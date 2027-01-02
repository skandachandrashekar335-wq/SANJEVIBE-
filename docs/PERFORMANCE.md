# SanjeVibe Performance Engineering Report

## 1. Profiling Methodology

- **Tooling:** `@el4cteo/fast-anything@4.5.1` (development-only global CLI, never bundled in `package.json` or production artifacts), `cargo test --release` with `CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=1`, and `bash scripts/verify-reliability.sh`.
- **Compilation isolation:** All Rust timing comparisons were collected against precompiled optimized release test binaries (`perf_bench`, `perf_latency`, `recommendation_eval`) so Cargo compilation time is never counted as application latency.
- **Repeated runs:** Release `perf_bench` was measured across 5 repeated runs via `fast find --resources` (reporting median and range), alongside per-stage timings printed by `--nocapture`.

## 2. Hardware & Environment

| Component | Version / Spec |
| :--- | :--- |
| Architecture / CPU | `arm64` / Apple M5 |
| OS | macOS 27.3.1 |
| Rust toolchain | `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| Node.js | `v26.14.0` |
| Profiler | `@el4cteo/fast-anything` `4.5.1` (`fast doctor` all green) |
| Baseline commit | `d5d0af8` (`rebuild/rust-session-engine`) |
| `target/` size | `7.3 GiB` |

## 3. Baseline Measurements (`d5d0af8`)

- **`perf_bench --nocapture` (release):**
  - `filter_10k=42.54ms`, `rank_3.5k=25.58ms`, `art_1k=0.72ms`, `eq_140=0.03ms`, `csv_500=0.17ms` (`0.07s` total).
  - `fast find --resources` (5 runs): **Elapsed median `71.5 ms`** (`71.3..71.9 ms`), **CPU `70.6 ms`** (`70.3..70.9 ms`), **Peak RAM `13.0 MiB`** (`13.0..13.1 MiB`).
  - `filter_10k` + `rank_3.5k` accounted for **96.5%** of total `perf_bench` execution time.
- **`recommendation_eval --nocapture` (release):**
  - Total: `0.25s` (`kannada=1.010ms`, `multilingual_pivot=0.607ms`, `tamil=0.304ms`, `hindi_romantic=0.309ms`, `telugu=0.275ms`, `malayalam=0.317ms`, `cold_start=0.178ms`).
  - `fast find`: **`238.3 ms`**, **`258.1 ms` CPU**, **`10.5 MiB` RAM**.
- **Frontend unit suite (`node --experimental-strip-types --test src/lib/*.test.ts`):**
  - `fast find`: `200.0 ms`, `933.8 ms` CPU, `74.0 MiB` RAM. Flagged hotspot #2: `src/lib/v11-helpers.ts:79 filterAndSortLibraryTracks` (`2.6%`, `5.2 ms`) from per-comparison `localeCompare` collator creation.
- **Physical device (`adb devices -l`):** No Android device connected during this profiling pass; physical-device PSS/telemetry deltas remain pending hardware attachment.

## 4. Confirmed Bottlenecks & Optimizations Implemented

1. **Single-pass regex junk/remix/language matching (`crates/sanjevibe-core/src/taste/filter.rs`, `mod.rs`):**
   - Replaced per-track `format!("{} {}", title, artist).to_lowercase()` + 60+ `has_word_phrase` linear scans + per-track `HashSet<&str>` token allocation in `is_autoplay_junk_with_prefs` and `is_unwanted_remix` with `OnceLock<Regex>` (`(?i)(?:^|[^[:alnum:]])...(?:$|[^[:alnum:]])`) and zero-alloc ASCII token checks.
   - Replaced `format!("{title} {artist}").to_lowercase()` + ~105 `has_word_phrase` scans in `detect_track_language` with direct Unicode-script char iteration and 5 `OnceLock<Regex>` matchers.
2. **Zero-alloc canonical track key & O(1) exclusion lookup (`taste/filter.rs`, `taste/mod.rs`, `taste/ranker.rs`):**
   - Added `write_canonical_track_key` with a fast-path bracket skip, single-pass `push_normalized_tag`, zero-alloc `first_artist_fast`, and pre-sized `HashSet::with_capacity` in `filter_and_dedupe_autoplay`.
   - Changed `is_song_excluded` to O(1) `HashSet::contains(song.id.as_str())`.
   - Replaced per-slot `HashSet<&str>` allocations in `fuse_dual_graph_mix` MMR interleaving with slice scans over the 2–3-element recency window.
3. **Deduplicated affinity cluster extraction (`crates/sanjevibe-core/src/taste/adaptive.rs`):**
   - Added `cosine_similarity_tags` so `score_song_affinity` reuses its already-computed `clusters` slice instead of calling `extract_track_clusters` twice per candidate.
4. **Tauri IPC `Arc` snapshot sharing & hoisted download callback (`src-tauri/src/lib.rs`):**
   - Changed `watch::channel(None::<PlaybackStateEvent>)` to `Option<Arc<PlaybackStateEvent>>` so `states.borrow_and_update().clone()` is an O(1) refcount bump rather than deep-cloning `queue` and `manual_queue`.
   - Hoisted `on_event` closure outside the track loop in `download_collection`.
5. **Frontend render isolation & sort/lookup optimization (`src/lib/v11-helpers.ts`, `src/lib/downloads-store.ts`, `src/components/PlayerBar.tsx`, `src/App.tsx`):**
   - Hoisted `LIBRARY_COLLATOR = new Intl.Collator()` and precomputed sort timestamps once in O(N) inside `filterAndSortLibraryTracks` and `filterAndSortPlaylists`.
   - Extracted `PlayerTopProgressBar` and `PlayerScrubber` into `React.memo` components so `PlayerBar` no longer re-renders at 12.5 Hz on `usePlaybackTelemetry()`.
   - Removed root `useDownloadStore()` subscription from `App.tsx` (using imperative `getDownloadSnapshot()`) and replaced O(P × L) `playlistSongs` lookup with a `Map<string, Song>`.

## 5. Before & After Measurements (Release Mode)

| Benchmark / Metric | Baseline (`d5d0af8`) | Optimized | Improvement |
| :--- | :---: | :---: | :---: |
| `perf_bench`: `filter_10k` | `42.54 ms` | `10.00 ms` | **-76.5%** (4.25× faster) |
| `perf_bench`: `rank_3.5k` | `25.58 ms` | `7.78 ms` | **-69.6%** (3.29× faster) |
| `perf_bench` 5-run median (`fast find --resources`) | `71.5 ms` (`71.3..71.9`) | `25.4 ms` (`23.9..25.9`) | **-64.5%** (2.81× faster) |
| `perf_bench` CPU time median (`fast find --resources`) | `70.6 ms` (`70.3..70.9`) | `24.7 ms` (`23.2..25.1`) | **-65.0%** (2.86× faster) |
| `recommendation_eval` (`fast find` wall / CPU) | `238.3 ms` / `258.1 ms` | `47.5 ms` / `62.8 ms` | **-80.1%** wall / **-75.7%** CPU |
| `rec_eval[kannada]` | `1.010 ms` | `0.601 ms` | **-40.5%** |
| `rec_eval[tamil]` | `0.304 ms` | `0.150 ms` | **-50.7%** |
| `rec_eval[hindi_romantic]` | `0.309 ms` | `0.120 ms` | **-61.2%** |
| `rec_eval[telugu]` | `0.275 ms` | `0.104 ms` | **-62.2%** |
| `rec_eval[malayalam]` | `0.317 ms` | `0.098 ms` | **-69.1%** |
| `rec_eval[cold_start]` | `0.178 ms` | `0.035 ms` | **-80.3%** |
| `v11-helpers.ts:79 filterAndSortLibraryTracks` (`fast find`) | `5.2 ms` (`2.6%`, hotspot #2) | Not in hotspot list | Eliminated |

All checks in `bash scripts/verify-reliability.sh` passed after the final edit (173 core lib tests, `perf_latency` 15 tests, `recommendation_eval` 12 tests, `regression_shield` 6 tests, 10 desktop tests, `cargo fmt --check`, strict `clippy`, `npm run build`, 33 frontend tests, `npm audit`, Python release-classifier self-tests, and `git diff --check`).

## 6. Remaining Limitations

- Physical Android device (`adb devices -l` empty) and interactive macOS WebView frame profiling were not attached during this session; device PSS and cold-start timings remain to be re-measured on hardware.
- `playback_stress` integration test target does not compile in `--release` (`#[cfg(test)]`-only helpers), so stress tests continue to run under debug test profiles.

## 7. Commands to Reproduce

```bash
export PATH="$HOME/.cargo/bin:$PATH"
CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=1 \
  cargo test --locked --release -p sanjevibe-core \
  --test perf_bench --test perf_latency --test recommendation_eval --no-run

# Run precompiled release binaries directly & via fast-anything:
./target/release/build/sanjevibe-core/3bb850f98c0dd564/out/perf_bench-3bb850f98c0dd564 --nocapture
fast find --resources -- ./target/release/build/sanjevibe-core/3bb850f98c0dd564/out/perf_bench-3bb850f98c0dd564 --nocapture
fast find -- node --experimental-strip-types --test src/lib/*.test.ts
bash scripts/verify-reliability.sh
```

## 8. Playback Latency & Startup Optimization Pass

### Stream & Cache Hot-Path Improvements
- **Incremental chunk-0 streaming (`crates/sanjevibe-core/src/cache/downloader.rs`):** Added `stream_initial_range_to_part` (`RangeReply::StreamedPartial`) for `from == 0` so chunk 0 flushes to `.part` and publishes `buf.record_written` every `32 KiB` (`SINGLE_GET_FLUSH_INTERVAL`) instead of buffering the entire `256 KiB` chunk in RAM before Symphonia can read byte 0.
- **Early `prefetch_slot` publication (`crates/sanjevibe-core/src/cache/mod.rs`):** `prefetch_next_bounded` now publishes `PrefetchEntry` (resolved `StreamInfo` + live `ProgressiveBuffer`) into `prefetch_slot` immediately after `resolve_stream_excluding_with_cancel`, before downloading the `256 KiB` prebuffer. Skipping mid-prefetch promotes the in-flight buffer instead of repeating `/player` and restarting from byte 0.
- **Non-blocking cache metadata (`crates/sanjevibe-core/src/cache/mod.rs`, `lru.rs`):** Moved `db.upsert_song` and `lru.touch` off the `prepare_audio_progressive` critical path into `tokio::task::spawn_blocking`, avoiding synchronous SQLite `Mutex<Connection>` and extra `stat`/write-open syscalls on Tier 0/1 cache hits.
- **Parallel startup prewarm (`crates/sanjevibe-core/src/innertube/mod.rs`, `src-tauri/src/lib.rs`):** Parallelized `restore_auth()` and `innertube.prewarm()` (`tokio::join!`) and added a concurrent `HEAD https://music.youtube.com/generate_204` ping alongside `VISIONOS` visitor minting so both `www.youtube.com` and `music.youtube.com` DNS/TLS pools are warm before first play/search.

### Startup & UI Responsiveness Improvements
- **Isolated download-store subscriptions (`src/components/SearchBrowseView.tsx`, `src/components/SettingsView.tsx`):** Moved `useDownloadStore()` out of the `SearchBrowseView` root into a memoized `DownloadsModeView` child (rendered only when `mode === "downloads"`), and subscribed `SettingsView` directly to `useDownloadStore()` so `downloadCount` stays live without re-rendering `App`.
- **Memoized library filtering (`src/components/SearchBrowseView.tsx`):** Wrapped `likedSongs`, `downloadedIds`, `filteredTracks`, `filteredPlaylists`, and `filteredSongs` in `useMemo`.
- **Leaner startup & optimistic skip (`src/App.tsx`):** Deferred `refreshAudioState()` (4 DSP/mixer IPCs) out of `refreshLibrary()` so track/playlist/download mutations no longer re-fetch DSP config, and added optimistic `setPlayback` track/artwork/loading updates to `handleNext` and `handlePrevious` using `playbackRef.current`.

### Release Verification After Final Edits
- `bash scripts/verify-reliability.sh`: **ALL CHECKS PASSED** (`173` core lib tests, `15` `perf_latency` tests, `12` `recommendation_eval` tests, `6` `regression_shield` tests, `10` desktop tests, `cargo fmt --check`, strict `clippy`, `npm run build`, `33` frontend tests, `npm audit`, Python release-classifier self-tests, `git diff --check`).
- Release `real_pcm_callback_drains_100_consecutive_natural_eof_transitions`: `finished=50 swapped=50 cb_n=50 p50=4.03ms p95=4.99ms max=5.01ms` (`3.25s`, vs `p50=4.38ms` baseline).
- Release `progressive_streaming_starts_before_full_body_finishes`: `ok` in `1.02s`.
- Release `single_seed_empty_queue_autoplay_discovers_and_advances_100_transitions`: `ok` in `26.35s`.

## 9. Independent Review of `89d073f` & `5ec3283` + Benchmark Command Investigation

- **Commit `89d073f` review:** Regex word-boundary matching, `first_artist_fast`, `cosine_similarity_tags`, and MMR slice scans were verified equivalent, with **one edge-case bug fixed**: `strip_brackets_into` in `taste/filter.rs` truncated `out` on outer `')'` in nested brackets like `"Song (Live (2024))"`; removing `buf_start`/`out.truncate` restored exact parity with the prior implementation.
- **Commit `5ec3283` review:** Two UI reactivity regressions were caught and fixed:
  1. `SettingsView.tsx` now subscribes to `useDownloadStore()` directly so `downloadCount` updates live after removing `useDownloadStore()` from `App.tsx`.
  2. `PlayerBar.tsx` keeps `seekDrag` state so `PlayerTopProgressBar` tracks scrubbing live while still isolating 12.5 Hz `usePlaybackTelemetry()` re-renders inside `PlayerTopProgressBar` and `PlayerScrubber`.
- **Previous `fast check` exit code `1` cause:** `fast check -- node --experimental-strip-types --test src/lib/*.test.ts` exited `1` because `fast check` re-runs the command stored from the preceding `fast find` automatically and rejects passing another command after `--` (printing: `check compares your edit with the last fast find, which already knows the command. Give a command only with a limit, such as --max-memory 512MiB.`).

## 10. Prefetch Promotion, Stale Completion & Optimistic UI Verification

- **In-flight prefetch promotion (`crates/sanjevibe-core/src/cache/mod.rs`, `downloader.rs`):**
  - Added unique `prefetch_id: u64` (`PREFETCH_SEQ`) and explicit writer-handoff fields (`writer_cancel`, `promoted`, `writer_done`, `writer_done_notify`) to `PrefetchEntry`.
  - Updated `download_progressive_with_headers` so bounded prefetch (`byte_budget.is_some()`) disarms `ProgressiveAbortGuard` on cancellation instead of poisoning `ProgressiveBuffer` as failed; real network errors still mark the buffer failed.
  - `prepare_audio_progressive` coordinates writer handoff before starting continuation from `existing_buf.bytes_written()`, ensuring zero concurrent writers to `.part`, zero duplicate `/player` calls, and full reuse of committed bytes across 0%, mid-flight, and 100% promotion.
  - Stale prefetch completion/failure checks now match both `prefetch_id` and `account_scope`.
  - Enabled `api_base_override` for `/player` in `innertube::InnerTubeClient::resolve_stream_excluding_with_cancel` so loopback tests exercise real `/player` + range streaming without hitting live YouTube.
- **Optimistic Next/Previous reconciliation (`src/App.tsx`):**
  - Guarded optimistic predictions in `handleNext`/`handlePrevious` against shuffle, `repeatMode === "one"`, and mid-track rewind (`positionSec > 3`), and added `getPlaybackState()` reconciliation on `.catch(...)` so failed or empty-queue skips always converge to the active Rust generation.
- **Auth & startup concurrency audit (`src-tauri/src/lib.rs`, `crates/sanjevibe-core/src/lib.rs`, `innertube/mod.rs`):**
  - Verified `restore_auth()` (Keychain/SQLite auth restore + `set_auth`) and `innertube.prewarm()` (`VISIONOS` visitor minting + `music.youtube.com/generate_204` ping) touch disjoint state, so `tokio::join!` has zero guest-state or account-isolation race.

## 11. Coordinator `AbortHandle::abort()` Prefetch Handoff & 15-Run Benchmark Audit

- **Confirmed `AbortHandle::abort()` race fixed (`crates/sanjevibe-core/src/cache/mod.rs`, `downloader.rs`):**
  - `PlaybackCoordinator::begin_selection()` calls `prev_token.cancel()` and `AbortHandle::abort()` on the outer prefetch task. Previously, `writer_done.store(true)` / `writer_done_notify.notify_waiters()` ran after `.await`, so aborting mid-`.await` could leave `writer_done == false` and hang `prepare_audio_progressive`.
  - Fixed by spawning the file writer in a cooperative inner task guarded by RAII `WriterDoneGuard` (`Drop` always signals `writer_done` + `writer_done_notify` after `tokio::fs::File` closes), while the outer abortable task holds RAII `OuterAbortCancelGuard` (`Drop` fires `writer_cancel.cancel()`), plus a 2s bounded handoff fallback to a fresh `.part` path.
  - Also fixed `stream_initial_range_to_part` (`set_total` on header arrival) and `download_progressive_inner` (`HTTP 416` at `start_offset > 0` finalized via `mark_complete()`) so 100%-flushed small tracks never fail with `416` when promoted right before `mark_complete()`.
  - Regression coverage (`cache::tests`, 11/11 pass in `1.05s` release): `coordinator_abort_before_first_byte_and_after_32kib_hands_off_cleanly` and `coordinator_abort_100x_concurrent_stress_never_hangs_or_corrupts`.
- **15-run release `perf_bench` audit (Apple M5, explaining single-run `21.32ms / 12.82ms` cold outlier):**
  - `filter_10k` (15 runs): `min=8.72ms`, **`median=8.86ms`**, `p95=11.39ms`, `max=20.69ms` (cold run #1 immediately post-compile).
  - `rank_3.5k` (15 runs): `min=7.11ms`, **`median=7.29ms`**, `p95=8.87ms`, `max=12.76ms` (cold run #1 immediately post-compile).
  - Confirmed **zero regression** vs `3dbd1a6`.

