pub mod adaptive;
pub mod filter;
pub mod ranker;

pub use adaptive::{
    apply_radio_parity_ranking, apply_transition_boosts, blended_recency_decay,
    build_adaptive_recent_shelf, build_reels_home_shelves, build_seed_events_from_remote,
    compute_adaptive_snapshot, cosine_similarity_song, extract_track_clusters, merge_compact_taste,
    score_song_affinity, AdaptiveTasteSnapshot, CompactTasteExport, PlaybackOutcome,
    RecommendationMode, TasteEvent, TasteSignalKind, TimeBucket, MAX_TASTE_EVENTS,
    MAX_TASTE_TRANSITIONS, MAX_TASTE_WEIGHTS,
};
pub use filter::{
    canonical_track_key, extract_movie_or_album_tag, filter_and_dedupe_autoplay, is_autoplay_junk,
    is_autoplay_junk_with_prefs, is_unwanted_remix,
};
pub use ranker::{
    fuse_and_rank_autoplay, fuse_dual_graph_mix, is_multilanguage_profile, rerank_tier2_on_skip,
    AutoPlayDiagnostics,
};

use crate::models::{
    ArtistWeight, BrowseItem, BrowseSection, ExploreSyncPayload, FeaturedSelection, FeaturedSource,
    PageRef, RefKind, Song, TasteProfile, TrackRecord,
};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::OnceLock;

/// Detected primary language of a track from Unicode script ranges and artist/title tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackLanguage {
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Hindi,
    English,
    Unknown,
}

impl TrackLanguage {
    pub fn as_str(&self) -> &'static str {
        match self {
            TrackLanguage::Tamil => "tamil",
            TrackLanguage::Telugu => "telugu",
            TrackLanguage::Kannada => "kannada",
            TrackLanguage::Malayalam => "malayalam",
            TrackLanguage::Hindi => "hindi",
            TrackLanguage::English => "english",
            TrackLanguage::Unknown => "unknown",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag.trim().to_lowercase().as_str() {
            "tamil" | "ta" => TrackLanguage::Tamil,
            "telugu" | "te" => TrackLanguage::Telugu,
            "kannada" | "kn" => TrackLanguage::Kannada,
            "malayalam" | "ml" => TrackLanguage::Malayalam,
            "hindi" | "hi" => TrackLanguage::Hindi,
            "english" | "en" => TrackLanguage::English,
            _ => TrackLanguage::Unknown,
        }
    }
}

/// Era / vibe preference controlling whether 90s/retro/classic tracks are suppressed or allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EraPreference {
    #[default]
    Modern,
    Balanced,
    Classic,
}

/// Persistent user-configurable Taste & Autoplay preferences stored in SQLite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TastePreferences {
    pub preferred_languages: Vec<String>,
    pub era_preference: EraPreference,
    pub lock_autoplay_language: bool,
    pub auto_follow_session_language: bool,
    #[serde(default = "default_home_recommendation_mode")]
    pub home_recommendation_mode: RecommendationMode,
    #[serde(default = "default_radio_recommendation_mode")]
    pub radio_recommendation_mode: RecommendationMode,
    #[serde(default = "default_exploration_ratio")]
    pub exploration_ratio: f64,
}

fn default_home_recommendation_mode() -> RecommendationMode {
    RecommendationMode::AdaptiveTasteMix
}

fn default_radio_recommendation_mode() -> RecommendationMode {
    RecommendationMode::AdaptiveTasteMix
}

fn default_exploration_ratio() -> f64 {
    0.20
}

impl Default for TastePreferences {
    fn default() -> Self {
        Self {
            preferred_languages: Vec::new(),
            era_preference: EraPreference::Modern,
            lock_autoplay_language: true,
            auto_follow_session_language: true,
            home_recommendation_mode: RecommendationMode::AdaptiveTasteMix,
            radio_recommendation_mode: default_radio_recommendation_mode(),
            exploration_ratio: 0.20,
        }
    }
}

/// Case-sensitive word-boundary phrase check (callers pass lowercased strings).
/// Prevents substring false positives like `"warm"` matching `"arm"` or `"alive"` matching `"live"`.
pub(crate) fn has_word_phrase(hay: &str, phrase: &str) -> bool {
    if phrase.is_empty() || phrase.len() > hay.len() {
        return false;
    }
    let mut offset = 0usize;
    while let Some(rel) = hay[offset..].find(phrase) {
        let start = offset + rel;
        let end = start + phrase.len();
        let left_ok = hay[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let right_ok = hay[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        offset = start + hay[start..].chars().next().map_or(1, char::len_utf8);
        if offset >= hay.len() {
            break;
        }
    }
    false
}

fn build_lang_regex(tokens: &[&str]) -> Regex {
    let joined = tokens
        .iter()
        .map(|t| regex::escape(t))
        .collect::<Vec<_>>()
        .join("|");
    Regex::new(&format!(
        r"(?i)(?:^|[^[:alnum:]])(?:{joined})(?:$|[^[:alnum:]])"
    ))
    .expect("valid language token regex")
}

/// Detects track language deterministically from Unicode script ranges first, then artist/title tokens.
pub fn detect_track_language(title: &str, artist: &str) -> TrackLanguage {
    for ch in title.chars().chain(artist.chars()) {
        match ch as u32 {
            0x0B80..=0x0BFF => return TrackLanguage::Tamil,
            0x0C00..=0x0C7F => return TrackLanguage::Telugu,
            0x0C80..=0x0CFF => return TrackLanguage::Kannada,
            0x0D00..=0x0D7F => return TrackLanguage::Malayalam,
            0x0900..=0x097F => return TrackLanguage::Hindi,
            _ => {}
        }
    }
    static TAMIL_RE: OnceLock<Regex> = OnceLock::new();
    let tamil_re = TAMIL_RE.get_or_init(|| {
        build_lang_regex(&[
            "tamil",
            "kollywood",
            "anirudh",
            "sai abhyankkar",
            "yuvan",
            "ilaiyaraaja",
            "harris jayaraj",
            "g.v. prakash",
            "gv prakash",
            "santhosh narayanan",
            "sid sriram",
            "dhanush",
            "a.r. rahman",
            "ar rahman",
            "shashaa tirupati",
            "pradeep kumar",
            "leon james",
            "sean roldan",
            "vijay antony",
            "hiphop tamizha",
            "oorum blood",
            "aasa kooda",
            "pavazha malli",
            "radhimaa",
            "katchi sera",
            "jailer",
            "leo",
            "vikram",
            "kaithi",
            "master",
            "varisu",
            "vettaiyan",
            "deva",
            "karthik",
            "chinmayi",
            "andrea jeremiah",
            "saindhavi",
        ])
    });
    if tamil_re.is_match(title) || tamil_re.is_match(artist) {
        return TrackLanguage::Tamil;
    }

    static HINDI_RE: OnceLock<Regex> = OnceLock::new();
    let hindi_re = HINDI_RE.get_or_init(|| {
        build_lang_regex(&[
            "hindi",
            "bollywood",
            "arijit",
            "pritam",
            "kishore kumar",
            "lata mangeshkar",
            "mohammed rafi",
            "mukesh",
            "kumar sanu",
            "udit narayan",
            "alka yagnik",
            "sonu nigam",
            "shreya ghoshal",
            "sunidhi chauhan",
            "neha kakkar",
            "badshah",
            "diljit",
            "jubin nautiyal",
            "atif aslam",
            "vishal-shekhar",
            "shankar-ehsaan-loy",
            "amit trivedi",
            "r.d. burman",
            "rd burman",
            "qawwali",
            "mehfil",
            "ishq",
            "tum hi ho",
            "khamoshiyan",
            "tujhe dekha",
            "pehla nasha",
            "lag ja gale",
            "aashiqui",
            "pyaar",
            "dil hai",
            "tere naam",
            "zindagi",
            "mohabbat",
        ])
    });
    if hindi_re.is_match(title) || hindi_re.is_match(artist) {
        return TrackLanguage::Hindi;
    }

    static TELUGU_RE: OnceLock<Regex> = OnceLock::new();
    let telugu_re = TELUGU_RE.get_or_init(|| {
        build_lang_regex(&[
            "telugu",
            "tollywood",
            "devi sri prasad",
            "thaman",
            "keeravani",
            "ram miriyala",
            "mangli",
            "pushpa",
            "rrr",
            "devara",
        ])
    });
    if telugu_re.is_match(title) || telugu_re.is_match(artist) {
        return TrackLanguage::Telugu;
    }

    static KANNADA_RE: OnceLock<Regex> = OnceLock::new();
    let kannada_re = KANNADA_RE.get_or_init(|| {
        build_lang_regex(&[
            "kannada",
            "sandalwood",
            "ravi basrur",
            "charan raj",
            "raghu dixit",
            "sanjith hegde",
            "kgf",
            "kantara",
            "vijay prakash",
        ])
    });
    if kannada_re.is_match(title) || kannada_re.is_match(artist) {
        return TrackLanguage::Kannada;
    }

    static MALAYALAM_RE: OnceLock<Regex> = OnceLock::new();
    let malayalam_re = MALAYALAM_RE.get_or_init(|| {
        build_lang_regex(&[
            "malayalam",
            "mollywood",
            "sushin shyam",
            "jakes bejoy",
            "hesham abdul",
            "vineeth sreenivasan",
            "k.s. chithra",
            "yesudas",
            "aavesham",
            "premam",
        ])
    });
    if malayalam_re.is_match(title) || malayalam_re.is_match(artist) {
        return TrackLanguage::Malayalam;
    }
    TrackLanguage::Unknown
}

/// Returns `true` when title/subtitle clearly represents 60s–90s, old, retro, evergreen, or classic music.
pub fn is_retro_or_classic_text(text: &str) -> bool {
    let hay = text.to_lowercase();
    const RETRO_TOKENS: &[&str] = &[
        "90s",
        "90's",
        "80s",
        "80's",
        "70s",
        "70's",
        "60s",
        "60's",
        "1990",
        "1991",
        "1992",
        "1993",
        "1994",
        "1995",
        "1996",
        "1997",
        "1998",
        "1999",
        "1980",
        "1981",
        "1982",
        "1983",
        "1984",
        "1985",
        "1986",
        "1987",
        "1988",
        "1989",
        "1970",
        "1975",
        "1960",
        "1965",
        "retro",
        "oldies",
        "old hindi",
        "old romantic",
        "classic",
        "evergreen",
        "golden era",
        "nostalgia",
        "vintage",
        "mehfil",
        "qawwali",
        "kishore kumar",
        "lata mangeshkar",
        "mohammed rafi",
        "mukesh",
        "rd burman",
        "r.d. burman",
        "purani yaadein",
        "purane geet",
    ];
    RETRO_TOKENS.iter().any(|t| hay.contains(t))
}

/// Builds a language- and era-safe fallback search query strictly from the seed song.
pub fn build_language_safe_fallback_query(seed: &Song, prefs: &TastePreferences) -> String {
    let lang = detect_track_language(&seed.title, &seed.artist);
    let lang_label = match lang {
        TrackLanguage::Unknown => prefs
            .preferred_languages
            .first()
            .map(|s| s.as_str())
            .unwrap_or(""),
        other => other.as_str(),
    };
    let era_word = match prefs.era_preference {
        EraPreference::Modern => "latest",
        EraPreference::Balanced => "",
        EraPreference::Classic => "classic",
    };
    let artist = split_artists(&seed.artist)
        .into_iter()
        .next()
        .unwrap_or_else(|| seed.artist.clone());
    [artist.as_str(), lang_label, era_word, "songs"]
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Deterministic AutoPlay filter + reranker enforcing:
/// 1. Strict language lock (e.g. modern Tamil session rejects Hindi/unrelated tracks).
/// 2. Era preference (Modern suppresses 90s/retro/old/classic/evergreen unless explicitly liked).
/// 3. Exclusions, last-30 dedup, and `< 20s` skip cooldown penalties.
#[allow(clippy::too_many_arguments)]
pub fn filter_and_rank_autoplay_candidates(
    candidates: Vec<Song>,
    seed_song: &Song,
    prefs: &TastePreferences,
    local_tracks: &[TrackRecord],
    current_queue_ids: &HashSet<String>,
    recent_played_ids: &HashSet<String>,
    excluded_track_ids: &HashSet<String>,
    excluded_artist_names: &HashSet<String>,
    limit: usize,
) -> Vec<Song> {
    let excl_artists_lower: HashSet<String> = excluded_artist_names
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();

    let preferred_langs: HashSet<TrackLanguage> = prefs
        .preferred_languages
        .iter()
        .map(|l| TrackLanguage::from_tag(l))
        .filter(|l| *l != TrackLanguage::Unknown)
        .collect();

    let seed_lang = detect_track_language(&seed_song.title, &seed_song.artist);
    let active_lang = if prefs.auto_follow_session_language && seed_lang != TrackLanguage::Unknown {
        seed_lang
    } else {
        TrackLanguage::Unknown
    };

    let by_id: HashMap<&str, &TrackRecord> = local_tracks
        .iter()
        .map(|t| (t.song.id.as_str(), t))
        .collect();

    let seed_primary_artist = split_artists(&seed_song.artist)
        .into_iter()
        .next()
        .unwrap_or_default()
        .to_lowercase();

    let mut seen = HashSet::new();
    let mut seen_keys = HashSet::new();
    let mut scored: Vec<(f64, Song)> = Vec::new();

    for song in candidates {
        let canon = canonical_track_key(&song);
        if current_queue_ids.contains(&song.id)
            || recent_played_ids.contains(&song.id)
            || recent_played_ids.contains(&canon)
            || is_song_excluded(&song, excluded_track_ids, &excl_artists_lower)
            || !seen.insert(song.id.clone())
            || !seen_keys.insert(canon)
        {
            continue;
        }

        let cand_lang = detect_track_language(&song.title, &song.artist);
        let rec = by_id.get(song.id.as_str()).copied();
        let is_liked = rec.is_some_and(|r| r.liked);
        let is_short_skipped = rec.is_some_and(|r| r.skip_count > 0 && r.listened_seconds < 20.0);

        // 1. Hard language lock when session language is known (never jump Tamil -> Hindi!)
        if prefs.lock_autoplay_language
            && active_lang != TrackLanguage::Unknown
            && cand_lang != TrackLanguage::Unknown
            && cand_lang != active_lang
            && !preferred_langs.contains(&cand_lang)
        {
            continue;
        }

        // 2. Era suppression: Modern suppresses 90s/80s/retro/old/classic unless explicitly liked
        let hay = format!("{} {}", song.title, song.artist);
        if prefs.era_preference == EraPreference::Modern
            && is_retro_or_classic_text(&hay)
            && !is_liked
        {
            continue;
        }

        let mut score = 0.0;
        if active_lang != TrackLanguage::Unknown && cand_lang == active_lang {
            score += 10.0;
        } else if preferred_langs.contains(&cand_lang) {
            score += 6.0;
        }
        if is_liked {
            score += 4.0;
        }
        if let Some(r) = rec {
            score += (r.play_count as f64 * 0.6).min(3.0);
            if r.skip_count > 0 {
                score -= (r.skip_count as f64 * 3.0).min(12.0);
            }
        }
        if is_short_skipped {
            score -= 10.0;
        }
        // Slight diversity nudge so radio blends similar artists rather than spamming one artist
        let cand_primary_artist = split_artists(&song.artist)
            .into_iter()
            .next()
            .unwrap_or_default()
            .to_lowercase();
        if !seed_primary_artist.is_empty() && cand_primary_artist == seed_primary_artist {
            score -= 0.5;
        }

        scored.push((score, song));
    }

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(limit).map(|(_, s)| s).collect()
}

/// Builds a weighted `TasteProfile` from local SQLite listening records, optional authenticated
/// InnerTube history tracks, and explicitly excluded artist names.
pub fn build_taste_profile(
    local_tracks: &[TrackRecord],
    remote_history: &[Song],
    excluded_artists: &[String],
    session_valid: bool,
    now: DateTime<Utc>,
) -> TasteProfile {
    let mut excluded_track_ids: HashSet<String> = HashSet::new();
    let mut excluded_artist_names: HashSet<String> = excluded_artists
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();

    for t in local_tracks {
        if t.disliked {
            excluded_track_ids.insert(t.song.id.clone());
        }
    }

    let mut artist_scores: HashMap<String, (String, f64, u32)> = HashMap::new();
    let mut scored_recent: Vec<(f64, Song)> = Vec::new();
    let mut seen_recent: HashSet<String> = HashSet::new();

    for rec in local_tracks {
        if is_song_excluded(&rec.song, &excluded_track_ids, &excluded_artist_names) {
            continue;
        }
        let has_signal = rec.liked || rec.play_count > 0 || rec.listened_seconds >= 15.0;
        if !has_signal {
            continue;
        }

        // Weight by play completion + likes + recency decay (14-day half-life)
        let completion = if rec.song.duration > 0 {
            (rec.listened_seconds / rec.song.duration as f64).clamp(0.0, 4.0)
        } else {
            (rec.listened_seconds / 180.0).clamp(0.0, 4.0)
        };
        let like_bonus = if rec.liked { 2.5 } else { 0.0 };
        let recency = rec
            .last_played
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| {
                let days = (now - dt.with_timezone(&Utc)).num_seconds().max(0) as f64 / 86_400.0;
                (-days / 14.0).exp()
            })
            .unwrap_or(0.35);
        let skip_penalty = (rec.skip_count as f64 * 0.4).min(2.0);
        let weight = ((rec.play_count as f64 * 1.2 + completion + like_bonus - skip_penalty)
            .max(0.1))
            * recency;

        if seen_recent.insert(rec.song.id.clone()) {
            scored_recent.push((weight, rec.song.clone()));
        }

        for artist in split_artists(&rec.song.artist) {
            let key = artist.to_lowercase();
            let entry = artist_scores.entry(key).or_insert_with(|| (artist, 0.0, 0));
            entry.1 += weight;
            entry.2 = entry.2.saturating_add(rec.play_count.max(1));
        }
    }

    // Merge authenticated YouTube Music history songs with mild recency weighting
    for (idx, song) in remote_history.iter().enumerate() {
        if is_song_excluded(song, &excluded_track_ids, &excluded_artist_names) {
            continue;
        }
        let recency = 1.0 / (1.0 + idx as f64 * 0.12);
        if seen_recent.insert(song.id.clone()) {
            scored_recent.push((0.9 * recency, song.clone()));
        }
        for artist in split_artists(&song.artist) {
            let key = artist.to_lowercase();
            let entry = artist_scores.entry(key).or_insert_with(|| (artist, 0.0, 0));
            entry.1 += 0.9 * recency;
            entry.2 = entry.2.saturating_add(1);
        }
    }

    scored_recent.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let recent_tracks: Vec<Song> = scored_recent.into_iter().take(25).map(|(_, s)| s).collect();

    let mut top_artists: Vec<ArtistWeight> = artist_scores
        .into_values()
        .map(|(name, score, play_count)| ArtistWeight {
            name,
            score,
            play_count,
        })
        .collect();
    top_artists.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_artists.truncate(15);

    // Ensure excluded_artist_names retains normalized lowercase entries deterministically
    let mut excl_tracks: Vec<String> = excluded_track_ids.into_iter().collect();
    excl_tracks.sort();
    let mut excl_artists: Vec<String> = excluded_artist_names.drain().collect();
    excl_artists.sort();

    TasteProfile {
        top_artists,
        recent_tracks,
        excluded_track_ids: excl_tracks,
        excluded_artist_names: excl_artists,
        last_synced_at: Some(now.to_rfc3339()),
        session_valid,
    }
}

/// Picks the best non-excluded seed song to feed into InnerTube `/next` (`RDAMVM<id>`).
pub fn select_seed_song(profile: &TasteProfile) -> Option<Song> {
    let excl_tracks: HashSet<&str> = profile
        .excluded_track_ids
        .iter()
        .map(String::as_str)
        .collect();
    let excl_artists: HashSet<String> = profile
        .excluded_artist_names
        .iter()
        .map(|a| a.to_lowercase())
        .collect();
    profile
        .recent_tracks
        .iter()
        .find(|s| !is_song_excluded(s, &excl_tracks, &excl_artists))
        .cloned()
}

/// Resolves the Home "FEATURED SELECTION" hero card strictly following the 3-step priority:
/// 1. Personalized item from authenticated `FEmusic_home` overlapping `TasteProfile`
/// 2. Generated mix seeded from the top non-excluded recent listen (`RDAMVM<seed_video_id>`)
/// 3. Regional `FEmusic_home` fallback only when both auth and listening history are empty.
pub fn resolve_featured_selection(
    profile: &TasteProfile,
    home_sections: &[BrowseSection],
    radio_tracks: Vec<Song>,
    seed_song: Option<Song>,
) -> FeaturedSelection {
    let excl_tracks: HashSet<String> = profile.excluded_track_ids.iter().cloned().collect();
    let excl_artists: HashSet<String> = profile
        .excluded_artist_names
        .iter()
        .map(|a| a.to_lowercase())
        .collect();
    let top_artist_keys: Vec<String> = profile
        .top_artists
        .iter()
        .map(|a| a.name.to_lowercase())
        .filter(|a| a.len() >= 2 && !excl_artists.contains(a))
        .collect();

    // 1. Check authenticated FEmusic_home for a personalized item matching user's taste
    if profile.session_valid && !top_artist_keys.is_empty() {
        for sec in home_sections {
            for item in &sec.items {
                if let Some(sel) = match_home_item_to_taste(
                    item,
                    &top_artist_keys,
                    &excl_tracks,
                    &excl_artists,
                    profile,
                ) {
                    return sel;
                }
            }
        }
    }

    // 2. Build a dynamic taste-synced Featured Selection Mix from top non-excluded recent listen
    if let Some(seed) = seed_song.filter(|s| !is_song_excluded(s, &excl_tracks, &excl_artists)) {
        let mut tracks = vec![seed.clone()];
        let mut seen = HashSet::new();
        seen.insert(seed.id.clone());
        for s in radio_tracks {
            if !is_song_excluded(&s, &excl_tracks, &excl_artists) && seen.insert(s.id.clone()) {
                tracks.push(s);
            }
        }

        let primary_artist = split_artists(&seed.artist)
            .into_iter()
            .next()
            .or_else(|| profile.top_artists.first().map(|a| a.name.clone()))
            .unwrap_or_else(|| "Your Library".to_string());

        let mut mix_artists: Vec<String> = Vec::new();
        for t in tracks.iter().take(6) {
            for a in split_artists(&t.artist) {
                if !mix_artists.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                    mix_artists.push(a);
                }
                if mix_artists.len() >= 4 {
                    break;
                }
            }
            if mix_artists.len() >= 4 {
                break;
            }
        }

        let subtitle = if mix_artists.is_empty() {
            format!("AutoMix radio seeded from {}", seed.title)
        } else {
            format!("Featuring {}", mix_artists.join(" • "))
        };

        return FeaturedSelection {
            badge: "Taste-Synced Mix".to_string(),
            title: format!("Picked from {primary_artist}"),
            subtitle,
            thumbnail: seed.thumbnail.clone(),
            source: FeaturedSource::TasteMix,
            page_ref: None,
            seed_song: Some(seed),
            tracks,
            session_valid: profile.session_valid,
            last_synced_at: profile.last_synced_at.clone(),
        };
    }

    // 3. Fallback to default regional FEmusic_home item only when auth & history are empty
    for sec in home_sections {
        for item in &sec.items {
            match item {
                BrowseItem::Song { song }
                    if !is_song_excluded(song, &excl_tracks, &excl_artists) =>
                {
                    return FeaturedSelection {
                        badge: "Featured Selection".to_string(),
                        title: song.title.clone(),
                        subtitle: song.artist.clone(),
                        thumbnail: song.thumbnail.clone(),
                        source: FeaturedSource::RegionalFallback,
                        page_ref: None,
                        seed_song: Some(song.clone()),
                        tracks: vec![song.clone()],
                        session_valid: profile.session_valid,
                        last_synced_at: profile.last_synced_at.clone(),
                    };
                }
                BrowseItem::Page { page } if page.thumbnail.is_some() => {
                    return FeaturedSelection {
                        badge: "Featured Selection".to_string(),
                        title: page.title.clone(),
                        subtitle: page.subtitle.clone(),
                        thumbnail: page.thumbnail.clone(),
                        source: FeaturedSource::RegionalFallback,
                        page_ref: Some(page.clone()),
                        seed_song: None,
                        tracks: Vec::new(),
                        session_valid: profile.session_valid,
                        last_synced_at: profile.last_synced_at.clone(),
                    };
                }
                _ => {}
            }
        }
    }

    FeaturedSelection::default()
}

fn match_home_item_to_taste(
    item: &BrowseItem,
    top_artist_keys: &[String],
    excl_tracks: &HashSet<String>,
    excl_artists: &HashSet<String>,
    profile: &TasteProfile,
) -> Option<FeaturedSelection> {
    match item {
        BrowseItem::Song { song } => {
            if is_song_excluded(song, excl_tracks, excl_artists) {
                return None;
            }
            let hay = format!("{} {}", song.title, song.artist).to_lowercase();
            if top_artist_keys.iter().any(|k| hay.contains(k)) {
                return Some(FeaturedSelection {
                    badge: "Picked For You".to_string(),
                    title: song.title.clone(),
                    subtitle: song.artist.clone(),
                    thumbnail: song.thumbnail.clone(),
                    source: FeaturedSource::HomePersonalized,
                    page_ref: None,
                    seed_song: Some(song.clone()),
                    tracks: vec![song.clone()],
                    session_valid: profile.session_valid,
                    last_synced_at: profile.last_synced_at.clone(),
                });
            }
            None
        }
        BrowseItem::Page { page } => {
            let hay = format!("{} {}", page.title, page.subtitle).to_lowercase();
            if excl_artists
                .iter()
                .any(|e| !e.is_empty() && hay.contains(e))
            {
                return None;
            }
            if top_artist_keys.iter().any(|k| hay.contains(k)) {
                return Some(FeaturedSelection {
                    badge: "Picked For You".to_string(),
                    title: page.title.clone(),
                    subtitle: page.subtitle.clone(),
                    thumbnail: page.thumbnail.clone(),
                    source: FeaturedSource::HomePersonalized,
                    page_ref: Some(page.clone()),
                    seed_song: None,
                    tracks: Vec::new(),
                    session_valid: profile.session_valid,
                    last_synced_at: profile.last_synced_at.clone(),
                });
            }
            None
        }
    }
}

fn split_ascii_ci<'a>(input: &'a str, marker: &str) -> Vec<&'a str> {
    let bytes = input.as_bytes();
    let mbytes = marker.as_bytes();
    if mbytes.is_empty() || mbytes.len() > bytes.len() {
        return vec![input];
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i + mbytes.len() <= bytes.len() {
        if bytes[i..i + mbytes.len()].eq_ignore_ascii_case(mbytes) {
            out.push(&input[start..i]);
            i += mbytes.len();
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&input[start..]);
    out
}

pub fn split_artists(raw: &str) -> Vec<String> {
    const MARKERS: &[&str] = &[" feat. ", " feat ", " ft. ", " ft ", " x "];
    let mut parts: Vec<&str> = raw.split([',', '•', '&', '|']).collect();
    for marker in MARKERS {
        let mut next = Vec::with_capacity(parts.len());
        for p in parts {
            next.extend(split_ascii_ci(p, marker));
        }
        parts = next;
    }
    parts
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("and"))
        .collect()
}

/// Builds the full personalized Home page section list in strict priority order:
/// 1. Quick Picks / Listen Again (recent & high-affinity tracks)
/// 2. From Your YouTube Music Library (liked songs & saved playlists when signed in)
/// 3. More Like `<Top Non-Excluded Artist>` (2–3 dynamic radio mix shelves)
/// 4. Recommended From Your Home Feed (only `FEmusic_home` shelves overlapping `TasteProfile`;
///    unrelated generic regional filler is suppressed whenever personalized shelves exist).
///    Falls back to regional `FEmusic_home` only when both auth AND local listening history are empty.
pub fn build_personalized_home_sections(
    profile: &TasteProfile,
    history: &[Song],
    liked_songs: &[Song],
    liked_playlists: &[BrowseSection],
    home_sections: &[BrowseSection],
    artist_radio_shelves: Vec<(String, Vec<Song>)>,
) -> Vec<BrowseSection> {
    let excl_tracks: HashSet<String> = profile.excluded_track_ids.iter().cloned().collect();
    let excl_artists: HashSet<String> = profile
        .excluded_artist_names
        .iter()
        .map(|a| a.to_lowercase())
        .collect();
    let top_artist_keys: Vec<String> = profile
        .top_artists
        .iter()
        .map(|a| a.name.to_lowercase())
        .filter(|a| a.len() >= 2 && !excl_artists.contains(a))
        .collect();

    let has_taste = profile.session_valid
        || !profile.recent_tracks.is_empty()
        || !history.is_empty()
        || !liked_songs.is_empty();

    if !has_taste {
        return home_sections.to_vec();
    }

    let mut sections: Vec<BrowseSection> = Vec::new();

    // 1. Quick Picks / Listen Again
    let mut quick_seen = HashSet::new();
    let mut quick_items: Vec<BrowseItem> = Vec::new();
    for s in profile.recent_tracks.iter().chain(history.iter()) {
        if !is_song_excluded(s, &excl_tracks, &excl_artists) && quick_seen.insert(s.id.clone()) {
            quick_items.push(BrowseItem::Song { song: s.clone() });
        }
        if quick_items.len() >= 12 {
            break;
        }
    }
    if !quick_items.is_empty() {
        sections.push(BrowseSection {
            title: "Quick Picks · Listen Again".to_string(),
            items: quick_items,
        });
    }

    // 2. From Your YouTube Music Library (when authenticated / liked items exist)
    let mut lib_items: Vec<BrowseItem> = Vec::new();
    let mut lib_seen = HashSet::new();
    for s in liked_songs.iter().take(8) {
        if !is_song_excluded(s, &excl_tracks, &excl_artists) && lib_seen.insert(s.id.clone()) {
            lib_items.push(BrowseItem::Song { song: s.clone() });
        }
    }
    for sec in liked_playlists {
        for item in &sec.items {
            if let BrowseItem::Page { page } = item {
                let hay = format!("{} {}", page.title, page.subtitle).to_lowercase();
                if !excl_artists
                    .iter()
                    .any(|e| !e.is_empty() && hay.contains(e))
                    && lib_seen.insert(format!("pl:{}", page.id))
                {
                    lib_items.push(item.clone());
                }
            }
            if lib_items.len() >= 12 {
                break;
            }
        }
    }
    if !lib_items.is_empty() {
        sections.push(BrowseSection {
            title: "From Your YouTube Music Library".to_string(),
            items: lib_items,
        });
    }

    // 3. More Like <Top Non-Excluded Artist> (dynamic radio mixes)
    for (artist_name, songs) in artist_radio_shelves.into_iter().take(3) {
        let mut r_seen = HashSet::new();
        let items: Vec<BrowseItem> = songs
            .into_iter()
            .filter(|s| {
                !is_song_excluded(s, &excl_tracks, &excl_artists) && r_seen.insert(s.id.clone())
            })
            .take(8)
            .map(|song| BrowseItem::Song { song })
            .collect();
        if !items.is_empty() {
            sections.push(BrowseSection {
                title: format!("More Like {artist_name}"),
                items,
            });
        }
    }

    // 4. Recommended From Your Home Feed (re-ranked by overlap with TasteProfile; drop unrelated filler)
    if !top_artist_keys.is_empty() {
        let mut scored_home: Vec<(usize, BrowseSection)> = Vec::new();
        for sec in home_sections {
            let mut matched_items = Vec::new();
            let mut overlap_score = 0usize;
            for item in &sec.items {
                match item {
                    BrowseItem::Song { song } => {
                        if is_song_excluded(song, &excl_tracks, &excl_artists) {
                            continue;
                        }
                        let hay = format!("{} {}", song.title, song.artist).to_lowercase();
                        let hits = top_artist_keys.iter().filter(|k| hay.contains(*k)).count();
                        if hits > 0 {
                            overlap_score += hits;
                            matched_items.push(item.clone());
                        }
                    }
                    BrowseItem::Page { page } => {
                        let hay = format!("{} {}", page.title, page.subtitle).to_lowercase();
                        if excl_artists
                            .iter()
                            .any(|e| !e.is_empty() && hay.contains(e))
                        {
                            continue;
                        }
                        let hits = top_artist_keys.iter().filter(|k| hay.contains(*k)).count();
                        if hits > 0 {
                            overlap_score += hits;
                            matched_items.push(item.clone());
                        }
                    }
                }
            }
            if overlap_score > 0 && !matched_items.is_empty() {
                scored_home.push((
                    overlap_score,
                    BrowseSection {
                        title: if sec.title.is_empty() {
                            "Recommended From Your Home Feed".to_string()
                        } else {
                            sec.title.clone()
                        },
                        items: matched_items,
                    },
                ));
            }
        }
        scored_home.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, sec) in scored_home.into_iter().take(2) {
            sections.push(sec);
        }
    }

    if sections.is_empty() {
        home_sections.to_vec()
    } else {
        sections
    }
}

pub(crate) fn is_song_excluded<S: Borrow<str> + Eq + Hash>(
    song: &Song,
    excl_tracks: &HashSet<S>,
    excl_artists: &HashSet<String>,
) -> bool {
    if excl_tracks.contains(song.id.as_str()) {
        return true;
    }
    if excl_artists.is_empty() {
        return false;
    }
    split_artists(&song.artist).into_iter().any(|a| {
        let norm = a.trim().to_lowercase();
        !norm.is_empty() && excl_artists.contains(&norm)
    })
}

/// Filters AutoPlay / infinite radio candidates so excluded tracks, excluded artists,
/// songs already in the active queue, and songs played in the last 30 items never repeat.
pub fn filter_autoplay_candidates(
    candidates: Vec<Song>,
    current_queue_ids: &HashSet<String>,
    recent_played_ids: &HashSet<String>,
    excluded_track_ids: &HashSet<String>,
    excluded_artist_names: &HashSet<String>,
    limit: usize,
) -> Vec<Song> {
    let excl_artists_lower: HashSet<String> = excluded_artist_names
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    let mut seen = HashSet::new();
    let mut seen_keys = HashSet::new();
    let mut out = Vec::new();
    for song in candidates {
        if out.len() >= limit {
            break;
        }
        let canon = canonical_track_key(&song);
        if current_queue_ids.contains(&song.id)
            || recent_played_ids.contains(&song.id)
            || recent_played_ids.contains(&canon)
            || is_song_excluded(&song, excluded_track_ids, &excl_artists_lower)
        {
            continue;
        }
        if seen.insert(song.id.clone()) && seen_keys.insert(canon) {
            out.push(song);
        }
    }
    out
}

/// Structures Explore into:
/// 1. Compact category navigation pills (`New releases`, `Charts`, `Moods & genres`, `Podcasts`)
/// 2. `New Releases For You` (matched/ranked against TasteProfile & liked artists)
/// 3. `Trending in Your Taste` / `Recommended Moods & Rooms` (filtered by exclusions)
/// 4. `Global / Regional New Releases` (remaining unrelated items tucked below, clearly secondary)
pub fn build_personalized_explore(
    profile: &TasteProfile,
    raw_explore_sections: &[BrowseSection],
    liked_songs: &[Song],
    liked_playlists: &[BrowseSection],
) -> ExploreSyncPayload {
    let excl_tracks: HashSet<String> = profile.excluded_track_ids.iter().cloned().collect();
    let excl_artists: HashSet<String> = profile
        .excluded_artist_names
        .iter()
        .map(|a| a.to_lowercase())
        .collect();

    // Collect taste artist keywords from TasteProfile + liked songs/playlists
    let mut taste_artists: HashSet<String> = profile
        .top_artists
        .iter()
        .map(|a| a.name.to_lowercase())
        .filter(|a| a.len() >= 2 && !excl_artists.contains(a))
        .collect();
    for s in liked_songs.iter().take(40) {
        for a in split_artists(&s.artist) {
            let lower = a.to_lowercase();
            if lower.len() >= 2 && !excl_artists.contains(&lower) {
                taste_artists.insert(lower);
            }
        }
    }
    for sec in liked_playlists {
        for item in &sec.items {
            if let BrowseItem::Page { page } = item {
                for a in split_artists(&page.subtitle) {
                    let lower = a.to_lowercase();
                    if lower.len() >= 2 && !excl_artists.contains(&lower) {
                        taste_artists.insert(lower);
                    }
                }
            }
        }
    }

    let mut categories: Vec<PageRef> = Vec::new();
    let mut cat_seen: HashSet<String> = HashSet::new();
    let mut matched_releases: Vec<BrowseItem> = Vec::new();
    let mut matched_trending: Vec<BrowseItem> = Vec::new();
    let mut unmatched_global: Vec<BrowseItem> = Vec::new();
    let mut mood_items: Vec<BrowseItem> = Vec::new();
    let mut item_seen: HashSet<String> = HashSet::new();

    for sec in raw_explore_sections {
        let title_lower = sec.title.to_lowercase();
        let is_releases = title_lower.contains("new album")
            || title_lower.contains("new release")
            || title_lower.contains("single");
        let is_mood = title_lower.contains("mood")
            || title_lower.contains("genre")
            || title_lower.contains("room");

        for item in &sec.items {
            if let BrowseItem::Page { page } = item {
                if page.kind == RefKind::Category {
                    if cat_seen.insert(format!("{}:{}", page.id, page.title.to_lowercase())) {
                        categories.push(page.clone());
                    }
                    continue;
                }
            }

            let (hay, excluded) = match item {
                BrowseItem::Song { song } => (
                    format!("{} {}", song.title, song.artist).to_lowercase(),
                    is_song_excluded(song, &excl_tracks, &excl_artists),
                ),
                BrowseItem::Page { page } => {
                    let h = format!("{} {}", page.title, page.subtitle).to_lowercase();
                    let ex = excl_artists.iter().any(|e| !e.is_empty() && h.contains(e));
                    (h, ex)
                }
            };
            if excluded || !item_seen.insert(item.id()) {
                continue;
            }

            let matches_taste =
                !taste_artists.is_empty() && taste_artists.iter().any(|a| hay.contains(a));

            if is_mood {
                mood_items.push(item.clone());
            } else if matches_taste && is_releases {
                matched_releases.push(item.clone());
            } else if matches_taste {
                matched_trending.push(item.clone());
            } else {
                unmatched_global.push(item.clone());
            }
        }
    }

    let mut sections: Vec<BrowseSection> = Vec::new();
    let mut global_sections: Vec<BrowseSection> = Vec::new();
    let has_personalization = profile.session_valid || !taste_artists.is_empty();

    if has_personalization {
        if !matched_releases.is_empty() {
            sections.push(BrowseSection {
                title: "New Releases For You".to_string(),
                items: matched_releases,
            });
        }
        if !matched_trending.is_empty() {
            sections.push(BrowseSection {
                title: "Trending in Your Taste".to_string(),
                items: matched_trending,
            });
        }
        if !mood_items.is_empty() {
            sections.push(BrowseSection {
                title: "Recommended Moods & Rooms".to_string(),
                items: mood_items,
            });
        }
        if !unmatched_global.is_empty() {
            // Suppress unrelated regional filler from default Explore; keep tucked behind toggle
            global_sections.push(BrowseSection {
                title: "Global / Regional New Releases".to_string(),
                items: unmatched_global,
            });
        }
    } else {
        // Guest with zero history: keep default `sections` empty so UI shows Connect CTA instead of random filler
        for sec in raw_explore_sections {
            let items: Vec<BrowseItem> = sec
                .items
                .iter()
                .filter(
                    |it| !matches!(it, BrowseItem::Page { page } if page.kind == RefKind::Category),
                )
                .cloned()
                .collect();
            if !items.is_empty() {
                global_sections.push(BrowseSection {
                    title: sec.title.clone(),
                    items,
                });
            }
        }
    }

    ExploreSyncPayload {
        categories,
        sections,
        global_sections,
        has_personalization,
        epoch: 0,
        account_scope: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PageRef, RefKind};

    fn make_track(id: &str, title: &str, artist: &str, plays: u32, disliked: bool) -> TrackRecord {
        TrackRecord {
            song: Song {
                id: id.into(),
                title: title.into(),
                artist: artist.into(),
                thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
                duration: 240,
            },
            liked: plays > 0 && !disliked,
            liked_at: None,
            play_count: plays,
            skip_count: 0,
            last_played: Some(Utc::now().to_rfc3339()),
            disliked,
            listened_seconds: plays as f64 * 200.0,
            downloaded: false,
            local_path: None,
        }
    }

    #[test]
    fn excluded_track_is_skipped_and_does_not_seed_featured_selection() {
        let now = Utc::now();
        let local = vec![
            make_track("bad1", "Outlier Track", "Random Artist", 5, true), // disliked/excluded!
            make_track("sai1", "Oorum Blood", "Sai Abhyankkar", 3, false),
            make_track("gvp1", "Raaja Raaja", "G.V. Prakash Kumar", 2, false),
        ];
        let profile = build_taste_profile(&local, &[], &[], true, now);
        assert!(profile.excluded_track_ids.contains(&"bad1".to_string()));
        assert!(!profile.recent_tracks.iter().any(|s| s.id == "bad1"));

        let seed = select_seed_song(&profile).expect("seed must exist");
        assert_eq!(seed.id, "sai1");

        let generic_home = vec![BrowseSection {
            title: "Trending".into(),
            items: vec![BrowseItem::Page {
                page: PageRef {
                    kind: RefKind::Playlist,
                    id: "PL_BOLLYWOOD".into(),
                    title: "Uncut Bollywood".into(),
                    subtitle: "Arijit Singh • Pritam".into(),
                    thumbnail: Some("https://example.com/bolly.jpg".into()),
                    params: None,
                    color: None,
                },
            }],
        }];
        let radio = vec![
            Song {
                id: "bad1".into(),
                title: "Outlier Track".into(),
                artist: "Random Artist".into(),
                thumbnail: None,
                duration: 180,
            },
            Song {
                id: "sai2".into(),
                title: "Aasa Kooda".into(),
                artist: "Sai Abhyankkar".into(),
                thumbnail: None,
                duration: 210,
            },
        ];

        let featured = resolve_featured_selection(&profile, &generic_home, radio, Some(seed));
        assert_eq!(featured.source, FeaturedSource::TasteMix);
        assert_eq!(featured.title, "Picked from Sai Abhyankkar");
        assert!(!featured.tracks.iter().any(|s| s.id == "bad1"));
        assert!(featured.tracks.iter().any(|s| s.id == "sai2"));
    }

    #[test]
    fn prefers_personalized_home_item_when_session_valid_and_taste_overlaps() {
        let now = Utc::now();
        let local = vec![make_track(
            "sai1",
            "Oorum Blood",
            "Sai Abhyankkar",
            4,
            false,
        )];
        let profile = build_taste_profile(&local, &[], &[], true, now);
        let home = vec![BrowseSection {
            title: "Quick picks".into(),
            items: vec![BrowseItem::Page {
                page: PageRef {
                    kind: RefKind::Playlist,
                    id: "PL_TAMIL".into(),
                    title: "Tamil Indie Essentials".into(),
                    subtitle: "Sai Abhyankkar • Anirudh Ravichander".into(),
                    thumbnail: Some("https://example.com/tamil.jpg".into()),
                    params: None,
                    color: None,
                },
            }],
        }];
        let featured = resolve_featured_selection(&profile, &home, vec![], None);
        assert_eq!(featured.source, FeaturedSource::HomePersonalized);
        assert_eq!(featured.title, "Tamil Indie Essentials");
        assert!(featured.page_ref.is_some());
    }

    #[test]
    fn modern_tamil_autoplay_strictly_rejects_90s_hindi_and_keeps_modern_tamil() {
        let seed = Song {
            id: "ta_seed".into(),
            title: "Oorum Blood".into(),
            artist: "Sai Abhyankkar".into(),
            thumbnail: None,
            duration: 210,
        };
        let candidates = vec![
            Song {
                id: "hi_90s".into(),
                title: "Tujhe Dekha To (90s Classic)".into(),
                artist: "Kumar Sanu, Lata Mangeshkar".into(),
                thumbnail: None,
                duration: 300,
            },
            Song {
                id: "hi_old".into(),
                title: "Lag Ja Gale".into(),
                artist: "Lata Mangeshkar".into(),
                thumbnail: None,
                duration: 260,
            },
            Song {
                id: "ta_mod_1".into(),
                title: "Hukum".into(),
                artist: "Anirudh Ravichander".into(),
                thumbnail: None,
                duration: 205,
            },
            Song {
                id: "ta_mod_2".into(),
                title: "ஆசை கூட (Tamil Indie)".into(),
                artist: "Sai Abhyankkar".into(),
                thumbnail: None,
                duration: 220,
            },
        ];
        let prefs = TastePreferences::default(); // Modern + lock_autoplay_language + auto_follow_session_language
        let out = filter_and_rank_autoplay_candidates(
            candidates,
            &seed,
            &prefs,
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            10,
        );
        let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["ta_mod_1", "ta_mod_2"]);
        let q = build_language_safe_fallback_query(&seed, &prefs);
        assert!(q.contains("tamil"), "fallback query must carry tamil: {q}");
        assert!(
            q.contains("latest"),
            "fallback query must carry latest: {q}"
        );
    }

    #[test]
    fn short_skipped_track_is_downranked_below_unskipped_same_language_track() {
        let seed = Song {
            id: "ta_seed".into(),
            title: "Radhimaa".into(),
            artist: "Sai Abhyankkar".into(),
            thumbnail: None,
            duration: 200,
        };
        let mut skipped = make_track("ta_skip", "Aasa Kooda", "Sai Abhyankkar", 1, false);
        skipped.liked = false;
        skipped.skip_count = 2;
        skipped.listened_seconds = 9.0; // < 20s skip!

        let candidates = vec![
            skipped.song.clone(),
            Song {
                id: "ta_fresh".into(),
                title: "Badass (From Leo)".into(),
                artist: "Anirudh Ravichander".into(),
                thumbnail: None,
                duration: 230,
            },
        ];
        let out = filter_and_rank_autoplay_candidates(
            candidates,
            &seed,
            &TastePreferences::default(),
            &[skipped],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            10,
        );
        assert_eq!(out[0].id, "ta_fresh");
    }

    #[test]
    fn modern_era_suppresses_retro_tamil_unless_liked() {
        let seed = Song {
            id: "ta_seed".into(),
            title: "Hukum".into(),
            artist: "Anirudh Ravichander".into(),
            thumbnail: None,
            duration: 210,
        };
        let candidates = vec![
            Song {
                id: "ta_retro".into(),
                title: "90s Evergreen Tamil Classics".into(),
                artist: "Ilaiyaraaja".into(),
                thumbnail: None,
                duration: 260,
            },
            Song {
                id: "ta_now".into(),
                title: "Manasilaayo".into(),
                artist: "Anirudh Ravichander".into(),
                thumbnail: None,
                duration: 220,
            },
        ];
        let out = filter_and_rank_autoplay_candidates(
            candidates,
            &seed,
            &TastePreferences::default(),
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            10,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "ta_now");
    }

    #[test]
    fn takeout_watch_history_and_private_auth_file_roundtrip() {
        use crate::innertube::auth::{
            clear_auth_from_private_file, load_auth_from_private_file, parse_takeout_watch_history,
            save_auth_to_private_file,
        };
        use crate::models::LocalAuthState;

        let raw = r#"[
          {"title":"Watched Oorum Blood","titleUrl":"https://www.youtube.com/watch?v=abc123XYZ01","subtitles":[{"name":"Sai Abhyankkar - Topic"}]},
          {"title":"Watched Oorum Blood","titleUrl":"https://www.youtube.com/watch?v=abc123XYZ01","subtitles":[{"name":"Sai Abhyankkar - Topic"}]},
          {"title":"Watched a video that has been removed","titleUrl":"https://www.youtube.com/watch?v=dead0000001"}
        ]"#;
        let parsed = parse_takeout_watch_history(raw).expect("takeout parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "abc123XYZ01");
        assert_eq!(parsed[0].title, "Oorum Blood");
        assert_eq!(parsed[0].artist, "Sai Abhyankkar");

        let dir = std::env::temp_dir().join(format!("sv-auth-test-{}", std::process::id()));
        let state = LocalAuthState {
            cookie: Some("SAPISID=test; SID=xyz".into()),
            visitor_data: None,
            data_sync_id: None,
            account_name: Some("Skanda".into()),
            auth_user: Some("0".into()),
            page_id: None,
        };
        save_auth_to_private_file(&dir, &state).expect("save private auth");
        let loaded = load_auth_from_private_file(&dir).expect("load private auth");
        assert_eq!(loaded.account_name.as_deref(), Some("Skanda"));
        clear_auth_from_private_file(&dir);
        assert!(load_auth_from_private_file(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn full_home_sections_suppress_unrelated_regional_filler_and_rank_by_taste() {
        let now = Utc::now();
        let local = vec![
            make_track("sai1", "Oorum Blood", "Sai Abhyankkar", 5, false),
            make_track("bad1", "Skip Me", "Bad Artist", 1, true),
        ];
        let profile = build_taste_profile(&local, &[], &["Bad Artist".into()], true, now);
        let generic_bolly = BrowseSection {
            title: "Uncut Bollywood".into(),
            items: vec![BrowseItem::Page {
                page: PageRef {
                    kind: RefKind::Playlist,
                    id: "PL_BOLLY".into(),
                    title: "Old Hindi Romantic Songs".into(),
                    subtitle: "Arijit Singh • Pritam".into(),
                    thumbnail: Some("https://example.com/b.jpg".into()),
                    params: None,
                    color: None,
                },
            }],
        };
        let matching_home = BrowseSection {
            title: "Fresh Tamil Picks".into(),
            items: vec![BrowseItem::Song {
                song: Song {
                    id: "sai2".into(),
                    title: "Aasa Kooda".into(),
                    artist: "Sai Abhyankkar".into(),
                    thumbnail: None,
                    duration: 210,
                },
            }],
        };
        let radio = vec![(
            "Sai Abhyankkar".to_string(),
            vec![
                Song {
                    id: "bad1".into(),
                    title: "Skip Me".into(),
                    artist: "Bad Artist".into(),
                    thumbnail: None,
                    duration: 180,
                },
                Song {
                    id: "sai3".into(),
                    title: "Radhimaa".into(),
                    artist: "Sai Abhyankkar".into(),
                    thumbnail: None,
                    duration: 348,
                },
            ],
        )];

        let sections = build_personalized_home_sections(
            &profile,
            &[],
            &[],
            &[],
            &[generic_bolly, matching_home],
            radio,
        );
        let titles: Vec<&str> = sections.iter().map(|s| s.title.as_str()).collect();
        assert!(titles.contains(&"Quick Picks · Listen Again"));
        assert!(titles.contains(&"More Like Sai Abhyankkar"));
        assert!(titles.contains(&"Fresh Tamil Picks"));
        assert!(!titles.contains(&"Uncut Bollywood"));
        // Excluded track must never leak into any radio shelf
        let radio_sec = sections
            .iter()
            .find(|s| s.title == "More Like Sai Abhyankkar")
            .unwrap();
        assert!(radio_sec.items.iter().all(|it| match it {
            BrowseItem::Song { song } => song.id != "bad1",
            _ => true,
        }));
    }

    #[test]
    fn explore_separates_category_tiles_and_ranks_by_taste() {
        let now = Utc::now();
        let local = vec![make_track(
            "sai1",
            "Oorum Blood",
            "Sai Abhyankkar",
            4,
            false,
        )];
        let profile = build_taste_profile(&local, &[], &["Spam Artist".into()], true, now);

        let raw_explore = vec![
            BrowseSection {
                title: "".into(),
                items: vec![
                    BrowseItem::Page {
                        page: PageRef {
                            kind: RefKind::Category,
                            id: "FEmusic_new_releases".into(),
                            title: "New releases".into(),
                            subtitle: "".into(),
                            thumbnail: None,
                            params: None,
                            color: Some(0xFF38BDF8),
                        },
                    },
                    BrowseItem::Page {
                        page: PageRef {
                            kind: RefKind::Category,
                            id: "FEmusic_charts".into(),
                            title: "Charts".into(),
                            subtitle: "".into(),
                            thumbnail: None,
                            params: None,
                            color: Some(0xFF22C55E),
                        },
                    },
                ],
            },
            BrowseSection {
                title: "New albums & singles".into(),
                items: vec![
                    BrowseItem::Page {
                        page: PageRef {
                            kind: RefKind::Album,
                            id: "alb_random".into(),
                            title: "Unrelated Devotional Drop".into(),
                            subtitle: "Random Singer".into(),
                            thumbnail: Some("https://example.com/r.jpg".into()),
                            params: None,
                            color: None,
                        },
                    },
                    BrowseItem::Page {
                        page: PageRef {
                            kind: RefKind::Album,
                            id: "alb_spam".into(),
                            title: "Blocked Drop".into(),
                            subtitle: "Spam Artist".into(),
                            thumbnail: Some("https://example.com/s.jpg".into()),
                            params: None,
                            color: None,
                        },
                    },
                    BrowseItem::Page {
                        page: PageRef {
                            kind: RefKind::Album,
                            id: "alb_sai".into(),
                            title: "Radhimaa Deluxe".into(),
                            subtitle: "Sai Abhyankkar".into(),
                            thumbnail: Some("https://example.com/sai.jpg".into()),
                            params: None,
                            color: None,
                        },
                    },
                ],
            },
        ];

        let payload = build_personalized_explore(&profile, &raw_explore, &[], &[]);
        assert_eq!(payload.categories.len(), 2);
        assert!(payload.has_personalization);
        assert_eq!(payload.sections.len(), 1);
        assert_eq!(payload.sections[0].title, "New Releases For You");
        assert_eq!(payload.sections[0].items.len(), 1);
        // Unrelated regional releases are suppressed into `global_sections`
        assert_eq!(payload.global_sections.len(), 1);
        assert_eq!(
            payload.global_sections[0].title,
            "Global / Regional New Releases"
        );
        // Excluded artist never appears in either list
        assert!(payload
            .sections
            .iter()
            .chain(payload.global_sections.iter())
            .flat_map(|s| &s.items)
            .all(|it| it.id() != "Album:alb_spam"));

        // Guest with zero history leaves default `sections` empty (renders Connect CTA)
        let guest_profile = TasteProfile::default();
        let guest_payload = build_personalized_explore(&guest_profile, &raw_explore, &[], &[]);
        assert!(!guest_payload.has_personalization);
        assert!(guest_payload.sections.is_empty());
        assert!(!guest_payload.global_sections.is_empty());
    }

    #[test]
    fn autoplay_filters_queue_recent_30_and_exclusions() {
        let mk = |id: &str, artist: &str| Song {
            id: id.into(),
            title: format!("Song {id}"),
            artist: artist.into(),
            thumbnail: None,
            duration: 200,
        };
        let candidates = vec![
            mk("in_queue", "Sai"),
            mk("in_recent", "Sai"),
            mk("disliked_id", "Sai"),
            mk("blocked_artist", "Skip Me"),
            mk("fresh1", "Anirudh"),
            mk("fresh1", "Anirudh"), // duplicate
            mk("fresh2", "Sai"),
        ];
        let queue_ids: HashSet<String> = ["in_queue".to_string()].into_iter().collect();
        let recent_ids: HashSet<String> = ["in_recent".to_string()].into_iter().collect();
        let excl_ids: HashSet<String> = ["disliked_id".to_string()].into_iter().collect();
        let excl_artists: HashSet<String> = ["skip me".to_string()].into_iter().collect();

        let filtered = filter_autoplay_candidates(
            candidates,
            &queue_ids,
            &recent_ids,
            &excl_ids,
            &excl_artists,
            10,
        );
        let ids: Vec<&str> = filtered.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["fresh1", "fresh2"]);
    }

    #[test]
    fn word_boundary_language_detection_exact_artist_exclusion_and_split_artists() {
        // Substring false positives must stay Unknown
        for (title, artist) in [
            ("Warm Nights", "Indie Band"),
            ("Karma Police", "Radiohead"),
            ("Alarm", "Anne-Marie"),
            ("Charm", "Pop Artist"),
            ("Arm in Arm", "Folk Band"),
            ("Remastered Classic", "Rock Band"),
            ("Masterpiece", "Alt Duo"),
            ("Leona", "Singer"),
            ("Chameleon", "Jazz Trio"),
            ("Mahadeva", "Vocalist"),
            ("Devotional Chant", "Choir"),
        ] {
            assert_eq!(
                detect_track_language(title, artist),
                TrackLanguage::Unknown,
                "false positive on {title} / {artist}"
            );
        }

        // Exact artist names still detect cleanly
        assert_eq!(
            detect_track_language("Hukum", "Anirudh"),
            TrackLanguage::Tamil
        );
        assert_eq!(
            detect_track_language("Leo Theme", "Anirudh"),
            TrackLanguage::Tamil
        );
        assert_eq!(
            detect_track_language("Devara Part 1", "Composer"),
            TrackLanguage::Telugu
        );

        // split_artists splits feat. / feat / ft. / ft / x case-insensitively
        assert_eq!(
            split_artists("Anirudh feat. Jonita Gandhi x Sid Sriram"),
            vec!["Anirudh", "Jonita Gandhi", "Sid Sriram"]
        );
        assert_eq!(
            split_artists("Artist A ft. Artist B feat Artist C FT Artist D"),
            vec!["Artist A", "Artist B", "Artist C", "Artist D"]
        );

        // Exact normalized artist exclusion must NOT substring-match unrelated artist names
        let excl_artists: HashSet<String> = ["anirudh".to_string()].into_iter().collect();
        let exact_match = Song {
            id: "1".into(),
            title: "T".into(),
            artist: "Anirudh feat. Jonita Gandhi".into(),
            thumbnail: None,
            duration: 200,
        };
        let substring_only = Song {
            id: "2".into(),
            title: "T".into(),
            artist: "Anirudhish Project".into(),
            thumbnail: None,
            duration: 200,
        };
        assert!(is_song_excluded(
            &exact_match,
            &HashSet::<String>::new(),
            &excl_artists
        ));
        assert!(!is_song_excluded(
            &substring_only,
            &HashSet::<String>::new(),
            &excl_artists
        ));
    }
}
