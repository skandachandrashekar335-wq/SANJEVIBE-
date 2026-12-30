// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Content quality junk filter, movie/album tag extraction, and artist-aware canonical
//! deduplication calibrated from live `www.youtube.com` Mix observations (`docs/youtube-algorithm-study.md`).

use crate::models::Song;
use crate::taste::{has_word_phrase, split_artists};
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
    "1hr",
    "hour loop",
    "extended loop",
    "1 hour loop",
    "reaction video",
    "first time reaction",
    "music reaction",
    "reacts to",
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
    "sped-up",
    "slowed + reverb",
    "slowed and reverb",
    "slowed & reverb",
    "slowed reverb",
    "slowed+reverb",
    "8d audio",
    "nightcore",
    "chipmunk version",
    "bass boosted loop",
    "how to play",
    "how to sing",
    "how to make",
    "how to learn",
    "guitar tutorial",
    "piano tutorial",
    "guitar lesson",
    "piano lesson",
    "status video",
    "whatsapp status",
    "ringtone",
    "caller tune",
    "jukebox",
    "nonstop jukebox",
    "tutorial",
    "audiobook",
    "full movie",
    "stand up comedy",
    "stand-up comedy",
    "asmr",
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
    is_autoplay_junk_with_prefs(song, false)
}

/// Contextual junk filter allowing legitimate interludes (35..60s) and extended compositions
/// (12..40m) when `allow_extended` is true while still rejecting spam, teasers, and compilations.
pub fn is_autoplay_junk_with_prefs(song: &Song, allow_extended: bool) -> bool {
    let (min_secs, max_secs) = if allow_extended {
        (35, 40 * 60)
    } else {
        (MIN_AUTOPLAY_SECS, MAX_AUTOPLAY_SECS)
    };
    if song.duration > 0 && (song.duration < min_secs || song.duration > max_secs) {
        return true;
    }
    let hay = format!("{} {}", song.title, song.artist).to_lowercase();
    if JUNK_PHRASES.iter().any(|p| has_word_phrase(&hay, p)) {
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
            || tokens.contains("interview")
            || tokens.contains("tutorial")
            || tokens.contains("audiobook")
            || tokens.contains("jukebox")
            || tokens.contains("ringtone")
            || tokens.contains("ringtones")
            || (tokens.contains("shorts") && tokens.contains("yt"))
    )
}

/// Detects alternate remix/mashup uploads when the user hasn't shown remix affinity.
pub fn is_unwanted_remix(song: &Song, prefers_remixes_or_live: bool) -> bool {
    if prefers_remixes_or_live {
        return false;
    }
    let lower = song.title.to_lowercase();
    const REMIX_TAGS: &[&str] = &[
        "dj remix",
        "dj mix",
        "dj set",
        "nonstop dj",
        "mashup",
        "club mix",
        "bootleg",
        "bass boosted",
        "reverb remix",
        "trap remix",
        "edm remix",
        "drill remix",
        "phonk",
        "tiktok remix",
        "reels remix",
        "lofi flip",
    ];
    REMIX_TAGS.iter().any(|t| has_word_phrase(&lower, t))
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
    let primary_artist = primary_artist
        .strip_suffix(" - topic")
        .unwrap_or(&primary_artist)
        .trim();
    let artist_norm = normalize_tag(primary_artist);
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
                    "official",
                    "video",
                    "audio",
                    "lyric",
                    "lyrics",
                    "4k",
                    "hd",
                    "from ",
                    "feat",
                    "ft.",
                    "full song",
                    "music video",
                    "remaster",
                    "visualizer",
                    "with lyrics",
                    "lyrical",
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
        " feat.",
        " feat ",
        " ft.",
        " ft ",
        " - audio",
        " - official",
        " - video",
        " - lyric",
        " - lyrical",
        " - music video",
        " - full song",
        " full audio",
        " lyric video",
        " video with lyrics",
        " lyrical",
        " visualizer",
        " music video",
        " full video",
        " | ",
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
        assert!(is_autoplay_junk(&song(
            "1",
            "Rain 1 Hour Loop",
            "Sleep",
            3600
        )));
        assert!(is_autoplay_junk(&song(
            "2",
            "Track Reaction Video",
            "Youtuber",
            420
        )));
        assert!(is_autoplay_junk(&song("3", "Song (Sped Up)", "Remix", 140)));
        assert!(is_autoplay_junk(&song(
            "4",
            "Song (Slowed + Reverb)",
            "Edit",
            220
        )));
        assert!(is_autoplay_junk(&song(
            "5",
            "8D Audio Experience",
            "Mix",
            210
        )));
        assert!(is_autoplay_junk(&song("6", "Hit Karaoke", "Sing", 200)));
        assert!(is_autoplay_junk(&song("7", "Tiny Clip", "Artist", 35)));
        assert!(is_autoplay_junk(&song("8", "Nightcore Remix", "NC", 160)));
        assert!(is_autoplay_junk(&song(
            "9",
            "Actor Full Interview",
            "Channel",
            500
        )));

        // Official single formats observed in real YouTube Mix panels MUST PASS!
        assert!(!is_autoplay_junk(&song(
            "ok1",
            "Track Alpha (Visualizer) | Film One",
            "Label A",
            178
        )));
        assert!(!is_autoplay_junk(&song(
            "ok2",
            "Track Beta Lyric Video | Film One",
            "Label A",
            151
        )));
        assert!(!is_autoplay_junk(&song(
            "ok3",
            "Track Gamma - Video with Lyrics | Film Two",
            "Label B",
            161
        )));
        assert!(!is_autoplay_junk(&song(
            "ok4",
            "Track Delta (From \"Movie Three\")",
            "Artist C",
            177
        )));
        assert!(!is_autoplay_junk(&song(
            "ok5",
            "Slowed Down",
            "The Lumineers",
            215
        )));
        assert!(!is_autoplay_junk(&song(
            "ok6",
            "Loop of Love",
            "Indie Band",
            198
        )));
    }

    #[test]
    fn artist_aware_dedupe_collapses_same_artist_variants_but_keeps_distinct_same_title_songs() {
        let songs = vec![
            song("v1", "Radhimaa (Official Video)", "Sai Abhyankkar", 240),
            song("v2", "Radhimaa (Lyric Video) [4K]", "Sai Abhyankkar", 240),
            song("v3", "Radhimaa - Audio", "Sai Abhyankkar", 240),
            // Two genuinely different songs titled "Aeroplane" from different artists/labels!
            song(
                "a1",
                "Aeroplane Lyric Video | SCENE | Suriya",
                "Sony Music South",
                151,
            ),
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
        assert_eq!(
            extract_movie_or_album_tag("Aeroplane (From \"Think Indie\")"),
            None
        );
    }

    #[test]
    fn word_boundary_junk_remix_and_topic_canonical_dedupe() {
        // Legitimate songs that previously false-positived must PASS
        assert!(!is_autoplay_junk(&song(
            "ok_h1",
            "How to Save a Life",
            "The Fray",
            262
        )));
        assert!(!is_autoplay_junk(&song(
            "ok_h2",
            "How to Disappear Completely",
            "Radiohead",
            356
        )));
        assert!(!is_autoplay_junk(&song(
            "ok_cr",
            "Chain Reaction",
            "Diana Ross",
            227
        )));

        // Spam / status / jukebox / tutorial / sped-up / slowed+reverb must BLOCK
        assert!(is_autoplay_junk(&song(
            "j_st",
            "Love Status Video",
            "Channel",
            120
        )));
        assert!(is_autoplay_junk(&song(
            "j_wa",
            "Sad WhatsApp Status",
            "Channel",
            90
        )));
        assert!(is_autoplay_junk(&song(
            "j_rt",
            "Best Ringtone 2026",
            "Tone",
            120
        )));
        assert!(is_autoplay_junk(&song(
            "j_ct",
            "Caller Tune Melody",
            "Tone",
            120
        )));
        assert!(is_autoplay_junk(&song(
            "j_jb",
            "Nonstop Jukebox Hits",
            "Label",
            600
        )));
        assert!(is_autoplay_junk(&song(
            "j_sp",
            "Track (Sped-Up)",
            "Edit",
            150
        )));
        assert!(is_autoplay_junk(&song(
            "j_sr",
            "Track Slowed+Reverb",
            "Edit",
            220
        )));
        assert!(is_autoplay_junk(&song(
            "j_gt",
            "Guitar Tutorial Song",
            "Teacher",
            300
        )));
        assert!(is_autoplay_junk(&song(
            "j_hp",
            "How to Play Track",
            "Teacher",
            300
        )));
        assert!(is_autoplay_junk(&song(
            "j_re",
            "Vocal Coach Reacts to Song",
            "Coach",
            300
        )));

        // Unwanted remix tags vs official unplugged
        assert!(is_unwanted_remix(
            &song("r1", "Song DJ Remix", "DJ", 200),
            false
        ));
        assert!(is_unwanted_remix(
            &song("r2", "Track (DJ Set)", "DJ", 200),
            false
        ));
        assert!(is_unwanted_remix(
            &song("r3", "Track Phonk Edit", "Producer", 180),
            false
        ));
        assert!(is_unwanted_remix(
            &song("r4", "Track (Lofi Flip)", "Producer", 180),
            false
        ));
        assert!(!is_unwanted_remix(
            &song("r_ok", "Track (Official Unplugged)", "Artist", 210),
            false
        ));
        assert!(!is_unwanted_remix(
            &song("r_ac", "Track (Acoustic Version)", "Artist", 210),
            false
        ));
        assert!(!is_unwanted_remix(
            &song("r_pref", "Song DJ Remix", "DJ", 200),
            true
        ));

        // Canonical dedupe collapses "Anirudh - Topic" vs "Anirudh" and new title noise suffixes
        let k1 = canonical_track_key(&song("c1", "Hukum - Lyrical", "Anirudh - Topic", 200));
        let k2 = canonical_track_key(&song("c2", "Hukum - Music Video", "Anirudh", 200));
        let k3 = canonical_track_key(&song("c3", "Hukum - Full Song", "Anirudh", 200));
        let k4 = canonical_track_key(&song("c4", "Hukum Full Audio", "Anirudh - Topic", 200));
        assert_eq!(k1, k2);
        assert_eq!(k2, k3);
        assert_eq!(k3, k4);
    }
}
