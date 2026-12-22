use crate::models::{
    ArtistWeight, BrowseItem, BrowseSection, ExploreSyncPayload, FeaturedSelection, FeaturedSource,
    PageRef, RefKind, Song, TasteProfile, TrackRecord,
};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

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
            let entry = artist_scores
                .entry(key)
                .or_insert_with(|| (artist, 0.0, 0));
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
            let entry = artist_scores
                .entry(key)
                .or_insert_with(|| (artist, 0.0, 0));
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
                if let Some(sel) =
                    match_home_item_to_taste(item, &top_artist_keys, &excl_tracks, &excl_artists, profile)
                {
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
            if excl_artists.iter().any(|e| !e.is_empty() && hay.contains(e)) {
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

pub fn split_artists(raw: &str) -> Vec<String> {
    raw.split([',', '•', '&', '|'])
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
                if !excl_artists.iter().any(|e| !e.is_empty() && hay.contains(e))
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
            .filter(|s| !is_song_excluded(s, &excl_tracks, &excl_artists) && r_seen.insert(s.id.clone()))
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
                        if excl_artists.iter().any(|e| !e.is_empty() && hay.contains(e)) {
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

fn is_song_excluded<S: AsRef<str>>(
    song: &Song,
    excl_tracks: &HashSet<S>,
    excl_artists: &HashSet<String>,
) -> bool {
    if excl_tracks.iter().any(|t| t.as_ref() == song.id) {
        return true;
    }
    let artist_lower = song.artist.to_lowercase();
    excl_artists
        .iter()
        .any(|ex| !ex.is_empty() && artist_lower.contains(ex))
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
    let mut out = Vec::new();
    for song in candidates {
        if out.len() >= limit {
            break;
        }
        if current_queue_ids.contains(&song.id)
            || recent_played_ids.contains(&song.id)
            || is_song_excluded(&song, excluded_track_ids, &excl_artists_lower)
        {
            continue;
        }
        if seen.insert(song.id.clone()) {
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

            let matches_taste = !taste_artists.is_empty()
                && taste_artists.iter().any(|a| hay.contains(a));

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
                .filter(|it| !matches!(it, BrowseItem::Page { page } if page.kind == RefKind::Category))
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
        let local = vec![make_track("sai1", "Oorum Blood", "Sai Abhyankkar", 4, false)];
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
        let local = vec![make_track("sai1", "Oorum Blood", "Sai Abhyankkar", 4, false)];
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
}
