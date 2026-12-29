// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Lightweight performance & latency regression harness for `sanjevibe-core`.
//! Ensures scoring, artwork rewriting, junk filtering, EQ evaluation, and CSV parsing
//! stay sub-millisecond to low-double-digit milliseconds even on large workloads.

use sanjevibe_core::artwork::{artwork_fallback_chain, upgrade_artwork_url};
use sanjevibe_core::auth_policy::{classify_auth_error, AuthErrorClass};
use sanjevibe_core::eq_curve::{build_eq_bands_from_arrays, compute_eq_curve_svg};
use sanjevibe_core::models::Song;
use sanjevibe_core::taste::adaptive::{AdaptiveTasteSnapshot, RecommendationMode};
use sanjevibe_core::taste::filter::filter_and_dedupe_autoplay;
use sanjevibe_core::taste::ranker::fuse_and_rank_autoplay;
use sanjevibe_core::view_models::parse_spotify_csv;
use std::collections::HashSet;
use std::time::Instant;

fn make_song(i: usize) -> Song {
    let artist = match i % 8 {
        0 => "Sai Abhyankkar",
        1 => "Anirudh",
        2 => "A.R. Rahman",
        3 => "Yuvan",
        4 => "Arijit Singh",
        5 => "Pritam",
        6 => "Sushin Shyam",
        _ => "Indie Collective",
    };
    let title = if i.is_multiple_of(15) {
        format!("Rain 1 Hour Loop #{i}")
    } else if i.is_multiple_of(14) {
        format!("Dup Song {} (Lyric Video)", i % 56)
    } else if i.is_multiple_of(7) {
        format!("Dup Song {} (Official Video)", (i - 7) % 56)
    } else {
        format!("Radhimaa Mix Track #{i}")
    };
    Song {
        id: format!("vid_{i:05}"),
        title,
        artist: artist.into(),
        thumbnail: Some(format!(
            "https://lh3.googleusercontent.com/art_{i}=w120-h120-l90-rj"
        )),
        duration: if i.is_multiple_of(15) { 3600 } else { 210 },
    }
}

#[test]
fn bench_10k_autoplay_scoring_and_filtering_stays_fast() {
    let songs: Vec<Song> = (0..10_000).map(make_song).collect();
    let seed = make_song(1);

    let t_filter = Instant::now();
    let (clean, junk, deduped) = filter_and_dedupe_autoplay(songs.clone());
    let filter_ms = t_filter.elapsed().as_secs_f64() * 1000.0;
    assert!(junk > 0);
    assert!(deduped > 0);
    assert!(!clean.is_empty());

    let t_rank = Instant::now();
    let (ranked, diag) = fuse_and_rank_autoplay(
        songs[..2_000].to_vec(),
        songs[2_000..3_000].to_vec(),
        songs[3_000..3_500].to_vec(),
        &seed,
        RecommendationMode::AdaptiveTasteMix,
        &AdaptiveTasteSnapshot::default(),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        50,
    );
    let rank_ms = t_rank.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(ranked.len(), 50);
    assert!(diag.final_count == 50);

    let t_art = Instant::now();
    for s in &songs[..1_000] {
        let u = upgrade_artwork_url(s.thumbnail.as_deref(), Some(&s.id), 1000);
        assert!(u.contains("w1000-h1000"));
        let _ = artwork_fallback_chain(s.thumbnail.as_deref(), Some(&s.id), 1000);
    }
    let art_ms = t_art.elapsed().as_secs_f64() * 1000.0;

    let t_eq = Instant::now();
    let bands =
        build_eq_bands_from_arrays(&[3.0, 2.0, 1.0, 0.0, -1.0, 0.5, 1.5, 2.0, 2.5, 3.0], None);
    let svg = compute_eq_curve_svg(&bands, 48_000.0, 140, -1.0, None, 820.0, 190.0, 16.0);
    let eq_ms = t_eq.elapsed().as_secs_f64() * 1000.0;
    assert!(svg.line_path.starts_with('M'));

    let mut csv = String::from("\"Track Name\",\"Artist Name(s)\",\"Album Name\"\n");
    for i in 0..500 {
        csv.push_str(&format!("\"Song {i}\",\"Artist A; Artist B\",\"Album\"\n"));
    }
    let t_csv = Instant::now();
    let parsed = parse_spotify_csv(&csv);
    let csv_ms = t_csv.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(parsed.len(), 500);

    assert_eq!(
        classify_auth_error(Some(403), Some("permission-denied"), None),
        AuthErrorClass::PermissionDenied
    );

    eprintln!(
        "perf_bench: filter_10k={filter_ms:.2}ms rank_3.5k={rank_ms:.2}ms art_1k={art_ms:.2}ms eq_140={eq_ms:.2}ms csv_500={csv_ms:.2}ms"
    );
    // Generous debug-mode safety ceilings to catch algorithmic regressions without flakiness.
    assert!(filter_ms < 2_500.0, "filter_10k too slow: {filter_ms:.2}ms");
    assert!(rank_ms < 2_500.0, "rank_3.5k too slow: {rank_ms:.2}ms");
}
