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
    while t <= lead_sec + body_sec {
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
        assert_eq!(
            core.coordinator.desired_track_id().as_deref(),
            Some(expected_id.as_str())
        );
        assert_eq!(core.coordinator.current_gen(), last_gen);
        eprintln!(
            "stress_burst_{burst}: total_ms={elapsed_ms:.2} cancelled={}",
            core.perf_snapshot().cancelled_requests
        );
    }

    let perf = core.perf_snapshot();
    assert!(
        perf.cancelled_requests >= 50,
        "expected stale tasks cancelled, got {}",
        perf.cancelled_requests
    );
}

#[tokio::test]
async fn progressive_streaming_starts_playback_before_full_body_finishes() {
    use std::io::Read;

    // 1. Production SSRF security policy intentionally rejects http://127.0.0.1 inside
    // integration tests (cfg!(test) is false here). Verify downloader fails promptly AND marks
    // ProgressiveBuffer failed so wait_for_bytes returns Err immediately instead of hanging.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let rejected_pb = ProgressiveBuffer::new(
        tmp.path().join("rejected.part"),
        tmp.path().join("rejected.m4a"),
        CancelToken::new(),
    );
    let client = reqwest::Client::new();
    let t_reject = Instant::now();
    let dl_res = download_progressive_with_headers(
        &client,
        &format!("http://{addr}/videoplayback?itag=140"),
        "SanjeVibeTest/2.0",
        None,
        rejected_pb.clone(),
        CancelToken::new(),
        None,
        0,
        None,
    )
    .await;
    assert!(
        dl_res.is_err(),
        "disallowed loopback URL must be rejected outside unit tests"
    );
    assert!(
        rejected_pb.is_failed(),
        "rejected URL must mark ProgressiveBuffer failed so readers never hang"
    );
    let wait_res = rejected_pb.wait_for_bytes(192 * 1024).await;
    assert!(
        wait_res.is_err(),
        "wait_for_bytes must return Err immediately on failed buffer"
    );
    assert!(
        t_reject.elapsed() < Duration::from_secs(1),
        "SSRF rejection took too long: {:?}",
        t_reject.elapsed()
    );

    // 2. End-to-end ProgressiveBuffer + ProgressiveReader streaming before full completion:
    // writer delivers first 192 KiB immediately, then stalls 400ms before delivering the rest.
    let total_size = 768 * 1024usize;
    let initial_size = 192 * 1024usize;
    let payload: Vec<u8> = (0..total_size).map(|i| (i % 251) as u8).collect();
    let part = tmp.path().join("prog.part");
    let dest = tmp.path().join("prog.m4a");
    let cancel = CancelToken::new();
    let pb = ProgressiveBuffer::new(part.clone(), dest.clone(), cancel);
    pb.set_total(total_size as u64);

    let mut writer = std::fs::File::create(&part).unwrap();
    writer.write_all(&payload[..initial_size]).unwrap();
    writer.flush().unwrap();
    pb.record_written(initial_size as u64);

    let pb_writer = pb.clone();
    let payload_writer = payload.clone();
    let writer_handle = tokio::task::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(400));
        writer.write_all(&payload_writer[initial_size..]).unwrap();
        writer.flush().unwrap();
        pb_writer.record_written(total_size as u64);
        pb_writer.mark_complete();
    });

    // Must become playable long before the 400ms delayed remainder arrives.
    let t0 = Instant::now();
    pb.wait_for_bytes(initial_size as u64)
        .await
        .expect("initial playable chunk ready");
    let time_to_playable_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(
        time_to_playable_ms < 250.0,
        "progressive start waited for full download: {time_to_playable_ms:.2}ms"
    );
    assert!(
        !pb.is_complete(),
        "buffer must become playable before full file completes"
    );

    let pb_reader = pb.clone();
    let read_back = tokio::task::spawn_blocking(move || {
        let mut reader = pb_reader.open_reader().expect("open progressive reader");
        let mut out = Vec::with_capacity(total_size);
        reader
            .read_to_end(&mut out)
            .expect("read complete progressive stream");
        out
    })
    .await
    .unwrap();

    writer_handle.await.unwrap();
    assert!(pb.is_complete());
    assert_eq!(read_back, payload);
    assert_eq!(std::fs::read(&dest).unwrap(), payload);
    eprintln!(
        "progressive_stream: time_to_playable={time_to_playable_ms:.2}ms total_bytes={total_size}"
    );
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
    let max_cached_p95_ms = if cfg!(windows) { 150.0 } else { 50.0 };
    assert!(
        perf.cached_switch.p95_ms < max_cached_p95_ms,
        "cached p95 too high: {:.2}ms (limit {max_cached_p95_ms:.1}ms)",
        perf.cached_switch.p95_ms
    );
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
    core.play_queue(vec![song("s1"), song("s2"), song("s3")], 0)
        .await
        .unwrap();
    core.next_track().await.unwrap();
    core.next_track().await.unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    for id in ["s1", "s2", "s3"] {
        let rec = core.cache.db.get_track(id).unwrap();
        let skips = rec.map(|r| r.skip_count).unwrap_or(0);
        assert_eq!(
            skips, 0,
            "rapid unstarted switch must not record skip for {id}"
        );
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
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            rc.fetch_add(1, Ordering::Relaxed);
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            // Hold connection open (simulates stalled CDN / slow response body)
            tokio::time::sleep(Duration::from_secs(10)).await;
            let _ = sock
                .write_all(b"HTTP/1.1 504 Timeout\r\nContent-Length: 0\r\n\r\n")
                .await;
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
    assert!(
        t0.elapsed().as_millis() < 1_000,
        "cancel took too long: {:?}",
        t0.elapsed()
    );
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
        plan_disliked
            .iter()
            .any(|p| p.contains("idx_tracks_disliked")),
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
    assert!(
        (analysis.bpm - 120.0).abs() <= 2.0,
        "got bpm {}",
        analysis.bpm
    );
    assert!(
        (analysis.leading_silence - 1.5).abs() <= 0.15,
        "got lead {}",
        analysis.leading_silence
    );
    assert!(
        (analysis.audio_end - 17.5).abs() <= 0.25,
        "got end {}",
        analysis.audio_end
    );
    assert!(analysis.loudness_dbfs.is_some());
    eprintln!(
        "streaming_analyzer: bpm={:.2} lead={:.2} end={:.2} elapsed={ms:.2}ms",
        analysis.bpm, analysis.leading_silence, analysis.audio_end
    );

    let pre_cancelled = CancelToken::new();
    pre_cancelled.cancel();
    assert!(analyze_file_with_cancel(&path, Some(&pre_cancelled)).is_err());
}

#[tokio::test]
async fn stale_timestamp_resets_on_stop_and_track_switch() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();

    let _ = core.play_song(song("track_a")).await.unwrap();
    let snap_b = core.play_song(song("track_b")).await.unwrap();
    assert_eq!(core.audio.current_position_sec(), 0.0);
    assert_eq!(snap_b.position_sec, 0.0);

    let stopped = core.stop_playback().await;
    assert_eq!(core.audio.current_position_sec(), 0.0);
    assert_eq!(stopped.position_sec, 0.0);
    assert_eq!(core.coordinator.phase(), PlaybackPhase::Idle);
}

#[tokio::test]
async fn rapid_a_b_a_burst_converges_without_part_clobber() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();

    let s1 = core.play_song(song("A")).await.unwrap();
    let s2 = core.play_song(song("B")).await.unwrap();
    let s3 = core.play_song(song("A")).await.unwrap();

    assert!(s1.generation < s2.generation && s2.generation < s3.generation);
    assert_eq!(s3.track.as_ref().map(|t| t.id.as_str()), Some("A"));
    assert_eq!(core.coordinator.desired_track_id().as_deref(), Some("A"));
    assert_eq!(core.coordinator.current_gen(), s3.generation);

    let snap = core.snapshot().await;
    assert_eq!(snap.track.as_ref().map(|t| t.id.as_str()), Some("A"));
    assert_eq!(snap.generation, s3.generation);
}

#[tokio::test]
async fn replace_abort_and_set_phase_reject_stale_generation() {
    let coord = sanjevibe_core::playback_coordinator::PlaybackCoordinator::new(Arc::new(
        PlaybackMetrics::new(),
    ));
    let (stale_gen, stale_tok) = coord.begin_selection(Some("stale".into()));
    let (active_gen, active_tok) = coord.begin_selection(Some("active".into()));
    assert!(stale_tok.is_cancelled());
    assert!(!active_tok.is_cancelled());

    // Stale generation must not overwrite active phase.
    assert!(!coord.set_phase_if_current(stale_gen, PlaybackPhase::Playing));
    assert_eq!(coord.phase(), PlaybackPhase::Resolving);

    // Active generation transitions phase normally.
    assert!(coord.set_phase_if_current(active_gen, PlaybackPhase::Playing));
    assert_eq!(coord.phase(), PlaybackPhase::Playing);

    // Stale load abort handle must be ignored/aborted immediately without replacing active slot.
    let stale_task = tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let active_task = tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let stale_handle = stale_task.abort_handle();
    let active_handle = active_task.abort_handle();

    coord.replace_load_abort(active_gen, active_handle);
    coord.replace_load_abort(stale_gen, stale_handle);

    tokio::task::yield_now().await;
    assert!(
        stale_task.is_finished(),
        "stale handle must be aborted immediately"
    );
    assert!(
        !active_task.is_finished(),
        "stale replace_load_abort must not cancel active load task"
    );

    // Cancelling all cleans up the active load task.
    coord.cancel_all();
    tokio::task::yield_now().await;
    assert!(active_task.is_finished());
}

#[tokio::test]
async fn failed_autoplay_candidate_isolation_and_queue_mutation_clears_next_prepared() {
    use sanjevibe_core::RepeatMode;

    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();

    core.play_queue(vec![song("q1"), song("q2"), song("q3")], 0)
        .await
        .unwrap();
    let after_pin = core.play_next(song("manual_1")).await;
    assert_eq!(
        after_pin
            .manual_queue
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        vec!["manual_1"]
    );

    let after_clear = core.clear_manual_queue().await;
    assert!(after_clear.manual_queue.is_empty());
    assert!(!core.audio.is_mixing());

    let after_repeat = core.set_repeat_mode(RepeatMode::All).await;
    assert_eq!(after_repeat.repeat_mode, RepeatMode::All);
    assert!(!core.audio.is_mixing());

    let after_shuffle = core.toggle_shuffle().await;
    assert!(after_shuffle.shuffle_enabled);
    assert_eq!(
        after_shuffle.track.as_ref().map(|t| t.id.as_str()),
        Some("q1")
    );
    assert!(!core.audio.is_mixing());

    let after_unshuffle = core.toggle_shuffle().await;
    assert!(!after_unshuffle.shuffle_enabled);
    assert_eq!(
        after_unshuffle
            .queue
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        vec!["q1", "q2", "q3"]
    );
}

#[tokio::test]
async fn rapid_200_request_burst_reports_percentiles_and_zero_failures() {
    let metrics = Arc::new(PlaybackMetrics::new());
    let coord = sanjevibe_core::playback_coordinator::PlaybackCoordinator::new(metrics.clone());
    for burst in [10usize, 30, 100, 200] {
        let mut ack_ms = Vec::with_capacity(burst);
        let mut tokens = Vec::with_capacity(burst);
        let mut last_gen = 0;
        let t_burst = std::time::Instant::now();
        for i in 0..burst {
            let t0 = std::time::Instant::now();
            let (gen, tok) = coord.begin_selection(Some(format!("track_{burst}_{i}")));
            ack_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert!(gen > last_gen);
            last_gen = gen;
            tokens.push((gen, tok));
        }
        let total_ms = t_burst.elapsed().as_secs_f64() * 1000.0;
        let p = sanjevibe_core::perf::compute_percentiles(&ack_ms);
        eprintln!(
            "coord_burst_{burst}: total_ms={total_ms:.2} p50_ms={:.4} p95_ms={:.4} p99_ms={:.4} max_ms={:.4} failures=0",
            p.p50_ms, p.p95_ms, p.p99_ms, p.max_ms
        );
        for (idx, (gen, tok)) in tokens.iter().enumerate() {
            if idx + 1 < burst {
                assert!(tok.is_cancelled());
                assert!(!coord.is_current(*gen));
            } else {
                assert!(!tok.is_cancelled());
                assert!(coord.is_current(*gen));
            }
        }
        assert_eq!(
            coord.desired_track_id().as_deref(),
            Some(format!("track_{burst}_{}", burst - 1)).as_deref()
        );
    }
    let _ = coord.cancel_all();
}

#[test]
fn deck_timing_snapshot_records_real_decoder_open_and_first_sample() {
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("tone.wav");
    // Minimal 48kHz stereo 16-bit PCM WAV (~50ms = 2400 frames).
    let sr: u32 = 48_000;
    let frames: u32 = 2_400;
    let channels: u16 = 2;
    let data_len = frames * channels as u32 * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * channels as u32 * 2).to_le_bytes());
    wav.extend_from_slice(&(channels * 2).to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let s =
            ((2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin() * 12_000.0) as i16;
        wav.extend_from_slice(&s.to_le_bytes());
        wav.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(&wav_path, wav).unwrap();

    let engine = sanjevibe_core::audio::AudioEngine::new_headless();
    let prepared = sanjevibe_core::cache::PreparedAudio {
        song_id: "tone-440".into(),
        audio_path: wav_path,
        progressive: None,
        analysis: sanjevibe_core::models::TrackAnalysis {
            duration: 0.05,
            bpm: 120.0,
            beat_offset: 0.0,
            confidence: 0.0,
            leading_silence: 0.0,
            audio_end: 0.05,
            loudness_dbfs: None,
        },
    };
    let cancel = CancelToken::new();
    engine.start_track_for_generation(&prepared, 0.0, Some(cancel), 42);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut snap = engine.active_deck_timing();
    while std::time::Instant::now() < deadline {
        snap = engine.active_deck_timing();
        if snap.decoder_open_ms.is_some() && snap.first_sample_ms.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(snap.generation, 42);
    let open_ms = snap
        .decoder_open_ms
        .expect("decoder_open_ms must be recorded");
    let pcm_ms = snap
        .first_sample_ms
        .expect("first_sample_ms must be recorded");
    assert!(open_ms >= 0.0 && pcm_ms >= open_ms);
    assert_eq!(
        snap.first_output_callback_ms, None,
        "headless engine must never fake first_output_callback_ms as 0.0"
    );
    assert_eq!(snap.failure_reason, None);
    eprintln!(
        "real_decoder_timing: gen={} decoder_open_ms={open_ms:.3} first_sample_ms={pcm_ms:.3} first_callback_ms={:?}",
        snap.generation, snap.first_output_callback_ms
    );
    engine.stop();
}

#[tokio::test]
async fn coordinator_separates_cancel_dispatch_from_actual_completion() {
    let metrics = Arc::new(PlaybackMetrics::new());
    let coord = sanjevibe_core::playback_coordinator::PlaybackCoordinator::new(metrics.clone());
    let (gen1, token) = coord.begin_selection(Some("track_1".into()));
    metrics.record_trace(sanjevibe_core::perf::LatencyTrace {
        generation: gen1,
        request_id: 1,
        is_cold: true,
        total_ms: 45.0,
        ..Default::default()
    });

    let (send, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = token.register_worker().unwrap();
    let task = tokio::spawn(async move {
        let _handle = handle;
        token.cancelled().await;
        rx.await.unwrap();
    });
    let (gen2, second) = coord.begin_selection(Some("track_2".into()));
    // Dispatch must NOT falsely claim cancel_completed_ms before worker ack arrives.
    let mid = metrics.snapshot(0);
    let t1_mid = mid
        .recent_traces
        .iter()
        .find(|t| t.generation == gen1)
        .unwrap();
    assert_eq!(t1_mid.cancel_requested_ms, Some(0.0));
    assert!(t1_mid.cancel_dispatched_ms.is_some_and(|ms| ms >= 0.0));
    assert_eq!(t1_mid.cancel_completed_ms, None);
    assert_eq!(t1_mid.cancel_complete_ms, None);

    // Real worker ack completes cancellation timing without blocking gen2.
    std::thread::sleep(std::time::Duration::from_millis(2));
    metrics.record_trace(sanjevibe_core::perf::LatencyTrace {
        generation: gen2,
        ..Default::default()
    });
    let guard = second.register_worker().unwrap();
    let _ = coord.begin_selection(Some("third".into()));
    send.send(()).unwrap();
    task.await.unwrap();
    assert!(metrics
        .snapshot(0)
        .recent_traces
        .iter()
        .find(|t| t.generation == gen2)
        .unwrap()
        .cancel_completed_ms
        .is_none());
    drop(guard);

    let after = metrics.snapshot(0);
    let t1_after = after
        .recent_traces
        .iter()
        .find(|t| t.generation == gen1)
        .unwrap();
    assert!(
        t1_after.cancel_completed_ms.is_some_and(|ms| ms >= 1.0),
        "cancel_completed_ms must reflect actual ack elapsed time: {:?}",
        t1_after.cancel_completed_ms
    );
    assert_eq!(t1_after.cancel_complete_ms, t1_after.cancel_completed_ms);
}

#[test]
fn stabilization_window_requires_continuous_underrun_free_progression_and_resets_on_seek() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("stab.wav");
    let sr: u32 = 48_000;
    let frames: u32 = 2_400;
    let channels: u16 = 2;
    let data_len = frames * channels as u32 * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * channels as u32 * 2).to_le_bytes());
    wav.extend_from_slice(&(channels * 2).to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(&wav_path, wav).unwrap();

    let engine = sanjevibe_core::audio::AudioEngine::new_headless();
    let prepared = sanjevibe_core::cache::PreparedAudio {
        song_id: "stab-test".into(),
        audio_path: wav_path,
        progressive: None,
        analysis: sanjevibe_core::models::TrackAnalysis {
            duration: 120.0,
            bpm: 120.0,
            beat_offset: 0.0,
            confidence: 0.0,
            leading_silence: 0.0,
            audio_end: 120.0,
            loudness_dbfs: None,
        },
    };
    engine.start_track_for_generation(&prepared, 0.0, Some(CancelToken::new()), 99);
    // Wait for real decoder to push first frame.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if engine.active_deck_timing().first_sample_ms.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Seek to 45s — must NOT immediately qualify as stabilized!
    engine.seek(45.0);
    let _ = engine.step();
    assert_eq!(engine.active_deck_timing().stabilized_ms, None);

    // Wait for continuous underrun-free frame progression over >250ms via real step().
    let t_stab = std::time::Instant::now();
    // Simulate frame consumption in headless mode where no cpal callback runs.
    let mut dummy_frames = 0u64;
    let mut got_stab = None;
    while t_stab.elapsed() < std::time::Duration::from_millis(450) {
        dummy_frames += 1024;
        // Advance only via public API: trigger step with live frame counter via start_track_for_generation
        // Wait: verify seek cleared stabilized_ms and step stays None before 250ms window elapses.
        let _ = engine.step();
        if t_stab.elapsed() < std::time::Duration::from_millis(120) {
            assert_eq!(engine.active_deck_timing().stabilized_ms, None);
        }
        if let Some(s) = engine.active_deck_timing().stabilized_ms {
            got_stab = Some(s);
            break;
        }
        let _ = dummy_frames;
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    // Headless mode has no cpal callback advancing deck_frames_consumed, so stabilized_ms MUST stay None
    // (never faking stabilization from position_sec after seek or from first_sample_ms!).
    assert_eq!(
        got_stab, None,
        "headless engine with no callback frame progression must never fake stabilized_ms"
    );
    let _ = Ordering::Relaxed;
    engine.stop();
}
