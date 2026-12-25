// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Lightweight, zero-ML, recency-weighted adaptive taste engine.
//!
//! Uses exponential time decay (7-day half-life for recent momentum blended with
//! 30-day half-life for core affinity) plus a short-term session vector (last 10
//! positive tracks) so shifting mood shifts Home immediately without hurting
//! YouTube Music's own `/next` radio parity.

use crate::models::{BrowseItem, BrowseSection, Song};
use crate::taste::{is_song_excluded, split_artists};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_TASTE_EVENTS: usize = 500;
const HALF_LIFE_SHORT_DAYS: f64 = 7.0;
const HALF_LIFE_LONG_DAYS: f64 = 30.0;
const SHORT_WEIGHT: f64 = 0.65;
const LONG_WEIGHT: f64 = 0.35;
const SKIP_DEMOTE_DAYS: i64 = 7;
const SESSION_VECTOR_LIMIT: usize = 10;

/// Controls whether recommendations keep YouTube Music's exact `/next` order
/// or apply SanjeVibe's lightweight recency-weighted adaptive blending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecommendationMode {
    ExactYoutubeOrder,
    #[default]
    AdaptiveTasteMix,
}

/// Implicit and explicit listening signals tracked in bounded SQLite storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TasteSignalKind {
    CompleteHigh,
    CompleteMid,
    EarlySkip,
    Replay24h,
    SearchPlay,
    QueueAdd,
    Download,
    Like,
    Dislike,
}

impl TasteSignalKind {
    pub fn weight(self) -> f64 {
        match self {
            Self::CompleteHigh => 1.0,
            Self::CompleteMid => 0.4,
            Self::EarlySkip => -0.8,
            Self::Replay24h => 1.5,
            Self::SearchPlay => 1.0,
            Self::QueueAdd => 0.8,
            Self::Download => 1.2,
            Self::Like => 3.0,
            Self::Dislike => -3.0,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::CompleteHigh => "complete_high",
            Self::CompleteMid => "complete_mid",
            Self::EarlySkip => "early_skip",
            Self::Replay24h => "replay_24h",
            Self::SearchPlay => "search_play",
            Self::QueueAdd => "queue_add",
            Self::Download => "download",
            Self::Like => "like",
            Self::Dislike => "dislike",
        }
    }

    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "complete_high" => Some(Self::CompleteHigh),
            "complete_mid" => Some(Self::CompleteMid),
            "early_skip" => Some(Self::EarlySkip),
            "replay_24h" => Some(Self::Replay24h),
            "search_play" => Some(Self::SearchPlay),
            "queue_add" => Some(Self::QueueAdd),
            "download" => Some(Self::Download),
            "like" => Some(Self::Like),
            "dislike" => Some(Self::Dislike),
            _ => None,
        }
    }

    /// Maps listened duration / total duration into a completion or early-skip signal.
    pub fn from_playback_progress(listened_sec: f64, duration_sec: u32) -> Option<Self> {
        if duration_sec == 0 {
            return if listened_sec >= 90.0 {
                Some(Self::CompleteHigh)
            } else if listened_sec >= 40.0 {
                Some(Self::CompleteMid)
            } else {
                None
            };
        }
        let ratio = (listened_sec / duration_sec as f64).clamp(0.0, 1.0);
        if ratio >= 0.80 {
            Some(Self::CompleteHigh)
        } else if ratio >= 0.40 {
            Some(Self::CompleteMid)
        } else if listened_sec >= 3.0 && ratio < 0.20 {
            Some(Self::EarlySkip)
        } else {
            None
        }
    }
}

/// Persisted row inside `taste_events` (bounded to `MAX_TASTE_EVENTS`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TasteEvent {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub genre_tag: Option<String>,
    pub signal: TasteSignalKind,
    pub weight: f64,
    pub created_at_epoch: i64,
}

impl TasteEvent {
    pub fn new(
        song: &Song,
        signal: TasteSignalKind,
        genre_tag: Option<String>,
        created_at_epoch: i64,
    ) -> Self {
        Self {
            video_id: song.id.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            genre_tag,
            signal,
            weight: signal.weight(),
            created_at_epoch,
        }
    }
}

/// Computed in-memory snapshot derived from recent `taste_events`.
#[derive(Debug, Clone, Default)]
pub struct AdaptiveTasteSnapshot {
    pub artist_scores: HashMap<String, f64>,
    pub track_scores: HashMap<String, f64>,
    pub genre_scores: HashMap<String, f64>,
    /// Most recent distinct positive tracks (newest first, max 10).
    pub session_vector: Vec<String>,
    /// Tracks early-skipped or disliked inside the last 7 days.
    pub recently_skipped_ids: HashSet<String>,
}

/// Blended exponential decay factor: 65% 7-day half-life + 35% 30-day half-life.
pub fn blended_recency_decay(age_secs: i64) -> f64 {
    let age_days = (age_secs.max(0) as f64) / 86_400.0;
    let ln2 = std::f64::consts::LN_2;
    let short_decay = (-ln2 * age_days / HALF_LIFE_SHORT_DAYS).exp();
    let long_decay = (-ln2 * age_days / HALF_LIFE_LONG_DAYS).exp();
    SHORT_WEIGHT * short_decay + LONG_WEIGHT * long_decay
}

/// Computes time-decayed artist, track, and genre affinity scores plus the
/// short-term session vector and 7-day skip-demotion set.
/// Expects `events` in any order; sorts newest-first internally for the session vector.
pub fn compute_adaptive_snapshot(
    events: &[TasteEvent],
    now_epoch: i64,
) -> AdaptiveTasteSnapshot {
    let mut snap = AdaptiveTasteSnapshot::default();
    if events.is_empty() {
        return snap;
    }
    let skip_cutoff = now_epoch - SKIP_DEMOTE_DAYS * 86_400;

    let mut ordered: Vec<&TasteEvent> = events.iter().collect();
    ordered.sort_by_key(|e| std::cmp::Reverse(e.created_at_epoch));

    let mut seen_session = HashSet::new();
    for ev in ordered {
        let decay = blended_recency_decay(now_epoch.saturating_sub(ev.created_at_epoch));
        let weighted = ev.weight * decay;

        *snap.track_scores.entry(ev.video_id.clone()).or_insert(0.0) += weighted;
        for artist in split_artists(&ev.artist) {
            let key = artist.trim().to_lowercase();
            if key.len() >= 2 {
                *snap.artist_scores.entry(key).or_insert(0.0) += weighted;
            }
        }
        if let Some(ref g) = ev.genre_tag {
            let key = g.trim().to_lowercase();
            if !key.is_empty() {
                *snap.genre_scores.entry(key).or_insert(0.0) += weighted;
            }
        }

        if ev.created_at_epoch >= skip_cutoff
            && matches!(ev.signal, TasteSignalKind::EarlySkip | TasteSignalKind::Dislike)
        {
            snap.recently_skipped_ids.insert(ev.video_id.clone());
        }

        if ev.weight > 0.0
            && snap.session_vector.len() < SESSION_VECTOR_LIMIT
            && seen_session.insert(ev.video_id.clone())
        {
            snap.session_vector.push(ev.video_id.clone());
        }
    }
    snap
}

fn primary_artist_key(song: &Song) -> String {
    split_artists(&song.artist)
        .into_iter()
        .next()
        .map(|a| a.trim().to_lowercase())
        .unwrap_or_default()
}

/// Applies YouTube Music radio parity ranking:
/// - `ExactYoutubeOrder`: returns `candidates` verbatim.
/// - `AdaptiveTasteMix`: preserves YouTube's `/next` order as the base, softly
///   demotes tracks hard-skipped/disliked in the last 7 days, and breaks up runs
///   of >2 consecutive songs by the same primary artist.
pub fn apply_radio_parity_ranking(
    candidates: Vec<Song>,
    mode: RecommendationMode,
    snapshot: &AdaptiveTasteSnapshot,
) -> Vec<Song> {
    if mode == RecommendationMode::ExactYoutubeOrder || candidates.len() <= 1 {
        return candidates;
    }

    // Stable partition: keep normal tracks in YouTube order, move recently skipped to tail
    let mut active = Vec::with_capacity(candidates.len());
    let mut demoted = Vec::new();
    for song in candidates {
        if snapshot.recently_skipped_ids.contains(&song.id) {
            demoted.push(song);
        } else {
            active.push(song);
        }
    }
    active.extend(demoted);

    // Diversity pass: never play >2 consecutive songs from the same primary artist
    let mut result = Vec::with_capacity(active.len());
    let mut remaining = active;
    while !remaining.is_empty() {
        let len = result.len();
        let blocked_artist = if len >= 2 {
            let a1 = primary_artist_key(&result[len - 1]);
            let a2 = primary_artist_key(&result[len - 2]);
            if !a1.is_empty() && a1 == a2 {
                Some(a1)
            } else {
                None
            }
        } else {
            None
        };

        let pick_idx = blocked_artist
            .as_deref()
            .and_then(|blocked| {
                remaining
                    .iter()
                    .position(|s| primary_artist_key(s) != blocked)
            })
            .unwrap_or(0);
        result.push(remaining.remove(pick_idx));
    }
    result
}

/// Scores a song against the recency-weighted adaptive snapshot.
pub fn score_song_affinity(song: &Song, snapshot: &AdaptiveTasteSnapshot) -> f64 {
    let mut score = snapshot.track_scores.get(&song.id).copied().unwrap_or(0.0);
    for artist in split_artists(&song.artist) {
        let key = artist.trim().to_lowercase();
        if let Some(a_score) = snapshot.artist_scores.get(&key) {
            score += a_score * 0.6;
        }
    }
    if snapshot.recently_skipped_ids.contains(&song.id) {
        score -= 2.5;
    }
    if let Some(pos) = snapshot.session_vector.iter().position(|id| id == &song.id) {
        // Gentle boost for current-session tracks (newest higher)
        score += (SESSION_VECTOR_LIMIT - pos) as f64 * 0.08;
    }
    score
}

/// Builds the dynamic `Based on Your Recent Listening` Home shelf:
/// blends ~80% recency-weighted affinity/history/likes with ~20% fresh discovery
/// tracks from seed radio mixes so Home adapts quickly without looping.
#[allow(clippy::too_many_arguments)]
pub fn build_adaptive_recent_shelf(
    recent_seeds: &[Song],
    yt_history: &[Song],
    liked_songs: &[Song],
    discovery_tracks: &[Song],
    snapshot: &AdaptiveTasteSnapshot,
    excl_tracks: &HashSet<String>,
    excl_artists: &HashSet<String>,
    limit: usize,
) -> Option<BrowseSection> {
    if limit == 0 {
        return None;
    }

    let mut seen = HashSet::new();
    let mut core_pool: Vec<(f64, Song)> = Vec::new();
    for song in recent_seeds.iter().chain(yt_history.iter()).chain(liked_songs.iter()) {
        if is_song_excluded(song, excl_tracks, excl_artists)
            || snapshot.recently_skipped_ids.contains(&song.id)
            || !seen.insert(song.id.clone())
        {
            continue;
        }
        core_pool.push((score_song_affinity(song, snapshot), song.clone()));
    }
    core_pool.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut fresh_pool: Vec<Song> = Vec::new();
    for song in discovery_tracks {
        if is_song_excluded(song, excl_tracks, excl_artists)
            || snapshot.recently_skipped_ids.contains(&song.id)
            || !seen.insert(song.id.clone())
        {
            continue;
        }
        fresh_pool.push(song.clone());
    }

    if core_pool.is_empty() && fresh_pool.is_empty() {
        return None;
    }

    // Target ~20% fresh discovery slots (at least 1 when discovery exists and limit >= 5)
    let target_fresh = if fresh_pool.is_empty() {
        0
    } else {
        ((limit as f64) * 0.20).round().max(1.0) as usize
    };
    let target_fresh = target_fresh.min(fresh_pool.len());
    let target_core = limit.saturating_sub(target_fresh).min(core_pool.len());

    let mut chosen: Vec<Song> = core_pool
        .into_iter()
        .take(target_core)
        .map(|(_, s)| s)
        .collect();
    let fresh_take = (limit - chosen.len()).min(fresh_pool.len());
    for (idx, song) in fresh_pool.into_iter().take(fresh_take).enumerate() {
        // Interleave fresh discovery smoothly (~every 4th position)
        let insert_at = ((idx + 1) * 4).min(chosen.len());
        chosen.insert(insert_at, song);
    }

    let items: Vec<BrowseItem> = chosen
        .into_iter()
        .map(|song| BrowseItem::Song { song })
        .collect();
    if items.is_empty() {
        return None;
    }

    Some(BrowseSection {
        title: "Based on Your Recent Listening".to_string(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, title: &str, artist: &str) -> Song {
        Song {
            id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            duration: 210,
            thumbnail: None,
        }
    }

    #[test]
    fn signal_weights_match_spec() {
        assert_eq!(TasteSignalKind::CompleteHigh.weight(), 1.0);
        assert_eq!(TasteSignalKind::CompleteMid.weight(), 0.4);
        assert_eq!(TasteSignalKind::EarlySkip.weight(), -0.8);
        assert_eq!(TasteSignalKind::Replay24h.weight(), 1.5);
        assert_eq!(TasteSignalKind::SearchPlay.weight(), 1.0);
        assert_eq!(TasteSignalKind::QueueAdd.weight(), 0.8);
        assert_eq!(TasteSignalKind::Download.weight(), 1.2);
        assert_eq!(TasteSignalKind::Like.weight(), 3.0);
        assert_eq!(TasteSignalKind::Dislike.weight(), -3.0);
    }

    #[test]
    fn playback_progress_maps_completion_and_early_skip() {
        assert_eq!(
            TasteSignalKind::from_playback_progress(170.0, 200),
            Some(TasteSignalKind::CompleteHigh)
        );
        assert_eq!(
            TasteSignalKind::from_playback_progress(100.0, 200),
            Some(TasteSignalKind::CompleteMid)
        );
        assert_eq!(
            TasteSignalKind::from_playback_progress(10.0, 200),
            Some(TasteSignalKind::EarlySkip)
        );
        assert_eq!(TasteSignalKind::from_playback_progress(1.5, 200), None);
        assert_eq!(TasteSignalKind::from_playback_progress(50.0, 200), None);
    }

    #[test]
    fn exponential_decay_prefers_recent_over_old() {
        let now = 1_760_000_000i64;
        let d_now = blended_recency_decay(0);
        let d_7d = blended_recency_decay(7 * 86_400);
        let d_30d = blended_recency_decay(30 * 86_400);
        assert!((d_now - 1.0).abs() < 1e-9);
        assert!(d_now > d_7d && d_7d > d_30d);

        let events = vec![
            TasteEvent::new(&song("old", "Old Song", "Old Artist"), TasteSignalKind::Like, None, now - 30 * 86_400),
            TasteEvent::new(&song("new", "New Song", "New Artist"), TasteSignalKind::Like, None, now - 3_600),
        ];
        let snap = compute_adaptive_snapshot(&events, now);
        assert!(snap.track_scores["new"] > snap.track_scores["old"] * 2.0);
        assert_eq!(snap.session_vector.first().map(String::as_str), Some("new"));
    }

    #[test]
    fn replay_boost_beats_single_completion() {
        let now = 1_760_000_000i64;
        let s_single = song("single", "Once", "Artist A");
        let s_replay = song("replay", "Again", "Artist B");
        let events = vec![
            TasteEvent::new(&s_single, TasteSignalKind::CompleteHigh, None, now - 100),
            TasteEvent::new(&s_replay, TasteSignalKind::CompleteHigh, None, now - 100),
            TasteEvent::new(&s_replay, TasteSignalKind::Replay24h, None, now - 50),
        ];
        let snap = compute_adaptive_snapshot(&events, now);
        assert!(score_song_affinity(&s_replay, &snap) > score_song_affinity(&s_single, &snap));
    }

    #[test]
    fn radio_parity_exact_preserves_order_and_adaptive_demotes_skips_and_caps_artists() {
        let now = 1_760_000_000i64;
        let skipped = song("sk1", "Skipped", "Other");
        let events = vec![TasteEvent::new(
            &skipped,
            TasteSignalKind::EarlySkip,
            None,
            now - 86_400,
        )];
        let snap = compute_adaptive_snapshot(&events, now);
        let candidates = vec![
            skipped.clone(),
            song("a1", "One", "SameArtist"),
            song("a2", "Two", "SameArtist"),
            song("a3", "Three", "SameArtist"),
            song("b1", "Four", "DiffArtist"),
        ];

        let exact = apply_radio_parity_ranking(
            candidates.clone(),
            RecommendationMode::ExactYoutubeOrder,
            &snap,
        );
        assert_eq!(exact[0].id, "sk1");

        let adaptive = apply_radio_parity_ranking(
            candidates,
            RecommendationMode::AdaptiveTasteMix,
            &snap,
        );
        let ids: Vec<&str> = adaptive.iter().map(|s| s.id.as_str()).collect();
        // Skipped track demoted to tail, and SameArtist never appears 3x in a row
        assert_eq!(ids.last().copied(), Some("sk1"));
        assert_eq!(ids, vec!["a1", "a2", "b1", "a3", "sk1"]);
    }

    #[test]
    fn adaptive_recent_shelf_blends_discovery_and_handles_cold_start() {
        let now = 1_760_000_000i64;
        let empty = build_adaptive_recent_shelf(
            &[],
            &[],
            &[],
            &[],
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &HashSet::new(),
            10,
        );
        assert!(empty.is_none());

        let core: Vec<Song> = (0..10)
            .map(|i| song(&format!("c{i}"), &format!("Core {i}"), "CoreArtist"))
            .collect();
        let fresh: Vec<Song> = (0..3)
            .map(|i| song(&format!("f{i}"), &format!("Fresh {i}"), "NewArtist"))
            .collect();
        let events = vec![TasteEvent::new(&core[9], TasteSignalKind::Like, None, now - 60)];
        let snap = compute_adaptive_snapshot(&events, now);
        let shelf = build_adaptive_recent_shelf(
            &core,
            &[],
            &[],
            &fresh,
            &snap,
            &HashSet::new(),
            &HashSet::new(),
            10,
        )
        .expect("shelf should exist");
        assert_eq!(shelf.title, "Based on Your Recent Listening");
        assert_eq!(shelf.items.len(), 10);
        let song_ids: Vec<String> = shelf
            .items
            .into_iter()
            .filter_map(|it| match it {
                BrowseItem::Song { song } => Some(song.id),
                _ => None,
            })
            .collect();
        assert!(song_ids.contains(&"c9".to_string()));
        let fresh_count = song_ids.iter().filter(|id| id.starts_with('f')).count();
        assert_eq!(fresh_count, 2); // 20% of 10
    }
}
