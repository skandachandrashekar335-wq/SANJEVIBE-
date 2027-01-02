// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Dual-graph (`WEB` `RD`/`RDMM` + `WEB_REMIX` `RDAMVM`/`Related`) AutoPlay Mix fusion,
//! movie/album & artist interleaving, diagnostics, and live skip-pivot reranker.

use crate::models::Song;
use crate::taste::adaptive::{score_song_affinity, AdaptiveTasteSnapshot, RecommendationMode};
use crate::taste::filter::{
    canonical_track_key, extract_movie_or_album_tag, is_autoplay_junk_with_prefs,
    is_unwanted_remix, write_canonical_track_key,
};
use crate::taste::{detect_track_language, is_song_excluded, split_artists, TrackLanguage};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoPlayDiagnostics {
    pub radio_count: usize,
    #[serde(default)]
    pub web_rd_count: usize,
    #[serde(default)]
    pub rdmm_count: usize,
    pub related_count: usize,
    pub transition_count: usize,
    pub junk_filtered: usize,
    pub deduped: usize,
    #[serde(default)]
    pub excluded_count: usize,
    #[serde(default)]
    pub crossover_count: usize,
    #[serde(default)]
    pub unique_artists: usize,
    #[serde(default)]
    pub latency_ms: u64,
    #[serde(default)]
    pub language_distribution: std::collections::BTreeMap<String, usize>,
    pub language_coherence_pct: u8,
    pub final_count: usize,
    #[serde(default)]
    pub source_label: String,
}

fn primary_artist_key(song: &Song) -> String {
    split_artists(&song.artist)
        .into_iter()
        .next()
        .map(|a| a.trim().to_lowercase())
        .unwrap_or_default()
}

/// Detects whether a user's real listening history / `RDMM` pool genuinely spans multiple
/// known languages (requiring at least 2 tracks in each of >= 2 languages so a single stray
/// track never enables cross-language crossover injections).
pub fn is_multilanguage_profile(songs: &[Song]) -> bool {
    let mut counts: std::collections::HashMap<TrackLanguage, usize> =
        std::collections::HashMap::new();
    for s in songs.iter().take(40) {
        let l = detect_track_language(&s.title, &s.artist);
        if l != TrackLanguage::Unknown {
            *counts.entry(l).or_insert(0) += 1;
        }
    }
    counts.values().filter(|&&c| c >= 2).count() >= 2
}

/// Backward-compatible wrapper around `fuse_dual_graph_mix` for `RDAMVM` + `Related` + transitions.
#[allow(clippy::too_many_arguments)]
pub fn fuse_and_rank_autoplay(
    radio_songs: Vec<Song>,
    related_songs: Vec<Song>,
    transition_songs: Vec<Song>,
    seed_song: &Song,
    mode: RecommendationMode,
    snapshot: &AdaptiveTasteSnapshot,
    blocked_ids: &HashSet<String>,
    recent_played_ids: &HashSet<String>,
    excluded_artists: &HashSet<String>,
    limit: usize,
) -> (Vec<Song>, AutoPlayDiagnostics) {
    fuse_dual_graph_mix(
        Vec::new(),
        radio_songs,
        related_songs,
        Vec::new(),
        transition_songs,
        seed_song,
        mode,
        snapshot,
        blocked_ids,
        recent_played_ids,
        excluded_artists,
        false,
        limit,
    )
}

/// Dual-graph YouTube (`WEB` `RD<seed>` + `RDMM` My Mix) & YouTube Music (`WEB_REMIX` `RDAMVM`
/// + `Related` tab) + local transition fusion engine calibrated against `docs/youtube-algorithm-study.md`:
/// - `ExactYoutubeOrder`: preserves `RD<seed>` (or `RDAMVM` fallback) order after queue and user exclusions.
/// - `AdaptiveTasteMix` / `BalancedMix`:
///   - Filters spam (`1 hour`, reactions, podcasts, karaoke, etc.) while keeping official
///     `Visualizer`, `Lyric Video`, `Video with Lyrics`, and `From "<Movie>"` releases.
///   - Artist-aware canonical dedupe so distinct same-title songs stay intact.
///   - Interleaves same-movie/album & same-artist tracks with `>= 2`-slot gaps when alternatives exist.
///   - Allows ~1-in-6 controlled cross-language taste favorites from `RDMM` **only** when
///     `allow_multilang_crossover` is true (proven by user's multi-language listening history).
#[allow(clippy::too_many_arguments)]
pub fn fuse_dual_graph_mix(
    web_rd_songs: Vec<Song>,
    radio_songs: Vec<Song>,
    related_songs: Vec<Song>,
    rdmm_songs: Vec<Song>,
    transition_songs: Vec<Song>,
    seed_song: &Song,
    mode: RecommendationMode,
    snapshot: &AdaptiveTasteSnapshot,
    blocked_ids: &HashSet<String>,
    recent_played_ids: &HashSet<String>,
    excluded_artists: &HashSet<String>,
    allow_multilang_crossover: bool,
    limit: usize,
) -> (Vec<Song>, AutoPlayDiagnostics) {
    let source_label = match (
        !web_rd_songs.is_empty(),
        !radio_songs.is_empty(),
        !rdmm_songs.is_empty(),
    ) {
        (true, true, true) => "YouTube Mix + YT Music + My Mix",
        (true, true, false) => "YouTube Mix + YT Music",
        (true, false, _) => "YouTube Mix (RD)",
        (false, true, true) => "YT Music Radio + My Mix",
        (false, true, false) => "YT Music Radio",
        _ => "Personalized Mix",
    }
    .to_string();

    let mut diag = AutoPlayDiagnostics {
        radio_count: radio_songs.len(),
        web_rd_count: web_rd_songs.len(),
        rdmm_count: rdmm_songs.len(),
        related_count: related_songs.len(),
        transition_count: transition_songs.len(),
        source_label,
        ..Default::default()
    };

    let excl_lower: HashSet<String> = excluded_artists
        .iter()
        .map(|a| a.trim().to_lowercase())
        .collect();

    if mode == RecommendationMode::ExactYoutubeOrder {
        let mut seen = HashSet::new();
        let mut kept = Vec::new();
        for primary in [web_rd_songs, radio_songs] {
            kept = primary
                .into_iter()
                .filter(|s| {
                    let canon = canonical_track_key(s);
                    s.id != seed_song.id
                        && !snapshot.hard_blocked_ids.contains(&s.id)
                        && !is_song_excluded(s, blocked_ids, &excl_lower)
                        && !recent_played_ids.contains(&s.id)
                        && !recent_played_ids.contains(&canon)
                        && seen.insert(s.id.clone())
                })
                .take(limit)
                .collect();
            if !kept.is_empty() {
                break;
            }
        }
        diag.final_count = kept.len();
        diag.language_coherence_pct = 100;
        return (kept, diag);
    }

    let seed_lang = detect_track_language(&seed_song.title, &seed_song.artist);
    let seed_movie = extract_movie_or_album_tag(&seed_song.title);
    let mut seen_ids = HashSet::new();
    let mut seen_keys = HashSet::new();
    seen_ids.insert(seed_song.id.clone());
    seen_keys.insert(canonical_track_key(seed_song));

    let mut main_pool: Vec<(f64, Song)> = Vec::new();
    let mut crossover_pool: Vec<(f64, Song)> = Vec::new();

    // Graduated multi-source agreement + bounded Reciprocal Rank Fusion (RRF, k=60)
    // across distinct candidate sources. Duplicate uploads inside one source never stack.
    let mut source_hits: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut rrf_scores: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for source in [
        &web_rd_songs,
        &radio_songs,
        &transition_songs,
        &rdmm_songs,
        &related_songs,
    ] {
        let mut seen_in_source = HashSet::new();
        for (rank_idx, song) in source.iter().take(40).enumerate() {
            let key = canonical_track_key(song);
            if seen_in_source.insert(key.clone()) {
                *source_hits.entry(key.clone()).or_insert(0) += 1;
                *rrf_scores.entry(key).or_insert(0.0) += 1.0 / (60.0 + (rank_idx as f64 + 1.0));
            }
        }
    }
    let affinity_weight = match mode {
        RecommendationMode::BalancedMix => 0.25,
        RecommendationMode::AdaptiveTasteMix => 0.65,
        RecommendationMode::ExactYoutubeOrder => 0.0,
    };
    let mut key_buf = String::with_capacity(64);
    let mut ingest = |songs: Vec<Song>, source_base: f64, rank_decay: f64, is_rdmm: bool| {
        for (idx, s) in songs.into_iter().enumerate() {
            if snapshot.hard_blocked_ids.contains(&s.id)
                || is_song_excluded(&s, blocked_ids, &excl_lower)
            {
                diag.excluded_count += 1;
                continue;
            }
            if is_autoplay_junk_with_prefs(&s, snapshot.prefers_extended_or_interludes) {
                diag.junk_filtered += 1;
                continue;
            }
            write_canonical_track_key(&s, &mut key_buf);
            if recent_played_ids.contains(&s.id) || recent_played_ids.contains(&key_buf) {
                continue;
            }
            let hits = source_hits.get(&key_buf).copied().unwrap_or(1);
            let agreement = match hits {
                0 | 1 => 0.0,
                2 => 0.35,
                _ => 0.65,
            };
            let rrf_bonus = if hits >= 2 {
                (rrf_scores.get(&key_buf).copied().unwrap_or(0.0) * 12.0).min(0.50)
            } else {
                0.0
            };
            if !seen_ids.insert(s.id.clone()) || seen_keys.contains(&key_buf) {
                diag.deduped += 1;
                continue;
            }
            seen_keys.insert(key_buf.clone());

            let cand_lang = detect_track_language(&s.title, &s.artist);
            let is_cross_lang = seed_lang != TrackLanguage::Unknown
                && cand_lang != TrackLanguage::Unknown
                && cand_lang != seed_lang;
            let lang_bonus = match (seed_lang, cand_lang) {
                (TrackLanguage::Unknown, _) | (_, TrackLanguage::Unknown) => 0.0,
                (a, b) if a == b => 2.2,
                _ => -3.2,
            };

            let rank_prior = (source_base - (idx as f64) * rank_decay).max(0.0);
            let affinity = score_song_affinity(&s, snapshot);
            let remix_penalty = if is_unwanted_remix(&s, snapshot.prefers_remixes_or_live) {
                -6.5
            } else {
                0.0
            };
            if is_rdmm && is_cross_lang {
                if !allow_multilang_crossover {
                    continue;
                }
                crossover_pool.push((rank_prior + affinity * 0.6 + remix_penalty, s));
            } else {
                let score = rank_prior
                    + agreement
                    + rrf_bonus
                    + lang_bonus
                    + affinity * affinity_weight
                    + remix_penalty;
                main_pool.push((score, s));
            }
        }
    };

    ingest(web_rd_songs, 3.4, 0.07, false);
    ingest(radio_songs, 3.0, 0.08, false);
    ingest(transition_songs, 2.7, 0.10, false);
    ingest(rdmm_songs, 2.4, 0.09, true);
    ingest(related_songs, 2.2, 0.06, false);

    main_pool.sort_by(|a, b| b.0.total_cmp(&a.0));
    crossover_pool.sort_by(|a, b| b.0.total_cmp(&a.0));

    // Interleaving pass matching real YouTube Mix spacing:
    // - Never stack same movie/album or same primary artist back-to-back (prefer gap >= 2 slots).
    // - Inject ~1-in-6 personal RDMM crossover track when allow_multilang_crossover is true.
    let mut final_list: Vec<Song> =
        Vec::with_capacity(limit.min(main_pool.len() + crossover_pool.len()));
    let mut recent_movies: Vec<Option<String>> = vec![seed_movie];
    let mut recent_artists: Vec<String> = vec![primary_artist_key(seed_song)];

    while final_list.len() < limit && (!main_pool.is_empty() || !crossover_pool.is_empty()) {
        // Controlled crossover slot at positions 5, 11, 17... (1-in-6 ratio)
        let slot_num = final_list.len() + 1;
        if allow_multilang_crossover
            && !crossover_pool.is_empty()
            && slot_num >= 5
            && (slot_num - 5).is_multiple_of(6)
        {
            let (_, pick) = crossover_pool.remove(0);
            diag.crossover_count += 1;
            recent_movies.push(extract_movie_or_album_tag(&pick.title));
            recent_artists.push(primary_artist_key(&pick));
            final_list.push(pick);
            continue;
        }

        // Never drain the remaining crossover pool into consecutive slots.
        if main_pool.is_empty() {
            break;
        }

        let best_score = main_pool[0].0;

        // Lightweight Maximal Marginal Relevance (MMR) selection over top candidate slice:
        // balances relevance score against artist, movie/album, and language redundancy.
        let ratio = if snapshot.exploration_ratio.is_finite() {
            snapshot.exploration_ratio.clamp(0.0, 0.5)
        } else {
            0.20
        };
        let lambda = (1.0 - ratio).clamp(0.50, 1.00);
        let search_limit = main_pool.len().min(32);
        let mut best_mmr_idx: Option<usize> = None;
        let mut best_mmr_val = f64::NEG_INFINITY;
        for (i, (sc, s)) in main_pool.iter().take(search_limit).enumerate() {
            let a = primary_artist_key(s);
            let is_repeat_artist = !a.is_empty()
                && recent_artists
                    .iter()
                    .rev()
                    .take(3)
                    .any(|wa| !wa.is_empty() && wa == &a);
            let score_floor = if is_repeat_artist {
                best_score - 2.5
            } else {
                best_score - 4.0
            };
            if *sc < score_floor {
                continue;
            }
            if seed_lang != TrackLanguage::Unknown {
                let l = detect_track_language(&s.title, &s.artist);
                if l != TrackLanguage::Unknown && l != seed_lang {
                    continue;
                }
            }
            let mv = extract_movie_or_album_tag(&s.title);
            let mut max_sim = 0.0f64;
            if is_repeat_artist {
                max_sim = max_sim.max(0.85);
            }
            if mv.as_deref().is_some_and(|m| {
                recent_movies
                    .iter()
                    .rev()
                    .take(2)
                    .flatten()
                    .any(|wm| wm == m)
            }) {
                max_sim = max_sim.max(0.90);
            }
            // Genuine MMR trade-off: exploration_ratio = 0.0 is pure relevance (lambda = 1.0),
            // higher exploration penalizes artist/movie redundancy across all candidates.
            let repeat_penalty = if is_repeat_artist && lambda < 0.999 {
                1.8
            } else {
                0.0
            };
            let mmr = lambda * (*sc) - (1.0 - lambda) * (max_sim * 4.5) - repeat_penalty;
            if mmr > best_mmr_val {
                best_mmr_val = mmr;
                best_mmr_idx = Some(i);
            }
        }

        let pick_idx = best_mmr_idx
            .or_else(|| {
                // Relax movie gap first, still avoid consecutive identical artist/movie
                // and keep language locked when the user is monolingual.
                let last_artist = recent_artists.last().map(String::as_str).unwrap_or("");
                let last_movie = recent_movies.last().and_then(|m| m.as_deref());
                main_pool.iter().position(|(sc, s)| {
                    if *sc < best_score - 2.5 {
                        return false;
                    }
                    if !allow_multilang_crossover && seed_lang != TrackLanguage::Unknown {
                        let l = detect_track_language(&s.title, &s.artist);
                        if l != TrackLanguage::Unknown && l != seed_lang {
                            return false;
                        }
                    }
                    let a = primary_artist_key(s);
                    let mv = extract_movie_or_album_tag(&s.title);
                    (a.is_empty() || a != last_artist)
                        && (mv.as_deref().is_none() || mv.as_deref() != last_movie)
                })
            })
            .unwrap_or(0);

        let (_, chosen) = main_pool.remove(pick_idx);
        recent_movies.push(extract_movie_or_album_tag(&chosen.title));
        recent_artists.push(primary_artist_key(&chosen));
        final_list.push(chosen);
    }

    let mut unique_artist_set: HashSet<String> = HashSet::new();
    for s in &final_list {
        let a = primary_artist_key(s);
        if !a.is_empty() {
            unique_artist_set.insert(a);
        }
        let l = detect_track_language(&s.title, &s.artist);
        *diag
            .language_distribution
            .entry(l.as_str().to_string())
            .or_insert(0) += 1;
    }
    diag.unique_artists = unique_artist_set.len();
    if !final_list.is_empty() && seed_lang != TrackLanguage::Unknown {
        let coherent = final_list
            .iter()
            .filter(|s| {
                let l = detect_track_language(&s.title, &s.artist);
                l == TrackLanguage::Unknown || l == seed_lang
            })
            .count();
        diag.language_coherence_pct = ((coherent * 100) / final_list.len()).min(100) as u8;
    } else {
        diag.language_coherence_pct = 100;
    }
    diag.final_count = final_list.len();
    (final_list, diag)
}

/// Immediately re-ranks ONLY upcoming Tier 2 AutoPlay slots (`current_index+1..`) after an
/// early skip or `Not interested`. Never touches played history or Tier 1 `manual_queue`!
pub fn rerank_tier2_on_skip(
    items: &mut [Song],
    current_index: usize,
    skipped_song: &Song,
    snapshot: &AdaptiveTasteSnapshot,
) {
    let start = current_index.saturating_add(1);
    if start >= items.len() {
        return;
    }
    let skipped_artist = primary_artist_key(skipped_song);
    // Graduated penalty: a single skip gently demotes the artist (-2.0), whereas repeated
    // session skips (tracked via cooled_down_artists) apply a stronger penalty (-4.0).
    let artist_penalty =
        if !skipped_artist.is_empty() && snapshot.cooled_down_artists.contains(&skipped_artist) {
            4.0
        } else {
            2.0
        };
    let tail = &mut items[start..];
    tail.sort_by(|a, b| {
        let sa = score_song_affinity(a, snapshot)
            - if a.id == skipped_song.id { 20.0 } else { 0.0 }
            - if !skipped_artist.is_empty() && primary_artist_key(a) == skipped_artist {
                artist_penalty
            } else {
                0.0
            };
        let sb = score_song_affinity(b, snapshot)
            - if b.id == skipped_song.id { 20.0 } else { 0.0 }
            - if !skipped_artist.is_empty() && primary_artist_key(b) == skipped_artist {
                artist_penalty
            } else {
                0.0
            };
        sb.total_cmp(&sa)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taste::{TasteEvent, TasteSignalKind};

    fn song(id: &str, title: &str, artist: &str, duration: u32) -> Song {
        Song {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            thumbnail: None,
            duration,
        }
    }

    #[test]
    fn fuses_radio_related_and_transitions_with_junk_dedupe_dislike_and_language_guard() {
        let seed = song("s0", "Radhimaa", "Sai Abhyankkar", 240);
        let radio = vec![
            song("j1", "Rain 1 Hour Loop", "Sleep", 3600),
            song("d1", "Disliked Tamil Track", "Anirudh", 200),
            song("t1", "Oorum Blood (Official Video)", "Sai Abhyankkar", 210),
            song("t2", "Oorum Blood (Lyric Video)", "Sai Abhyankkar", 210),
            song("h1", "Tum Hi Ho", "Arijit Singh", 250),
        ];
        let related = vec![
            song("t3", "Aasa Kooda", "Sai Abhyankkar", 215),
            song("t4", "Katchi Sera", "Anirudh", 205),
        ];
        let trans = vec![song("t5", "Vikram Title", "Anirudh", 220)];
        let mut blocked = HashSet::new();
        blocked.insert("d1".to_string());

        let (ranked, diag) = fuse_and_rank_autoplay(
            radio,
            related,
            trans,
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &AdaptiveTasteSnapshot::default(),
            &blocked,
            &HashSet::new(),
            &HashSet::new(),
            10,
        );
        assert_eq!(diag.junk_filtered, 1);
        assert_eq!(diag.deduped, 1);
        assert_eq!(diag.excluded_count, 1);
        assert!(diag.unique_artists >= 2);
        assert!(!diag.language_distribution.is_empty());
        assert!(diag.language_coherence_pct >= 75);
        assert!(!ranked.iter().any(|s| s.id == "d1"));
        assert!(!ranked.iter().any(|s| s.id == "j1"));
        assert!(
            ranked.iter().position(|s| s.id == "t4").unwrap()
                < ranked.iter().position(|s| s.id == "h1").unwrap()
        );
    }

    #[test]
    fn dual_graph_interleaves_same_album_and_injects_controlled_multilang_crossover() {
        let seed = song(
            "s0",
            "Radhimaa (Visualizer) | FilmAlpha | Star",
            "Label One",
            180,
        );
        let web_rd = vec![
            song(
                "a1",
                "Alpha Two Lyric Video | FilmAlpha | Star",
                "Label One",
                170,
            ),
            song("b1", "Beta Track | FilmBeta | Star", "Label Two", 190),
            song("c1", "Gamma Track (From \"FilmGamma\")", "Anirudh", 200),
            song("d1", "Delta Track | FilmDelta", "Harris Jayaraj", 210),
            song("e1", "Epsilon Track | FilmEpsilon", "Yuvan", 195),
            song("a2", "Alpha Three | FilmAlpha", "Label Three", 185),
        ];
        let rdmm = vec![
            song("en1", "Tum Hi Ho", "Arijit Singh", 240), // Hindi crossover from user RDMM
        ];
        let (ranked, diag) = fuse_dual_graph_mix(
            web_rd,
            vec![],
            vec![],
            rdmm,
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            true,
            7,
        );
        assert_eq!(diag.web_rd_count, 6);
        assert_eq!(diag.rdmm_count, 1);
        assert!(diag.source_label.contains("YouTube Mix"));
        // Same movie ("filmalpha") must NOT be placed at slot 1 right after the seed!
        assert_ne!(ranked[0].id, "a1");
        // Controlled crossover appears around slot 5 (index 4) when multilang history is true!
        assert_eq!(ranked[4].id, "en1");
    }

    #[test]
    fn crossover_requires_history_and_cannot_fill_the_tail() {
        let seed = song("seed", "தமிழ்", "Artist", 200);
        let personal = vec![song("x", "हिन्दी", "A", 200), song("y", "संगीत", "B", 200)];
        for allowed in [false, true] {
            let main = (1..=4)
                .map(|n| {
                    song(
                        &n.to_string(),
                        &format!("தமிழ் {n}"),
                        &format!("Artist {n}"),
                        180,
                    )
                })
                .collect();
            let (tracks, _) = fuse_dual_graph_mix(
                main,
                vec![],
                vec![],
                personal.clone(),
                vec![],
                &seed,
                RecommendationMode::AdaptiveTasteMix,
                &AdaptiveTasteSnapshot::default(),
                &HashSet::new(),
                &HashSet::new(),
                &HashSet::new(),
                allowed,
                20,
            );
            assert_eq!(tracks.len(), if allowed { 5 } else { 4 });
        }
    }

    #[test]
    fn exact_order_refill_respects_queue_and_artist_exclusions() {
        let (tracks, _) = fuse_dual_graph_mix(
            vec![
                song("queued", "Queued", "A", 200),
                song("blocked", "Blocked", "B", 200),
                song("first", "First", "C", 200),
                song("second", "Second", "D", 200),
            ],
            vec![],
            vec![],
            vec![],
            vec![],
            &song("seed", "Seed", "E", 200),
            RecommendationMode::ExactYoutubeOrder,
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &HashSet::from(["queued".into()]),
            &HashSet::from(["b".into()]),
            false,
            20,
        );
        assert_eq!(
            tracks.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    #[test]
    fn exact_order_uses_radio_when_web_is_filtered() {
        let (tracks, _) = fuse_dual_graph_mix(
            vec![
                song("queued", "Queued", "A", 200),
                song("blocked", "Blocked", "B", 200),
            ],
            vec![
                song("first", "First", "C", 200),
                song("second", "Second", "D", 200),
            ],
            vec![],
            vec![],
            vec![],
            &song("seed", "Seed", "E", 200),
            RecommendationMode::ExactYoutubeOrder,
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &HashSet::from(["queued".into()]),
            &HashSet::from(["b".into()]),
            false,
            20,
        );
        assert_eq!(
            tracks.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    #[test]
    fn early_skip_reranks_only_tier2_after_current_index() {
        let skipped = song("a1", "Skipped Track", "BadArtist", 200);
        let mut items = vec![
            song("prev", "Played", "Artist0", 200),
            skipped.clone(),
            song("a2", "Same Bad Artist", "BadArtist", 200),
            song("g1", "Fresh Great Track", "GoodArtist", 200),
        ];
        let mut snap = AdaptiveTasteSnapshot::default();
        snap.artist_scores.insert("goodartist".into(), 2.0);
        let _ = TasteEvent::new(&skipped, TasteSignalKind::EarlySkip, None, 1_760_000_000);
        rerank_tier2_on_skip(&mut items, 1, &skipped, &snap);
        assert_eq!(items[0].id, "prev");
        assert_eq!(items[1].id, "a1");
        assert_eq!(items[2].id, "g1");
        assert_eq!(items[3].id, "a2");
    }

    #[test]
    fn artist_diversity_caps_to_one_per_four_track_window_when_alternatives_exist() {
        let seed = song("s0", "Seed", "Other", 200);
        let radio = vec![
            song("1", "T1", "ArtA", 200),
            song("2", "T2", "ArtA", 200),
            song("3", "T3", "ArtA", 200),
            song("4", "T4", "ArtB", 200),
            song("5", "T5", "ArtC", 200),
            song("6", "T6", "ArtD", 200),
        ];
        let (ranked, _) = fuse_and_rank_autoplay(
            radio,
            vec![],
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            4,
        );
        let unique_artists: HashSet<String> = ranked.iter().map(primary_artist_key).collect();
        assert_eq!(unique_artists.len(), 4);
    }

    #[test]
    fn exploration_ratio_sweep_changes_mmr_diversity_ordering() {
        let seed = song("s0", "Seed", "Other", 200);
        let make_radio = || {
            vec![
                song("a1", "One", "ArtA", 200),
                song("a2", "Two", "ArtA", 200),
                song("a3", "Three", "ArtA", 200),
                song("b1", "Four", "ArtB", 200),
                song("c1", "Five", "ArtC", 200),
            ]
        };

        let pure_rel = AdaptiveTasteSnapshot {
            exploration_ratio: 0.0,
            ..Default::default()
        };
        let (rel_order, _) = fuse_and_rank_autoplay(
            make_radio(),
            vec![],
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &pure_rel,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            4,
        );

        let diverse = AdaptiveTasteSnapshot {
            exploration_ratio: 0.5,
            ..Default::default()
        };
        let (div_order, _) = fuse_and_rank_autoplay(
            make_radio(),
            vec![],
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &diverse,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            4,
        );

        let rel_ids: Vec<&str> = rel_order.iter().map(|s| s.id.as_str()).collect();
        let div_ids: Vec<&str> = div_order.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(rel_ids, vec!["a1", "a2", "a3", "b1"]);
        assert_eq!(div_ids, vec!["a1", "b1", "c1", "a2"]);
    }

    #[test]
    fn is_multilanguage_profile_ignores_single_stray_track() {
        let one_stray = vec![
            song("t1", "தமிழ் 1", "A", 200),
            song("t2", "தமிழ் 2", "B", 200),
            song("t3", "தமிழ் 3", "C", 200),
            song("h1", "हिन्दी 1", "D", 200),
        ];
        assert!(!is_multilanguage_profile(&one_stray));

        let genuinely_bilingual = vec![
            song("t1", "தமிழ் 1", "A", 200),
            song("t2", "தமிழ் 2", "B", 200),
            song("h1", "हिन्दी 1", "D", 200),
            song("h2", "हिन्दी 2", "E", 200),
        ];
        assert!(is_multilanguage_profile(&genuinely_bilingual));
    }

    #[test]
    fn canonical_key_in_recent_played_ids_skips_reupload_variant() {
        let seed = song("s0", "Seed", "Other", 200);
        let played = song("orig", "Hukum - Official Video", "Anirudh", 200);
        let recent = HashSet::from([canonical_track_key(&played)]);
        let (ranked, _) = fuse_dual_graph_mix(
            vec![
                song("dup", "Hukum - Lyrical", "Anirudh - Topic", 200),
                song("fresh", "Badass", "Anirudh", 210),
            ],
            vec![],
            vec![],
            vec![],
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &recent,
            &HashSet::new(),
            false,
            5,
        );
        assert_eq!(
            ranked.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["fresh"]
        );
    }
}
