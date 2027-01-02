// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Zero-cost, SQLite-backed, Instagram Reels-style continuous adaptive taste engine.
//!
//! Combines three timescales:
//! 1. Instant Session Vector (last 10 interactions, rapid pivot when vibe changes)
//! 2. Short-Term Momentum (7-day half-life)
//! 3. Core Long-Term Affinity (30-day half-life)
//!
//! Uses lightweight local cluster extraction (artist tokens, title keywords, Unicode
//! script/language tag), time-of-day context buckets, track-to-track co-occurrence
//! transitions, negative feedback cooldowns/hard-blocks, fatigue penalties, and a
//! 60/20/20 exploit-core-explore blend without any cloud/LLM API calls.

use crate::models::{BrowseItem, BrowseSection, Song};
use crate::taste::{detect_track_language, is_song_excluded, split_artists};
use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_TASTE_EVENTS: usize = 2_000;
pub const MAX_TASTE_WEIGHTS: usize = 500;
pub const MAX_TASTE_TRANSITIONS: usize = 1_000;

const HALF_LIFE_SHORT_DAYS: f64 = 7.0;
const HALF_LIFE_LONG_DAYS: f64 = 30.0;
const SHORT_WEIGHT: f64 = 0.65;
const LONG_WEIGHT: f64 = 0.35;
const SKIP_DEMOTE_DAYS: i64 = 7;
const DISLIKE_HARD_BLOCK_DAYS: i64 = 30;
const SESSION_VECTOR_LIMIT: usize = 10;

/// Controls whether Home/AutoPlay apply continuous adaptive ranking or exact YouTube order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecommendationMode {
    ExactYoutubeOrder,
    BalancedMix,
    #[default]
    AdaptiveTasteMix,
}

/// Time-of-day listening context bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeBucket {
    Morning,
    Afternoon,
    Evening,
    LateNight,
}

impl TimeBucket {
    pub fn from_epoch(epoch_secs: i64) -> Self {
        let hour = DateTime::<Utc>::from_timestamp(epoch_secs, 0)
            .map(|dt| dt.hour())
            .unwrap_or(12);
        match hour {
            5..=11 => Self::Morning,
            12..=16 => Self::Afternoon,
            17..=21 => Self::Evening,
            _ => Self::LateNight,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Morning => "morning",
            Self::Afternoon => "afternoon",
            Self::Evening => "evening",
            Self::LateNight => "late_night",
        }
    }
}

/// Implicit and explicit behavioral listening signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TasteSignalKind {
    CompleteHigh,
    CompleteMid,
    CompleteLow,
    EarlySkip,
    InstantSkip,
    DoubleSkipCooldown,
    Replay1h,
    Replay24h,
    SearchPlay,
    QueueAdd,
    PlaylistAdd,
    Download,
    Share,
    MoreLikeThis,
    Like,
    Dislike,
}

/// Explicit playback termination reason preventing failed, cancelled, network-dropped,
/// or rapid-browse tracks from polluting behavioral taste weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackOutcome {
    Completed,
    IntentionalSkip,
    Failure,
    Cancelled,
    RapidBrowse,
    NetworkDrop,
    Seek,
    Shutdown,
}

impl TasteSignalKind {
    /// Maps an explicit `PlaybackOutcome` + actual audible duration into a taste signal.
    /// Non-preference endings (`Failure`, `Cancelled`, `RapidBrowse`, `NetworkDrop`, `Seek`,
    /// `Shutdown`) never produce negative signals.
    pub fn from_playback_outcome(
        outcome: PlaybackOutcome,
        listened_sec: f64,
        duration_sec: u32,
    ) -> Option<Self> {
        match outcome {
            PlaybackOutcome::Failure
            | PlaybackOutcome::Cancelled
            | PlaybackOutcome::RapidBrowse
            | PlaybackOutcome::NetworkDrop
            | PlaybackOutcome::Seek
            | PlaybackOutcome::Shutdown => None,
            PlaybackOutcome::Completed => {
                if !listened_sec.is_finite() || listened_sec < 0.0 {
                    return None;
                }
                match Self::from_playback_progress(listened_sec, duration_sec) {
                    Some(Self::CompleteHigh) => Some(Self::CompleteHigh),
                    Some(Self::CompleteMid) => Some(Self::CompleteMid),
                    Some(Self::CompleteLow)
                    | Some(Self::EarlySkip)
                    | Some(Self::InstantSkip)
                    | None => Some(Self::CompleteLow),
                    other => other,
                }
            }
            PlaybackOutcome::IntentionalSkip => {
                Self::from_playback_progress(listened_sec, duration_sec)
            }
        }
    }

    pub fn weight(self) -> f64 {
        match self {
            Self::CompleteHigh => 1.2,
            Self::CompleteMid => 0.5,
            Self::CompleteLow => 0.1,
            Self::EarlySkip => -1.0,
            Self::InstantSkip => -1.5,
            Self::DoubleSkipCooldown => -2.0,
            Self::Replay1h => 2.2,
            Self::Replay24h => 1.8,
            Self::SearchPlay => 1.2,
            Self::QueueAdd => 1.0,
            Self::PlaylistAdd => 1.5,
            Self::Download => 1.5,
            Self::Share => 1.0,
            Self::MoreLikeThis => 2.5,
            Self::Like => 3.5,
            Self::Dislike => -4.0,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::CompleteHigh => "complete_high",
            Self::CompleteMid => "complete_mid",
            Self::CompleteLow => "complete_low",
            Self::EarlySkip => "early_skip",
            Self::InstantSkip => "instant_skip",
            Self::DoubleSkipCooldown => "double_skip_cooldown",
            Self::Replay1h => "replay_1h",
            Self::Replay24h => "replay_24h",
            Self::SearchPlay => "search_play",
            Self::QueueAdd => "queue_add",
            Self::PlaylistAdd => "playlist_add",
            Self::Download => "download",
            Self::Share => "share",
            Self::MoreLikeThis => "more_like_this",
            Self::Like => "like",
            Self::Dislike => "dislike",
        }
    }

    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "complete_high" => Some(Self::CompleteHigh),
            "complete_mid" => Some(Self::CompleteMid),
            "complete_low" => Some(Self::CompleteLow),
            "early_skip" => Some(Self::EarlySkip),
            "instant_skip" => Some(Self::InstantSkip),
            "double_skip_cooldown" => Some(Self::DoubleSkipCooldown),
            "replay_1h" => Some(Self::Replay1h),
            "replay_24h" => Some(Self::Replay24h),
            "search_play" => Some(Self::SearchPlay),
            "queue_add" => Some(Self::QueueAdd),
            "playlist_add" => Some(Self::PlaylistAdd),
            "download" => Some(Self::Download),
            "share" => Some(Self::Share),
            "more_like_this" => Some(Self::MoreLikeThis),
            "like" => Some(Self::Like),
            "dislike" => Some(Self::Dislike),
            _ => None,
        }
    }

    /// Maps listened seconds / total duration into completion or skip feedback signals.
    pub fn from_playback_progress(listened_sec: f64, duration_sec: u32) -> Option<Self> {
        if !listened_sec.is_finite() || listened_sec < 3.0 {
            return None;
        }
        if listened_sec < 5.0 {
            return Some(Self::InstantSkip);
        }
        if duration_sec == 0 {
            return if listened_sec >= 120.0 {
                Some(Self::CompleteHigh)
            } else if listened_sec >= 60.0 {
                Some(Self::CompleteMid)
            } else if listened_sec >= 25.0 {
                Some(Self::CompleteLow)
            } else {
                Some(Self::EarlySkip)
            };
        }
        let ratio = (listened_sec / duration_sec as f64).clamp(0.0, 1.0);
        if ratio >= 0.85 {
            Some(Self::CompleteHigh)
        } else if ratio >= 0.50 {
            Some(Self::CompleteMid)
        } else if ratio >= 0.20 {
            Some(Self::CompleteLow)
        } else {
            Some(Self::EarlySkip)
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

    pub fn with_weight(
        song: &Song,
        signal: TasteSignalKind,
        weight: f64,
        genre_tag: Option<String>,
        created_at_epoch: i64,
    ) -> Self {
        Self {
            video_id: song.id.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            genre_tag,
            signal,
            weight,
            created_at_epoch,
        }
    }
}

/// Compact non-secret taste summary safe for optional Firebase cross-device merge.
/// Contains ZERO cookies, tokens, emails, or raw listening URLs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CompactTasteExport {
    pub weights: HashMap<String, f64>,
    pub recommendation_mode: RecommendationMode,
    pub updated_at_ms: i64,
}

/// Merges two compact taste exports cleanly without ever losing positive/negative updates.
pub fn merge_compact_taste(
    local: &CompactTasteExport,
    remote: &CompactTasteExport,
) -> CompactTasteExport {
    let mut merged: HashMap<String, f64> = local.weights.clone();
    for (k, v) in &remote.weights {
        let entry = merged.entry(k.clone()).or_insert(0.0);
        *entry = if entry.abs() < 1e-9 {
            *v
        } else {
            (*entry * 0.6) + (*v * 0.4)
        };
    }
    let mut pairs: Vec<(String, f64)> = merged.into_iter().collect();
    pairs.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    pairs.truncate(50);
    let mode = if remote.updated_at_ms > local.updated_at_ms {
        remote.recommendation_mode
    } else {
        local.recommendation_mode
    };
    CompactTasteExport {
        weights: pairs.into_iter().collect(),
        recommendation_mode: mode,
        updated_at_ms: local.updated_at_ms.max(remote.updated_at_ms),
    }
}

/// Lightweight local feature/cluster tags extracted without any cloud/LLM call.
fn is_indic_word_char(c: char) -> bool {
    let u = c as u32;
    c.is_alphanumeric()
        || ((0x0900..=0x0DFF).contains(&u) && u != 0x0964 && u != 0x0965 && u != 0x0970)
}

pub fn extract_track_clusters(song: &Song) -> Vec<String> {
    let mut tags = Vec::new();
    let lang = detect_track_language(&song.title, &song.artist);
    if lang != crate::taste::TrackLanguage::Unknown {
        tags.push(format!("lang:{}", lang.as_str()));
    }
    for artist in split_artists(&song.artist).into_iter().take(2) {
        let clean = artist.trim().to_lowercase();
        if clean.len() >= 2 {
            tags.push(format!("artist:{clean}"));
        }
    }
    // Extract stripped mood/vibe keywords (skip generic release noise)
    const STOP: &[&str] = &[
        "the",
        "and",
        "for",
        "from",
        "with",
        "official",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "feat",
        "ft",
        "song",
        "songs",
        "full",
        "version",
        "music",
        "hd",
        "4k",
        "remastered",
    ];
    let lower_title = song.title.to_lowercase();
    for tok in lower_title.split(|c: char| !is_indic_word_char(c)) {
        if tok.len() >= 4 && !STOP.contains(&tok) && !tok.chars().all(|c| c.is_ascii_digit()) {
            tags.push(format!("kw:{tok}"));
            if tags.len() >= 6 {
                break;
            }
        }
    }
    tags
}

/// Seeds Day-1 weights immediately upon YouTube Music sign-in so the front page
/// transforms before the user plays a single track inside SanjeVibe.
pub fn build_seed_events_from_remote(
    liked_songs: &[Song],
    history: &[Song],
    now_epoch: i64,
) -> Vec<TasteEvent> {
    let mut events = Vec::new();
    for (idx, s) in liked_songs.iter().take(40).enumerate() {
        let ts = now_epoch - (idx as i64 * 600);
        events.push(TasteEvent::with_weight(
            s,
            TasteSignalKind::Like,
            2.5,
            None,
            ts,
        ));
    }
    for (idx, s) in history.iter().take(30).enumerate() {
        let ts = now_epoch - (idx as i64 * 1_800);
        events.push(TasteEvent::with_weight(
            s,
            TasteSignalKind::CompleteHigh,
            1.0,
            None,
            ts,
        ));
    }
    events
}

/// Computed multi-timescale snapshot powering instant vibe pivots & anti-echo-chamber rules.
#[derive(Debug, Clone)]
pub struct AdaptiveTasteSnapshot {
    pub artist_scores: HashMap<String, f64>,
    pub track_scores: HashMap<String, f64>,
    pub cluster_scores: HashMap<String, f64>,
    pub genre_scores: HashMap<String, f64>,
    pub time_bucket_scores: HashMap<(TimeBucket, String), f64>,
    /// Most recent distinct positive tracks (newest first, max 10).
    pub session_vector: Vec<String>,
    /// Cluster momentum strictly from the last 10 positive interactions (fast Reels pivot).
    pub session_cluster_scores: HashMap<String, f64>,
    /// Tracks skipped inside last 7 days.
    pub recently_skipped_ids: HashSet<String>,
    /// Tracks disliked inside last 30 days (hard blocked).
    pub hard_blocked_ids: HashSet<String>,
    /// Artists cooled down after >=2 skips in the current session.
    pub cooled_down_artists: HashSet<String>,
    /// Track play counts in the last 24h for fatigue penalties.
    pub plays_last_24h: HashMap<String, u32>,
    /// Track IDs explicitly marked liked or replayed (exempt from fatigue penalty).
    pub favorite_ids: HashSet<String>,
    /// Co-occurrence transition boost targets (`video_id -> score`).
    pub transition_boosts: HashMap<String, f64>,
    /// Current time-of-day bucket.
    pub active_bucket: Option<TimeBucket>,
    /// Top recent seed track (if present in `session_vector`).
    pub dominant_seed: Option<Song>,
    /// L2-normalized sparse long-term feature vector for cosine similarity scoring.
    pub long_term_norm: f64,
    /// L2-normalized sparse session feature vector for rapid mood-pivot similarity.
    pub session_norm: f64,
    /// True when the user's positive events show genuine interest in remixes/covers/live tracks.
    pub prefers_remixes_or_live: bool,
    /// True when the user's positive events include interludes, classical, or extended compositions.
    pub prefers_extended_or_interludes: bool,
    /// Configurable exploration ratio (`0.0..=0.5`, default `0.20`).
    pub exploration_ratio: f64,
}

impl Default for AdaptiveTasteSnapshot {
    fn default() -> Self {
        Self {
            artist_scores: HashMap::new(),
            track_scores: HashMap::new(),
            cluster_scores: HashMap::new(),
            genre_scores: HashMap::new(),
            time_bucket_scores: HashMap::new(),
            session_vector: Vec::new(),
            session_cluster_scores: HashMap::new(),
            recently_skipped_ids: HashSet::new(),
            hard_blocked_ids: HashSet::new(),
            cooled_down_artists: HashSet::new(),
            plays_last_24h: HashMap::new(),
            favorite_ids: HashSet::new(),
            transition_boosts: HashMap::new(),
            active_bucket: None,
            dominant_seed: None,
            long_term_norm: 0.0,
            session_norm: 0.0,
            prefers_remixes_or_live: false,
            prefers_extended_or_interludes: false,
            exploration_ratio: 0.20,
        }
    }
}

/// Blended exponential decay factor: 65% 7-day half-life + 35% 30-day half-life.
pub fn blended_recency_decay(age_secs: i64) -> f64 {
    let age_days = (age_secs.max(0) as f64) / 86_400.0;
    let ln2 = std::f64::consts::LN_2;
    let short_decay = (-ln2 * age_days / HALF_LIFE_SHORT_DAYS).exp();
    let long_decay = (-ln2 * age_days / HALF_LIFE_LONG_DAYS).exp();
    SHORT_WEIGHT * short_decay + LONG_WEIGHT * long_decay
}

/// Computes multi-timescale scores, session vibe vector, cooldowns, and hard blocks.
pub fn compute_adaptive_snapshot(events: &[TasteEvent], now_epoch: i64) -> AdaptiveTasteSnapshot {
    let mut snap = AdaptiveTasteSnapshot {
        active_bucket: Some(TimeBucket::from_epoch(now_epoch)),
        exploration_ratio: 0.20,
        ..Default::default()
    };
    if events.is_empty() {
        return snap;
    }

    let skip_cutoff = now_epoch - SKIP_DEMOTE_DAYS * 86_400;
    let block_cutoff = now_epoch - DISLIKE_HARD_BLOCK_DAYS * 86_400;
    let day_cutoff = now_epoch - 86_400;

    let mut ordered: Vec<&TasteEvent> = events.iter().collect();
    ordered.sort_by_key(|e| std::cmp::Reverse(e.created_at_epoch));

    let mut seen_session = HashSet::new();
    let mut recent_skip_counts: HashMap<String, u32> = HashMap::new();
    let mut session_pos_count = 0usize;

    for (idx, ev) in ordered.iter().enumerate() {
        let age = now_epoch.saturating_sub(ev.created_at_epoch);
        let decay = blended_recency_decay(age);
        let weighted = ev.weight * decay;
        let bucket = TimeBucket::from_epoch(ev.created_at_epoch);

        *snap.track_scores.entry(ev.video_id.clone()).or_insert(0.0) += weighted;
        let song_stub = Song {
            id: ev.video_id.clone(),
            title: ev.title.clone(),
            artist: ev.artist.clone(),
            thumbnail: None,
            duration: 0,
        };
        let clusters = extract_track_clusters(&song_stub);

        for artist in split_artists(&ev.artist) {
            let key = artist.trim().to_lowercase();
            if key.len() >= 2 {
                *snap.artist_scores.entry(key.clone()).or_insert(0.0) += weighted;
                *snap
                    .time_bucket_scores
                    .entry((bucket, key.clone()))
                    .or_insert(0.0) += weighted * 0.5;
                if ev.created_at_epoch >= day_cutoff
                    && matches!(
                        ev.signal,
                        TasteSignalKind::EarlySkip
                            | TasteSignalKind::InstantSkip
                            | TasteSignalKind::DoubleSkipCooldown
                    )
                {
                    let c = recent_skip_counts.entry(key.clone()).or_insert(0);
                    *c += 1;
                    if *c >= 2 {
                        snap.cooled_down_artists.insert(key);
                    }
                }
            }
        }
        for tag in &clusters {
            *snap.cluster_scores.entry(tag.clone()).or_insert(0.0) += weighted * 0.7;
        }
        if let Some(ref g) = ev.genre_tag {
            let key = g.trim().to_lowercase();
            if !key.is_empty() {
                *snap.genre_scores.entry(key).or_insert(0.0) += weighted;
            }
        }

        if ev.created_at_epoch >= block_cutoff && ev.signal == TasteSignalKind::Dislike {
            snap.hard_blocked_ids.insert(ev.video_id.clone());
        }
        if ev.created_at_epoch >= skip_cutoff
            && matches!(
                ev.signal,
                TasteSignalKind::EarlySkip
                    | TasteSignalKind::InstantSkip
                    | TasteSignalKind::DoubleSkipCooldown
                    | TasteSignalKind::Dislike
            )
        {
            snap.recently_skipped_ids.insert(ev.video_id.clone());
        }
        if matches!(
            ev.signal,
            TasteSignalKind::Like | TasteSignalKind::Replay1h | TasteSignalKind::Replay24h
        ) {
            snap.favorite_ids.insert(ev.video_id.clone());
        }
        if ev.created_at_epoch >= day_cutoff
            && matches!(
                ev.signal,
                TasteSignalKind::CompleteHigh
                    | TasteSignalKind::CompleteMid
                    | TasteSignalKind::CompleteLow
                    | TasteSignalKind::Replay1h
                    | TasteSignalKind::Replay24h
            )
        {
            *snap.plays_last_24h.entry(ev.video_id.clone()).or_insert(0) += 1;
        }

        if ev.weight > 0.0 && session_pos_count < SESSION_VECTOR_LIMIT {
            // Instant Reels session vibe only counts recent plays (<= 6h) so 10-day-old
            // likes never hijack today's mood pivot.
            if age <= 6 * 3_600 {
                let session_w = (-(session_pos_count as f64) * 0.20).exp() * ev.weight;
                for tag in &clusters {
                    *snap
                        .session_cluster_scores
                        .entry(tag.clone())
                        .or_insert(0.0) += session_w;
                }
            }
            session_pos_count += 1;
            if seen_session.insert(ev.video_id.clone()) {
                snap.session_vector.push(ev.video_id.clone());
                if snap.dominant_seed.is_none() && idx < 6 && age <= 6 * 3_600 {
                    snap.dominant_seed = Some(song_stub);
                }
            }
            let lower_title = ev.title.to_lowercase();
            if ev.signal != TasteSignalKind::CompleteLow
                && ["remix", "live", "cover", "unplugged"]
                    .iter()
                    .any(|tok| crate::taste::has_word_phrase(&lower_title, tok))
            {
                snap.prefers_remixes_or_live = true;
            }
            if ev.signal != TasteSignalKind::CompleteLow
                && [
                    "interlude",
                    "classical",
                    "raga",
                    "symphony",
                    "concerto",
                    "instrumental",
                    "suite",
                    "full concert",
                ]
                .iter()
                .any(|tok| crate::taste::has_word_phrase(&lower_title, tok))
            {
                snap.prefers_extended_or_interludes = true;
            }
        }
    }

    snap.long_term_norm = snap
        .cluster_scores
        .values()
        .filter(|v| **v > 0.0)
        .map(|v| v * v)
        .sum::<f64>()
        .sqrt();
    snap.session_norm = snap
        .session_cluster_scores
        .values()
        .filter(|v| **v > 0.0)
        .map(|v| v * v)
        .sum::<f64>()
        .sqrt();

    snap
}

/// Computes positive affinity cosine similarity (`[0.0, 1.0]`) between a candidate song's
/// sparse cluster tags and the listener's active session / long-term preference vectors.
pub fn cosine_similarity_song(song: &Song, snapshot: &AdaptiveTasteSnapshot) -> (f64, f64) {
    let tags = extract_track_clusters(song);
    cosine_similarity_tags(&tags, snapshot)
}

pub(crate) fn cosine_similarity_tags(
    tags: &[String],
    snapshot: &AdaptiveTasteSnapshot,
) -> (f64, f64) {
    if tags.is_empty() {
        return (0.0, 0.0);
    }
    let cand_norm = (tags.len() as f64).sqrt();
    let mut lt_dot = 0.0f64;
    let mut sess_dot = 0.0f64;
    for tag in tags {
        if let Some(&v) = snapshot.cluster_scores.get(tag) {
            if v > 0.0 {
                lt_dot += v;
            }
        }
        if let Some(&v) = snapshot.session_cluster_scores.get(tag) {
            if v > 0.0 {
                sess_dot += v;
            }
        }
    }
    let lt_sim = if snapshot.long_term_norm > 1e-6 {
        (lt_dot / (snapshot.long_term_norm * cand_norm)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sess_sim = if snapshot.session_norm > 1e-6 {
        (sess_dot / (snapshot.session_norm * cand_norm)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (lt_sim, sess_sim)
}

/// Attaches co-occurrence transition targets (from SQLite `taste_transitions`) to the snapshot.
pub fn apply_transition_boosts(snap: &mut AdaptiveTasteSnapshot, transitions: &[(String, u32)]) {
    for (next_id, count) in transitions {
        let boost = (*count as f64).min(5.0) * 0.6;
        *snap.transition_boosts.entry(next_id.clone()).or_insert(0.0) += boost;
    }
}

fn primary_artist_key(song: &Song) -> String {
    split_artists(&song.artist)
        .into_iter()
        .next()
        .map(|a| a.trim().to_lowercase())
        .unwrap_or_default()
}

/// Preserves exact YouTube `/next` order when `ExactYoutubeOrder` is chosen; otherwise
/// softly demotes recently hard-skipped tracks and caps consecutive runs by the same artist.
pub fn apply_radio_parity_ranking(
    candidates: Vec<Song>,
    mode: RecommendationMode,
    snapshot: &AdaptiveTasteSnapshot,
) -> Vec<Song> {
    if mode == RecommendationMode::ExactYoutubeOrder || candidates.len() <= 1 {
        return candidates;
    }

    let mut active = Vec::with_capacity(candidates.len());
    let mut demoted = Vec::new();
    for song in candidates {
        if snapshot.hard_blocked_ids.contains(&song.id) {
            continue;
        }
        if snapshot.recently_skipped_ids.contains(&song.id) {
            demoted.push(song);
        } else {
            active.push(song);
        }
    }
    active.extend(demoted);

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

/// Multi-timescale candidate score combining instant session vibe, 7d/30d affinity,
/// time-of-day match, co-occurrence transitions, fatigue, and negative cooldowns.
pub fn score_song_affinity(song: &Song, snapshot: &AdaptiveTasteSnapshot) -> f64 {
    if snapshot.hard_blocked_ids.contains(&song.id) {
        return -100.0;
    }
    let mut score = snapshot.track_scores.get(&song.id).copied().unwrap_or(0.0);
    let clusters = extract_track_clusters(song);
    for artist in split_artists(&song.artist) {
        let key = artist.trim().to_lowercase();
        if let Some(a_score) = snapshot.artist_scores.get(&key) {
            score += a_score * 0.55;
        }
        if snapshot.cooled_down_artists.contains(&key) {
            score -= 2.0;
        }
        if let Some(bucket) = snapshot.active_bucket {
            if let Some(b_score) = snapshot.time_bucket_scores.get(&(bucket, key)) {
                score += b_score * 0.35;
            }
        }
    }
    for tag in &clusters {
        let is_artist = tag.starts_with("artist:");
        if let Some(c_score) = snapshot.cluster_scores.get(tag) {
            // Artist scores are already weighted directly via `artist_scores` above;
            // dampen duplicate `artist:` cluster contribution to prevent overconcentration.
            score += c_score * if is_artist { 0.10 } else { 0.25 };
        }
        // Instant Reels-style session vibe pivot boost (stronger on mood/keyword tags
        // than broad language or already-counted artist tags).
        if let Some(s_score) = snapshot.session_cluster_scores.get(tag) {
            let mult = if tag.starts_with("lang:") {
                0.5
            } else if is_artist {
                0.9
            } else {
                2.6
            };
            score += s_score * mult;
        }
    }
    if let Some(t_boost) = snapshot.transition_boosts.get(&song.id) {
        score += t_boost;
    }
    let (lt_cos, sess_cos) = cosine_similarity_tags(&clusters, snapshot);
    score += lt_cos * 1.4 + sess_cos * 2.1;
    if snapshot.recently_skipped_ids.contains(&song.id) {
        score -= 3.0;
    }
    // Fatigue penalty if played >3 times in last 24h (favorites/replays exempt)
    if !snapshot.favorite_ids.contains(&song.id) {
        if let Some(&plays) = snapshot.plays_last_24h.get(&song.id) {
            if plays > 3 {
                score -= (plays - 3) as f64 * 0.8;
            }
        }
    }
    score
}

/// Applies max-2 consecutive artist cap and returns ordered songs.
fn enforce_artist_diversity(mut ranked: Vec<Song>, limit: usize) -> Vec<Song> {
    let mut out = Vec::with_capacity(limit.min(ranked.len()));
    while !ranked.is_empty() && out.len() < limit {
        let len = out.len();
        let blocked = if len >= 2 {
            let a1 = primary_artist_key(&out[len - 1]);
            let a2 = primary_artist_key(&out[len - 2]);
            if !a1.is_empty() && a1 == a2 {
                Some(a1)
            } else {
                None
            }
        } else {
            None
        };
        let pick = blocked
            .as_deref()
            .and_then(|b| ranked.iter().position(|s| primary_artist_key(s) != b))
            .unwrap_or(0);
        out.push(ranked.remove(pick));
    }
    out
}

/// Backward-compatible single shelf builder (wraps the 60/20/20 adaptive scoring).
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
    for song in recent_seeds
        .iter()
        .chain(yt_history.iter())
        .chain(liked_songs.iter())
    {
        if is_song_excluded(song, excl_tracks, excl_artists)
            || snapshot.hard_blocked_ids.contains(&song.id)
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
            || snapshot.hard_blocked_ids.contains(&song.id)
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

    let target_fresh = if fresh_pool.is_empty() {
        0
    } else {
        let ratio = if snapshot.exploration_ratio.is_finite() {
            snapshot.exploration_ratio.clamp(0.0, 0.5)
        } else {
            0.20
        };
        if ratio == 0.0 {
            0
        } else {
            ((limit as f64) * ratio).round().max(1.0) as usize
        }
    }
    .min(fresh_pool.len());
    let target_core = limit.saturating_sub(target_fresh).min(core_pool.len());
    let mut chosen: Vec<Song> = core_pool
        .into_iter()
        .take(target_core)
        .map(|(_, s)| s)
        .collect();
    let fresh_take = if target_fresh == 0 && !chosen.is_empty() {
        0
    } else {
        (limit - chosen.len()).min(fresh_pool.len())
    };
    for (idx, song) in fresh_pool.into_iter().take(fresh_take).enumerate() {
        let insert_at = ((idx + 1) * 4).min(chosen.len());
        chosen.insert(insert_at, song);
    }
    let items: Vec<BrowseItem> = enforce_artist_diversity(chosen, limit)
        .into_iter()
        .map(|song| BrowseItem::Song { song })
        .collect();
    if items.is_empty() {
        None
    } else {
        Some(BrowseSection {
            title: "Based on Your Recent Listening".to_string(),
            items,
        })
    }
}

/// Builds the full Instagram Reels-style front page using a **60 / 20 / 20** blend:
/// 1. `Made for Your Vibe` (60% session momentum, 20% core favorites, 20% fresh discoveries)
/// 2. `Because You Played <Seed>` (appears dynamically when session vector has a clear seed)
/// 3. `Jump Back In` (real listening history)
/// 4. `Your Liked Songs & Favorites` (real `VLLM`/`LM` proof immediately visible on Home)
/// 5. `Fresh Discoveries` (unexplored radio mix candidates)
#[allow(clippy::too_many_arguments)]
pub fn build_reels_home_shelves(
    recent_seeds: &[Song],
    yt_history: &[Song],
    liked_songs: &[Song],
    discovery_tracks: &[Song],
    snapshot: &AdaptiveTasteSnapshot,
    excl_tracks: &HashSet<String>,
    excl_artists: &HashSet<String>,
    mode: RecommendationMode,
) -> Vec<BrowseSection> {
    let mut shelves = Vec::new();
    let is_blocked = |s: &Song| {
        is_song_excluded(s, excl_tracks, excl_artists) || snapshot.hard_blocked_ids.contains(&s.id)
    };

    // Candidate pool deduplicated across all real sources
    let mut seen_all = HashSet::new();
    let mut all_core: Vec<(f64, Song)> = Vec::new();
    for s in recent_seeds
        .iter()
        .chain(yt_history.iter())
        .chain(liked_songs.iter())
    {
        if is_blocked(s)
            || snapshot.recently_skipped_ids.contains(&s.id)
            || !seen_all.insert(s.id.clone())
        {
            continue;
        }
        all_core.push((score_song_affinity(s, snapshot), s.clone()));
    }
    all_core.sort_by(|a, b| b.0.total_cmp(&a.0));

    let played_ids: HashSet<String> = recent_seeds
        .iter()
        .chain(yt_history.iter())
        .map(|s| s.id.clone())
        .collect();
    let mut fresh_candidates: Vec<(f64, Song)> = Vec::new();
    for s in discovery_tracks {
        if is_blocked(s)
            || snapshot.recently_skipped_ids.contains(&s.id)
            || played_ids.contains(&s.id)
            || !seen_all.insert(s.id.clone())
        {
            continue;
        }
        fresh_candidates.push((score_song_affinity(s, snapshot), s.clone()));
    }
    fresh_candidates.sort_by(|a, b| b.0.total_cmp(&a.0));

    // 1. Primary Reels-style shelf: exploit/favorite/explore blend driven by exploration_ratio
    let total_vibe = 12usize;
    let base_ratio = if snapshot.exploration_ratio.is_finite() {
        snapshot.exploration_ratio.clamp(0.0, 0.5)
    } else {
        0.20
    };
    let effective_ratio = if mode == RecommendationMode::BalancedMix {
        base_ratio.max(1.0 / 3.0)
    } else {
        base_ratio
    };
    let target_fresh =
        (((total_vibe as f64) * effective_ratio).round() as usize).min(fresh_candidates.len());
    let target_fav = 2usize.min(liked_songs.len());
    let target_session = total_vibe.saturating_sub(target_fresh + target_fav);

    let mut vibe_seen = HashSet::new();
    let mut vibe_songs: Vec<Song> = Vec::new();
    for (_, s) in all_core.iter().take(target_session) {
        if vibe_seen.insert(s.id.clone()) {
            vibe_songs.push(s.clone());
        }
    }
    for s in liked_songs {
        if is_blocked(s) || snapshot.recently_skipped_ids.contains(&s.id) {
            continue;
        }
        if vibe_songs.len() >= target_session + target_fav {
            break;
        }
        if vibe_seen.insert(s.id.clone()) {
            vibe_songs.push(s.clone());
        }
    }
    for (_, s) in &fresh_candidates {
        if vibe_songs.len() >= total_vibe {
            break;
        }
        if vibe_seen.insert(s.id.clone()) {
            vibe_songs.push(s.clone());
        }
    }
    let vibe_songs = enforce_artist_diversity(vibe_songs, total_vibe);
    if !vibe_songs.is_empty() {
        shelves.push(BrowseSection {
            title: "Made for Your Vibe".to_string(),
            items: vibe_songs
                .into_iter()
                .map(|song| BrowseItem::Song { song })
                .collect(),
        });
    }

    // 2. Dynamic "Because You Played <Seed>" shelf
    if let Some(ref seed) = snapshot.dominant_seed {
        if !seed.title.trim().is_empty() && !fresh_candidates.is_empty() {
            let related: Vec<Song> = fresh_candidates
                .iter()
                .map(|(_, s)| s.clone())
                .take(10)
                .collect();
            let related = enforce_artist_diversity(related, 10);
            if !related.is_empty() {
                shelves.push(BrowseSection {
                    title: format!("Because You Played {}", seed.title),
                    items: related
                        .into_iter()
                        .map(|song| BrowseItem::Song { song })
                        .collect(),
                });
            }
        }
    }

    // 3. Jump Back In (real history)
    let mut hist_seen = HashSet::new();
    let jump_back: Vec<BrowseItem> = yt_history
        .iter()
        .chain(recent_seeds.iter())
        .filter(|s| !is_blocked(s) && hist_seen.insert(s.id.clone()))
        .take(12)
        .cloned()
        .map(|song| BrowseItem::Song { song })
        .collect();
    if !jump_back.is_empty() {
        shelves.push(BrowseSection {
            title: "Jump Back In".to_string(),
            items: jump_back,
        });
    }

    // 4. Direct Liked Songs & Favorites proof shelf
    let liked_items: Vec<BrowseItem> = liked_songs
        .iter()
        .filter(|s| !is_blocked(s))
        .take(12)
        .cloned()
        .map(|song| BrowseItem::Song { song })
        .collect();
    if !liked_items.is_empty() {
        shelves.push(BrowseSection {
            title: "Your Liked Songs & Favorites".to_string(),
            items: liked_items,
        });
    }

    // 5. Fresh Discoveries shelf
    let fresh_items: Vec<BrowseItem> =
        enforce_artist_diversity(fresh_candidates.into_iter().map(|(_, s)| s).collect(), 12)
            .into_iter()
            .map(|song| BrowseItem::Song { song })
            .collect();
    if !fresh_items.is_empty() {
        shelves.push(BrowseSection {
            title: "Fresh Discoveries".to_string(),
            items: fresh_items,
        });
    }

    shelves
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
    fn signal_weights_and_progress_mapping_match_spec() {
        assert_eq!(TasteSignalKind::CompleteHigh.weight(), 1.2);
        assert_eq!(TasteSignalKind::CompleteMid.weight(), 0.5);
        assert_eq!(TasteSignalKind::CompleteLow.weight(), 0.1);
        assert_eq!(TasteSignalKind::EarlySkip.weight(), -1.0);
        assert_eq!(TasteSignalKind::InstantSkip.weight(), -1.5);
        assert_eq!(TasteSignalKind::DoubleSkipCooldown.weight(), -2.0);
        assert_eq!(TasteSignalKind::Replay1h.weight(), 2.2);
        assert_eq!(TasteSignalKind::Replay24h.weight(), 1.8);
        assert_eq!(TasteSignalKind::SearchPlay.weight(), 1.2);
        assert_eq!(TasteSignalKind::QueueAdd.weight(), 1.0);
        assert_eq!(TasteSignalKind::PlaylistAdd.weight(), 1.5);
        assert_eq!(TasteSignalKind::Download.weight(), 1.5);
        assert_eq!(TasteSignalKind::Share.weight(), 1.0);
        assert_eq!(TasteSignalKind::MoreLikeThis.weight(), 2.5);
        assert_eq!(TasteSignalKind::Like.weight(), 3.5);
        assert_eq!(TasteSignalKind::Dislike.weight(), -4.0);

        assert_eq!(
            TasteSignalKind::from_playback_progress(180.0, 200),
            Some(TasteSignalKind::CompleteHigh)
        );
        assert_eq!(
            TasteSignalKind::from_playback_progress(120.0, 200),
            Some(TasteSignalKind::CompleteMid)
        );
        assert_eq!(
            TasteSignalKind::from_playback_progress(60.0, 200),
            Some(TasteSignalKind::CompleteLow)
        );
        assert_eq!(
            TasteSignalKind::from_playback_progress(15.0, 200),
            Some(TasteSignalKind::EarlySkip)
        );
        assert_eq!(
            TasteSignalKind::from_playback_progress(4.0, 200),
            Some(TasteSignalKind::InstantSkip)
        );
        assert_eq!(TasteSignalKind::from_playback_progress(1.5, 200), None);
    }

    #[test]
    fn exponential_decay_monotonically_decreases_over_90_days() {
        let d0 = blended_recency_decay(0);
        let d7 = blended_recency_decay(7 * 86_400);
        let d30 = blended_recency_decay(30 * 86_400);
        let d90 = blended_recency_decay(90 * 86_400);
        assert!(d0 > d7 && d7 > d30 && d30 > d90);
    }

    #[test]
    fn reels_vibe_pivot_shifts_home_immediately_after_new_cluster() {
        let now = 1_760_000_000i64;
        let chill1 = song("ch1", "Quiet Acoustic Morning", "Chill Artist");
        let chill2 = song("ch2", "Soft Acoustic Rain", "Chill Artist");
        let hip1 = song("hh1", "Airplane Fast Beat", "HipHop Star");
        let hip2 = song("hh2", "Airplane Mode Remix", "HipHop Star");
        let hip3 = song("hh3", "Fast Street Flow", "HipHop Duo");
        let hip_fresh = song("hhf", "New Street Anthem", "Fresh MC");
        let other_fresh = song("othf", "Random Piano Study", "Other Pianist");

        // Older chill likes
        let mut events = vec![
            TasteEvent::new(&chill1, TasteSignalKind::Like, None, now - 10 * 86_400),
            TasteEvent::new(&chill2, TasteSignalKind::Like, None, now - 10 * 86_400),
        ];
        // Now user completes 3 energetic hip-hop tracks in a row!
        events.push(TasteEvent::new(
            &hip1,
            TasteSignalKind::CompleteHigh,
            None,
            now - 300,
        ));
        events.push(TasteEvent::new(
            &hip2,
            TasteSignalKind::CompleteHigh,
            None,
            now - 180,
        ));
        events.push(TasteEvent::new(
            &hip3,
            TasteSignalKind::CompleteHigh,
            None,
            now - 60,
        ));

        let snap = compute_adaptive_snapshot(&events, now);
        assert_eq!(
            snap.dominant_seed.as_ref().map(|s| s.id.as_str()),
            Some("hh3")
        );
        // Active session track cleanly outranks 10-day-old chill like
        assert!(score_song_affinity(&hip3, &snap) > score_song_affinity(&chill1, &snap));
        // Among unseen discovery tracks, session-matching hip_fresh outranks unrelated track
        assert!(score_song_affinity(&hip_fresh, &snap) > score_song_affinity(&other_fresh, &snap));

        let shelves = build_reels_home_shelves(
            &[hip3.clone(), hip2.clone(), hip1.clone()],
            &[chill1.clone(), chill2.clone()],
            std::slice::from_ref(&chill1),
            &[other_fresh, hip_fresh.clone()],
            &snap,
            &HashSet::new(),
            &HashSet::new(),
            RecommendationMode::AdaptiveTasteMix,
        );
        let titles: Vec<&str> = shelves.iter().map(|s| s.title.as_str()).collect();
        assert!(titles.contains(&"Made for Your Vibe"));
        assert!(titles.iter().any(|t| t.starts_with("Because You Played ")));
        assert!(titles.contains(&"Your Liked Songs & Favorites"));
        assert!(titles.contains(&"Fresh Discoveries"));
    }

    #[test]
    fn dislike_hard_blocks_30d_and_double_skip_cools_artist() {
        let now = 1_760_000_000i64;
        let bad = song("bad1", "Annoying Track", "SpamArtist");
        let spam2 = song("bad2", "Another One", "SpamArtist");
        let good = song("ok1", "Great Track", "GoodArtist");
        let events = vec![
            TasteEvent::new(&bad, TasteSignalKind::Dislike, None, now - 2 * 86_400),
            TasteEvent::new(&spam2, TasteSignalKind::EarlySkip, None, now - 600),
            TasteEvent::new(&bad, TasteSignalKind::EarlySkip, None, now - 300),
            TasteEvent::new(&good, TasteSignalKind::CompleteHigh, None, now - 100),
        ];
        let snap = compute_adaptive_snapshot(&events, now);
        assert!(snap.hard_blocked_ids.contains("bad1"));
        assert!(snap.cooled_down_artists.contains("spamartist"));
        assert!(score_song_affinity(&bad, &snap) < -50.0);
        assert!(score_song_affinity(&good, &snap) > score_song_affinity(&spam2, &snap));
    }

    #[test]
    fn compact_taste_merge_combines_disjoint_devices_and_contains_no_secrets() {
        let mut w1 = HashMap::new();
        w1.insert("artist:a".into(), 3.0);
        let mut w2 = HashMap::new();
        w2.insert("artist:b".into(), 2.5);
        let local = CompactTasteExport {
            weights: w1,
            recommendation_mode: RecommendationMode::AdaptiveTasteMix,
            updated_at_ms: 100,
        };
        let remote = CompactTasteExport {
            weights: w2,
            recommendation_mode: RecommendationMode::BalancedMix,
            updated_at_ms: 200,
        };
        let merged = merge_compact_taste(&local, &remote);
        assert!(merged.weights.contains_key("artist:a"));
        assert!(merged.weights.contains_key("artist:b"));
        assert_eq!(merged.recommendation_mode, RecommendationMode::BalancedMix);
        let json = serde_json::to_string(&merged).unwrap();
        assert!(!json.contains("SAPISID"));
        assert!(!json.contains("cookie"));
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

        let adaptive =
            apply_radio_parity_ranking(candidates, RecommendationMode::AdaptiveTasteMix, &snap);
        let ids: Vec<&str> = adaptive.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["a1", "a2", "b1", "a3", "sk1"]);
    }

    #[test]
    fn adaptive_recent_shelf_blends_discovery_and_handles_cold_start() {
        let now = 1_760_000_000i64;
        assert!(build_adaptive_recent_shelf(
            &[],
            &[],
            &[],
            &[],
            &AdaptiveTasteSnapshot::default(),
            &HashSet::new(),
            &HashSet::new(),
            10,
        )
        .is_none());

        let core: Vec<Song> = (0..10)
            .map(|i| {
                song(
                    &format!("c{i}"),
                    &format!("Core {i}"),
                    &format!("Artist {i}"),
                )
            })
            .collect();
        let fresh: Vec<Song> = (0..3)
            .map(|i| {
                song(
                    &format!("f{i}"),
                    &format!("Fresh {i}"),
                    &format!("NewArtist {i}"),
                )
            })
            .collect();
        let events = vec![TasteEvent::new(
            &core[9],
            TasteSignalKind::Like,
            None,
            now - 60,
        )];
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
        assert_eq!(song_ids.iter().filter(|id| id.starts_with('f')).count(), 2);
    }

    #[test]
    fn day_one_seed_events_generate_from_remote_likes_and_history() {
        let now = 1_760_000_000i64;
        let liked = vec![
            song("lk1", "Fav One", "Star A"),
            song("lk2", "Fav Two", "Star B"),
        ];
        let hist = vec![song("h1", "Hist One", "Star C")];
        let seeded = build_seed_events_from_remote(&liked, &hist, now);
        assert_eq!(seeded.len(), 3);
        let snap = compute_adaptive_snapshot(&seeded, now);
        assert!(snap.track_scores["lk1"] > snap.track_scores["h1"]);
    }

    #[test]
    fn nan_negative_and_completed_short_listened_time_behave_safely() {
        assert_eq!(TasteSignalKind::from_playback_progress(f64::NAN, 200), None);
        assert_eq!(
            TasteSignalKind::from_playback_progress(f64::INFINITY, 200),
            None
        );
        assert_eq!(TasteSignalKind::from_playback_progress(-5.0, 200), None);
        assert_eq!(
            TasteSignalKind::from_playback_outcome(PlaybackOutcome::Completed, f64::NAN, 200),
            None
        );
        assert_eq!(
            TasteSignalKind::from_playback_outcome(PlaybackOutcome::Completed, -2.0, 200),
            None
        );
        assert_eq!(
            TasteSignalKind::from_playback_outcome(PlaybackOutcome::Completed, 2.0, 200),
            Some(TasteSignalKind::CompleteLow)
        );
        assert_eq!(
            TasteSignalKind::from_playback_outcome(PlaybackOutcome::Completed, 4.0, 200),
            Some(TasteSignalKind::CompleteLow)
        );
        assert_eq!(
            TasteSignalKind::from_playback_outcome(PlaybackOutcome::Completed, 10.0, 200),
            Some(TasteSignalKind::CompleteLow)
        );
        for non_pref in [
            PlaybackOutcome::Failure,
            PlaybackOutcome::Cancelled,
            PlaybackOutcome::RapidBrowse,
            PlaybackOutcome::NetworkDrop,
            PlaybackOutcome::Seek,
            PlaybackOutcome::Shutdown,
        ] {
            assert_eq!(
                TasteSignalKind::from_playback_outcome(non_pref, 15.0, 200),
                None
            );
        }
    }

    #[test]
    fn indic_words_are_preserved_in_track_clusters() {
        let kn = song("kn1", "ಮುಂಗಾರು ಮಳೆ", "Sonu Nigam");
        let tags = extract_track_clusters(&kn);
        assert!(tags.contains(&"lang:kannada".to_string()), "tags: {tags:?}");
        assert!(tags.contains(&"kw:ಮುಂಗಾರು".to_string()), "tags: {tags:?}");
        assert!(tags.contains(&"kw:ಮಳೆ".to_string()), "tags: {tags:?}");

        let ta = song("ta1", "கண்ணம்மா", "Anirudh");
        let ta_tags = extract_track_clusters(&ta);
        assert!(
            ta_tags.contains(&"kw:கண்ணம்மா".to_string()),
            "ta_tags: {ta_tags:?}"
        );
    }

    #[test]
    fn snapshot_fatigue_seed_age_and_word_boundary_remix_affinity() {
        let now = 1_760_000_000i64;
        let t = song(
            "t1",
            "Alive to Deliver Olive Discover Recover Undercover",
            "Artist",
        );
        let events = vec![
            TasteEvent::new(&t, TasteSignalKind::SearchPlay, None, now - 600),
            TasteEvent::new(&t, TasteSignalKind::QueueAdd, None, now - 500),
            TasteEvent::new(&t, TasteSignalKind::PlaylistAdd, None, now - 400),
            TasteEvent::new(&t, TasteSignalKind::Download, None, now - 300),
            TasteEvent::new(&t, TasteSignalKind::Share, None, now - 200),
            TasteEvent::new(&t, TasteSignalKind::MoreLikeThis, None, now - 100),
            TasteEvent::new(&t, TasteSignalKind::CompleteHigh, None, now - 50),
        ];
        let snap = compute_adaptive_snapshot(&events, now);
        assert_eq!(snap.plays_last_24h.get("t1").copied(), Some(1));
        assert!(!snap.prefers_remixes_or_live);
        assert!(snap.dominant_seed.is_some());

        // Old event (> 6h) must NOT become dominant_seed
        let old_events = vec![TasteEvent::new(
            &t,
            TasteSignalKind::CompleteHigh,
            None,
            now - 7 * 3_600,
        )];
        let old_snap = compute_adaptive_snapshot(&old_events, now);
        assert!(old_snap.dominant_seed.is_none());

        // Genuine "(Live)" token enables prefers_remixes_or_live
        let live = song("t2", "Concert Song (Live)", "Artist");
        let live_snap = compute_adaptive_snapshot(
            &[TasteEvent::new(
                &live,
                TasteSignalKind::CompleteHigh,
                None,
                now - 60,
            )],
            now,
        );
        assert!(live_snap.prefers_remixes_or_live);
    }

    #[test]
    fn exploration_ratio_controls_fresh_count_in_shelves() {
        let core: Vec<Song> = (0..12)
            .map(|i| {
                song(
                    &format!("c{i}"),
                    &format!("Core {i}"),
                    &format!("Artist {i}"),
                )
            })
            .collect();
        let fresh: Vec<Song> = (0..8)
            .map(|i| {
                song(
                    &format!("f{i}"),
                    &format!("Fresh {i}"),
                    &format!("NewArtist {i}"),
                )
            })
            .collect();

        let snap_exploit = AdaptiveTasteSnapshot {
            exploration_ratio: 0.0,
            ..Default::default()
        };
        let snap_explore = AdaptiveTasteSnapshot {
            exploration_ratio: 0.5,
            ..Default::default()
        };

        let shelf_0 = build_adaptive_recent_shelf(
            &core,
            &[],
            &[],
            &fresh,
            &snap_exploit,
            &HashSet::new(),
            &HashSet::new(),
            10,
        )
        .unwrap();
        let shelf_50 = build_adaptive_recent_shelf(
            &core,
            &[],
            &[],
            &fresh,
            &snap_explore,
            &HashSet::new(),
            &HashSet::new(),
            10,
        )
        .unwrap();
        let count_fresh = |s: &BrowseSection| {
            s.items
                .iter()
                .filter(|it| matches!(it, BrowseItem::Song { song } if song.id.starts_with('f')))
                .count()
        };
        assert_eq!(count_fresh(&shelf_0), 0);
        assert_eq!(count_fresh(&shelf_50), 5);

        let reels_0 = build_reels_home_shelves(
            &core,
            &[],
            &[],
            &fresh,
            &snap_exploit,
            &HashSet::new(),
            &HashSet::new(),
            RecommendationMode::AdaptiveTasteMix,
        );
        let reels_50 = build_reels_home_shelves(
            &core,
            &[],
            &[],
            &fresh,
            &snap_explore,
            &HashSet::new(),
            &HashSet::new(),
            RecommendationMode::AdaptiveTasteMix,
        );
        assert_eq!(count_fresh(&reels_0[0]), 0);
        assert_eq!(count_fresh(&reels_50[0]), 6);
    }
}
