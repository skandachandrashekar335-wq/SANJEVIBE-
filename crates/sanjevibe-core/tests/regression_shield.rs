// SPDX-License-Identifier: GPL-3.0-only
// Phase 1 Regression Shield — locks v1.5.0 invariants before sync/feed overhaul.

use sanjevibe_core::analysis::MAX_ANALYSIS_MONO_SECS;
use sanjevibe_core::innertube::client::{ANDROID_VR, IOS, VISIONOS, WEB_REMIX};
use sanjevibe_core::models::Song;
use sanjevibe_core::taste::{
    apply_radio_parity_ranking, AdaptiveTasteSnapshot, RecommendationMode,
};
use sanjevibe_core::SanjeVibeCore;

fn test_song(id: &str, title: &str, artist: &str) -> Song {
    Song {
        id: id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
        duration: 200,
    }
}

#[test]
fn client_isolation_keeps_visionos_first_with_own_visitor_id() {
    assert_eq!(VISIONOS.client_name, "VISIONOS");
    const { assert!(VISIONOS.own_visitor_id) };
    const { assert!(ANDROID_VR.own_visitor_id) };
    const { assert!(IOS.own_visitor_id) };
    // Browse client stays strictly WEB_REMIX and login-capable
    assert_eq!(WEB_REMIX.client_name, "WEB_REMIX");
    const { assert!(WEB_REMIX.login_supported) };
    assert!(!WEB_REMIX.is_native_app());
}

#[test]
fn sqlite_ram_caps_are_enforced_on_fresh_db() {
    let dir = tempfile::tempdir().expect("tempdir");
    let core = SanjeVibeCore::new_headless(dir.path()).expect("headless core");
    assert_eq!(core.cache.db.read_pragma_i64("cache_size").unwrap(), -2048);
    assert_eq!(core.cache.db.read_pragma_i64("mmap_size").unwrap(), 0);
    // SQLite temp_store=FILE is numeric value 1
    assert_eq!(core.cache.db.read_pragma_i64("temp_store").unwrap(), 1);
}

#[test]
fn analysis_buffer_cap_stays_bounded_at_six_minutes() {
    assert_eq!(MAX_ANALYSIS_MONO_SECS, 360);
}

#[tokio::test]
async fn cold_start_empty_dir_initializes_without_panics() {
    let dir = tempfile::tempdir().expect("tempdir");
    let core = SanjeVibeCore::new_headless(dir.path()).expect("headless core");
    // Check empty app-private dir directly (avoid touching the host OS Keychain in integration tests).
    assert!(sanjevibe_core::innertube::auth::load_auth_from_private_file(dir.path()).is_none());
    let diag = core.get_auth_diagnostics().await;
    assert!(!diag.is_signed_in);
    assert!(!diag.session_valid);
    assert_eq!(diag.history_count, 0);
    assert_eq!(diag.liked_songs_count, 0);
}

#[tokio::test]
async fn queue_two_tier_and_exact_radio_parity_invariant() {
    let dir = tempfile::tempdir().expect("tempdir");
    let core = SanjeVibeCore::new_headless(dir.path()).expect("headless core");
    let a = test_song("id_a", "Song A", "Artist 1");
    let b = test_song("id_b", "Song B", "Artist 2");
    let c = test_song("id_c", "Song C", "Artist 3");

    let snap1 = core.add_to_queue(a.clone()).await;
    assert_eq!(snap1.manual_queue.len(), 1);
    assert_eq!(snap1.manual_queue[0].id, "id_a");

    let snap2 = core.add_to_queue(b.clone()).await;
    assert_eq!(snap2.manual_queue.len(), 2);
    assert_eq!(snap2.manual_queue[0].id, "id_a");
    assert_eq!(snap2.manual_queue[1].id, "id_b");

    let snap3 = core.play_next(c.clone()).await;
    assert_eq!(snap3.manual_queue.len(), 3);
    assert_eq!(snap3.manual_queue[0].id, "id_c");

    // Exact YouTube Order must preserve input order verbatim
    let out = apply_radio_parity_ranking(
        vec![c, b, a],
        RecommendationMode::ExactYoutubeOrder,
        &AdaptiveTasteSnapshot::default(),
    );
    let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["id_c", "id_b", "id_a"]);
}

#[test]
fn artwork_sizing_respects_resolution_thresholds() {
    let s = test_song("jR3rWCBeO6M", "Radhimaa", "Sai");
    assert!(s.artwork_url(240).ends_with("/hqdefault.jpg"));
    assert!(s.artwork_url(544).ends_with("/sddefault.jpg"));
    assert!(s.artwork_url(800).ends_with("/maxresdefault.jpg"));
    assert!(s.artwork_url(1200).ends_with("/maxresdefault.jpg"));
}
