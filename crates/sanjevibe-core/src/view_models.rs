// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Pure shared domain logic, formatters, CSV/release parsers, and library view-models.
//!
//! Consolidates non-DOM logic out of TypeScript so business rules stay in one tested Rust crate.

use crate::models::{PlaylistRecord, TrackRecord};
use crate::taste::ranker::AutoPlayDiagnostics;
use crate::taste::TastePreferences;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryFilter {
    #[default]
    All,
    Liked,
    Playlists,
    Downloads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibrarySort {
    #[default]
    Recent,
    Az,
    Artist,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvImportEntry {
    pub title: String,
    pub artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseSummary {
    pub tag: String,
    pub name: String,
    pub published_at: String,
    pub url: String,
    pub highlights: Vec<String>,
    pub asset_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySummary {
    pub total_tracks: usize,
    pub liked_count: usize,
    pub downloaded_count: usize,
    pub playlist_count: usize,
    pub total_listened_label: String,
}

/// Non-mutating queue reorder (`from_index` -> `to_index`).
pub fn reorder_queue_items<T: Clone>(items: &[T], from_index: usize, to_index: usize) -> Vec<T> {
    if from_index >= items.len() || to_index >= items.len() || from_index == to_index {
        return items.to_vec();
    }
    let mut next = items.to_vec();
    let moved = next.remove(from_index);
    next.insert(to_index, moved);
    next
}

/// Filters and sorts library tracks cleanly by query, filter pill, download set, and sort order.
pub fn filter_and_sort_library_tracks(
    tracks: &[TrackRecord],
    query: &str,
    filter: LibraryFilter,
    sort: LibrarySort,
    downloaded_ids: Option<&HashSet<String>>,
) -> Vec<TrackRecord> {
    let q = query.trim().to_lowercase();
    let mut filtered: Vec<TrackRecord> = tracks
        .iter()
        .filter(|t| {
            if filter == LibraryFilter::Liked && !t.liked {
                return false;
            }
            if filter == LibraryFilter::Downloads {
                let is_dl = downloaded_ids.map_or(t.downloaded, |set| set.contains(&t.song.id));
                if !is_dl {
                    return false;
                }
            }
            if q.is_empty() {
                return true;
            }
            t.song.title.to_lowercase().contains(&q) || t.song.artist.to_lowercase().contains(&q)
        })
        .cloned()
        .collect();

    match sort {
        LibrarySort::Az => filtered.sort_by(|a, b| {
            a.song
                .title
                .to_lowercase()
                .cmp(&b.song.title.to_lowercase())
        }),
        LibrarySort::Artist => filtered.sort_by(|a, b| {
            a.song
                .artist
                .to_lowercase()
                .cmp(&b.song.artist.to_lowercase())
                .then_with(|| {
                    a.song
                        .title
                        .to_lowercase()
                        .cmp(&b.song.title.to_lowercase())
                })
        }),
        LibrarySort::Recent => filtered.sort_by(|a, b| {
            let ta = parse_iso_millis(a.last_played.as_deref());
            let tb = parse_iso_millis(b.last_played.as_deref());
            tb.cmp(&ta)
        }),
    }
    filtered
}

/// Filters and sorts playlists by search query and sort order.
pub fn filter_and_sort_playlists(
    playlists: &[PlaylistRecord],
    query: &str,
    sort: LibrarySort,
) -> Vec<PlaylistRecord> {
    let q = query.trim().to_lowercase();
    let mut filtered: Vec<PlaylistRecord> = playlists
        .iter()
        .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q))
        .cloned()
        .collect();

    match sort {
        LibrarySort::Az | LibrarySort::Artist => {
            filtered.sort_by_key(|a| a.name.to_lowercase());
        }
        LibrarySort::Recent => {
            filtered.sort_by(|a, b| {
                let ta = parse_iso_millis(Some(&a.created_at)).max(a.id);
                let tb = parse_iso_millis(Some(&b.created_at)).max(b.id);
                tb.cmp(&ta)
            });
        }
    }
    filtered
}

fn parse_iso_millis(raw: Option<&str>) -> i64 {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

fn split_csv_row(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                let _ = chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == ',' && !in_quotes {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

const MAX_CSV_BYTES: usize = 5 * 1024 * 1024;
const MAX_CSV_ROWS: usize = 5_000;

/// Parses Spotify / Exportify / Apple Music / generic CSV playlists into deduplicated entries.
pub fn parse_spotify_csv(csv_text: &str) -> Vec<CsvImportEntry> {
    if csv_text.len() > MAX_CSV_BYTES {
        return Vec::new();
    }
    let cleaned = csv_text.trim_start_matches('\u{feff}').trim();
    if cleaned.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = cleaned.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() < 2 {
        return Vec::new();
    }
    let headers: Vec<String> = split_csv_row(lines[0])
        .into_iter()
        .map(|h| h.to_lowercase())
        .collect();
    let title_idx = headers.iter().position(|h| {
        matches!(
            h.as_str(),
            "track name" | "title" | "song" | "name" | "track"
        )
    });
    let artist_idx = headers.iter().position(|h| {
        matches!(
            h.as_str(),
            "artist name(s)" | "artist names" | "artist name" | "artist" | "artists"
        )
    });
    let album_idx = headers
        .iter()
        .position(|h| matches!(h.as_str(), "album name" | "album"));

    let (Some(title_idx), Some(artist_idx)) = (title_idx, artist_idx) else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for line in lines[1..].iter().take(MAX_CSV_ROWS) {
        let cols = split_csv_row(line);
        let title = cols.get(title_idx).map(|s| s.trim()).unwrap_or("");
        let raw_artist = cols.get(artist_idx).map(|s| s.trim()).unwrap_or("");
        let artist = raw_artist
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        let album = album_idx
            .and_then(|i| cols.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        let key = format!("{}::{}", title.to_lowercase(), artist.to_lowercase());
        if !seen.insert(key) {
            continue;
        }
        entries.push(CsvImportEntry {
            title: title.to_string(),
            artist,
            album,
        });
    }
    entries
}

/// Parses GitHub Releases API JSON into concise non-draft `ReleaseSummary` rows.
pub fn parse_github_releases(raw: &serde_json::Value) -> Vec<ReleaseSummary> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(rec) = item.as_object() else {
            continue;
        };
        if rec.get("draft").and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        let tag = rec
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let url = rec
            .get("html_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() || !url.starts_with("https://github.com/") {
            continue;
        }
        let name = rec
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&tag)
            .to_string();
        let published_at = rec
            .get("published_at")
            .and_then(|v| v.as_str())
            .map(|s| s.chars().take(10).collect::<String>())
            .unwrap_or_default();
        let body = rec.get("body").and_then(|v| v.as_str()).unwrap_or("");
        let asset_count = rec
            .get("assets")
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len);
        let highlights = body
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("- ") || l.starts_with("* "))
            .map(|l| l[2..].replace("**", "").trim().to_string())
            .filter(|s| !s.is_empty())
            .take(4)
            .collect();
        out.push(ReleaseSummary {
            tag,
            name,
            published_at,
            url,
            highlights,
            asset_count,
        });
    }
    out
}

/// Bidirectional timestamp-aware merge of local and remote `TastePreferences`.
pub fn merge_taste_preferences(
    local: &TastePreferences,
    remote: Option<&TastePreferences>,
    local_updated_at: Option<&str>,
    remote_updated_at: Option<&str>,
) -> TastePreferences {
    let Some(remote) = remote else {
        return local.clone();
    };
    let local_ms = parse_iso_millis(local_updated_at);
    let remote_ms = parse_iso_millis(remote_updated_at);
    let local_valid = local_ms > 0;
    let remote_valid = remote_ms > 0;
    let prefer_remote = remote_valid && (!local_valid || remote_ms > local_ms);
    let winner = if prefer_remote { remote } else { local };

    let mut seen = HashSet::new();
    let mut merged_languages = Vec::new();
    let source_iter: Box<dyn Iterator<Item = &String>> =
        if local_valid && remote_valid && local_ms != remote_ms {
            Box::new(winner.preferred_languages.iter())
        } else {
            Box::new(
                local
                    .preferred_languages
                    .iter()
                    .chain(remote.preferred_languages.iter()),
            )
        };
    for raw in source_iter {
        let clean = raw.trim().to_lowercase();
        if !clean.is_empty() && seen.insert(clean.clone()) {
            merged_languages.push(clean);
        }
    }

    TastePreferences {
        preferred_languages: merged_languages,
        era_preference: winner.era_preference,
        lock_autoplay_language: winner.lock_autoplay_language,
        auto_follow_session_language: winner.auto_follow_session_language,
        home_recommendation_mode: winner.home_recommendation_mode,
        radio_recommendation_mode: winner.radio_recommendation_mode,
        exploration_ratio: if winner.exploration_ratio.is_finite() {
            winner.exploration_ratio.clamp(0.0, 0.5)
        } else {
            0.20
        },
    }
}

/// Formats playback seconds as `m:ss` (never negative or NaN).
pub fn format_time_mmss(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_string();
    }
    let whole = seconds.floor() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Formats byte sizes concisely (`0 B`, `420 KB`, `12.4 MB`, `1.20 GB`).
pub fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 {
        return format!("{kb:.0} KB");
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{mb:.1} MB");
    }
    format!("{:.2} GB", mb / 1024.0)
}

/// Formats a human-readable summary label for total listening seconds.
pub fn format_duration_label(total_seconds: f64) -> String {
    if !total_seconds.is_finite() || total_seconds <= 0.0 {
        return "0m".to_string();
    }
    let total_mins = (total_seconds / 60.0).floor() as u64;
    if total_mins < 60 {
        format!("{total_mins}m")
    } else {
        format!("{}h {}m", total_mins / 60, total_mins % 60)
    }
}

/// Formats a concise diagnostic summary string for Settings/Diagnostics panels.
pub fn format_autoplay_diagnostics_line(diag: &AutoPlayDiagnostics) -> String {
    format!(
        "{} tracks · {}% lang · {} junk · {} deduped (R:{} Rel:{} T:{})",
        diag.final_count,
        diag.language_coherence_pct,
        diag.junk_filtered,
        diag.deduped,
        diag.radio_count,
        diag.related_count,
        diag.transition_count
    )
}

/// Builds a compact library overview view-model in Rust.
pub fn build_library_summary(
    tracks: &[TrackRecord],
    playlists: &[PlaylistRecord],
) -> LibrarySummary {
    let liked_count = tracks.iter().filter(|t| t.liked).count();
    let downloaded_count = tracks.iter().filter(|t| t.downloaded).count();
    let listened_secs: f64 = tracks.iter().map(|t| t.listened_seconds.max(0.0)).sum();
    LibrarySummary {
        total_tracks: tracks.len(),
        liked_count,
        downloaded_count,
        playlist_count: playlists.len(),
        total_listened_label: format_duration_label(listened_secs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Song;
    use crate::taste::EraPreference;

    fn sample_track(
        id: &str,
        title: &str,
        artist: &str,
        liked: bool,
        dl: bool,
        ts: &str,
    ) -> TrackRecord {
        TrackRecord {
            song: Song {
                id: id.into(),
                title: title.into(),
                artist: artist.into(),
                thumbnail: None,
                duration: 200,
            },
            liked,
            liked_at: None,
            play_count: 1,
            skip_count: 0,
            last_played: Some(ts.into()),
            disliked: false,
            listened_seconds: 180.0,
            downloaded: dl,
            local_path: None,
        }
    }

    #[test]
    fn reorder_library_filter_and_sort_match_specs() {
        assert_eq!(
            reorder_queue_items(&["a", "b", "c", "d"], 0, 2),
            vec!["b", "c", "a", "d"]
        );
        let tracks = vec![
            sample_track("1", "Zebra", "Bala", true, false, "2026-12-20T00:00:00Z"),
            sample_track("2", "Alpha", "Anirudh", false, true, "2026-12-22T00:00:00Z"),
            sample_track(
                "3",
                "Mango",
                "AR Rahman",
                true,
                true,
                "2026-12-21T00:00:00Z",
            ),
        ];
        let az: Vec<_> =
            filter_and_sort_library_tracks(&tracks, "", LibraryFilter::All, LibrarySort::Az, None)
                .into_iter()
                .map(|t| t.song.id)
                .collect();
        assert_eq!(az, vec!["2", "3", "1"]);
        let liked: Vec<_> = filter_and_sort_library_tracks(
            &tracks,
            "",
            LibraryFilter::Liked,
            LibrarySort::Recent,
            None,
        )
        .into_iter()
        .map(|t| t.song.id)
        .collect();
        assert_eq!(liked, vec!["3", "1"]);
        let dl: Vec<_> = filter_and_sort_library_tracks(
            &tracks,
            "anirudh",
            LibraryFilter::Downloads,
            LibrarySort::Recent,
            None,
        )
        .into_iter()
        .map(|t| t.song.id)
        .collect();
        assert_eq!(dl, vec!["2"]);
    }

    #[test]
    fn parse_csv_and_releases_dedupe_and_skip_drafts() {
        let csv = "\u{feff}\"Track Name\",\"Artist Name(s)\",\"Album Name\"\n\"Katchi Sera\",\"Sai Abhyankkar\",\"Katchi Sera\"\n\"Oorum Blood\",\"Sai Abhyankkar; Paal Dabba\",\"Dude\"\n\"Katchi Sera\",\"Sai Abhyankkar\",\"Katchi Sera\"\n";
        let rows = parse_spotify_csv(csv);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].artist, "Sai Abhyankkar, Paal Dabba");

        let rel_json = serde_json::json!([
            {"draft": true, "tag_name": "v9.9.9", "html_url": "https://github.com/org/repo/releases/tag/v9.9.9", "body": "- Hidden"},
            {"draft": false, "tag_name": "v1.6.9", "html_url": "https://evil.example/phish", "body": "- Blocked"},
            {"draft": false, "tag_name": "v1.7.0", "name": "SanjeVibe v1.7.0", "published_at": "2026-12-25T10:00:00Z", "html_url": "https://github.com/org/repo/releases/tag/v1.7.0", "body": "- **Instant Play**\n- **Smart AutoPlay**", "assets": [{}, {}]}
        ]);
        let rels = parse_github_releases(&rel_json);
        assert_eq!(rels.len(), 1);
        assert_eq!(rels[0].tag, "v1.7.0");
        assert_eq!(rels[0].asset_count, 2);
        assert_eq!(rels[0].highlights, vec!["Instant Play", "Smart AutoPlay"]);
    }

    #[test]
    fn taste_preference_merge_respects_newer_timestamps_and_unions_without_ts() {
        let local = TastePreferences {
            preferred_languages: vec!["tamil".into()],
            era_preference: EraPreference::Modern,
            lock_autoplay_language: true,
            ..Default::default()
        };
        let remote = TastePreferences {
            preferred_languages: vec!["english".into(), "tamil".into()],
            era_preference: EraPreference::Classic,
            lock_autoplay_language: false,
            ..Default::default()
        };
        let local_wins = merge_taste_preferences(
            &local,
            Some(&remote),
            Some("2026-12-22T12:00:00Z"),
            Some("2026-12-22T10:00:00Z"),
        );
        assert_eq!(local_wins.preferred_languages, vec!["tamil"]);
        assert_eq!(local_wins.era_preference, EraPreference::Modern);

        let unioned = merge_taste_preferences(&local, Some(&remote), None, None);
        assert_eq!(unioned.preferred_languages, vec!["tamil", "english"]);
    }

    #[test]
    fn formatters_and_library_summary_work() {
        assert_eq!(format_time_mmss(125.9), "2:05");
        assert_eq!(format_time_mmss(-3.0), "0:00");
        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(1536), "2 KB");
        assert_eq!(format_bytes_human(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_duration_label(3900.0), "1h 5m");
    }
}
