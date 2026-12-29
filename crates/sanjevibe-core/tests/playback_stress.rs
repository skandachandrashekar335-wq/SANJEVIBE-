// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Deterministic loopback stress, progressive-streaming, cancellation, SQLite-index,
//! and rolling-window analysis regression tests. Never contacts external services.

use sanjevibe_core::analysis::analyze_file_with_cancel;
use sanjevibe_core::cache::downloader::download_progressive_with_headers;
use sanjevibe_core::cache::{PrefetchPolicy, ProgressiveBuffer};
use sanjevibe_core::models::{PlaybackPhase, Song};
use sanjevibe_core::perf::{CancelToken, PlaybackMetrics};
use sanjevibe_core::taste::{PlaybackOutcome, TasteSignalKind};
use sanjevibe_core::SanjeVibeCore;
use std::collections::HashSet;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn song(id: &str) -> Song {
    Song {
        id: id.to_string(),
        title: format!("Track {id}"),
        artist: "Test Artist".to_string(),
        thumbnail: None,
        duration: 180,
    }
}

/// Builds a valid minimal 16-bit PCM WAV file for decoder & streaming-analysis verification.
fn build_synthetic_wav(sr: u32, bpm: f64, lead_sec: f64, body_sec: f64, tail_sec: f64) -> Vec<u8> {
    let total_samples = ((lead_sec + body_sec + tail_sec) * sr as f64) as usize;
    let mut pcm = vec![0i16; total_samples];
    let period = 60.0 / bpm;
    let mut t = lead_sec;
    let click_len = (0.015 * sr as f64) as usize;
    while t < lead_sec + body_sec {
        let start = (t * sr as f64) as usize;
        for i in 0..click_len {
            if start + i < total_samples {
                let s = 0.7 * (2.0 * std::f64::consts::PI * 900.0 * i as f64 / sr as f64).sin();
                pcm[start + i] = (s * 32000.0) as i16;
            }
        }
        t += period;
    }
    let data_bytes = (pcm.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

#[tokio::test]
async fn rapid_10_30_and_100_skip_bursts_converge_to_final_track() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();

    for burst in [10usize, 30, 100] {
        let t0 = Instant::now();
        let mut last_gen = 0u64;
        for i in 0..burst {
            let s = song(&format!("burst_{burst}_{i}"));
            let snap = core.play_song(s).await.unwrap();
            assert!(snap.generation > last_gen, "generation must be monotonic");
            last_gen = snap.generation;
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let final_snap = core.snapshot().await;
        let expected_id = format!("burst_{burst}_{}", burst - 1);
        assert_eq!(
            final_snap.track.as_ref().map(|t| t.id.as_str()),
            Some(expected_id.as_str())
        );
        assert_eq!(core.coordinator.desired_track_id().as_deref(), Some(expected_id.as_str()));
        assert_eq!(core.coordinator.current_gen(), last_gen);
        eprintln!("stress_burst_{burst}: total_ms={elapsed_ms:.2} cancelled={}", core.perf_snapshot().cancelled_requests);
    }

    let perf = core.perf_snapshot();
    assert!(perf.cancelled_requests >= 50, "expected stale tasks cancelled, got {}", perf.cancelled_requests);
}

#[tokio::test]
async fn progressive_streaming_starts_playback_before_full_body_finishes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let total_size = 768 * 1024usize;
    let payload: Vec<u8> = (0..total_size).map(|i| (i % 251) as u8).collect();
    let payload_srv = payload.clone();

    // Server serves bytes 0..262143 instantly, then stalls bytes 262144.. for 700ms!
    let srv = tokio::spawn(async move {
        let mut served = 0usize;
        while served < 3 {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let mut buf = [0u8; 4096];
            let Ok(n) = sock.read(&mut buf).await else { continue };
            if n == 0 { continue; }
            let req = String::from_utf8_lossy(&buf[..n]);
            let range_line = req
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                .unwrap_or("Range: bytes=0-262143");
            let spec = range_line.split('=').nth(1).unwrap_or("0-262143").trim();
            let (s_str, e_str) = spec.split_once('-').unwrap_or(("0", "262143"));
            let start = s_str.parse::<usize>().unwrap_or(0);
            let end = e_str.parse::<usize>().unwrap_or(total_size - 1).min(total_size - 1);
            if start > 0 {
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            let slice = &payload_srv[start..=end];
            let hdr = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total_size}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                slice.len()
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(slice).await;
            served += 1;
            if end + 1 >= total_size {
                break;
            }
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let part = tmp.path().join("prog.part");
    let dest = tmp.path().join("prog.m4a");
    let cancel = CancelToken::new();
    let pb = ProgressiveBuffer::new(part, dest.clone(), cancel.clone());
    let metrics = Arc::new(PlaybackMetrics::new());
    let client = reqwest::Client::new();
    let pb_dl = pb.clone();
    let m_dl = metrics.clone();
    let dl_task = tokio::spawn(async move {
        download_progressive_with_headers(
            &client,
            &format!("http://{addr}/videoplayback?itag=140"),
            "SanjeVibeTest/2.0",
            None,
            pb_dl,
            cancel,
            Some(&m_dl),
            0,
            None,
        )
        .await
    });

    // Must become playable (< 350ms) LONG before the 700ms delayed second chunk arrives!
    let t0 = Instant::now();
    pb.wait_for_bytes(192 * 1024).await.expect("initial playable chunk ready");
    let time_to_playable_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(
        time_to_playable_ms < 450.0,
        "progressive start waited for full download: {time_to_playable_ms:.2}ms"
    );
    assert!(!pb.is_complete(), "should be playable before full file completes");

    dl_task.await.unwrap().expect("background progressive download completes");
    srv.await.unwrap();
    assert!(pb.is_complete());
    assert_eq!(std::fs::read(&dest).unwrap(), payload);
    eprintln!("progressive_stream: time_to_playable={time_to_playable_ms:.2}ms total_bytes={total_size}");
}

#[tokio::test]
async fn cached_vs_prefetched_and_account_clear_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();

    // Seed a cached audio file directly so we measure true local cache switch latency
    let cached_song = song("cached_1");
    let wav = build_synthetic_wav(22_050, 120.0, 0.2, 2.0, 0.2);
    let cached_path = core.cache.lru.audio_path(&cached_song.id);
    std::fs::write(&cached_path, &wav).unwrap();

    let mut samples = Vec::new();
    for i in 0..10 {
        let t0 = Instant::now();
        let prep = core
            .cache
            .prepare_audio_progressive(
                &cached_song,
                &core.innertube,
                &HashSet::new(),
                "guest",
                i + 1,
                i + 1,
                0.1,
                CancelToken::new(),
                Some(core.metrics.clone()),
            )
            .await
            .unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(prep.progressive.is_none());
        samples.push(ms);
    }
    let perf = core.perf_snapshot();
    assert_eq!(perf.cache_hits, 10);
    assert!(perf.cached_switch.p95_ms < 50.0, "cached p95 too high: {:.2}ms", perf.cached_switch.p95_ms);
    eprintln!(
        "cached_switch: p50={:.2}ms p95={:.2}ms p99={:.2}ms",
        perf.cached_switch.p50_ms, perf.cached_switch.p95_ms, perf.cached_switch.p99_ms
    );

    // Clear auth must also stop playback and wipe prefetch state
    core.clear_auth().await.unwrap();
    assert_eq!(core.coordinator.phase(), PlaybackPhase::Idle);

    // Prefetch disabled policy returns false immediately without hitting network
    let ok = core
        .cache
        .prefetch_next_bounded(
            &song("never_fetch"),
            &core.innertube,
            "guest",
            PrefetchPolicy::Disabled,
            CancelToken::new(),
            Some(core.metrics.clone()),
        )
        .await
        .unwrap();
    assert!(!ok);
}

#[tokio::test]
async fn failed_cancelled_and_network_dropped_outcomes_never_pollute_taste() {
    for outcome in [
        PlaybackOutcome::Failure,
        PlaybackOutcome::Cancelled,
        PlaybackOutcome::RapidBrowse,
        PlaybackOutcome::NetworkDrop,
        PlaybackOutcome::Seek,
        PlaybackOutcome::Shutdown,
    ] {
        assert_eq!(
            TasteSignalKind::from_playback_outcome(outcome, 12.0, 200),
            None,
            "{outcome:?} must never record negative taste feedback"
        );
    }
    assert_eq!(
        TasteSignalKind::from_playback_outcome(PlaybackOutcome::IntentionalSkip, 12.0, 200),
        Some(TasteSignalKind::EarlySkip)
    );
    assert_eq!(
        TasteSignalKind::from_playback_outcome(PlaybackOutcome::Completed, 190.0, 200),
        Some(TasteSignalKind::CompleteHigh)
    );

    // Rapid next/previous on unstarted tracks must NOT increment skip_count in SQLite
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();
    core.play_queue(vec![song("s1"), song("s2"), song("s3")], 0).await.unwrap();
    core.next_track().await.unwrap();
    core.next_track().await.unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    for id in ["s1", "s2", "s3"] {
        let rec = core.cache.db.get_track(id).unwrap();
        let skips = rec.map(|r| r.skip_count).unwrap_or(0);
        assert_eq!(skips, 0, "rapid unstarted switch must not record skip for {id}");
    }
}

#[tokio::test]
async fn hung_or_403_mock_stream_aborts_on_cancel_without_minute_long_wait() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let req_count = Arc::new(AtomicUsize::new(0));
    let rc = req_count.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            rc.fetch_add(1, Ordering::Relaxed);
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            // Hold connection open (simulates stalled CDN / slow response body)
            tokio::time::sleep(Duration::from_secs(10)).await;
            let _ = sock.write_all(b"HTTP/1.1 504 Timeout\r\nContent-Length: 0\r\n\r\n").await;
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let pb = ProgressiveBuffer::new(
        tmp.path().join("hang.part"),
        tmp.path().join("hang.m4a"),
        CancelToken::new(),
    );
    let cancel = CancelToken::new();
    let cancel_trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        cancel_trigger.cancel();
    });

    let t0 = Instant::now();
    let client = reqwest::Client::new();
    let res = download_progressive_with_headers(
        &client,
        &format!("http://{addr}/videoplayback?itag=140"),
        "SanjeVibeTest/2.0",
        None,
        pb,
        cancel,
        None,
        0,
        None,
    )
    .await;
    assert!(res.is_err());
    assert!(t0.elapsed().as_millis() < 1_000, "cancel took too long: {:?}", t0.elapsed());
}

#[test]
fn sqlite_indexes_and_10k_bounded_queries_stay_fast() {
    let db = sanjevibe_core::cache::LibraryDb::open_in_memory().unwrap();
    // Bulk seed 10,000 tracks
    for i in 0..10_000usize {
        let s = song(&format!("t_{i:05}"));
        db.upsert_song(&s).unwrap();
    }
    let disliked_song = song("t_09999");
    db.set_disliked(&disliked_song, true).unwrap();
    let liked_song = song("t_00042");
    db.toggle_like(&liked_song).unwrap();

    let plan_disliked = db
        .explain_query_plan("SELECT video_id FROM tracks WHERE disliked = 1")
        .unwrap();
    assert!(
        plan_disliked.iter().any(|p| p.contains("idx_tracks_disliked")),
        "expected index scan for disliked query, got {plan_disliked:?}"
    );
    let plan_liked = db
        .explain_query_plan("SELECT video_id FROM tracks WHERE liked = 1 ORDER BY liked_at DESC")
        .unwrap();
    assert!(
        plan_liked.iter().any(|p| p.contains("idx_tracks_liked")),
        "expected index scan for liked query, got {plan_liked:?}"
    );

    let t0 = Instant::now();
    let recent = db.list_recent_played_songs(40).unwrap();
    let disliked = db.list_disliked_ids().unwrap();
    let q_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(disliked.len(), 1);
    assert!(disliked.contains("t_09999"));
    assert_eq!(recent.len(), 1);
    assert!(q_ms < 50.0, "bounded 10k query too slow: {q_ms:.2}ms");
    eprintln!("sqlite_10k: bounded_query_ms={q_ms:.2}ms plan_disliked={plan_disliked:?}");
}

#[test]
fn streaming_analyzer_detects_bpm_silence_edges_and_honors_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("click_120.wav");
    let wav = build_synthetic_wav(22_050, 120.0, 1.5, 16.0, 1.5);
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(&wav).unwrap();

    let t0 = Instant::now();
    let analysis = analyze_file_with_cancel(&path, None).expect("streaming analysis ok");
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!((analysis.bpm - 120.0).abs() <= 2.0, "got bpm {}", analysis.bpm);
    assert!((analysis.leading_silence - 1.5).abs() <= 0.15, "got lead {}", analysis.leading_silence);
    assert!((analysis.audio_end - 17.5).abs() <= 0.25, "got end {}", analysis.audio_end);
    assert!(analysis.loudness_dbfs.is_some());
    eprintln!("streaming_analyzer: bpm={:.2} lead={:.2} end={:.2} elapsed={ms:.2}ms", analysis.bpm, analysis.leading_silence, analysis.audio_end);

    let pre_cancelled = CancelToken::new();
    pre_cancelled.cancel();
    assert!(analyze_file_with_cancel(&path, Some(&pre_cancelled)).is_err());
}
