# Recommendation Engine (`v2.0.0`)

SanjeVibe runs lightweight, local-first pure-Rust online preference learning with zero ML runtimes or external AI services.

## Signal Collection & Outcome Isolation

- `PlaybackOutcome` explicitly separates preference endings (`Completed`, `IntentionalSkip`) from non-preference endings (`Failure`, `Cancelled`, `RapidBrowse`, `NetworkDrop`, `Seek`, `Shutdown`), which always map to `None`.
- `from_playback_progress()` rejects `NaN`/negative durations and durations under `3.0 s`.
- `PlaybackOutcome::Completed` floors at `CompleteLow` so short/near-end completions never generate skip penalties.
- Play counts, `Replay1h`/`Replay24h`, transitions, and `recent_played_ids` are recorded only after advancing playback (`>= 3.0 s` / `>= 30.0 s` measured by monotonic `Instant` delta on `q.current_track()`).
- Gapless AutoMix transitions flush `Completed` for the outgoing track before resetting accumulators.
- `rerank_tier2_on_skip()` runs only on AutoPlay/Mix queues (`mix_title.is_some()`), preserving user playlists and albums verbatim.

## Ranking, Diversity & Language Coherence

- Sparse blended long-term (65% 7-day / 35% 30-day decay) and session (6 h window) vectors score candidates with positive-affinity cosine similarity `[0.0, 1.0]`.
- `extract_track_clusters()` preserves Indic Unicode combining marks (`0x0900..=0x0DFF`) so Kannada, Tamil, Telugu, Hindi, and Malayalam words remain intact.
- `detect_track_language()`, `prefers_remixes_or_live`, `is_autoplay_junk()`, and `is_unwanted_remix()` use word-boundary phrase matching, preventing false positives on titles like *How to Save a Life*, *Chain Reaction*, *Alive*, *Warm*, or *Remastered*.
- `is_song_excluded()` matches normalized exact artists against `split_artists()` (including `feat.`/`ft.`/`x` delimiters).
- `is_multilanguage_profile()` requires at least 2 tracks in each of 2+ distinct languages before enabling crossover.
- `canonical_track_key()` strips `" - topic"` and common upload noise so re-uploads and recently played variants deduplicate cleanly.
- MMR diversification applies `lambda` directly from clamped `exploration_ratio` (`0.0..=0.5`, default `0.20`) with a monolingual guard inside the relaxed fallback.

## Automated Evaluation (`crates/sanjevibe-core/tests/recommendation_eval.rs`)

Measured on `v2.0.0` (debug build, synthetic fixtures — validates ranking math, decay, isolation, and anti-spam rules; distinct from real-world listener satisfaction):

- 9 ranked synthetic listener profiles (Kannada, Tamil, Telugu, Hindi, English, Multilingual, Multilingual Pivot, Instrumental, Cold Start): `P@5 = 1.00`, `R@5 = 1.00`, `NDCG@5 = 1.00`, `diversity = 1.00`, `lang = 1.00`, `novelty = 1.00` (`0.87–1.65 ms`).
- Shifting-taste pivot: `old_score = 0.53 < new_score = 3.40`.
- Exploration sweep (`unique artists` in top 4): `[(0.0, 2), (0.1, 4), (0.2, 4), (0.35, 4), (0.5, 4)]`.
