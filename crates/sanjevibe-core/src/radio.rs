// SPDX-License-Identifier: GPL-3.0-only
//! Session radio. Fetch and score without owning the transport lock.
//! The transport commits a plan only if its playback generation is still active.
use super::*;
use crate::taste::{canonical_track_key, fuse_dual_graph_mix, is_multilanguage_profile};
use std::time::{Duration, Instant};
use tokio::time::{timeout_at, Instant as Deadline};

#[derive(Default, Clone)]
struct Sources {
    web: Vec<Song>,
    radio: Vec<Song>,
    personal: Vec<Song>,
}

// Accept partial results. A personal list alone cannot determine the seed context.
async fn gather(
    web: impl std::future::Future<Output = Vec<Song>>,
    radio: impl std::future::Future<Output = Vec<Song>>,
    personal: impl std::future::Future<Output = Vec<Song>>,
    budget: Duration,
    urgent: bool,
    eligible: impl Fn(&Sources) -> bool,
) -> Sources {
    tokio::pin!(web, radio, personal);
    let mut out = Sources::default();
    let mut done = [false; 3];
    let mut deadline = Deadline::now() + budget;
    while !done.iter().all(|v| *v) {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            v = &mut web, if !done[0] => { out.web = v; done[0] = true; }
            v = &mut radio, if !done[1] => { out.radio = v; done[1] = true; }
            v = &mut personal, if !done[2] => { out.personal = v; done[2] = true; }
        }
        if urgent {
            if (!out.web.is_empty() || !out.radio.is_empty()) && eligible(&out) {
                break;
            }
        } else if out.web.len() >= 8 || out.radio.len() >= 8 {
            deadline = deadline.min(Deadline::now() + Duration::from_millis(220));
        }
    }
    out
}

fn excluded(q: &QueueState) -> HashSet<String> {
    let mut ids: HashSet<_> = q.recent_played_ids.iter().cloned().collect();
    for song in q
        .items
        .iter()
        .chain(&q.manual_queue)
        .chain(q.current_track())
    {
        ids.insert(song.id.clone());
        ids.insert(canonical_track_key(song));
    }
    ids
}

pub(super) fn admit(q: &QueueState, songs: Vec<Song>) -> Vec<Song> {
    let mut seen = excluded(q);
    songs
        .into_iter()
        .filter(|s| seen.insert(s.id.clone()) && seen.insert(canonical_track_key(s)))
        .collect()
}

struct Profile {
    artists: HashSet<String>,
    blocked: HashSet<String>,
    prefs: TastePreferences,
    taste: taste::AdaptiveTasteSnapshot,
    transitions: Vec<Song>,
    multilingual: bool,
}

impl Profile {
    fn load(cache: &CacheManager, id: &str) -> Result<Self> {
        let db = &cache.db;
        let prefs: TastePreferences = db
            .get_setting("taste_preferences_json")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut taste = compute_adaptive_snapshot(
            &db.list_taste_events(MAX_TASTE_EVENTS)?,
            Utc::now().timestamp(),
        );
        taste.exploration_ratio = prefs.exploration_ratio.clamp(0.0, 0.5);
        let edges = db.list_transitions_from(id, 10);
        apply_transition_boosts(&mut taste, &edges);
        let ids: Vec<_> = edges.into_iter().map(|(id, _)| id).collect();
        Ok(Self {
            artists: db.list_excluded_artists()?.into_iter().collect(),
            blocked: db.list_disliked_ids()?,
            transitions: db.get_songs_by_ids(&ids)?,
            multilingual: is_multilanguage_profile(&db.list_recent_played_songs(40)?),
            prefs,
            taste,
        })
    }

    fn rank(
        &self,
        seed: &Song,
        sources: Sources,
        seen: &HashSet<String>,
    ) -> (Vec<Song>, AutoPlayDiagnostics) {
        fuse_dual_graph_mix(
            sources.web,
            sources.radio,
            Vec::new(),
            sources.personal,
            self.transitions.clone(),
            seed,
            self.prefs.radio_recommendation_mode,
            &self.taste,
            &self.blocked,
            seen,
            &self.artists,
            self.multilingual,
            12,
        )
    }
}

pub(super) async fn plan(
    client: &InnerTubeClient,
    cache: Arc<CacheManager>,
    queue: &Mutex<QueueState>,
    seed: Song,
    urgent: bool,
) -> Result<(Vec<Song>, AutoPlayDiagnostics)> {
    let start = Instant::now();
    let deadline = Deadline::now() + Duration::from_secs(if urgent { 4 } else { 7 });
    let original_scope = account_scope_key(&client.auth_state().await);
    let seed_id = seed.id.clone();
    let read = tokio::task::spawn_blocking(move || Profile::load(&cache, &seed_id));
    let worker_error = |_| crate::error::CoreError::InvalidState("Radio worker interrupted".into());
    let profile = read.await.map_err(worker_error)??;
    let seen = {
        let q = queue.lock().await;
        excluded(&q)
    };
    let id = &seed.id;
    let playlist = format!("RD{id}");
    let sources = gather(
        async {
            client
                .youtube_web_mix(Some(id), &playlist)
                .await
                .map(|v| v.0)
                .unwrap_or_default()
        },
        async { client.up_next_mix(id).await.unwrap_or_default() },
        async {
            if urgent {
                Vec::new()
            } else {
                client.youtube_my_mix(Some(id)).await.unwrap_or_default()
            }
        },
        Duration::from_millis(if urgent { 2300 } else { 4800 }),
        urgent,
        |partial| {
            // Check a bounded prefix with the same exclusions as final admission.
            // Exact order gives the web source priority until it resolves or times out.
            if profile.prefs.radio_recommendation_mode == RecommendationMode::ExactYoutubeOrder
                && partial.web.is_empty()
            {
                return false;
            }
            let sample = Sources {
                web: partial.web.iter().take(12).cloned().collect(),
                radio: partial.radio.iter().take(12).cloned().collect(),
                personal: Vec::new(),
            };
            !profile.rank(&seed, sample, &seen).0.is_empty()
        },
    )
    .await;
    let (mut profile, mut seed, mut seen, mut result, sources) =
        tokio::task::spawn_blocking(move || {
            let saved = if urgent {
                sources.clone()
            } else {
                Sources::default()
            };
            let result = profile.rank(&seed, sources, &seen);
            (profile, seed, seen, result, saved)
        })
        .await
        .map_err(worker_error)?;
    // If urgent primary sources yielded zero eligible tracks after filtering,
    // pull personalized My Mix candidates within the remaining deadline before falling back to search.
    if urgent
        && result.0.is_empty()
        && profile.prefs.radio_recommendation_mode != RecommendationMode::ExactYoutubeOrder
    {
        if let Ok(Ok(personal)) = timeout_at(
            deadline.min(Deadline::now() + Duration::from_millis(700)),
            client.youtube_my_mix(Some(&seed.id)),
        )
        .await
        {
            if !personal.is_empty() {
                let web = sources.web;
                let radio = sources.radio;
                let rerun = tokio::task::spawn_blocking(move || {
                    let ranked = profile.rank(
                        &seed,
                        Sources {
                            web,
                            radio,
                            personal,
                        },
                        &seen,
                    );
                    (profile, seed, seen, ranked)
                })
                .await
                .map_err(worker_error)?;
                profile = rerun.0;
                seed = rerun.1;
                seen = rerun.2;
                result = rerun.3;
            }
        }
    }
    if result.0.is_empty()
        && profile.prefs.radio_recommendation_mode != RecommendationMode::ExactYoutubeOrder
    {
        let query = build_language_safe_fallback_query(&seed, &profile.prefs);
        if let Ok(Ok(radio)) = timeout_at(deadline, client.search_similar_tracks(&query, "")).await
        {
            result = tokio::task::spawn_blocking(move || {
                profile.rank(
                    &seed,
                    Sources {
                        radio,
                        ..Default::default()
                    },
                    &seen,
                )
            })
            .await
            .map_err(worker_error)?;
            result.1.source_label = "Related search".into();
        }
    }
    if account_scope_key(&client.auth_state().await) != original_scope {
        return Err(crate::error::CoreError::InvalidState(
            "Account changed".into(),
        ));
    }
    result.1.latency_ms = start.elapsed().as_millis() as u64;
    Ok(result)
}

/// Fetch each artist once. Slow responses cannot hold completed shelves hostage.
pub(super) async fn shelves(
    client: Arc<InnerTubeClient>,
    seed: Option<&Song>,
    recent: &[Song],
    signed_in: bool,
) -> (Vec<Song>, Vec<(String, Vec<Song>)>, Vec<Song>) {
    let mut jobs = tokio::task::JoinSet::new();
    let mut artists = HashSet::new();
    let mut results = Vec::new();
    let mut personal = Vec::new();
    for song in seed.into_iter().chain(recent.iter().take(6)) {
        let Some(artist) = taste::split_artists(&song.artist).into_iter().next() else {
            continue;
        };
        if artist.is_empty() || !artists.insert(artist.to_lowercase()) {
            continue;
        }
        let client = client.clone();
        let index = artists.len();
        let id = song.id.clone();
        jobs.spawn(async move {
            (
                index,
                Some((artist, id.clone())),
                client.radio_mix(&id).await.unwrap_or_default(),
            )
        });
        if index == 3 {
            break;
        }
    }
    if signed_in {
        let id = seed.map(|s| s.id.clone());
        jobs.spawn(async move {
            (
                0,
                None,
                client
                    .youtube_my_mix(id.as_deref())
                    .await
                    .unwrap_or_default(),
            )
        });
    }
    let mut hero = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(result) = jobs.join_next().await {
            let Ok((index, artist, tracks)) = result else {
                continue;
            };
            if tracks.is_empty() {
                continue;
            }
            if let Some((artist, id)) = artist {
                if seed.is_some_and(|s| s.id == id) {
                    hero = tracks.clone()
                }
                results.push((index, (artist, tracks)));
            } else {
                personal = tracks
            }
        }
    })
    .await;
    results.sort_by_key(|v| v.0);
    (hero, results.into_iter().map(|v| v.1).collect(), personal)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;
    #[tokio::test]
    async fn urgent_candidates_do_not_wait_for_a_stalled_source() {
        let song = Song {
            id: "ok".into(),
            title: "Ready".into(),
            artist: "Singer".into(),
            duration: 180,
            thumbnail: None,
        };
        for n in [1, 3, 8] {
            let got = tokio::time::timeout(
                Duration::from_millis(500),
                gather(
                    async { vec![song.clone(); n] },
                    pending(),
                    pending(),
                    Duration::from_secs(3),
                    true,
                    |s| s.web.iter().any(|v| v.id == "ok"),
                ),
            )
            .await
            .unwrap();
            assert_eq!(got.web.len(), n);
        }
        let got = gather(
            async {
                vec![
                    Song {
                        id: "blocked".into(),
                        ..song.clone()
                    };
                    8
                ]
            },
            async {
                tokio::task::yield_now().await;
                vec![song.clone()]
            },
            pending(),
            Duration::from_secs(1),
            true,
            |s| s.radio.iter().chain(&s.web).any(|v| v.id == "ok"),
        )
        .await;
        assert_eq!(got.radio[0].id, "ok");
    }

    #[tokio::test]
    async fn unavailable_sources_do_not_block_ready_radio() {
        let songs: Vec<_> = (0..10)
            .map(|i| Song {
                id: i.to_string(),
                artist: "a".into(),
                title: i.to_string(),
                duration: 180,
                thumbnail: None,
            })
            .collect();
        let got = tokio::time::timeout(
            Duration::from_secs(2),
            gather(
                pending(),
                async { songs },
                pending(),
                Duration::from_secs(12),
                false,
                |_| false,
            ),
        )
        .await
        .unwrap();
        assert_eq!(got.radio.len(), 10);
    }
    #[tokio::test]
    async fn empty_sources_finish_without_retrying_completed_futures() {
        let got = gather(
            async { vec![] },
            pending(),
            async { vec![] },
            Duration::from_millis(10),
            false,
            |_| false,
        )
        .await;
        assert!(got.radio.is_empty());
    }

    #[tokio::test]
    async fn manual_edits_take_priority_at_commit_time() {
        let tmp = tempfile::tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let mut q = core.queue.lock().await;
        let song = Song {
            id: "first".into(),
            title: "First Song".into(),
            artist: "Singer".into(),
            thumbnail: None,
            duration: 180,
        };
        q.manual_queue.push(song.clone());
        let alternate = Song {
            id: "other".into(),
            ..song.clone()
        };
        let fresh = Song {
            id: "fresh".into(),
            title: "New Song".into(),
            ..song.clone()
        };
        let accepted = admit(&q, vec![song, alternate, fresh.clone(), fresh]);
        assert_eq!(accepted.len(), 1);
        assert_eq!(accepted[0].id, "fresh");
    }
}
