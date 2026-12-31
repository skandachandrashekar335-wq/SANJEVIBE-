// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Chronological recommendation & AutoPlay V2 evaluation harness across 10 synthetic
//! listener archetypes. Measures Precision@K, Recall@K, NDCG@K, artist diversity,
//! language consistency, duplicate rate, novelty, disliked rate, and latency.
//!
//! Note: Synthetic metrics validate ranking math, decay, isolation, and anti-spam rules;
//! they are explicitly distinct from real-world listener satisfaction.

use sanjevibe_core::innertube::auth::account_scope_key;
use sanjevibe_core::models::{LocalAuthState, Song};
use sanjevibe_core::taste::{
    canonical_track_key, compute_adaptive_snapshot, detect_track_language, fuse_dual_graph_mix,
    is_autoplay_junk, is_multilanguage_profile, is_unwanted_remix, rerank_tier2_on_skip,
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
            let rel = if relevant.contains(s.id.as_str()) {
                1.0
            } else {
                0.0
            };
            rel / ((i as f64) + 2.0).log2()
        })
        .sum()
}

#[allow(clippy::too_many_arguments)]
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
    let hits = top_k
        .iter()
        .filter(|s| relevant.contains(s.id.as_str()))
        .count();
    let precision = hits as f64 / k.max(1) as f64;
    let recall = if relevant.is_empty() {
        1.0
    } else {
        hits as f64 / relevant.len().min(k).max(1) as f64
    };
    let dcg = dcg_at_k(ranked, relevant, k);
    let ideal_hits = relevant.len().min(k);
    let idcg: f64 = (0..ideal_hits)
        .map(|i| 1.0 / ((i as f64) + 2.0).log2())
        .sum();
    let ndcg = if idcg > 0.0 { dcg / idcg } else { 1.0 };

    let unique_artists: HashSet<&str> = top_k.iter().map(|s| s.artist.as_str()).collect();
    let diversity = unique_artists.len() as f64 / top_k.len().max(1) as f64;
    let unique_ids: HashSet<&str> = ranked.iter().map(|s| s.id.as_str()).collect();
    let dup_rate = 1.0 - (unique_ids.len() as f64 / ranked.len().max(1) as f64);
    let novelty = top_k
        .iter()
        .filter(|s| !history_ids.contains(&s.id))
        .count() as f64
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
    assert!(
        precision >= 0.8,
        "{profile_name}: Precision@{k} below threshold: {precision:.2}"
    );
    assert!(
        ndcg >= 0.8,
        "{profile_name}: NDCG@{k} below threshold: {ndcg:.2}"
    );
    assert!(
        lang_consistency >= 0.8,
        "{profile_name}: language consistency below threshold: {lang_consistency:.2}"
    );
    assert!(
        latency_ms < 25.0,
        "{profile_name}: ranking latency too high: {latency_ms:.3}ms"
    );
    eprintln!(
        "rec_eval[{profile_name}]: P@{k}={precision:.2} R@{k}={recall:.2} NDCG@{k}={ndcg:.2} diversity={diversity:.2} lang={lang_consistency:.2} novelty={novelty:.2} latency={latency_ms:.3}ms"
    );
}

#[test]
fn evaluates_eight_synthetic_listener_profiles_chronologically() {
    let now = 1_760_000_000i64;

    // 1. Kannada-focused listener
    let kn_seed = mk("kn0", "KGF Theme (Kannada)", "Ravi Basrur", 210);
    let kn_hist = [
        mk("kn1", "Kantara Varaha Roopam Kannada", "Charan Raj", 240),
        mk("kn2", "Sandalwood Melody", "Sanjith Hegde", 200),
    ];
    let kn_events: Vec<TasteEvent> = kn_hist
        .iter()
        .enumerate()
        .map(|(i, s)| {
            TasteEvent::new(
                s,
                TasteSignalKind::CompleteHigh,
                None,
                now - 600 - i as i64 * 100,
            )
        })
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
        kn_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &kn_seed,
        RecommendationMode::AdaptiveTasteMix,
        &kn_snap,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let kn_rel: HashSet<&str> = ["kn3", "kn4", "kn5", "kn6", "kn7"].into_iter().collect();
    eval_metrics(
        "kannada",
        &kn_rank,
        &kn_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Kannada,
        5,
        t0.elapsed().as_secs_f64() * 1000.0,
    );
    assert!(kn_rank
        .iter()
        .all(|s| s.id != "junk_tut" && s.id != "hi_bad"));

    // 2. Tamil film listener (checks dislike suppression + duplicate collapse)
    let ta_seed = mk("ta0", "Pavazha Malli", "Sai Abhyankkar", 240);
    let ta_disliked = mk("ta_dis", "Skip Me Forever", "Anirudh", 200);
    let ta_events = vec![
        TasteEvent::new(
            &mk("ta1", "Oorum Blood", "Sai Abhyankkar", 210),
            TasteSignalKind::Like,
            None,
            now - 500,
        ),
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
        ta_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &ta_seed,
        RecommendationMode::AdaptiveTasteMix,
        &ta_snap,
        &ta_blocked,
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    assert_eq!(diag_ta.deduped, 1);
    let ta_rel: HashSet<&str> = ["ta2", "ta3", "ta4", "ta5", "ta6"].into_iter().collect();
    eval_metrics(
        "tamil",
        &ta_rank,
        &ta_rel,
        &ta_blocked,
        &HashSet::new(),
        TrackLanguage::Tamil,
        5,
        t1.elapsed().as_secs_f64() * 1000.0,
    );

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
        hi_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &hi_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let hi_rel: HashSet<&str> = ["hi1", "hi2", "hi3", "hi4", "hi5"].into_iter().collect();
    eval_metrics(
        "hindi_romantic",
        &hi_rank,
        &hi_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Hindi,
        5,
        t2.elapsed().as_secs_f64() * 1000.0,
    );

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
        en_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &en_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let en_rel: HashSet<&str> = ["en1", "en2", "en3", "en4", "en5"].into_iter().collect();
    eval_metrics(
        "english_pop",
        &en_rank,
        &en_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Unknown,
        5,
        t3.elapsed().as_secs_f64() * 1000.0,
    );

    // 5. Multilingual listener (allows 1-in-6 controlled crossover from RDMM)
    let ml_seed = mk("ml0", "Tamil Vibe", "Anirudh", 200);
    let ml_web = (1..=6)
        .map(|i| {
            mk(
                &format!("ml_ta_{i}"),
                &format!("Tamil Hit {i}"),
                &format!("Composer {i}"),
                200,
            )
        })
        .collect();
    let ml_rdmm = vec![mk("ml_kn_fav", "Kannada Classic Fav", "Vijay Prakash", 210)];
    let t4 = Instant::now();
    let (ml_rank, ml_diag) = fuse_dual_graph_mix(
        ml_web,
        vec![],
        vec![],
        ml_rdmm,
        vec![],
        &ml_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        true,
        6,
    );
    assert_eq!(ml_diag.crossover_count, 1);
    let ml_rel: HashSet<&str> = ["ml_ta_1", "ml_ta_2", "ml_ta_3", "ml_ta_4", "ml_kn_fav"]
        .into_iter()
        .collect();
    eval_metrics(
        "multilingual",
        &ml_rank,
        &ml_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Unknown,
        5,
        t4.elapsed().as_secs_f64() * 1000.0,
    );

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
        ins_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &ins_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    assert!(ins_rank.iter().all(|s| s.id != "ins3"));
    let ins_rel: HashSet<&str> = ["ins1", "ins2", "ins4", "ins5", "ins6"]
        .into_iter()
        .collect();
    eval_metrics(
        "instrumental",
        &ins_rank,
        &ins_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Unknown,
        5,
        t5.elapsed().as_secs_f64() * 1000.0,
    );

    // 7. Cold-start (zero history)
    let cs_seed = mk("cs0", "First Track", "New Artist", 200);
    let cs_cands: Vec<Song> = (1..=6)
        .map(|i| {
            mk(
                &format!("cs{i}"),
                &format!("Song {i}"),
                &format!("Artist {i}"),
                200,
            )
        })
        .collect();
    let t6 = Instant::now();
    let (cs_rank, _) = fuse_dual_graph_mix(
        cs_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &cs_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let cs_rel: HashSet<&str> = ["cs1", "cs2", "cs3", "cs4", "cs5"].into_iter().collect();
    eval_metrics(
        "cold_start",
        &cs_rank,
        &cs_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Unknown,
        5,
        t6.elapsed().as_secs_f64() * 1000.0,
    );

    // 8. Shifting-taste chronological test (future events never affect past snapshot!)
    let old_song = mk("old1", "Old Acoustic Song", "Old Singer", 200);
    let new_song = mk("new1", "New Fast Rap", "New MC", 200);
    let past_events = vec![TasteEvent::new(
        &old_song,
        TasteSignalKind::Like,
        None,
        now - 40 * 86_400,
    )];
    let past_snap = compute_adaptive_snapshot(&past_events, now - 30 * 86_400);
    // Events older than 6h never become active dominant_seed, while retaining decayed score.
    assert!(past_snap.dominant_seed.is_none());
    assert!(past_snap.track_scores.get("old1").copied().unwrap_or(0.0) > 0.0);
    assert!(!past_snap.track_scores.contains_key("new1"));

    let mut present_events = past_events;
    present_events.push(TasteEvent::new(
        &new_song,
        TasteSignalKind::CompleteHigh,
        None,
        now - 120,
    ));
    present_events.push(TasteEvent::new(
        &new_song,
        TasteSignalKind::Replay1h,
        None,
        now - 60,
    ));
    let present_snap = compute_adaptive_snapshot(&present_events, now);
    assert_eq!(
        present_snap.dominant_seed.as_ref().map(|s| s.id.as_str()),
        Some("new1")
    );
    assert!(present_snap.track_scores["new1"] > present_snap.track_scores["old1"]);
    eprintln!(
        "rec_eval[shifting_taste]: pivot verified (old_score={:.2} < new_score={:.2})",
        present_snap.track_scores["old1"], present_snap.track_scores["new1"]
    );

    // 9. Telugu film listener
    let te_seed = mk("te0", "Devara Part 1 Telugu", "Thaman", 220);
    let te_cands = vec![
        mk("te1", "Pushpa Title Telugu", "Devi Sri Prasad", 215),
        mk("te2", "RRR Naatu Telugu", "Keeravani", 225),
        mk("hi_te_bad", "Tum Hi Ho", "Arijit Singh", 250),
        mk("te3", "Tollywood Beat", "Ram Miriyala", 205),
        mk("te4", "Telugu Folk", "Mangli", 200),
        mk("te5", "Devara Theme", "Thaman", 210),
        mk("te_junk", "Telugu Song Status Video", "Fan Page", 120),
    ];
    let t_te = Instant::now();
    let (te_rank, _) = fuse_dual_graph_mix(
        te_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &te_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let te_rel: HashSet<&str> = ["te1", "te2", "te3", "te4", "te5"].into_iter().collect();
    eval_metrics(
        "telugu",
        &te_rank,
        &te_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Telugu,
        5,
        t_te.elapsed().as_secs_f64() * 1000.0,
    );
    assert!(te_rank
        .iter()
        .all(|s| s.id != "te_junk" && s.id != "hi_te_bad"));

    // 10. Malayalam film listener
    let ml_m_seed = mk("mly0", "Aavesham Theme Malayalam", "Sushin Shyam", 215);
    let ml_m_cands = vec![
        mk("mly1", "Premam Melody Malayalam", "Jakes Bejoy", 220),
        mk("mly2", "Mollywood Acoustic", "Hesham Abdul", 210),
        mk("ta_mly_bad", "Vikram Tamil", "Anirudh", 200),
        mk("mly3", "Kerala Dawn", "Vineeth Sreenivasan", 205),
        mk("mly4", "Malayalam Classic", "K.S. Chithra", 230),
        mk("mly5", "Backwaters", "Yesudas", 225),
        mk("mly_junk", "Malayalam Karaoke Version", "Karaoke", 210),
    ];
    let t_mly = Instant::now();
    let (mly_rank, _) = fuse_dual_graph_mix(
        ml_m_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &ml_m_seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], now),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let mly_rel: HashSet<&str> = ["mly1", "mly2", "mly3", "mly4", "mly5"]
        .into_iter()
        .collect();
    eval_metrics(
        "malayalam",
        &mly_rank,
        &mly_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Malayalam,
        5,
        t_mly.elapsed().as_secs_f64() * 1000.0,
    );
    assert!(mly_rank
        .iter()
        .all(|s| s.id != "mly_junk" && s.id != "ta_mly_bad"));
}

#[test]
fn multilingual_pivot_switches_session_language_cleanly() {
    let now = 1_760_000_000i64;
    let mut history_songs = Vec::new();
    let mut events = Vec::new();
    // 12-track Kannada romantic session
    for i in 0..12 {
        let s = mk(
            &format!("kn_rom_{i}"),
            &format!("Kannada Romantic {i}"),
            if i % 2 == 0 {
                "Sanjith Hegde"
            } else {
                "Vijay Prakash"
            },
            210,
        );
        events.push(TasteEvent::new(
            &s,
            TasteSignalKind::CompleteHigh,
            None,
            now - 3_600 + i as i64 * 60,
        ));
        history_songs.push(s);
    }
    let before_pivot = compute_adaptive_snapshot(&events, now - 2_000);
    assert_eq!(
        before_pivot
            .dominant_seed
            .as_ref()
            .map(|s| detect_track_language(&s.title, &s.artist)),
        Some(TrackLanguage::Kannada)
    );

    // Mid-session pivot to Tamil & Hindi tracks
    let pivot_tracks = [
        mk("ta_piv_1", "Tamil Vibe One", "Anirudh", 205),
        mk("ta_piv_2", "Tamil Vibe Two", "Sai Abhyankkar", 215),
        mk("hi_piv_1", "Hindi Ballad One", "Arijit Singh", 240),
        mk("hi_piv_2", "Hindi Ballad Two", "Pritam", 230),
    ];
    for (i, s) in pivot_tracks.iter().enumerate() {
        events.push(TasteEvent::new(
            s,
            TasteSignalKind::CompleteHigh,
            None,
            now - 300 + i as i64 * 50,
        ));
        history_songs.push(s.clone());
    }
    events.push(TasteEvent::new(
        &pivot_tracks[3],
        TasteSignalKind::Replay1h,
        None,
        now - 30,
    ));

    assert!(is_multilanguage_profile(&history_songs));
    let after_pivot = compute_adaptive_snapshot(&events, now);
    assert_eq!(
        after_pivot.dominant_seed.as_ref().map(|s| s.id.as_str()),
        Some("hi_piv_2")
    );

    let hi_cands = vec![
        mk("hi_next_1", "Kesariya Hindi", "Pritam", 220),
        mk("hi_next_2", "Raabta Bollywood", "Arijit Singh", 215),
        mk("hi_next_3", "Channa Mereya Hindi", "Amit Trivedi", 230),
        mk("hi_next_4", "Tera Ban Jaunga Hindi", "Jubin Nautiyal", 210),
        mk("hi_next_5", "Khamoshiyan Hindi", "Shreya Ghoshal", 225),
        mk("kn_stale_1", "Kannada Old Track", "Ravi Basrur", 200),
    ];
    let t0 = Instant::now();
    let (ranked, _) = fuse_dual_graph_mix(
        hi_cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &pivot_tracks[3],
        RecommendationMode::AdaptiveTasteMix,
        &after_pivot,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        true,
        5,
    );
    let hi_rel: HashSet<&str> = [
        "hi_next_1",
        "hi_next_2",
        "hi_next_3",
        "hi_next_4",
        "hi_next_5",
    ]
    .into_iter()
    .collect();
    eval_metrics(
        "multilingual_pivot",
        &ranked,
        &hi_rel,
        &HashSet::new(),
        &HashSet::new(),
        TrackLanguage::Hindi,
        5,
        t0.elapsed().as_secs_f64() * 1000.0,
    );
}

#[test]
fn exploration_ratio_sweep_preserves_validity_and_increases_diversity() {
    let seed = mk("sw0", "Seed", "SeedArtist", 200);
    let make_cands = || {
        vec![
            mk("a1", "Alpha 1", "ArtA", 200),
            mk("a2", "Alpha 2", "ArtA", 200),
            mk("a3", "Alpha 3", "ArtA", 200),
            mk("a4", "Alpha 4", "ArtA", 200),
            mk("b1", "Beta 1", "ArtB", 200),
            mk("b2", "Beta 2", "ArtB", 200),
            mk("c1", "Gamma 1", "ArtC", 200),
            mk("d1", "Delta 1", "ArtD", 200),
        ]
    };

    let mut diversities = Vec::new();
    for ratio in [0.0f64, 0.1, 0.2, 0.35, 0.5] {
        let mut snap = compute_adaptive_snapshot(&[], 1_760_000_000);
        snap.exploration_ratio = ratio;
        let (ranked, diag) = fuse_dual_graph_mix(
            make_cands(),
            vec![],
            vec![],
            vec![],
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &snap,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            false,
            5,
        );
        assert_eq!(
            ranked.len(),
            5,
            "ratio={ratio}: expected full top-5 ranking"
        );
        assert_eq!(diag.final_count, 5);
        let unique_ids: HashSet<&str> = ranked.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            unique_ids.len(),
            5,
            "ratio={ratio}: duplicate ID in ranking"
        );
        let unique_artists: HashSet<&str> = ranked.iter().map(|s| s.artist.as_str()).collect();
        diversities.push((ratio, unique_artists.len()));
    }
    let div_zero = diversities.first().unwrap().1;
    let div_half = diversities.last().unwrap().1;
    assert!(
        div_half >= div_zero,
        "exploration_ratio=0.5 ({div_half}) must yield >= diversity than 0.0 ({div_zero})"
    );
    eprintln!("exploration_sweep: {diversities:?}");
}

#[test]
fn cross_upload_duplicate_suppression_handles_topic_and_recent_ids() {
    let seed = mk("s0", "Seed", "Other", 200);
    let played_orig = mk("orig_vid", "Rowdy Baby (Official Video)", "Dhanush", 210);
    let recent = HashSet::from([canonical_track_key(&played_orig)]);

    let cands = vec![
        mk("h1", "Hukum - Official Video", "Anirudh - Topic", 200),
        mk("h2", "Hukum - Lyrical", "Anirudh", 200),
        mk(
            "reupload_vid",
            "Rowdy Baby - Lyrical",
            "Dhanush - Topic",
            210,
        ),
        mk("fresh_1", "Badass", "Anirudh", 205),
    ];
    let (ranked, diag) = fuse_dual_graph_mix(
        cands,
        vec![],
        vec![],
        vec![],
        vec![],
        &seed,
        RecommendationMode::AdaptiveTasteMix,
        &compute_adaptive_snapshot(&[], 1_760_000_000),
        &HashSet::new(),
        &recent,
        &HashSet::new(),
        false,
        10,
    );
    assert_eq!(
        diag.deduped, 1,
        "expected Topic vs non-Topic duplicate collapsed"
    );
    let ids: Vec<&str> = ranked.iter().map(|s| s.id.as_str()).collect();
    assert!(
        !ids.contains(&"reupload_vid"),
        "recently played reupload must be suppressed"
    );
    assert!(
        ids.contains(&"h1") ^ ids.contains(&"h2"),
        "only one Hukum upload should remain"
    );
    assert!(ids.contains(&"fresh_1"));
}

#[test]
fn word_boundary_junk_remix_and_language_regressions() {
    assert!(!is_autoplay_junk(&mk(
        "wb1",
        "How to Save a Life",
        "The Fray",
        262
    )));
    assert!(!is_autoplay_junk(&mk(
        "wb2",
        "Chain Reaction",
        "Diana Ross",
        227
    )));

    let alive_song = mk("wb3", "Alive", "Indie Band", 210);
    let alive_snap = compute_adaptive_snapshot(
        &[TasteEvent::new(
            &alive_song,
            TasteSignalKind::CompleteHigh,
            None,
            1_760_000_000,
        )],
        1_760_000_060,
    );
    assert!(
        !alive_snap.prefers_remixes_or_live,
        "\"Alive\" must not trigger live/remix affinity"
    );

    assert_eq!(
        detect_track_language("Warm", "Indie Band"),
        TrackLanguage::Unknown
    );
    assert_eq!(
        detect_track_language("Remastered", "Rock Band"),
        TrackLanguage::Unknown
    );

    let dj_remix = mk("wb4", "Track DJ Remix", "DJ", 200);
    assert!(is_unwanted_remix(&dj_remix, false));
    assert!(!is_unwanted_remix(&dj_remix, true));

    let unplugged = mk("wb5", "Track (Official Unplugged)", "Artist", 210);
    assert!(!is_unwanted_remix(&unplugged, false));
    assert!(!is_autoplay_junk(&unplugged));
}

#[tokio::test]
async fn reset_taste_isolation_and_manual_queue_priority_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let core = SanjeVibeCore::new_headless(dir.path()).unwrap();
    let liked = mk("keep_1", "Saved Fav", "Artist Keep", 200);
    core.toggle_like(&liked).unwrap();
    core.create_playlist("Keep List", std::slice::from_ref(&liked))
        .unwrap();

    // Reset taste profile clears taste_events while preserving likes & playlists
    core.reset_taste_profile().await.unwrap();
    assert!(core.cache.db.list_taste_events(10).unwrap().is_empty());
    assert_eq!(core.list_liked().unwrap().len(), 1);
    assert_eq!(core.list_playlists().unwrap().len(), 1);

    // Account scopes remain strictly isolated
    let a = LocalAuthState {
        cookie: Some("SAPISID=aaa; SID=s1".into()),
        ..Default::default()
    };
    let b = LocalAuthState {
        cookie: Some("SAPISID=bbb; SID=s2".into()),
        ..Default::default()
    };
    assert_ne!(account_scope_key(&a), account_scope_key(&b));

    // Tier-2 early-skip reranking never alters Tier-1 manual queue ordering
    let m1 = mk("m1", "Pinned Next", "Manual Artist", 200);
    let mut items = vec![
        mk("cur", "Skipped", "BadArtist", 200),
        mk("t2_bad", "Same Bad Artist", "BadArtist", 200),
        mk("t2_good", "Fresh Good", "GoodArtist", 200),
    ];
    let events = vec![TasteEvent::new(
        &items[2],
        TasteSignalKind::CompleteHigh,
        None,
        1_760_000_000,
    )];
    let snap = compute_adaptive_snapshot(&events, 1_760_000_010);
    let skipped_item = items[0].clone();
    rerank_tier2_on_skip(&mut items, 0, &skipped_item, &snap);
    assert_eq!(items[1].id, "t2_good");
    assert_eq!(items[2].id, "t2_bad");

    core.play_queue(items, 0).await.unwrap();
    let q = core.play_next(m1).await;
    assert_eq!(q.manual_queue.first().map(|s| s.id.as_str()), Some("m1"));

    // Playlist-order preservation on skip: pinned manual track plays first, then remaining
    // playlist context tracks advance in exact original order without scrambling.
    let p_dir = tempfile::tempdir().unwrap();
    let p_core = SanjeVibeCore::new_headless(p_dir.path()).unwrap();
    let playlist = vec![
        mk("p0", "First", "Artist P", 200),
        mk("p1", "Second", "Artist P", 200),
        mk("p2", "Third", "Artist P", 200),
    ];
    p_core.play_queue(playlist, 0).await.unwrap();
    p_core.play_next(mk("pin", "Pinned", "Manual", 200)).await;
    let after_skip_1 = p_core.next_track().await.unwrap();
    assert_eq!(
        after_skip_1.track.as_ref().map(|s| s.id.as_str()),
        Some("pin")
    );
    let after_skip_2 = p_core.next_track().await.unwrap();
    assert_eq!(
        after_skip_2.track.as_ref().map(|s| s.id.as_str()),
        Some("p1")
    );
    let after_skip_3 = p_core.next_track().await.unwrap();
    assert_eq!(
        after_skip_3.track.as_ref().map(|s| s.id.as_str()),
        Some("p2")
    );
}

#[test]
fn held_out_noisy_catalog_compares_exact_order_vs_adaptive_mix() {
    let now = 1_760_000_000i64;
    let seed = mk("s0", "Mungaru Male Kannada", "Sonu Nigam", 250);

    let early_history = [
        mk("h1", "Anisuthide Kannada", "Sonu Nigam", 230),
        mk("h2", "Ninnindale", "Sonu Nigam", 240),
        mk("h3", "Belageddu Kannada", "Vijay Prakash", 210),
        mk("h4", "Sandalwood Acoustic", "Sanjith Hegde", 200),
        mk("h5", "Kannada Romantic", "Armaan Malik", 220),
        mk("h6", "Sapta Sagaradaache", "Charan Raj", 245),
        mk("h7", "Kantara Melody", "Charan Raj", 235),
    ];
    let mut events: Vec<TasteEvent> = early_history
        .iter()
        .enumerate()
        .map(|(i, s)| {
            TasteEvent::new(
                s,
                TasteSignalKind::CompleteHigh,
                None,
                now - 3600 + (i as i64) * 180,
            )
        })
        .collect();
    events.push(TasteEvent::new(
        &mk("skip_dj", "Mungaru Male DJ Remix", "Club Bootleg", 190),
        TasteSignalKind::EarlySkip,
        None,
        now - 1800,
    ));
    let snap = compute_adaptive_snapshot(&events, now);

    let held_out: HashSet<&str> = ["rel_1", "rel_2", "rel_3", "rel_4", "rel_5", "rel_6"]
        .into_iter()
        .collect();

    let noisy_radio = vec![
        mk("dj_1", "Sapta Sagaradaache DJ Remix", "DJ Mix", 210),
        mk("flood_1", "Random Track One", "Sonu Nigam", 200),
        mk("flood_2", "Random Track Two", "Sonu Nigam", 205),
        mk("flood_3", "Random Track Three", "Sonu Nigam", 208),
        mk("tut_1", "Guitar Tutorial How To Play", "Teacher", 320),
        mk("rel_1", "Ninna Danigaagi Kannada", "Vijay Prakash", 215),
        mk(
            "dup_h1",
            "Anisuthide Kannada - Lyrical",
            "Sonu Nigam - Topic",
            230,
        ),
        mk("wrong_1", "White Noise Rain Sleep", "Sleep Studio", 600),
        mk("rel_2", "Kannada Heartbeat", "Sanjith Hegde", 205),
        mk("rel_3", "Kantara Rain Melody", "Charan Raj", 240),
        mk("rel_4", "Sandalwood Strings", "Armaan Malik", 225),
        mk("rel_5", "Mungaru Breeze", "Raghu Dixit", 230),
        mk("rel_6", "Bangalore Nights Kannada", "Vasuki Vaibhav", 218),
        mk("dj_2", "Kannada Nonstop DJ Mix", "Club King", 420),
        mk("other_1", "Club Bass Boosted", "DJ X", 195),
    ];

    let mut recent_played = HashSet::new();
    recent_played.insert(early_history[0].id.clone());
    recent_played.insert(sanjevibe_core::taste::canonical_track_key(
        &early_history[0],
    ));

    let (exact_ranked, _) = fuse_dual_graph_mix(
        noisy_radio.clone(),
        vec![],
        vec![],
        vec![],
        vec![],
        &seed,
        RecommendationMode::ExactYoutubeOrder,
        &snap,
        &HashSet::new(),
        &recent_played,
        &HashSet::new(),
        false,
        10,
    );
    let (adapt_ranked, _) = fuse_dual_graph_mix(
        noisy_radio,
        vec![],
        vec![],
        vec![],
        vec![],
        &seed,
        RecommendationMode::AdaptiveTasteMix,
        &snap,
        &HashSet::new(),
        &recent_played,
        &HashSet::new(),
        false,
        10,
    );

    let hits = |xs: &[Song]| {
        xs.iter()
            .take(5)
            .filter(|s| held_out.contains(s.id.as_str()))
            .count()
    };
    let unique_artists = |xs: &[Song]| {
        xs.iter()
            .take(5)
            .map(|s| s.artist.as_str())
            .collect::<HashSet<_>>()
            .len()
    };
    let exact_hits = hits(&exact_ranked);
    let adapt_hits = hits(&adapt_ranked);
    let exact_recall = exact_hits as f64 / held_out.len() as f64;
    let adapt_recall = adapt_hits as f64 / held_out.len() as f64;
    let exact_div = unique_artists(&exact_ranked);
    let adapt_div = unique_artists(&adapt_ranked);
    assert!(
        adapt_ranked.iter().all(|s| s.id != "dup_h1"),
        "topic re-upload of recently played track leaked: {adapt_ranked:?}"
    );
    assert!(
        adapt_ranked
            .iter()
            .take(5)
            .all(|s| !s.id.starts_with("dj_") && s.id != "tut_1" && s.id != "wrong_1"),
        "junk/remix leaked into top 5: {:?}",
        adapt_ranked
            .iter()
            .take(5)
            .map(|s| &s.id)
            .collect::<Vec<_>>()
    );
    assert!(
        adapt_hits >= exact_hits,
        "adaptive should match or beat raw order on held-out noisy set ({adapt_hits} vs {exact_hits})"
    );
    assert!(
        adapt_div >= 3,
        "expected diverse artists in top 5, got {adapt_div}"
    );
    eprintln!(
        "held_out_ab: exact(hits@5={exact_hits}, R@5={exact_recall:.2}, artists={exact_div}) vs adaptive(hits@5={adapt_hits}, R@5={adapt_recall:.2}, artists={adapt_div})"
    );
}

#[test]
fn graduated_multisource_rrf_beats_single_source_noise_and_ignores_duplicates() {
    let seed = mk("seed", "Kannada Melody", "ArtSeed", 220);
    let snap = compute_adaptive_snapshot(&[], 1_760_000_000);
    let web_rd = vec![
        mk("single_dup_1", "Noisy Single Kannada", "ArtN", 200),
        mk(
            "single_dup_2",
            "Noisy Single Kannada (Lyrical)",
            "ArtN - Topic",
            200,
        ),
        mk("two_src", "Two Source Kannada", "ArtB", 205),
        mk("three_src", "Three Source Kannada", "ArtC", 210),
    ];
    let radio = vec![
        mk("three_src_r", "Three Source Kannada", "ArtC - Topic", 210),
        mk("two_src_r", "Two Source Kannada", "ArtB", 205),
    ];
    let related = vec![mk("three_src_rel", "Three Source Kannada", "ArtC", 210)];
    let (ranked, diag) = fuse_dual_graph_mix(
        web_rd,
        radio,
        related,
        vec![],
        vec![],
        &seed,
        RecommendationMode::AdaptiveTasteMix,
        &snap,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let ids: Vec<&str> = ranked.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids[0], "three_src",
        "3-source consensus track must lead: {ids:?}"
    );
    assert_eq!(
        ids[1], "two_src",
        "2-source consensus track must beat single-source dup: {ids:?}"
    );
    assert!(diag.deduped >= 1);
    assert_eq!(ids.len(), 3);
}

#[test]
fn contextual_duration_allows_interludes_and_classical_when_enabled() {
    use sanjevibe_core::taste::is_autoplay_junk_with_prefs;
    let interlude = mk("int1", "Album Interlude", "Composer", 45);
    let classical = mk("cl1", "Raga Yaman Full Concert", "Pandit Ji", 1_200);
    let teaser = mk("ts1", "Movie Official Teaser", "Studio", 45);
    let hour_loop = mk("lp1", "Rain 1 Hour Loop", "Sleep", 3_600);

    // Default strict mode rejects <60s and >720s
    assert!(is_autoplay_junk_with_prefs(&interlude, false));
    assert!(is_autoplay_junk_with_prefs(&classical, false));
    // Extended mode preserves legitimate interludes and classical pieces
    assert!(!is_autoplay_junk_with_prefs(&interlude, true));
    assert!(!is_autoplay_junk_with_prefs(&classical, true));
    // Spam/teasers/loops remain blocked even when extended mode is enabled
    assert!(is_autoplay_junk_with_prefs(&teaser, true));
    assert!(is_autoplay_junk_with_prefs(&hour_loop, true));
}

#[test]
fn graduated_skip_penalty_scales_from_single_to_repeated_skip() {
    use sanjevibe_core::taste::rerank_tier2_on_skip;
    let skipped = mk("sk1", "Song One", "ArtistX", 200);
    let same_artist = mk("sk2", "Song Two", "ArtistX", 200);
    // Rival sits 2.5 points below same_artist in baseline affinity:
    // - After a SINGLE skip (-2.0 penalty), same_artist stays ahead of rival.
    // - After REPEATED skips (cooled_down_artists => -4.0 penalty), rival jumps ahead.
    let mut single_snap = compute_adaptive_snapshot(&[], 1_760_000_000);
    single_snap.artist_scores.insert("artistx".into(), 6.0);
    single_snap.artist_scores.insert("artistrival".into(), 1.5);
    let rival = mk("rv1", "Song Rival", "ArtistRival", 200);

    let mut q_single = vec![skipped.clone(), same_artist.clone(), rival.clone()];
    rerank_tier2_on_skip(&mut q_single, 0, &skipped, &single_snap);
    assert_eq!(
        q_single[1].id, "sk2",
        "single skip should only gently demote"
    );

    let mut repeated_snap = single_snap;
    repeated_snap.cooled_down_artists.insert("artistx".into());
    let mut q_repeat = vec![skipped.clone(), same_artist, rival];
    rerank_tier2_on_skip(&mut q_repeat, 0, &skipped, &repeated_snap);
    assert_eq!(
        q_repeat[1].id, "rv1",
        "repeated skips must demote below rival"
    );
}

#[test]
fn ranker_wires_contextual_duration_and_distinguishes_balanced_vs_adaptive() {
    let now = 1_760_000_000i64;
    let seed = mk("s0", "Evening Raga", "ArtistA", 300);
    let concert = mk("cl_long", "Raga Yaman Full Concert", "Pandit Ji", 1_200);
    let loop_spam = mk("lp_spam", "Rain 1 Hour Loop", "Sleep", 3_600);
    let normal = mk("n1", "Evening Melody", "ArtistB", 220);

    // Without classical/extended history, 20-min concert is filtered out by default.
    let empty_snap = compute_adaptive_snapshot(&[], now);
    assert!(!empty_snap.prefers_extended_or_interludes);
    let (default_out, _) = fuse_dual_graph_mix(
        vec![concert.clone(), loop_spam.clone(), normal.clone()],
        vec![],
        vec![],
        vec![],
        vec![],
        &seed,
        RecommendationMode::AdaptiveTasteMix,
        &empty_snap,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    assert!(default_out
        .iter()
        .all(|s| s.id != "cl_long" && s.id != "lp_spam"));

    // With classical/extended listening history, 20-min concert survives while spam loop stays blocked.
    let events = vec![TasteEvent::new(
        &mk("hist_cl", "Morning Raga Instrumental", "Ustad Ji", 900),
        TasteSignalKind::CompleteHigh,
        None,
        now - 1_200,
    )];
    let classical_snap = compute_adaptive_snapshot(&events, now);
    assert!(classical_snap.prefers_extended_or_interludes);
    let (ext_out, _) = fuse_dual_graph_mix(
        vec![concert, loop_spam, normal],
        vec![],
        vec![],
        vec![],
        vec![],
        &seed,
        RecommendationMode::AdaptiveTasteMix,
        &classical_snap,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    assert!(ext_out.iter().any(|s| s.id == "cl_long"));
    assert!(ext_out.iter().all(|s| s.id != "lp_spam"));

    // Verify BalancedMix (affinity*0.25) vs AdaptiveTasteMix (affinity*0.65) meaningfully differ
    // when a personalized artist sits slightly lower in raw source order.
    let mut taste_snap = compute_adaptive_snapshot(&[], now);
    taste_snap.artist_scores.insert("favartist".into(), 5.0);
    let top_raw = mk("raw1", "Top Raw Track", "RawArtist", 210);
    let lower_fav = mk("fav1", "Liked Artist Track", "FavArtist", 210);
    let (balanced, _) = fuse_dual_graph_mix(
        vec![
            top_raw.clone(),
            mk("raw2", "Second Raw", "RawB", 200),
            mk("raw3", "Third Raw", "RawC", 200),
            mk("raw4", "Fourth Raw", "RawD", 200),
            lower_fav.clone(),
        ],
        vec![],
        vec![],
        vec![],
        vec![],
        &mk("seed_b", "Neutral Seed", "SeedArt", 200),
        RecommendationMode::BalancedMix,
        &taste_snap,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    let (adaptive, _) = fuse_dual_graph_mix(
        vec![
            top_raw,
            mk("raw2", "Second Raw", "RawB", 200),
            mk("raw3", "Third Raw", "RawC", 200),
            mk("raw4", "Fourth Raw", "RawD", 200),
            lower_fav,
        ],
        vec![],
        vec![],
        vec![],
        vec![],
        &mk("seed_b", "Neutral Seed", "SeedArt", 200),
        RecommendationMode::AdaptiveTasteMix,
        &taste_snap,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        false,
        5,
    );
    assert_eq!(balanced.len(), 5);
    assert_eq!(adaptive.len(), 5);
    assert_eq!(adaptive[0].id, "fav1");
}

#[test]
fn hundred_simulated_autoplay_transitions_never_loop_duplicate_or_stall() {
    let now = 1_760_000_000i64;
    let langs = [
        ("Kannada", "Sanjith Hegde"),
        ("Kannada", "Vijay Prakash"),
        ("Kannada", "Armaan Malik"),
        ("Kannada", "Shreya Ghoshal"),
        ("Kannada", "Sonu Nigam"),
        ("Kannada", "Rajesh Krishnan"),
    ];
    // Build a realistic 180-track catalog mixing clean songs, duplicates, junk, and remixes.
    let mut catalog = Vec::new();
    for i in 0..150 {
        let (lang, artist) = langs[i % langs.len()];
        catalog.push(mk(
            &format!("cat_{i}"),
            &format!("{lang} Melody {i}"),
            artist,
            190 + (i as u32 % 60),
        ));
    }
    for i in 0..15 {
        let (lang, artist) = langs[i % langs.len()];
        catalog.push(mk(
            &format!("dup_{i}"),
            &format!("{lang} Melody {i} (Lyrical)"),
            &format!("{artist} - Topic"),
            195,
        ));
    }
    for i in 0..10 {
        catalog.push(mk(
            &format!("junk_{i}"),
            &format!("Song {i} Reaction Video"),
            "Youtuber",
            420,
        ));
    }
    for i in 0..5 {
        catalog.push(mk(
            &format!("rmx_{i}"),
            &format!("Track {i} DJ Remix"),
            "DJ",
            200,
        ));
    }

    let mut recent = HashSet::new();
    let mut played_ids = HashSet::new();
    let mut seed = mk("seed_0", "Kannada Romantic Start", "Sanjith Hegde", 215);
    recent.insert(seed.id.clone());
    played_ids.insert(seed.id.clone());
    let snap = compute_adaptive_snapshot(&[], now);
    let mut failed_transitions = 0usize;
    let mut back_to_back_artist = 0usize;
    let mut last_artist = seed.artist.clone();

    for step in 0..100 {
        let (ranked, _) = fuse_dual_graph_mix(
            catalog.clone(),
            vec![],
            vec![],
            vec![],
            vec![],
            &seed,
            RecommendationMode::AdaptiveTasteMix,
            &snap,
            &HashSet::new(),
            &recent,
            &HashSet::new(),
            false,
            5,
        );
        let Some(next) = ranked.into_iter().next() else {
            failed_transitions += 1;
            break;
        };
        assert!(!next.id.starts_with("junk_"), "junk leaked at step {step}");
        assert!(
            !next.id.starts_with("dup_"),
            "canonical dup leaked at step {step}"
        );
        assert!(
            !next.id.starts_with("rmx_"),
            "unwanted remix leaked at step {step}"
        );
        assert!(
            played_ids.insert(next.id.clone()),
            "AutoPlay repeated track {} at step {step}",
            next.id
        );
        if next.artist == last_artist {
            back_to_back_artist += 1;
        }
        last_artist = next.artist.clone();
        recent.insert(next.id.clone());
        seed = next;
    }

    assert_eq!(
        failed_transitions, 0,
        "AutoPlay stalled before 100 transitions"
    );
    assert_eq!(played_ids.len(), 101);
    assert_eq!(
        back_to_back_artist, 0,
        "expected zero back-to-back identical artists with 6 diverse artists available"
    );
}
