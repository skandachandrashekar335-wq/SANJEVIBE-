// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Search query normalization, recent-search ring history, and filter chip helpers.

use crate::models::SearchFilter;

pub const MAX_RECENT_SEARCHES: usize = 8;

/// Collapses extra whitespace and trims leading/trailing spaces for cache-friendly lookups.
pub fn normalize_search_query(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Inserts a normalized query at the front of `history` without case-insensitive duplicates,
/// capping length strictly at `MAX_RECENT_SEARCHES`.
pub fn push_recent_search(history: &[String], query: &str) -> Vec<String> {
    let clean = normalize_search_query(query);
    if clean.is_empty() {
        return history.to_vec();
    }
    let clean_l = clean.to_lowercase();
    let mut out = Vec::with_capacity(MAX_RECENT_SEARCHES);
    out.push(clean);
    for item in history {
        if out.len() >= MAX_RECENT_SEARCHES {
            break;
        }
        let norm = normalize_search_query(item);
        if !norm.is_empty() && norm.to_lowercase() != clean_l {
            out.push(norm);
        }
    }
    out
}

/// Removes a query (case-insensitively) from `history`.
pub fn remove_recent_search(history: &[String], query: &str) -> Vec<String> {
    let target = normalize_search_query(query).to_lowercase();
    history
        .iter()
        .filter(|h| normalize_search_query(h).to_lowercase() != target)
        .cloned()
        .collect()
}

/// Maps a YouTube Music search chip label cleanly to a canonical `SearchFilter`.
pub fn classify_search_chip_filter(label: &str) -> SearchFilter {
    match label.trim().to_lowercase().as_str() {
        "songs" | "song" => SearchFilter::Songs,
        "albums" | "album" => SearchFilter::Albums,
        "artists" | "artist" => SearchFilter::Artists,
        "videos" | "video" => SearchFilter::Videos,
        "playlists" | "playlist" | "community playlists" | "featured playlists" => {
            SearchFilter::Playlists
        }
        _ => SearchFilter::All,
    }
}

/// Filters mood/genre chips case-insensitively, keeping original order.
pub fn filter_quick_moods(moods: &[&str], query: &str) -> Vec<String> {
    let q = normalize_search_query(query).to_lowercase();
    moods
        .iter()
        .filter(|m| q.is_empty() || m.to_lowercase().contains(&q))
        .map(|m| (*m).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_search_history_dedupes_and_caps_at_eight() {
        let mut hist = Vec::new();
        for i in 0..10 {
            hist = push_recent_search(&hist, &format!("  Song   {i}  "));
        }
        assert_eq!(hist.len(), MAX_RECENT_SEARCHES);
        assert_eq!(hist[0], "Song 9");
        assert_eq!(hist[MAX_RECENT_SEARCHES - 1], "Song 2");

        // Re-adding an older item case-insensitively promotes it without duplicating
        hist = push_recent_search(&hist, "song 3");
        assert_eq!(hist.len(), MAX_RECENT_SEARCHES);
        assert_eq!(hist[0], "song 3");
        assert_eq!(
            hist.iter().filter(|s| s.to_lowercase() == "song 3").count(),
            1
        );

        let removed = remove_recent_search(&hist, "SONG 3");
        assert_eq!(removed.len(), MAX_RECENT_SEARCHES - 1);
    }

    #[test]
    fn chip_classification_and_mood_filtering_work() {
        assert_eq!(classify_search_chip_filter("Songs"), SearchFilter::Songs);
        assert_eq!(
            classify_search_chip_filter("Community playlists"),
            SearchFilter::Playlists
        );
        assert_eq!(classify_search_chip_filter("Unknown"), SearchFilter::All);

        let moods = ["Chill Indie", "Tamil Hits", "Late Night Lo-Fi"];
        assert_eq!(filter_quick_moods(&moods, "tamil"), vec!["Tamil Hits"]);
        assert_eq!(filter_quick_moods(&moods, "").len(), moods.len());
    }
}
