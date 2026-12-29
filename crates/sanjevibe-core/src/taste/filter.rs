// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Content quality junk filter, movie/album tag extraction, and artist-aware canonical
//! deduplication calibrated from live `www.youtube.com` Mix observations (`docs/youtube-algorithm-study.md`).

use crate::models::Song;
use crate::taste::split_artists;
use std::collections::HashSet;

const MIN_AUTOPLAY_SECS: u32 = 60;
const MAX_AUTOPLAY_SECS: u32 = 12 * 60;

/// Spam / non-music pollution patterns excluded from AutoPlay radio.
/// Note: Official `"Visualizer"`, `"Lyric Video"`, `"Video with Lyrics"`, `"Music Video"`,
/// `"Video Song"`, `"Unplugged"`, and `"From \"<Movie>\""` are intentionally NOT filtered.
const JUNK_PHRASES: &[&str] = &[
    "1 hour",
    "2 hour",
    "3 hour",
    "10 hour",
    "1hr ",
    "hour loop",
    "extended loop",
    "1 hour loop",
    "reaction video",
    "first time reaction",
    "music reaction",
    "movie review",
    "album review",
    "full podcast",
    "podcast episode",
    "full interview",
    "unboxing",
    "#shorts",
    "youtube shorts",
    "official teaser",
    "official trailer",
    "motion poster",
    "karaoke version",
    "instrumental cover",
    "sped up",
    "slowed + reverb",
    "slowed and reverb",
    "slowed & reverb",
    "slowed reverb",
    "8d audio",
    "nightcore",
    "chipmunk version",
    "bass boosted loop",
    "how to ",
    "tutorial",
    "audiobook",
    "full movie",
    "stand up comedy",
    "stand-up comedy",
    "asmr ",
    "white noise",
    "brown noise",
    "pink noise",
    "sleep sounds",
    "lofi study stream",
    "live news",
    "breaking news",
];

/// Returns `true` when a track looks like non-music, tutorial, podcast, or spam pollution.
/// When `allow_remix_and_live` is `false`, fan remix spam is penalized/filtered gently via ranker.
pub fn is_autoplay_junk(song: &Song) -> bool {
    if song.duration > 0 && (song.duration < MIN_AUTOPLAY_SECS || song.duration > MAX_AUTOPLAY_SECS) {
        return true;
    }
    let hay = format!("{} {}", song.title, song.artist).to_lowercase();
    if JUNK_PHRASES.iter().any(|p| hay.contains(p)) {
        return true;
    }
    let tokens: HashSet<&str> = hay
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    matches!(
        true,
        _ if tokens.contains("karaoke")
            || tokens.contains("nightcore")
            || tokens.contains("unboxing")
            || tokens.contains("podcast")
            || tokens.contains("reaction")
            || tokens.contains("reactions")
            || tokens.contains("interview")
            || tokens.contains("tutorial")
            || tokens.contains("audiobook")
            || (tokens.contains("shorts") && tokens.contains("yt"))
    )
}

/// Detects alternate remix/mashup uploads when the user hasn't shown remix affinity.
pub fn is_unwanted_remix(song: &Song, prefers_remixes_or_live: bool) -> bool {
    if prefers_remixes_or_live {
        return false;
    }
    let lower = song.title.to_lowercase();
    const REMIX_TAGS: &[&str] = &["dj remix", "mashup", "club mix", "bootleg", "bass boosted", "reverb remix"];
    REMIX_TAGS.iter().any(|t| lower.contains(t))
}

/// Extracts a normalized movie / album soundtrack tag for Mix interleaving
/// (e.g., `From "O.M: Operation Mole"` or `Aeroplane Lyric Video | SCENE | Suriya` -> `"scene"`).
pub fn extract_movie_or_album_tag(title: &str) -> Option<String> {
    let lower = title.to_lowercase();
    // Pattern 1: `(From "Movie")` / `(From 'Movie')`
    if let Some(pos) = lower.find("from \"") {
        let rest = &lower[pos + 6..];
        if let Some(end) = rest.find('"') {
            let tag = normalize_tag(&rest[..end]);
            if tag.len() >= 2 && tag != "think indie" {
                return Some(tag);
            }
        }
    }
    if let Some(pos) = lower.find("from '") {
        let rest = &lower[pos + 6..];
        if let Some(end) = rest.find('\'') {
            let tag = normalize_tag(&rest[..end]);
            if tag.len() >= 2 && tag != "think indie" {
                return Some(tag);
            }
        }
    }
    // Pattern 2: `Title | Movie | Actor ...` (South Indian label convention)
    if let Some((_, after_pipe)) = lower.split_once('|') {
        let segment = after_pipe.split('|').next().unwrap_or("").trim();
        let cleaned = normalize_tag(segment);
        if (2..=32).contains(&cleaned.len())
            && !matches!(
                cleaned.as_str(),
                "official" | "tamil" | "kannada" | "telugu" | "hindi" | "malayalam" | "lyrics"
            )
        {
            return Some(cleaned);
        }
    }
    None
}

fn normalize_tag(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Artist-aware canonical deduplication key: `(normalized_title, normalized_primary_artist)`.
/// Two genuinely distinct songs sharing a title from different artists/labels (e.g.
/// `"Aeroplane Lyric Video | SCENE"` by `Sony Music South` vs `"Aeroplane (From \"Think Indie\")"`
/// by `Paal Dabba`) produce DIFFERENT keys and are BOTH preserved!
pub fn canonical_track_key(song: &Song) -> String {
    let stripped = strip_title_noise(&song.title);
    let primary_artist = split_artists(&song.artist)
        .into_iter()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let artist_norm = normalize_tag(&primary_artist);
    format!("{stripped}::{artist_norm}")
}

fn strip_title_noise(raw: &str) -> String {
    let mut s = raw.to_lowercase();
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut out = String::with_capacity(s.len());
        let mut depth = 0usize;
        let mut buf = String::new();
        for ch in s.chars() {
            if ch == open {
                depth += 1;
                buf.clear();
            } else if ch == close && depth > 0 {
                depth -= 1;
                let inner = buf.as_str();
                let is_noise = [
                    "official", "video", "audio", "lyric", "lyrics", "4k", "hd", "from ",
                    "feat", "ft.", "full song", "music video", "remaster", "visualizer",
                    "with lyrics", "lyrical",
                ]
                .iter()
                .any(|k| inner.contains(k));
                if !is_noise {
                    out.push(open);
                    out.push_str(inner);
                    out.push(close);
                }
                buf.clear();
            } else if depth > 0 {
                buf.push(ch);
            } else {
                out.push(ch);
            }
        }
        s = out;
    }
    for marker in [
        " feat.", " feat ", " ft.", " ft ", " - audio", " - official", " - video",
        " - lyric", " lyric video", " video with lyrics", " lyrical", " visualizer",
        " music video", " full video", " | ",
    ] {
        if let Some(i) = s.find(marker) {
            s.truncate(i);
        }
    }
    normalize_tag(&s)
}

/// Filters junk tracks and removes canonical duplicates while preserving input order.
pub fn filter_and_dedupe_autoplay(songs: Vec<Song>) -> (Vec<Song>, usize, usize) {
    let mut seen_ids = HashSet::new();
    let mut seen_keys = HashSet::new();
    let mut out = Vec::with_capacity(songs.len());
    let mut junk_filtered = 0usize;
    let mut deduped = 0usize;

    for s in songs {
        if is_autoplay_junk(&s) {
            junk_filtered += 1;
            continue;
        }
        if !seen_ids.insert(s.id.clone()) || !seen_keys.insert(canonical_track_key(&s)) {
            deduped += 1;
            continue;
        }
        out.push(s);
    }
    (out, junk_filtered, deduped)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn junk_filter_blocks_spam_and_allows_official_visualizers_and_lyric_videos() {
        assert!(is_autoplay_junk(&song("1", "Rain 1 Hour Loop", "Sleep", 3600)));
        assert!(is_autoplay_junk(&song("2", "Track Reaction Video", "Youtuber", 420)));
        assert!(is_autoplay_junk(&song("3", "Song (Sped Up)", "Remix", 140)));
        assert!(is_autoplay_junk(&song("4", "Song (Slowed + Reverb)", "Edit", 220)));
        assert!(is_autoplay_junk(&song("5", "8D Audio Experience", "Mix", 210)));
        assert!(is_autoplay_junk(&song("6", "Hit Karaoke", "Sing", 200)));
        assert!(is_autoplay_junk(&song("7", "Tiny Clip", "Artist", 35)));
        assert!(is_autoplay_junk(&song("8", "Nightcore Remix", "NC", 160)));
        assert!(is_autoplay_junk(&song("9", "Actor Full Interview", "Channel", 500)));

        // Official single formats observed in real YouTube Mix panels MUST PASS!
        assert!(!is_autoplay_junk(&song("ok1", "Track Alpha (Visualizer) | Film One", "Label A", 178)));
        assert!(!is_autoplay_junk(&song("ok2", "Track Beta Lyric Video | Film One", "Label A", 151)));
        assert!(!is_autoplay_junk(&song("ok3", "Track Gamma - Video with Lyrics | Film Two", "Label B", 161)));
        assert!(!is_autoplay_junk(&song("ok4", "Track Delta (From \"Movie Three\")", "Artist C", 177)));
        assert!(!is_autoplay_junk(&song("ok5", "Slowed Down", "The Lumineers", 215)));
        assert!(!is_autoplay_junk(&song("ok6", "Loop of Love", "Indie Band", 198)));
    }

    #[test]
    fn artist_aware_dedupe_collapses_same_artist_variants_but_keeps_distinct_same_title_songs() {
        let songs = vec![
            song("v1", "Radhimaa (Official Video)", "Sai Abhyankkar", 240),
            song("v2", "Radhimaa (Lyric Video) [4K]", "Sai Abhyankkar", 240),
            song("v3", "Radhimaa - Audio", "Sai Abhyankkar", 240),
            // Two genuinely different songs titled "Aeroplane" from different artists/labels!
            song("a1", "Aeroplane Lyric Video | SCENE | Suriya", "Sony Music South", 151),
            song("a2", "Aeroplane (From \"Think Indie\")", "Paal Dabba", 169),
        ];
        let (clean, junk, deduped) = filter_and_dedupe_autoplay(songs);
        assert_eq!(junk, 0);
        assert_eq!(deduped, 2);
        let ids: Vec<&str> = clean.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["v1", "a1", "a2"]);
    }

    #[test]
    fn extracts_movie_or_album_tags_for_mix_interleaving() {
        assert_eq!(
            extract_movie_or_album_tag("Aeroplane Lyric Video | SCENE | Suriya"),
            Some("scene".into())
        );
        assert_eq!(
            extract_movie_or_album_tag("FA FA FA (From \"O.M: Operation Mole\")"),
            Some("om operation mole".into())
        );
        assert_eq!(extract_movie_or_album_tag("Aeroplane (From \"Think Indie\")"), None);
    }
}
