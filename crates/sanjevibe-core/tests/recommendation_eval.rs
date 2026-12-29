// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Chronological recommendation & AutoPlay V2 evaluation harness across 8 synthetic
//! listener archetypes. Measures Precision@K, Recall@K, NDCG@K, artist diversity,
//! language consistency, duplicate rate, novelty, disliked rate, and latency.
//!
//! Note: Synthetic metrics validate ranking math, decay, isolation, and anti-spam rules;
//! they are explicitly distinct from real-world listener satisfaction.

use sanjevibe_core::innertube::auth::account_scope_key;
use sanjevibe_core::models::{LocalAuthState, Song};
use sanjevibe_core::taste::{
    compute_adaptive_snapshot, detect_track_language, fuse_dual_graph_mix, rerank_tier2_on_skip,
    RecommendationMode, TasteEvent, TasteSignalKind, TrackLanguage,
};
use sanjevibe_core::SanjeVibeCore;
use std::collections::HashSet;
use std::time::Instant;

fn mk(id: &str, title: &str, artist: &str, duration: u32) -> Song {
    Song {
        id: id.into(),
        title: title.into(),
        artist: artist.into(),
        thumbnail: None,
        duration,
    }
}

fn dcg_at_k(ranked: &[Song], relevant: &HashSet<&str>, k: usize) -> f64 {
    ranked
        .iter()
        .take(k)
        .enumerate()
        .map(|(i, s)| {
            let rel = if relevant.contains(s.id.as_str()) { 1.0 } else { 0.0 };
            rel / ((i as f64) + 2.0).log2()
        })
        .sum()
}

fn eval_metrics(
    profile_name: &str,
    ranked: &[Song],
    relevant: &HashSet<&str>,
    disliked: &HashSet<String>,
    history_ids: &HashSet<String>,
    seed_lang: TrackLanguage,
    k: usize,
    latency_ms: f64,
) {
    let top_k = &ranked[..ranked.len().min(k)];
    let hits = top_k.iter().filter(|s| relevant.contains(s.id.as_str())).count();
    let precision = hits as f64 / k.max(1) as f64;
    let recall = if relevant.is_empty() {
        1.0
    } else {
        hits as f64 / relevant.len().min(k).max(1) as f64
    };
    let dcg = dcg_at_k(ranked, relevant, k);
    let ideal_hits = relevant.len().min(k);
    let idcg: f64 = (0..ideal_hits).map(|i| 1.0 / ((i as f64) + 2.0).log2()).sum();
    let ndcg = if idcg > 0.0 { dcg / idcg } else { 1.0 };

    let unique_artists: HashSet<&str> = top_k.iter().map(|s| s.artist.as_str()).collect();
    let diversity = unique_artists.len() as f64 / top_k.len().max(1) as f64;
    let unique_ids: HashSet<&str> = ranked.iter().map(|s| s.id.as_str()).collect();
    let dup_rate = 1.0 - (unique_ids.len() as f64 / ranked.len().max(1) as f64);
    let novelty = top_k.iter().filter(|s| !history_ids.contains(&s.id)).count() as f64
        / top_k.len().max(1) as f64;
    let disliked_hits = ranked.iter().filter(|s| disliked.contains(&s.id)).count();
    let lang_ok = if seed_lang == TrackLanguage::Unknown {
        top_k.len()
    } else {
        top_k
            .iter()
            .filter(|s| {
                let l = detect_track_language(&s.title, &s.artist);
                l == TrackLanguage::Unknown || l == seed_lang
            })
            .count()
    };
    let lang_consistency = lang_ok as f64 / top_k.len().max(1) as f64;

    assert_eq!(disliked_hits, 0, "{profile_name}: disliked item leaked!");
    assert_eq!(dup_rate, 0.0, "{profile_name}: duplicate item leaked!");
    eprintln!(
        "rec_eval[{profile_name}]: P@{k}={precision:.2} R@{k}={recall:.2} NDCG@{k}={ndcg:.2} diversity={diversity:.2} lang={lang_consistency:.2} novelty={novelty:.2} latency={latency_ms:.3}ms"
    );
}

#[test]
fn evaluates_eight_synthetic_listener_profiles_chronologically() {
    let now = 1_760_000_000i64;

    // 1. Kannada-focused listener
    let kn_seed = mk("kn0", "KGF Theme (Kannada)", "Ravi Basrur", 210);
    let kn_hist = vec![
        mk("kn1", "Kantara Varaha Roopam Kannada", "Charan Raj", 240),
        mk("kn2", "Sandalwood Melody", "Sanjith Hegde", 200),
    ];
    let kn_events: Vec<TasteEvent> = kn_hist
        .iter()
        .enumerate()
        .map(|(i, s)| TasteEvent::new(s, TasteSignalKind::CompleteHigh, None, now - 600 - i as i64 * 100))
        .collect();
    let kn_snap = compute_adaptive_snapshot(&kn_events, now);
    let kn_cands = vec![
        mk("kn3", "Kannada Love Song", "Vijay Prakash", 210),
        mk("kn4", "Sandalwood Beats", "Raghu Dixit", 200),
        mk("hi_bad", "Tum Hi Ho", "Arijit Singh", 250),
        mk("kn5", "Kannada Acoustic", "Sanjith Hegde", 195),
        mk("junk_tut", "Guitar Tutorial How To Play", "Teacher", 300),
        mk("kn6", "KGF Chapter 2 Kannada", "Ravi Basrur", 220),
        mk("kn7", "Kantara Soul Kannada", "Charan Raj", 205),
    ];
    let t0 = Instant::now();
    let (kn_rank, _) = fuse_dual_graph_mix(
        kn_cands, vec![], vec![], vec![], vec![], &kn_seed,
        RecommendationMode::AdaptiveTasteMix, &kn_snap,
        &HashSet::new(), &HashSet::new(), &HashSet::new(), false, 5,
    );
    let kn_rel: HashSet<&str> = ["kn3", "kn4", "kn5", "kn6", "kn7"].into_iter().collect();
    eval_metrics("kannada", &kn_rank, &kn_rel, &HashSet::new(), &HashSet::new(), TrackLanguage::Kannada, 5, t0.elapsed().as_secs_f64() * 1000.0);
    assert!(kn_rank.iter().all(|s| s.id != "junk_tut" && s.id != "hi_bad"));

    // 2. Tamil film listener (checks dislike suppression + duplicate collapse)
    let ta_seed = mk("ta0", "Pavazha Malli", "Sai Abhyankkar", 240);
    let ta_disliked = mk("ta_dis", "Skip Me Forever", "Anirudh", 200);
    let ta_events = vec![
        TasteEvent::new(&mk("ta1", "Oorum Blood", "Sai Abhyankkar", 210), TasteSignalKind::Like, None, now - 500),
        TasteEvent::new(&ta_disliked, TasteSignalKind::Dislike, None, now - 200),
    ];
    let ta_snap = compute_adaptive_snapshot(&ta_events, now);
    let ta_blocked: HashSet<String> = ["ta_dis".into()].into_iter().collect();
    let ta_cands = vec![
        ta_disliked.clone(),
        mk("ta2", "Aasa Kooda (Official Video)", "Sai Abhyankkar", 210),
        mk("ta2_dup", "Aasa Kooda (Lyric Video)", "Sai Abhyankkar", 210),
        mk("ta3", "Vikram Title", "Anirudh", 220),
        mk("ta4", "Kaithi BGM", "Sam CS Tamil", 190),
        mk("ta5", "Katchi Sera", "Harris Jayaraj", 205),
        mk("ta6", "Leo Ordinary Person", "Yuvan", 215),
    ];
    let t1 = Instant::now();
    let (ta_rank, diag_ta) = fuse_dual_graph_mix(
        ta_cands, vec![], vec![], vec![], vec![], &ta_seed,
        RecommendationMode::AdaptiveTasteMix, &ta_snap,
        &ta_blocked, &HashSet::new(), &HashSet::new(), false, 5,
    );
    assert_eq!(diag_ta.deduped, 1);
    let ta_rel: HashSet<&str> = ["ta2", "ta3", "ta4", "ta5", "ta6"].into_iter().collect();
    eval_metrics("tamil", &ta_rank, &ta_rel, &ta_blocked, &HashSet::new(), TrackLanguage::Tamil, 5, t1.elapsed().as_secs_f64() * 1000.0);

    // 3. Hindi romantic listener
    let hi_seed = mk("hi0", "Tum Hi Ho", "Arijit Singh", 250);
    let hi_cands = vec![
        mk("hi1", "Khamoshiyan", "Arijit Singh", 240),
        mk("hi2", "Channa Mereya Hindi", "Pritam", 230),
        mk("hi3", "Raabta Bollywood", "Shreya Ghoshal", 210),
        mk("hi4", "Tera Ban Jaunga Hindi", "Jubin Nautiyal", 215),
        mk("hi5", "Kesariya Bollywood", "Amit Trivedi", 225),
        mk("ta_wrong", "Vikram Tamil", "Anirudh", 200),
    ];
    let t2 = Instant::now();
    let (hi_rank, _) = fuse_dual_graph_mix(
        hi_cands, vec![], vec![], vec![], vec![], &hi_seed,
        RecommendationMode::AdaptiveTasteMix, &compute_adaptive_snapshot(&[], now),
        &HashSet::new(), &HashSet::new(), &HashSet::new(), false, 5,
    );
    let hi_rel: HashSet<&str> = ["hi1", "hi2", "hi3", "hi4", "hi5"].into_iter().collect();
    eval_metrics("hindi_romantic", &hi_rank, &hi_rel, &HashSet::new(), &HashSet::new(), TrackLanguage::Hindi, 5, t2.elapsed().as_secs_f64() * 1000.0);

    // 4. English pop listener
    let en_seed = mk("en0", "Midnight City", "Synth Pop", 220);
    let en_cands = vec![
        mk("en1", "Neon Lights", "Nova", 200),
        mk("en2", "Sunset Drive", "Pulse", 210),
        mk("en3", "Starlight", "Echo", 195),
        mk("en4", "Golden Hour", "Verve", 205),
        mk("en5", "Skyline", "Drift", 215),
    ];
    let t3 = Instant::now();
    let (en_rank, _) = fuse_dual_graph_mix(
        en_cands, vec![], vec![], vec![], vec![], &en_seed,
        RecommendationMode::AdaptiveTasteMix, &compute_adaptive_snapshot(&[], now),
        &HashSet::new(), &HashSet::new(), &HashSet::new(), false, 5,
    );
    let en_rel: HashSet<&str> = ["en1", "en2", "en3", "en4", "en5"].into_iter().collect();
    eval_metrics("english_pop", &en_rank, &en_rel, &HashSet::new(), &HashSet::new(), TrackLanguage::Unknown, 5, t3.elapsed().as_secs_f64() * 1000.0);

    // 5. Multilingual listener (allows 1-in-6 controlled crossover from RDMM)
    let ml_seed = mk("ml0", "Tamil Vibe", "Anirudh", 200);
    let ml_web = (1..=6)
        .map(|i| mk(&format!("ml_ta_{i}"), &format!("Tamil Hit {i}"), &format!("Composer {i}"), 200))
        .collect();
    let ml_rdmm = vec![mk("ml_kn_fav", "Kannada Classic Fav", "Vijay Prakash", 210)];
    let t4 = Instant::now();
    let (ml_rank, ml_diag) = fuse_dual_graph_mix(
        ml_web, vec![], vec![], ml_rdmm, vec![], &ml_seed,
        RecommendationMode::AdaptiveTasteMix, &compute_adaptive_snapshot(&[], now),
        &HashSet::new(), &HashSet::new(), &HashSet::new(), true, 6,
    );
    assert_eq!(ml_diag.crossover_count, 1);
    let ml_rel: HashSet<&str> = ["ml_ta_1", "ml_ta_2", "ml_ta_3", "ml_ta_4", "ml_kn_fav"].into_iter().collect();
    eval_metrics("multilingual", &ml_rank, &ml_rel, &HashSet::new(), &HashSet::new(), TrackLanguage::Unknown, 5, t4.elapsed().as_secs_f64() * 1000.0);

    // 6. Instrumental listener (podcasts/white-noise filtered out cleanly)
    let ins_seed = mk("ins0", "Solo Piano Nocturne", "Pianist A", 210);
    let ins_cands = vec![
        mk("ins1", "Cello Suite", "Cellist B", 220),
        mk("ins2", "Ambient Guitar", "Guitarist C", 200),
        mk("ins3", "White Noise Sleep Sounds", "Sleep Co", 300),
        mk("ins4", "Violin Etude", "Violinist D", 210),
        mk("ins5", "Flute Dawn", "Flutist E", 195),
        mk("ins6", "String Quartet", "Ensemble F", 230),
    ];
    let t5 = Instant::now();
    let (ins_rank, _) = fuse_dual_graph_mix(
        ins_cands, vec![], vec![], vec![], vec![], &ins_seed,
        RecommendationMode::AdaptiveTasteMix, &compute_adaptive_snapshot(&[], now),
        &HashSet::new(), &HashSet::new(), &HashSet::new(), false, 5,
    );
    assert!(ins_rank.iter().all(|s| s.id != "ins3"));
    let ins_rel: HashSet<&str> = ["ins1", "ins2", "ins4", "ins5", "ins6"].into_iter().collect();
    eval_metrics("instrumental", &ins_rank, &ins_rel, &HashSet::new(), &HashSet::new(), TrackLanguage::Unknown, 5, t5.elapsed().as_secs_f64() * 1000.0);

    // 7. Cold-start (zero history)
    let cs_seed = mk("cs0", "First Track", "New Artist", 200);
    let cs_cands: Vec<Song> = (1..=6)
        .map(|i| mk(&format!("cs{i}"), &format!("Song {i}"), &format!("Artist {i}"), 200))
        .collect();
    let t6 = Instant::now();
    let (cs_rank, _) = fuse_dual_graph_mix(
        cs_cands, vec![], vec![], vec![], vec![], &cs_seed,
        RecommendationMode::AdaptiveTasteMix, &compute_adaptive_snapshot(&[], now),
        &HashSet::new(), &HashSet::new(), &HashSet::new(), false, 5,
    );
    let cs_rel: HashSet<&str> = ["cs1", "cs2", "cs3", "cs4", "cs5"].into_iter().collect();
    eval_metrics("cold_start", &cs_rank, &cs_rel, &HashSet::new(), &HashSet::new(), TrackLanguage::Unknown, 5, t6.elapsed().as_secs_f64() * 1000.0);

    // 8. Shifting-taste chronological test (future events never affect past snapshot!)
    let old_song = mk("old1", "Old Acoustic Song", "Old Singer", 200);
    let new_song = mk("new1", "New Fast Rap", "New MC", 200);
    let past_events = vec![TasteEvent::new(&old_song, TasteSignalKind::Like, None, now - 40 * 86_400)];
    let past_snap = compute_adaptive_snapshot(&past_events, now - 30 * 86_400);
    assert!(past_snap.dominant_seed.as_ref().map(|s| s.id.as_str()) == Some("old1"));
    assert!(!past_snap.track_scores.contains_key("new1"));

    let mut present_events = past_events;
    present_events.push(TasteEvent::new(&new_song, TasteSignalKind::CompleteHigh, None, now - 120));
    present_events.push(TasteEvent::new(&new_song, TasteSignalKind::Replay1h, None, now - 60));
    let present_snap = compute_adaptive_snapshot(&present_events, now);
    assert_eq!(present_snap.dominant_seed.as_ref().map(|s| s.id.as_str()), Some("new1"));
    assert!(present_snap.track_scores["new1"] > present_snap.track_scores["old1"]);
    eprintln!("rec_eval[shifting_taste]: pivot verified (old_score={:.2} < new_score={:.2})", present_snap.track_scores["old1"], present_snap.track_scores["new1"]);
}

#[tokio::test]
async fn reset_taste_isolation_and_manual_queue_priority_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();
    let liked = mk("keep_1", "Saved Fav", "Artist Keep", 200);
    core.toggle_like(&liked).unwrap();
    core.create_playlist("Keep List", std::slice::from_ref(&liked)).unwrap();

    // Reset taste profile clears taste_events while preserving likes & playlists
    core.reset_taste_profile().await.unwrap();
    assert!(core.cache.db.list_taste_events(10).unwrap().is_empty());
    assert_eq!(core.list_liked().unwrap().len(), 1);
    assert_eq!(core.list_playlists().unwrap().len(), 1);

    // Account scopes remain strictly isolated
    let a = LocalAuthState { cookie: Some("SAPISID=aaa; SID=s1".into()), ..Default::default() };
    let b = LocalAuthState { cookie: Some("SAPISID=bbb; SID=s2".into()), ..Default::default() };
    assert_ne!(account_scope_key(&a), account_scope_key(&b));

    // Tier-2 early-skip reranking never alters Tier-1 manual queue ordering
    let m1 = mk("m1", "Pinned Next", "Manual Artist", 200);
    let mut items = vec![
        mk("cur", "Skipped", "BadArtist", 200),
        mk("t2_bad", "Same Bad Artist", "BadArtist", 200),
        mk("t2_good", "Fresh Good", "GoodArtist", 200),
    ];
    let events = vec![TasteEvent::new(&items[2], TasteSignalKind::CompleteHigh, None, 1_760_000_000)];
    let snap = compute_adaptive_snapshot(&events, 1_760_000_010);
    let skipped_item = items[0].clone();
    rerank_tier2_on_skip(&mut items, 0, &skipped_item, &snap);
    assert_eq!(items[1].id, "t2_good");
    assert_eq!(items[2].id, "t2_bad");

    core.play_queue(items, 0).await.unwrap();
    let q = core.play_next(m1).await;
    assert_eq!(q.manual_queue.first().map(|s| s.id.as_str()), Some("m1"));
}
