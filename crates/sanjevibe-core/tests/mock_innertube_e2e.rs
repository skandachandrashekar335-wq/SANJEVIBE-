// SPDX-License-Identifier: GPL-3.0-only
// Phase 4 End-to-End Loopback Mock InnerTube State-Machine Integration Test.

use sanjevibe_core::innertube::auth::{account_scope_key, parse_ytmusic_cookie_input};
use sanjevibe_core::innertube::client::VISIONOS;
use sanjevibe_core::models::{LocalAuthState, Song};
use sanjevibe_core::taste::{
    compute_adaptive_snapshot, TasteEvent, TasteSignalKind, MAX_TASTE_EVENTS,
};
use sanjevibe_core::SanjeVibeCore;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone)]
struct RecordedReq {
    path: String,
    has_auth: bool,
    has_cookie: bool,
    has_auth_user: bool,
    client_name: String,
}

fn spawn_mock_innertube(
    home_status_override: Arc<Mutex<Option<u16>>>,
    reqs: Arc<Mutex<Vec<RecordedReq>>>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let base_url = format!("http://{addr}/youtubei/v1");

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut s = stream;
            let mut buf = [0u8; 32768];
            let Ok(n) = s.read(&mut buf) else { continue };
            if n == 0 {
                continue;
            }
            let raw = String::from_utf8_lossy(&buf[..n]);
            let Some((head, body_str)) = raw.split_once("\r\n\r\n") else {
                continue;
            };
            let mut lines = head.lines();
            let first = lines.next().unwrap_or("");
            let path = first
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .split('?')
                .next()
                .unwrap_or("/")
                .to_string();

            let lower_head = head.to_lowercase();
            let has_auth = lower_head.contains("\nauthorization: sapisidhash ");
            let has_cookie = lower_head.contains("\ncookie: ");
            let has_auth_user = lower_head.contains("\nx-goog-authuser:");
            let mut client_name = String::new();
            for l in head.lines() {
                if let Some((k, v)) = l.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("x-youtube-client-name") {
                        client_name = v.trim().to_string();
                    }
                }
            }
            reqs.lock().unwrap().push(RecordedReq {
                path: path.clone(),
                has_auth,
                has_cookie,
                has_auth_user,
                client_name,
            });

            let body: Value = serde_json::from_str(body_str).unwrap_or_else(|_| json!({}));
            let browse_id = body.get("browseId").and_then(|v| v.as_str()).unwrap_or("");
            let is_cont = body.get("continuation").is_some();

            let (status, resp_json) = if path.ends_with("/visitor_id") {
                (
                    200,
                    json!({"responseContext": {"visitorData": "mock_vis_auth"}}),
                )
            } else if path.ends_with("/account/account_menu") {
                if has_auth && has_cookie {
                    (
                        200,
                        json!({
                            "actions": [{
                                "openPopupAction": {
                                    "popup": {
                                        "multiPageMenuRenderer": {
                                            "header": {
                                                "activeAccountHeaderRenderer": {
                                                    "accountName": {"runs": [{"text": "Mock Listener"}]}
                                                }
                                            }
                                        }
                                    }
                                }
                            }]
                        }),
                    )
                } else {
                    (
                        200,
                        json!({"contents": {"messageRenderer": {"text": {"runs": [{"text": "Sign in"}]}}}}),
                    )
                }
            } else if path.ends_with("/browse") {
                if browse_id == "FEmusic_home" {
                    if let Some(code) = *home_status_override.lock().unwrap() {
                        (code, json!({"error": {"code": code}}))
                    } else if has_auth && has_cookie {
                        (
                            200,
                            mock_shelf_json(
                                "Your Personalized Vibe",
                                "p1",
                                "Real User Track",
                                "Fav Artist",
                            ),
                        )
                    } else {
                        (
                            200,
                            mock_shelf_json(
                                "Christmas Hits",
                                "g1",
                                "Generic Holiday Song",
                                "Holiday Choir",
                            ),
                        )
                    }
                } else if browse_id == "VLLM" && !is_cont {
                    if has_auth && has_cookie {
                        (
                            200,
                            json!({
                                "contents": {
                                    "singleColumnBrowseResultsRenderer": {
                                        "tabs": [{
                                            "tabRenderer": {
                                                "content": {
                                                    "sectionListRenderer": {
                                                        "contents": [{
                                                            "musicShelfRenderer": {
                                                                "contents": [mock_song_item("lk1", "User Favorite One", "Star Artist")]
                                                            }
                                                        }],
                                                        "continuations": [{
                                                            "nextContinuationData": {"continuation": "tok_page_2"}
                                                        }]
                                                    }
                                                }
                                            }
                                        }]
                                    }
                                }
                            }),
                        )
                    } else {
                        (200, json!({}))
                    }
                } else if is_cont && has_auth && has_cookie {
                    (
                        200,
                        mock_shelf_json("Liked Page 2", "lk2", "User Favorite Two", "Star Artist"),
                    )
                } else if browse_id == "FEmusic_history" && has_auth && has_cookie {
                    (
                        200,
                        mock_shelf_json("History", "h1", "Recent History Track", "History Artist"),
                    )
                } else if browse_id == "FEmusic_liked_playlists" && has_auth && has_cookie {
                    (
                        200,
                        mock_shelf_json("Playlists", "pl1", "Saved Mix Track", "Playlist Artist"),
                    )
                } else {
                    (200, json!({}))
                }
            } else if path.ends_with("/next") {
                let pl = body
                    .get("playlistId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if pl == "RDMM" && has_auth && has_cookie {
                    (
                        200,
                        json!({
                            "contents": {
                                "twoColumnWatchNextResults": {
                                    "playlist": {
                                        "playlist": {
                                            "contents": [{
                                                "playlistPanelVideoRenderer": {
                                                    "videoId": "rdmm0000001",
                                                    "title": { "simpleText": "My Mix Favorite" },
                                                    "shortBylineText": { "runs": [{ "text": "Star Artist" }] },
                                                    "lengthText": { "simpleText": "3:12" }
                                                }
                                            }]
                                        }
                                    }
                                }
                            }
                        }),
                    )
                } else {
                    (
                        200,
                        mock_shelf_json("Up Next", "rd1", "Fresh Discovery Song", "New Discovery"),
                    )
                }
            } else {
                (200, json!({}))
            };

            let resp_body = resp_json.to_string();
            let http_resp = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = s.write_all(http_resp.as_bytes());
        }
    });

    base_url
}

fn mock_song_item(id: &str, title: &str, artist: &str) -> Value {
    json!({
        "musicResponsiveListItemRenderer": {
            "playlistItemData": {"videoId": id},
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": title}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": artist}]}}}
            ],
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"), "width": 240, "height": 240}]}}}
        }
    })
}

fn mock_shelf_json(title: &str, id: &str, song_title: &str, artist: &str) -> Value {
    json!({
        "contents": {
            "singleColumnBrowseResultsRenderer": {
                "tabs": [{
                    "tabRenderer": {
                        "content": {
                            "sectionListRenderer": {
                                "contents": [{
                                    "musicShelfRenderer": {
                                        "title": {"runs": [{"text": title}]},
                                        "contents": [mock_song_item(id, song_title, artist)]
                                    }
                                }]
                            }
                        }
                    }
                }]
            }
        }
    })
}

#[tokio::test]
async fn end_to_end_guest_login_continuation_pivot_401_resilience_and_account_isolation() {
    let home_override = Arc::new(Mutex::new(None));
    let reqs = Arc::new(Mutex::new(Vec::<RecordedReq>::new()));
    let base_url = spawn_mock_innertube(home_override.clone(), reqs.clone());

    let dir = tempfile::tempdir().expect("tempdir");
    let core = SanjeVibeCore::new_headless(dir.path()).expect("core");
    core.innertube
        .set_api_base_url_for_tests(Some(base_url.clone()))
        .await;

    // 1. Cold start Guest Home works cleanly
    let guest_payload = core.sync_home_taste().await.expect("guest sync");
    assert_eq!(guest_payload.account_scope, "guest");
    assert!(!guest_payload.diagnostics.session_valid);
    assert!(guest_payload
        .sections
        .iter()
        .any(|s| s.title == "Christmas Hits"));
    let guest_epoch = guest_payload.epoch;

    // 2. Login Account A -> epoch advances, guest purged, WEB_REMIX + SAPISIDHASH sent, continuation fetched
    let cookie_a = parse_ytmusic_cookie_input("SAPISID=sapi_account_a; SID=sid_account_a").unwrap();
    let payload_a = core
        .import_ytmusic_session_with_user(&cookie_a, Some("Account A".into()), Some("0".into()))
        .await
        .expect("login A");
    let explore_a = core.explore_personalized().await.expect("explore A");
    assert_eq!(explore_a.epoch, payload_a.epoch);
    assert_eq!(explore_a.account_scope, payload_a.account_scope);
    assert!(payload_a.epoch > guest_epoch);
    assert!(payload_a.account_scope.starts_with("acct_"));
    assert!(payload_a.diagnostics.session_valid);
    assert_eq!(payload_a.diagnostics.liked_songs_count, 2); // page 1 + continuation page 2!
    assert_eq!(payload_a.diagnostics.history_count, 1);
    assert_eq!(payload_a.diagnostics.rdmm_count, 1);
    assert!(payload_a
        .explore_shelves
        .iter()
        .any(|s| s.title == "Your YouTube My Mix (RDMM)"));
    let titles_a: Vec<&str> = payload_a
        .sections
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    assert!(
        titles_a.contains(&"Your YouTube My Mix (RDMM)"),
        "titles={titles_a:?}"
    );
    assert!(
        titles_a.contains(&"Made for Your Vibe"),
        "titles={titles_a:?}"
    );
    assert!(
        titles_a.contains(&"Your Liked Songs & Favorites"),
        "titles={titles_a:?}"
    );
    assert!(
        !titles_a.contains(&"Christmas Hits"),
        "guest shelf leaked! {titles_a:?}"
    );

    // Verify SAPISIDHASH + Cookie + X-Goog-AuthUser actually arrived on mock server
    let recorded = reqs.lock().unwrap().clone();
    assert!(recorded.iter().any(|r| r.path.ends_with("/browse")
        && r.has_auth
        && r.has_cookie
        && r.has_auth_user
        && r.client_name == "67"));
    // Verify stream client remains VISIONOS untouched
    assert_eq!(VISIONOS.client_name, "VISIONOS");

    // 3. Transient 401 on FEmusic_home with valid VLLM keeps front page personalized (no Christmas collapse!)
    *home_override.lock().unwrap() = Some(401);
    let resilient = core.sync_home_taste().await.expect("resilient sync");
    assert!(resilient.diagnostics.session_valid);
    assert!(!resilient
        .sections
        .iter()
        .any(|s| s.title == "Christmas Hits"));
    assert!(resilient
        .sections
        .iter()
        .any(|s| s.title == "Your Liked Songs & Favorites"));
    *home_override.lock().unwrap() = None;

    // 4. Vibe pivot + dislike suppression + restart persistence
    let now = chrono::Utc::now().timestamp();
    let cluster_b = Song {
        id: "b1".into(),
        title: "Airplane Turbo Beat".into(),
        artist: "Turbo MC".into(),
        thumbnail: None,
        duration: 180,
    };
    let disliked = Song {
        id: "lk1".into(),
        title: "User Favorite One".into(),
        artist: "Star Artist".into(),
        thumbnail: None,
        duration: 180,
    };
    core.cache
        .db
        .record_taste_event(&TasteEvent::new(
            &cluster_b,
            TasteSignalKind::CompleteHigh,
            None,
            now + 10,
        ))
        .unwrap();
    core.cache
        .db
        .record_taste_event(&TasteEvent::new(
            &disliked,
            TasteSignalKind::Dislike,
            None,
            now + 20,
        ))
        .unwrap();

    // Restart core against same SQLite dir
    drop(core);
    let core2 = SanjeVibeCore::new_headless(dir.path()).expect("reopen core");
    let events = core2.cache.db.list_taste_events(MAX_TASTE_EVENTS).unwrap();
    let snap = compute_adaptive_snapshot(&events, now + 30);
    assert!(snap.hard_blocked_ids.contains("lk1"));
    assert_eq!(
        snap.dominant_seed.as_ref().map(|s| s.id.as_str()),
        Some("b1")
    );

    // 5. Account scope isolation between Account A and Account B
    let auth_a = LocalAuthState {
        cookie: Some("SAPISID=sapi_account_a; SID=sid_a".into()),
        auth_user: Some("0".into()),
        ..Default::default()
    };
    let auth_b = LocalAuthState {
        cookie: Some("SAPISID=sapi_account_b; SID=sid_b".into()),
        auth_user: Some("0".into()),
        ..Default::default()
    };
    assert_ne!(account_scope_key(&auth_a), account_scope_key(&auth_b));
    assert_eq!(account_scope_key(&LocalAuthState::default()), "guest");
}

#[tokio::test]
async fn reset_during_guest_fetch_cannot_repopulate_the_old_feed() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();
    let base = spawn_mock_innertube(Arc::new(Mutex::new(None)), Arc::new(Mutex::new(vec![])));
    core.innertube.set_api_base_url_for_tests(Some(base)).await;
    let pending = core.sync_home_taste();
    tokio::pin!(pending);
    tokio::select! {
        biased;
        result = &mut pending => panic!("unexpected synchronous fetch: {result:?}"),
        _ = std::future::ready(()) => {}
    }
    let epoch = core.current_home_epoch().await;
    core.reset_taste_profile().await.unwrap();
    assert!(core.current_home_epoch().await > epoch);
    assert!(pending
        .await
        .unwrap_err()
        .to_string()
        .contains("superseded"));
}
