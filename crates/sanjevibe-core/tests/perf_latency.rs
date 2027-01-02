// SPDX-License-Identifier: GPL-3.0-only
// Phase 1 Latency & Buffering Verification Tests.

use sanjevibe_core::cache::downloader::{CHUNK_BYTES, FIRST_CHUNK_BYTES};
use sanjevibe_core::innertube::client::VISIONOS;
use sanjevibe_core::models::{SearchFilter, Song};
use sanjevibe_core::SanjeVibeCore;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

#[test]
fn chunk_sizes_keep_initial_burst_fast_and_ram_bounded() {
    assert_eq!(FIRST_CHUNK_BYTES, 256 * 1024);
    const { assert!(CHUNK_BYTES <= 1024 * 1024) };
    const { assert!(FIRST_CHUNK_BYTES + CHUNK_BYTES <= 4 * 1024 * 1024) };
    assert_eq!(VISIONOS.client_name, "VISIONOS");
    const { assert!(VISIONOS.own_visitor_id) };
}

#[tokio::test]
async fn search_lru_cache_hits_skip_duplicate_http_roundtrip() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        for stream in listener.incoming().flatten().take(4) {
            let mut s = stream;
            let mut buf = [0u8; 8192];
            if s.read(&mut buf).is_err() {
                continue;
            }
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let body = json!({
                "contents": {
                    "tabbedSearchResultsRenderer": {
                        "tabs": [{
                            "tabRenderer": {
                                "content": {
                                    "sectionListRenderer": {
                                        "contents": [{
                                            "musicShelfRenderer": {
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "playlistItemData": {"videoId": "vid1"},
                                                        "flexColumns": [
                                                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Fast Song"}]}}},
                                                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Fast Artist"}]}}}
                                                        ]
                                                    }
                                                }]
                                            }
                                        }]
                                    }
                                }
                            }
                        }]
                    }
                }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let core = SanjeVibeCore::new_headless(dir.path()).expect("core");
    core.innertube
        .set_api_base_url_for_tests(Some(format!("http://{addr}/youtubei/v1")))
        .await;

    let first = core
        .innertube
        .search("fast song", SearchFilter::All, None)
        .await
        .unwrap();
    assert!(!first.items.is_empty());
    let hits_after_first = hits.load(Ordering::SeqCst);

    let t0 = Instant::now();
    let second = core
        .innertube
        .search("FAST SONG", SearchFilter::All, None)
        .await
        .unwrap();
    assert_eq!(first.items.len(), second.items.len());
    assert!(t0.elapsed().as_millis() < 50);
    assert_eq!(hits.load(Ordering::SeqCst), hits_after_first);
}

#[tokio::test]
async fn slow_up_next_mix_adds_zero_blocking_delay_to_play_song() {
    let dir = tempfile::tempdir().expect("tempdir");
    let core = SanjeVibeCore::new_headless(dir.path()).expect("core");
    let song = Song {
        id: "fast_play_1".into(),
        title: "Instant Track".into(),
        artist: "Speed Artist".into(),
        thumbnail: None,
        duration: 180,
    };
    let t0 = Instant::now();
    let snap = core
        .play_song(song)
        .await
        .expect("play_song returns immediately");
    assert!(
        t0.elapsed().as_millis() < 500,
        "play_song blocked for {:?}",
        t0.elapsed()
    );
    assert_eq!(
        snap.track.as_ref().map(|t| t.id.as_str()),
        Some("fast_play_1")
    );
}
