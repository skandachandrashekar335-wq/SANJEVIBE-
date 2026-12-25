// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Content quality junk filter & canonical track deduplication for AutoPlay / Smart Radio.

use crate::models::Song;
use crate::taste::split_artists;
use std::collections::HashSet;

const MIN_AUTOPLAY_SECS: u32 = 60;
const MAX_AUTOPLAY_SECS: u32 = 12 * 60;

/// Multi-word/specific pollution patterns that ruin AutoPlay radio streams while avoiding
/// false positives on legitimate titles like `"Slowed Down"` or `"Loop of Love"`.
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
];

/// Returns `true` when a track looks like non-music or low-quality AutoPlay pollution.
pub fn is_autoplay_junk(song: &Song) -> bool {
    if song.duration > 0 && (song.duration < MIN_AUTOPLAY_SECS || song.duration > MAX_AUTOPLAY_SECS) {
        return true;
    }
    let hay = format!("{} {}", song.title, song.artist).to_lowercase();
    if JUNK_PHRASES.iter().any(|p| hay.contains(p)) {
        return true;
    }
    // Check standalone tokens (`reaction`, `podcast`, `karaoke`, `nightcore`, `shorts`)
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
            || (tokens.contains("shorts") && tokens.contains("yt"))
    )
}

/// Strips version noise (`(Official Video)`, `(Lyric Video)`, `[4K]`, `feat. ...`, `- Audio`)
/// and combines with primary artist so duplicate formats collapse to one canonical key.
pub fn canonical_track_key(song: &Song) -> String {
    let stripped = strip_title_noise(&song.title);
    let primary_artist = split_artists(&song.artist)
        .into_iter()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let artist_norm: String = primary_artist
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!("{stripped}::{artist_norm}")
}

fn strip_title_noise(raw: &str) -> String {
    let mut s = raw.to_lowercase();
    // Drop parenthetical / bracketed edition noise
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
    // Truncate trailing `feat.` / `ft.` / `- audio` / `| ...`
    for marker in [" feat.", " feat ", " ft.", " ft ", " - audio", " - official", " | "] {
        if let Some(i) = s.find(marker) {
            s.truncate(i);
        }
    }
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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
    fn junk_filter_blocks_pollution_without_blocking_real_song_titles() {
        assert!(is_autoplay_junk(&song("1", "Rain 1 Hour Loop", "Sleep", 3600)));
        assert!(is_autoplay_junk(&song("2", "Track Reaction Video", "Youtuber", 420)));
        assert!(is_autoplay_junk(&song("3", "Song (Sped Up)", "Remix", 140)));
        assert!(is_autoplay_junk(&song("4", "Song (Slowed + Reverb)", "Edit", 220)));
        assert!(is_autoplay_junk(&song("5", "8D Audio Experience", "Mix", 210)));
        assert!(is_autoplay_junk(&song("6", "Hit Karaoke", "Sing", 200)));
        assert!(is_autoplay_junk(&song("7", "Tiny Clip", "Artist", 35)));
        assert!(is_autoplay_junk(&song("8", "Nightcore Remix", "NC", 160)));

        // Legitimate real song titles must NOT be blocked!
        assert!(!is_autoplay_junk(&song("ok1", "Slowed Down", "The Lumineers", 215)));
        assert!(!is_autoplay_junk(&song("ok2", "Loop of Love", "Indie Band", 198)));
        assert!(!is_autoplay_junk(&song("ok3", "Airplane", "Artist", 190)));
        assert!(!is_autoplay_junk(&song("ok4", "Unknown Duration Track", "Artist", 0)));
    }

    #[test]
    fn canonical_dedupe_collapses_video_lyric_and_audio_variants() {
        let songs = vec![
            song("v1", "Radhimaa (Official Video)", "Sai Abhyankkar", 240),
            song("v2", "Radhimaa (Lyric Video) [4K]", "Sai Abhyankkar", 240),
            song("v3", "Radhimaa - Audio", "Sai Abhyankkar", 240),
            song("v4", "Pavazha Malli", "Sai Abhyankkar", 220),
        ];
        let (clean, junk, deduped) = filter_and_dedupe_autoplay(songs);
        assert_eq!(junk, 0);
        assert_eq!(deduped, 2);
        let ids: Vec<&str> = clean.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["v1", "v4"]);
    }
}
