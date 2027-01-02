# Changelog

All notable changes to **SanjeVibe** are documented in this file.

## SanjeVibe — Endgame

- Playback can start while a track downloads. Switching to a prefetched song can reuse the bytes already saved.
- Improved recovery when an audio device changes, a download is interrupted or a track ends earlier than its metadata suggests.
- Android media controls use a native bridge. Progress and seeking now reconcile with the Rust engine after resuming.
- Automated tests exercise queue replenishment from a single song and cancellation during prefetch. Physical lock-screen and Bluetooth coverage remains incomplete.

### Rust playback and AutoPlay
- **Rust Session & AutoPlay Engine:** Unified `radio.rs` recommendation planner with concurrent source fetching, serialized track selection (`lib.rs`), adaptive initial buffering (`cache/downloader.rs`), atomic SQLite taste seeding (`cache/db.rs`), graduated multi-source RRF (`k=60`) and contextual duration filtering (`taste/ranker.rs`, `taste/filter.rs`), non-blocking urgent fallback, and bounded `PlaybackCoordinator` worker tickets.
- **Lock-Free Playback Telemetry & State Machine (`perf.rs`, `audio/{callback,decoder,engine}.rs`, `src/lib/{playback-store,playback-change}.ts`):** Added monotonic lock-free `decoder_open_ms`, `first_sample_ms`, `first_output_callback_ms`, true `250 ms` underrun-free `stabilized_ms`, separated cancellation ack timing (`cancel_requested_ms` / `cancel_dispatched_ms` / `cancel_completed_ms`), gated `PlaybackPhase::Playing` on actual PCM readiness, rejected stale same-generation telemetry (`telGen === pbGen && telSeq < pbSeq`), and fixed duplicate synthetic `onChange` seeks in `MobileNowPlaying.tsx`.
- **Streaming, EOF & Audio Device Recovery (`cache/progressive.rs`, `cache/downloader.rs`, `audio/{decoder,callback,engine}.rs`):**
  - Eliminated the `447–970 ms` `isomp4` fragmented MP4 startup stall by opening `ProgressiveReader::open_reader()` non-seekably until needed (`open_seekable_reader()` on explicit seeks/non-zero start), bringing real Galaxy A73 `vc25` decoder open to `p50 = 26.4–26.5 ms`, `max = 38.8 ms`.
  - Fixed `DeviceNotAvailable` permanent audio stalls by waking `sanjevibe-cpal-host` via bounded `sync_channel(1)` and auto-reopening with a `350 ms` cooldown (`OutputHeartbeat` also recovers silent routes); propagated sample-rate fallback to `atomics.sample_rate_hz` and decoder resampler; preserved continuous resampler phase across packets; joined decoder & host threads cleanly in `Drop`.
  - Guarded `UnexpectedEof` against cancelled/stale epochs, scoped `automix.reset()` to active-deck flushes, handled early-EOF scheduled swaps cleanly without stalling, fixed seek-near-EOF false `DecodeFailed`, and added `Content-Range` start-offset + non-media `Content-Type` + out-of-bounds `Seek` guards.
- **Native Android `MediaSession` JNI Bridge & Background Handoff (`src-tauri/src/{media_controls,lib}.rs`, `scripts/configure-android-release.py`):** Replaced the Android no-op in `media_controls.rs` with direct JNI calls (`applyFromNative` & `nativeDispatchAction`) via app `ClassLoader` + monotonic `(generation, seq)` ordering so `SanjeVibeMediaService`, lock-screen/notification/Bluetooth controls, `AudioFocus`, and `ACTION_AUDIO_BECOMING_NOISY` execute directly in Rust even when WebView JS is suspended; decoupled Rust tick stepping from `app.emit()` via `tokio::sync::watch` (`biased;`).
- **Verification & Tooling (`scripts/{verify-reliability,device-diag}.sh`, `.github/workflows/android-apk.yml`):** Added 100-track multi-threaded real PCM callback EOF harness (`p50 = 4.52–4.67 ms`, `0` failures), 100-track full-core autonomous AutoPlay integration test, and 100-transition single-seed empty-queue loopback AutoPlay test (`cfac98a`), single-command `verify-reliability.sh`, redacted `device-diag.sh` summary, and `timeout-minutes: 15` on Android emulator CI jobs.

### Codec, Android Background Playback & Release Safety (v2.0.0-rc2 / Android versionCode 22)
- **Pure-Rust Opus / WebM / Ogg Support (`audio/opus_codec.rs`, `audio/decoder.rs`, `analysis/mod.rs`, `innertube/parser.rs`, `cache/lru.rs`, `cache/mod.rs`):** Added `opus-decoder 0.1.1` (`MIT OR Apache-2.0`, `#![forbid(unsafe_code)]`, zero C/CMake/NDK/FFI) via a shared Symphonia `CodecRegistry` (`sanjevibe_codec_registry()`), keeping accurate `.webm`/`.ogg`/`.aac`/`.m4a` cache extensions and ranking AAC/MP4 ahead of Opus/WebM while still filtering out proprietary Dolby `ac-3`/`ec-3`.
- **Android Native Background Playback (`scripts/configure-android-release.py`, `src-tauri/src/lib.rs`, `src/lib/sanjevibe-api.ts`, `src/App.tsx`):** Added zero-extra-Gradle-dep framework `SanjeVibeMediaService` + `SanjeVibeMediaBridge` (`MediaSession`, `PlaybackState`, `MediaMetadata`, `Notification.MediaStyle` w/ `PendingIntent.FLAG_IMMUTABLE`, `AudioFocusRequest` API 26+ & API 24–25 fallback, `ACTION_AUDIO_BECOMING_NOISY` w/ `RECEIVER_NOT_EXPORTED`, 15-min bounded `PARTIAL_WAKE_LOCK` released on pause/stop/loss/destroy, async 2 MiB / 512 px HTTPS-allowlisted artwork loader, lazy API 33+ `POST_NOTIFICATIONS` prompt on first Play), idempotent `set_playing`/`stop_playback` commands, and Android-only JS bridge sync with double-duck protection.
- **Permanent Release Pipeline Protection (`.github/workflows/{release,android-apk,ios-ipa,verify}.yml`, `scripts/classify-release.py`, `scripts/test_release_classifier.py`):** Replaced blanket `tags: ["v*"]` with strict SemVer tag validation, separate `publish-prerelease` (`prerelease=true`, `make_latest=false`) and `publish-stable` jobs, `overwrite_files: false`, `verify_only` default dispatch mode, concurrency guards, and 9 classifier regression tests.
- **Recommendation & Throughput Improvements (`lib.rs`, `taste/adaptive.rs`, `taste/ranker.rs`, `perf.rs`, `cache/downloader.rs`, `cache/mod.rs`, `tests/recommendation_eval.rs`):** Fixed `push_recent_played_song()` to record canonical track keys (activating cross-upload duplicate suppression in production), damped triple-counted artist cluster affinity, raised unwanted-remix penalty to `-6.5`, guarded `repeat_penalty` behind `lambda < 0.999`, wired EWMA measured throughput into `adaptive_initial_buffer_bytes()`, typed `PerfSnapshot` in TypeScript, and added a realistic noisy held-out A/B evaluation (`ExactYoutubeOrder` `hits@5=0, R@5=0.00` vs `AdaptiveTasteMix` `hits@5=2, R@5=0.33`).

## [2.0.0] - 2026-12-29

### Playback Reliability, Progressive Streaming & Concurrency
- **Generation-Stamped `PlaybackCoordinator` (`crates/sanjevibe-core/src/playback_coordinator.rs`, `perf.rs`, `models.rs`, `lib.rs`):** Combined `(generation, phase)` under a single leaf mutex (atomic `set_phase_if_current`), added monotonic `seq` + `core_epoch` fields, tracked `desired_playing` across async loads, and gated all `replace_*_abort` task slots by generation so stale tasks can never abort or overwrite the active track.
- **Lost-Wakeup & Cancellation Fixes (`perf.rs`, `cache/progressive.rs`):** Pinned and eagerly enabled `tokio::sync::Notify::notified()` before atomic flag checks in `CancelToken::cancelled()` and `ProgressiveBuffer::wait_for_bytes()`. Added `ProgressiveBuffer::set_cancel()` so prefetch promotion swaps the outgoing track's cancelled token cleanly.
- **Stale Timestamp & Pause-at-0:00 Fixes (`audio/engine.rs`, `audio/callback.rs`, `audio/decoder.rs`, `src/lib/playback-store.ts`, `src/lib/playback-change.ts`, `src/App.tsx`):**
  - Preserved `base_frames_snapshot` in `stop_deck_locked` and returned `0.0` in `deck_position_locked` when no track is loaded, preventing cumulative deck frame counters from bleeding prior track timestamps onto newly selected tracks.
  - Reset `playback-store.ts` optimistically on track switches, removed the `generation === 0` bypass, enforced same-generation `seq` ordering, and replaced `telemetry.isPlaying || playback.isPlaying` with a shared `deriveTransportUiState()` helper across desktop `PlayerBar`, mobile mini-player, `MobileNowPlaying`, and `MobileVinylSheet`.
  - Tracked `deck_open_failed` and `deck_has_first_frame` atomics so `open_stream` failures surface `DecodeFailed` even without a running audio host or duration metadata, and counted underruns on rising edges only after the first decoded frame.
- **Progressive Streaming & Codec Compatibility (`cache/downloader.rs`, `cache/mod.rs`, `cache/lru.rs`, `innertube/mod.rs`, `innertube/parser.rs`):**
  - Filtered `parse_stream_candidates()` to Symphonia-supported codecs (skipping Opus/WebM/AC-3/EC-3 streams that previously downloaded as unplayable `.m4a` files).
  - Fixed premature 256 KiB finalization when `Content-Length` / `Content-Range` total is omitted, rejected HTTP `200` on non-zero Range offsets, enforced `MAX_AUDIO_FILE_BYTES` inside the chunk loop, propagated `sync_all()` errors, and added `ProgressiveAbortGuard` + `.truncate(start_offset == 0)`.
  - Replaced hardcoded mid-stream HLS 403 file deletion/overwrite with clean failure escalation, unique `{stem}.{gen}.{req_id}.{seq}.part` filenames, stale `.part` sweeping in `CacheLru::enforce_limit`, `existing_audio_path` non-empty check, and `InflightGuard` drop guards (`cache/mod.rs`, `thumb_cache.rs`).
  - Removed the global 12 s whole-body timeout from the shared `InnerTubeClient::http` pool (keeping connect + per-request JSON / per-chunk read timeouts), bounded `mint_visitor_id()` to 3 s, capped candidate probing to top 2 per client, and cleared `stream_cache` on `set_auth()`.
- **AutoMix, Audio Host & Battery Improvements (`audio/engine.rs`, `audio/callback.rs`, `audio/decoder.rs`, `analysis/mod.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/media_controls.rs`):**
  - Fixed premature Deck A EOF mid-AutoMix (atomically finishes transition to incoming deck), aborted stalled/failed incoming Deck B transitions without silencing Deck A, reset manual DJ crossfade on `start_track()`, and finalized active transitions on `cut_to_scheduled()`.
  - Added `cpal` init error logging, sample-rate fallback, `F32`/`I16`/`U16` stream support, and retryable `pending_host`.
  - Added idle silence bypass in `callback.rs`, 50 ms paused wait in `decoder.rs`, hop-batched `rolling.copy_within(hop.., 0)` in the streaming analyzer, and cancelled analysis bail-out (no fake 120 BPM stub cache writes).
  - Replaced fixed telemetry tick cadence in `src-tauri/src/lib.rs` with wall-clock 80 ms gating and pure `tick_notify` waiting when `Idle`. Hardened `media_controls.rs` with track-change-while-paused detection, metadata clearing on `Stopped`, stale dispatch rejection, and idempotent `set_playing(bool)`.
- **Android Bridge & Script Improvements (`src/App.tsx`, `scripts/configure-android-release.py`, `scripts/emulator-smoke-test.sh`):**
  - Added direct `window.SanjeVibeAndroidAuth` fallback in `loadSecureSession` and `clearSecureSession`, re-injected `window.__SANJEVIBE_NATIVE_AUTH__` on `onPageStarted`/`onPageFinished`, added `OnBackPressedCallback` forwarding to `MobileShell`, enabled `enableV3Signing = true`, updated API 35 edge-to-edge handling, and tightened `emulator-smoke-test.sh` (`versionCode` check + `FORTIFY` failure gate).
  - Bumped version to `2.0.0` and Android `versionCode` to `21`.

### Recommendation Intelligence & Taste Accuracy
- **Outcome Isolation (`taste/adaptive.rs`, `lib.rs`):** Guarded `from_playback_progress()` against `NaN`/negative durations; floored `PlaybackOutcome::Completed` at `CompleteLow`; deferred `Replay1h`/`Replay24h`, transitions, and `recent_played_ids` until real advancing playback (`>= 3 s`); tracked real elapsed playback deltas; credited `q.current_track()` instead of `items[index]`; flushed `Completed` on gapless `Swapped`; restricted `rerank_tier2_on_skip()` to AutoPlay/Mix queues (preserving playlist/album order).
- **MMR Exploration & Word-Boundary Filtering (`taste/ranker.rs`, `taste/filter.rs`, `taste/mod.rs`):** Removed the dead `if max_sim < 0.5` gate so `exploration_ratio` genuinely controls MMR diversity (verified sweep `0.0 -> 2` vs `0.1..0.5 -> 4` unique artists), added monolingual guard to relaxed fallback, fixed Indic combining-mark word splitting, switched language/junk/remix/exclusion checks to word-boundary / exact-artist matching, required `>= 2` tracks per language in `is_multilanguage_profile()`, and added `" - topic"` canonical deduplication.

### Security & Verification
- Added `CoreError::Network` `without_url()` sanitization, HTTPS/userinfo/port redirect checks in `is_allowed_innertube_redirect`, redirect policy in `CacheManager::new()`, `sanitize_video_id` containment in `CacheLru`, and `#[cfg(any(test, debug_assertions))]` gating on `explain_query_plan`.
- Preserved all `v1.8.2` security controls and `origin/main` docs/templates/verification guidance.
- Verified with `186` Rust tests (`149` core unit + `2` E2E + `1` perf_bench + `3` perf_latency + `11` playback_stress + `6` recommendation_eval + `6` regression_shield + `8` desktop unit), `33` JS/TS tests, `cargo fmt --check`, `cargo clippy -- -D warnings`, `npm run build`, `npm audit` (`0` vulns), `--self-check`, `configure-android-release.py --self-test`, and `test_altstore.py`.

## [1.8.2] - 2026-12-27

### Security Hardening
- **Sanitized Auth IPC & Scoped Events (`src-tauri/src/lib.rs`, `models.rs`, `sanjevibe-api.ts`, `App.tsx`):** Replaced raw `LocalAuthState` returned to React and emitted globally with cookie-free `AuthViewState` (`hasCookie`, `accountName`, `authUser`, `pageId`); removed unused `set_auth_state` command; scoped `AUTH_EVENT_NAME` and `HOME_EVENT_NAME` to `"main"` via `app.emit_to("main", ...)` so `external-display` never receives auth/home payloads.
- **OS-Backed Session Storage & Zero Plaintext Fallback (`crates/sanjevibe-core/src/lib.rs`, `innertube/auth.rs`, `innertube/mod.rs`, `scripts/configure-android-release.py`):**
  - **Android:** Added pure-Kotlin `AndroidKeyStore` (`AES/GCM/NoPadding`, 256-bit key) encrypted session storage inside `MODE_PRIVATE` `SharedPreferences` (`allowBackup="false"`), automatic migration & deletion of legacy `.ytmusic_session.json`, and full Keystore + `CookieManager` wipe on logout.
  - **macOS / Windows / Linux / iOS:** Enforced `keyring` OS Keychain storage (`apple-native` on macOS/iOS, `windows-native` on Windows, Secret Service on Linux) with one-time migration and deletion of legacy plaintext `.ytmusic_session.json` / SQLite `auth_state`; removed silent plaintext downgrade on `set_auth()` and `persist_rotated_auth()`.
  - Set `mode(0o600)` at file creation for test/helper private files and `0600` permissions on `sanjevibe.sqlite` (+ `-wal`/`-shm`) on Unix.
- **WebView & Desktop OAuth Hardening (`configure-android-release.py`, `src-tauri/src/lib.rs`, `desktop_oauth.rs`, `tauri.conf.json`):**
  - Android `signInYouTubeMusic`: replaced prefix `startsWith` check with exact `Uri` scheme/host check (`https://music.youtube.com`), added `shouldOverrideUrlLoading` allowlist, disabled file/content access and mixed content, added `WebView.destroy()` cleanup, and verified Tauri app origin in `NativeAuthBridge`.
  - Desktop `google-signin`: added `.on_navigation(is_allowed_signin_url)` HTTPS Google/YouTube origin guard.
  - Desktop OAuth (`desktop_oauth.rs`): replaced Windows `cmd /C start` with `rundll32 url.dll,FileProtocolHandler` (avoiding `&` metacharacter hazards), tightened `GET /callback` matching, added constant-time `state` comparison, capped loopback accepts (`25`), disabled token-exchange redirects (`Policy::none()`), and truncated error descriptions.
  - Tightened CSP to `script-src 'self'` (removed unused `https://apis.google.com`).
- **Firestore Rules & Client Payload Validation (`firestore.rules`, `src/lib/firebase.ts`, `tests/firestore.rules.test.mjs`):** Restricted rules to `docId == 'profile'`, required/allowed keys, integer bounds, and size limits (`backupJson <= 950000`, `tastePreferencesJson <= 16384`), added UTF-8 byte checks and `https://` thumbnail filtering in `firebase.ts`, and added isolated emulator rules tests (`demo-sanjevibe`) wired into CI.
- **Network, Media & Import Limits (`downloader.rs`, `cache/mod.rs`, `db.rs`, `innertube/mod.rs`, `lyrics/mod.rs`, `thumb_cache.rs`, `view_models.rs`):** Added HTTPS host allowlists, `200 MiB` audio / `2 MiB` range & manifest / `1000` HLS segment / `8 MiB` segment / `1 MiB` lyrics / `4096 px` artwork / `25 MiB` Takeout / `5 MiB` backup & CSV caps; canonical containment in `resolve_offline_file`; strict Netscape/Takeout domain host checks (plus `#HttpOnly_`-only Netscape parsing fix); DSP clamping on backup import; `https://github.com/` check on release links; and bounded HTTP error bodies.
- **Supply Chain & CI Hardening (`.github/workflows/*.yml`, `dependabot.yml`, `Cargo.lock`):** SHA-pinned all 11 GitHub Actions, made `cargo-audit` fail-closed, added `npm audit --omit=dev` and Firestore emulator tests to CI, replaced `secrets: inherit` with explicit Android secrets, passed `apksigner` passwords via `env:`, moved macOS temp cert cleanup into `trap`, bounded artifact retention (`7–14` days), added weekly grouped Dependabot config, and updated yanked Rust crates (`serde` `1.0.229` -> `1.0.230`, `pin-project-lite` `0.2.17` -> `0.2.19`).
- **Documentation & Tests:** Added `docs/SECURITY_ARCHITECTURE.md`, `docs/SECURITY_TESTS.md`, `.env.example`, and `src/lib/security-hardening.test.ts`; updated `SECURITY.md` and `PRIVACY.md`. Bumped Android `versionCode` to `20`.

## [1.8.1] - 2026-12-26

### Fixed
- **PR #2 Consolidation:** Ships all merged PR #2 (`cc4d9a1`) improvements in release binaries: stale Home/Explore feed separation, `feedRevision` / `home_epoch` guards, `active_syncs` ref-counting, `isCoarsePlaybackChanged` same-length queue reordering and late Mix status rendering, tail-track refill anchoring, personal crossover cap, single-song Mix launch from Search/Quick Picks/Explore preserving explicit album/playlist queues, `.github/workflows/verify.yml`, tag-pinned `ios-ipa.yml`, and `scripts/prepare-altstore.py`.
- **Critical AutoPlay Fallback Retry Hang (`crates/sanjevibe-core/src/lib.rs`):** Fixed the language-safe fallback retry branch inside `spawn_autoplay_find_and_play` that set `is_loading = true` and returned without loading/playing the selected track.
- **Manual Queue Head Invalidation & `previous_track` Context Return (`lib.rs`):** Reordering or removing index `0` of `manual_queue` now clears `next_prepared`, cancels any scheduled AutoMix transition, and triggers fresh prefetch; `previous_track()` now clears `active_manual_track` and returns to the active context track `index` instead of skipping past it.
- **Logout / Account-Switch Cache Isolation (`lib.rs`, `db.rs`, `innertube/mod.rs`):** `clear_auth()` now clears the cached `taste_profile` SQLite row (preserving local library, likes, playlists, and downloads), `set_auth()` clears `search_cache`, `sync_home_taste()` checks `ensure_current()` before writing `taste_profile`, and `ExploreSyncPayload` carries `epoch` + `account_scope` checked in both `MobileExplore` and desktop `SearchBrowseView`.
- **Consistent AutoPlay Refill Threshold & Stop Handling:** Unified `play_queue()` and `next_track()` on `should_trigger_autoplay()` (`remaining <= 5`), and added `stop_playback()` called by `MediaControlEvent::Stop`.
- **Loopback Test Isolation (`innertube/auth.rs`, `innertube/mod.rs`):** Routed `radio_mix`, `suggestions` fallback, and `up_next_mix` fallback through `ytmusic_api_base()` / `youtube_web_api_base()`, skipped `RotateCookies` under `api_base_override`, and isolated loopback integration tests from host OS Keychain (`mock_innertube_e2e` drops from hanging on host Keychain/network to `0.05s`).
- **UI Consistency & Feedback:** Replaced hardcoded `SanjeVibe v1.0.0` in `SettingsView.tsx` and version literals across `App.tsx`, `MobileShell.tsx`, and `MobileSettingsSubviews.tsx` with Vite-injected `__APP_VERSION__` from `package.json`; added toast feedback for Download / More like this / Not interested in `MobileNowPlaying.tsx`, a Retry button in `MobileExplore`, removed unused `lastTasteSyncAt` callback deps, and coalesced `handleResumeReconcile` (`15 s` cooldown unless auth changed).

### Added & Performance
- **Richer `AutoPlayDiagnostics` (`taste/ranker.rs`, `SettingsView.tsx`, `MobileSettingsSubviews.tsx`):** Added additive `excluded_count`, `crossover_count`, `unique_artists`, `latency_ms`, and `language_distribution` fields.
- **Frontend Code Splitting (`vite.config.ts`, `App.tsx`):** Lazy-loaded `EngineerModeView`, `MixerPanel`, `SettingsView`, `LyricsDrawer`, `CsvImportModal`, and `VinylDisplay` and split `firebase-vendor` / `icons-vendor`, cutting the initial entry JS chunk from `1,282.29 kB` (`325.57 kB` gzip) to `456.05 kB` (`120.54 kB` gzip).
- Bumped Android `versionCode` to `19` and version manifests to `1.8.1` (`122/122` Rust tests, `20/20` JS tests).

## [1.8.0] - 2026-12-26

### Added
- **Dual-Graph YouTube Mix Engine (`crates/sanjevibe-core/src/innertube/`, `taste/`):** Fuses main YouTube `WEB` (`RD<seed>` + `RDMM` My Mix via `youtubei/v1/next`) with `WEB_REMIX` (`RDAMVM<seed>` + `"Related"` tab) and local listening transitions, keeping `VISIONOS` / `ANDROID_VR` / `IOS` stream clients strictly isolated (`login_supported: false`, `own_visitor_id: true`). Includes read-only structural study notes in `docs/youtube-algorithm-study.md`.
- **2026 Watch-Next Parser & Content Rules (`parser.rs`, `filter.rs`, `ranker.rs`):** Added `parse_youtube_web_mix` supporting `playlistPanelVideoRenderer`, `compactVideoRenderer`, and `lockupViewModel`; allowed official `Visualizer`, `Lyric Video`, `Video with Lyrics`, and `From "<Movie>"` releases while blocking spam (including `interview`); switched to artist-aware canonical deduplication; interleaved same-movie/album and artist tracks with gaps; and added controlled ~1-in-6 multi-language `RDMM` crossover when synced history spans multiple languages.
- **Instant Named `Mix - <Seed>` Queue Across Desktop & Mobile:** Playing any single song immediately initializes a named `Mix - <Seed>` / `"Personalized mix made for your taste"` queue and refills endlessly when remaining tracks drop to `<= 5`, keeping Tier 1 `manual_queue` strictly pinned ahead of Tier 2 AutoPlay. Surfaced the unified mix header in both `SearchBrowseView.tsx` and `MobileNowPlaying.tsx`.
- **Personalized Home `RDMM` Shelf, Explore Shelves & Diagnostics:** `sync_home_taste` now fetches `RDMM`, seeds Day-1 events with `RDMM`, adds `Your YouTube My Mix (RDMM)`, computes `explore_shelves` / `top_languages`, and exposes `rdmmCount` / `webRdCount` / `sourceLabel`. Added **Sync & Mix Diagnostics** in `MobileSettingsSubviews.tsx` and expanded AutoPlay diagnostics in `SettingsView.tsx`.

### Fixed
- **Authenticated `WEB` Mix Requests (`innertube/client.rs`):** Enabled `WEB.login_supported = true` so signed-in `RD<seed>` and `RDMM` requests send `Cookie` / `SAPISIDHASH` instead of dropping auth headers.
- **Android Static Explore & Post-Login Refresh (`MobileHome.tsx`, `MobileShell.tsx`, `App.tsx`, `scripts/configure-android-release.py`):** Switched `MobileExplore` from raw unpersonalized `exploreFeed()` to `explorePersonalized()` re-fetching on `sessionValid` changes, and added an Android `onResume()` hook calling `window.__SANJEVIBE_ON_RESUME__` paired with `visibilitychange` reconciliation in `App.tsx`.
- Bumped Android `versionCode` to `18` and version manifests to `1.8.0` (`117/117` Rust tests, `18/18` JS tests).

## [1.7.1] - 2026-12-26

### Added
- **Bounded `25 MB` Rust Disk Thumbnail Cache (`crates/sanjevibe-core/src/thumb_cache.rs`):** Registered the cross-platform `svthumb` protocol (`svthumb://localhost` on macOS/Linux/iOS, `http://svthumb.localhost` on Windows/Android) with strict HTTPS host allowlisting (`googleusercontent.com`, `ggpht.com`, `ytimg.com`), redirect SSRF protection, `2 MB` incremental download cap, magic-byte MIME sniffing, JPEG/PNG/WebP header dimension parsing rejecting `120×90` YouTube placeholders, concurrent fetch deduplication, Windows-safe atomic overwrites, and `--self-check` coverage (`thumbCacheSelfCheck: true`).
- **AutoPlay Diagnostics in Settings (`SettingsView.tsx`):** Displays a muted diagnostic summary line (`queued`, `language coherence %`, `junk filtered`, `deduped`, `radio/related/transitions`) under Session Diagnostics.
- **Rust View-Models & IPC Sanitizers:** Added `queue_vm.rs`, `search_vm.rs`, and `settings_schema.rs` and routed `set_mixer_config`, `set_engineer_params`, `set_dj_deck_controls`, and `set_brand_account_page_id` through finite clamping / numeric ID validation (`113/113` Rust tests, `17/17` JS tests).

### Fixed & Performance
- **Bounded `stream_cache` (`innertube/mod.rs`):** Capped `stream_cache` at `MAX_STREAM_CACHE_ENTRIES = 20`, pruning expired entries first and evicting the soonest-expiring entry on overflow.
- **Reduced WebKit Graphics Peak:** Added `.sv-offscreen-shelf` / `.sv-offscreen-row` (`content-visibility: auto`) across desktop & mobile shelves/rows, `contain: layout paint` on `ArtworkImage`, removed redundant `will-change-transform` rings in `VinylDisplay`, tightened `VinylDisplay` label artwork (`1200` → `544 px`) and `LyricsDrawer` cover (`1000` → `720 px`), and softened `MobileNowPlaying` `64 px` backdrop blur (`blur-2xl` → `blur-xl`).
- Bumped Android `versionCode` to `17` and version manifests to `1.7.1`.

## [1.7.0] - 2026-12-25

### Performance
- **Faster Cold Start & First-Play Pipeline:** Added pooled HTTP keep-alive clients (`connect_timeout 4 s`, `tcp_nodelay`, `pool_idle_timeout 90 s`, `pool_max_idle_per_host 6`), startup DNS/TLS + `VISIONOS` `visitorData` `prewarm()`, a 25-entry 5-minute TTL search LRU cache, `6 s` per-client timeout caps in `resolve_stream_excluding()`, and faster sequential download bursts (`FIRST_CHUNK_BYTES = 256 KiB`, `CHUNK_BYTES = 512 KiB`, `15 ms` pace) with `play_latency` timing logs.
- **DPR-Tiered High-Res Low-RAM Artwork (`crates/sanjevibe-core/src/artwork.rs`):** Moved URL upgrading and fallback chain generation into Rust across four tiers (`Bg = 64 px`, `Sm = 180 px`, `Md = 544 px`, `Hero = 1000 px`) exposed via `get_tiered_artwork`. Upgraded `MobileNowPlaying` (`1000 px` eager hero + `64 px` ambient blurred backdrop), `MobileHome` grid cards (`544 px`), and `LyricsDrawer` (`1000 px` eager hero), and added automatic `120×90` YouTube placeholder rejection in `ArtworkImage.tsx`.

### Added
- **Smart AutoPlay Fusion & Live Skip-Pivot (`crates/sanjevibe-core/src/taste/filter.rs`, `ranker.rs`):** Added surgical non-music junk filtering (1-hour loops, reactions, reviews, podcasts, sped-up/slowed+reverb, karaoke, nightcore, `<60 s` / `>12 m` tracks), canonical title+artist deduplication, `/next` `RDAMVM` + `"Related"` tab + local transition fusion, 30-day local dislike overrides, language coherence protection inside the 1-per-4 artist diversity pass (preventing cross-language promotion), instant Tier 2 re-ranking on early skips without disturbing Tier 1 `manual_queue`, and `get_autoplay_diagnostics`.
- **Track Recommendation Controls:** Wired **More like this** and **Not interested** actions on both Desktop (`SearchBrowseView.tsx`) and Mobile (`MobileNowPlaying.tsx`).
- **Rust Logic Consolidation (`sanjevibe-core`):** Moved analytic EQ curve + SVG generation (`eq_curve.rs`, removing duplicate biquad formulas from `src/lib/eq-curve.ts`), auth error classification & retry policy (`auth_policy.rs`), account-scoped feed cache keys + epoch guards (`feed_cache.rs`), and CSV/GitHub release parsing, library filtering/sorting, taste preference merging, and formatters (`view_models.rs`). Added `tests/perf_bench.rs` and `tests/perf_latency.rs` (101/101 Rust tests, 17/17 JS tests).
- Bumped Android `versionCode` to `16` and version manifests to `1.7.0`.

## [1.6.0] - 2026-12-25

### Fixed
- **Stale Guest `visitorData` & Unscoped Home Cache Races:** `InnerTubeClient::set_auth()` now clears stale guest `last_visitor_data` and `own_visitors["WEB_REMIX"]` while leaving `VISIONOS`, `ANDROID_VR`, and `IOS` stream clients strictly isolated. Added monotonic `home_epoch` guards and `account_scope_key` cache partitioning across Rust (`sanjevibe-core`) and React (`App.tsx`, `SearchBrowseView.tsx`) so slow guest responses never overwrite authenticated Home shelves and accounts never leak into one another.
- **Cross-Platform Atomic Session Writes & Cookie Origins:** Hardened `save_auth_to_private_file()` with `sync_all()` plus Windows overwrite/sharing-violation retry handling, added bare `https://youtube.com` to both desktop and Android cookie harvesting (all 5 origins), and set `bundle.windows.webviewInstallMode = downloadBootstrapper`.
- **Bounded Continuation Pagination & Account Info:** Added bounded continuation pagination on `VLLM`/`LM`/`FEmusic_liked_videos` (≤ 200 tracks), `FEmusic_history` (≤ 100 tracks), and `FEmusic_liked_playlists` (≤ 50 items), plus `account/account_menu` label fetching and `get_sync_status` (`SyncState`).

### Added
- **Reels-Style Continuous Adaptive Feed (`crates/sanjevibe-core/src/taste/adaptive.rs`):** Upgraded to 2,000-event bounded SQLite storage with `taste_transitions` (1,000 edges) and `taste_weights` (top 500). Adds Day-1 cold-start seeding from synced YouTube Music Likes & History, instant 6-hour session vibe vector (`lang:` `0.5×`, `artist:`/`kw:` `3.0×`), time-of-day context buckets, 30-day dislike hard-blocks, double-skip artist cooldowns, >3/24h fatigue penalties, and the 60/20/20 dynamic Home builder (`Made for Your Vibe`, `Because You Played <Seed>`, `Jump Back In`, `Your Liked Songs & Favorites`, `Fresh Discoveries`).
- **3-Way `Recommendation Mode` & Reset Controls:** Added `Adaptive Feed`, `Balanced Mix`, and `Exact YouTube Order` modes plus `Reset Taste Profile` (preserves YouTube Music auth/playlists/likes) on Desktop & Mobile, plus `more_like_this` / `export_compact_taste` IPC commands.
- **Automated Verification & Windows `--self-check` CI Gate:** Added `tests/regression_shield.rs`, `tests/mock_innertube_e2e.rs` (local loopback mock server), `src/lib/home-sync.test.ts`, and native `--self-check` execution on **both** `windows-latest` and `macos-15` in `.github/workflows/release.yml`.
- Bumped Android `versionCode` to `15` and version manifests to `1.6.0`.

## [1.5.0] - 2026-12-25

### Added
- **Recency-Weighted Adaptive Taste Engine (`crates/sanjevibe-core/src/taste/adaptive.rs`):** SQLite-backed `taste_events` (bounded to the latest 500 events with index) and `taste_weights` tables tracking explicit and implicit signals (`CompleteHigh +1.0`, `CompleteMid +0.4`, `EarlySkip -0.8`, `Replay24h +1.5`, `QueueAdd +0.8`, `Download +1.2`, `Like +3.0`, `Dislike -3.0`). Uses a blended exponential decay (`0.65` × 7-day half-life + `0.35` × 30-day half-life) plus a 10-track session vector.
- **Dynamic Home Shelf & Radio Parity:** Adds the `Based on Your Recent Listening` shelf (~80% affinity/history/likes + ~20% fresh discovery tracks) on Home while keeping track radio focused (demoting last-7-day hard skips and preventing >2 consecutive tracks from the same primary artist).
- **`Recommendation Mode` Toggle (Desktop & Mobile):** Choose between `Adaptive Taste Mix` (default on Home) and `Exact YouTube Order` (default on track radio) in `SettingsView.tsx` and `MobileTools.tsx`.
- **Instant Post-Login Sync Events:** Added `sanjevibe://home-updated` (`HOME_EVENT_NAME`) emitted after `import_ytmusic_session` and desktop login polling so Home, History, and Library → Liked Songs refresh immediately without manual reload.
- **Optional macOS Developer ID Signing & Notarization in CI:** `.github/workflows/release.yml` automatically switches from ad-hoc signing to Developer ID signing, `notarytool` submission, and stapling when `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, and `APPLE_TEAM_ID` secrets are configured.

### Fixed
- **Truthful YouTube Music vs Firebase Account Status:** The header avatar green dot in `MobileShell.tsx` now reflects `authDiagnostics.sessionValid` (YouTube Music connected) only—never Firebase preference backup alone. `AuthModal.tsx` and `SettingsView.tsx` clearly separate primary **Connect YouTube Music** from optional **Cloud Preferences Sync (Optional)** and remove outdated cookie-paste wording.
- **Multi-Origin Cookie Harvest & Liked Songs Fallback:** Desktop (`src-tauri/src/lib.rs`) and Android (`scripts/configure-android-release.py`) now harvest cookies across `music.youtube.com`, `www.youtube.com`, `www.google.com`, and `accounts.google.com`, pass `authuser` through to `import_ytmusic_session`, and fall back from `VLLM` → `LM` → `FEmusic_liked_videos` in `innertube/mod.rs`.
- Bumped Android `versionCode` to `14` (above prior test builds) and version manifests to `1.5.0`.

## [1.4.1] - 2026-12-23

### Fixed
- **Silent Session Renewal & Clean Home UI:** Removed both red Home-screen expiry pills (`Session expired · Reconnect` and `Reconnect YouTube Music Taste Sync`) from `SearchBrowseView.tsx`, softened Settings diagnostics to quiet muted controls, added `withSilentIdTokenRefresh` (`src/lib/auth-refresh.ts`) for single silent Firebase ID token refresh on `401` (ignoring `permission-denied` and transient errors), and added atomic `Set-Cookie` absorption + `RotateCookies` with exponential backoff (`60s → 30m`) resetting only on authenticated HTTP 2xx responses (skipping geo-block/unavailable `/player` `403`s). Also initialized `InnerTubeClient.app_dir` synchronously via `OnceLock` in `SanjeVibeCore::new()` to eliminate any startup write race.

### Performance & Memory
- **WebKit Artwork & GPU Blur Cuts:** Lowered `ArtworkImage` default `size` from `600` to `240` (while keeping `size={544}` on Mobile Now Playing, `size={360}` on 2-column Mixes cards / vinyl disc label, `size={600}` on desktop hero, `size={120}` on `PlayerBar`, and `size={1200}` on external `VinylDisplay`), gated `maxresdefault.jpg` / `sddefault.jpg` fallbacks by requested size, and removed `backdrop-blur-md` from persistent `MobileShell` sticky chrome.
- **Rust Heap, SQLite & Release Profile:** Capped buffered mono analysis samples to 6 minutes (`MAX_ANALYSIS_MONO_SECS`) and dropped Symphonia decoder/format buffers before FFT analysis, added SQLite memory cap pragmas (`cache_size = -2048`, `temp_store = FILE`, `mmap_size = 0`), and added `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`).
- Bumped Android `versionCode` to `10` and version manifests to `1.4.1`.

## [1.4.0] - 2026-12-22

### Added
- **Native Android Google Sign-In (Credential Manager):** Pure-Kotlin `@JavascriptInterface` bridge (`window.__SANJEVIBE_NATIVE_AUTH__`) wired idempotently via `scripts/configure-android-release.py` using `GetSignInWithGoogleOption` + `R.string.default_web_client_id`, `JSONObject.quote(...)` escaping, zero token logging, and `com.google.gms.google-services`. Decodes `ANDROID_GOOGLE_SERVICES_JSON_BASE64` fail-closed in CI and scrubs afterward.
- **Desktop Loopback OAuth + PKCE (`S256`):** Added `#[cfg(desktop)]` Tauri command `desktop_google_sign_in` (`src-tauri/src/desktop_oauth.rs`) opening the system default browser with ephemeral `127.0.0.1:0` loopback redirect, CSPRNG `state` validation, and Firebase `signInWithCredential` exchange.
- **Clean `AuthModal.tsx`:** Replaced the ~320-line DevTools cookie-paste dialog with one clean `"Continue with Google"` button shared across Desktop and Mobile (`< 768px`).
- **7-Stage Audio & Metadata Pipeline Facade:** Added `crates/sanjevibe-core/src/pipeline.rs` documenting and typing the linear flow (`innertube → metadata → stream_resolver → buffer → cache → audio::engine → Player UI`).
- **Timestamp-Aware Two-Way Taste Sync:** Added `src/lib/taste-sync.ts` (`mergeTastePreferences`) synced bidirectionally via Firestore (`users/{uid}/taste/profile`, locked to `request.auth.uid == userId`).

### Security
- Enforced `android:allowBackup="false"` on `<application>` in `AndroidManifest.xml`.
- Added `google-services.json` and `**/google-services.json` to `.gitignore`.
- Bumped Android `versionCode` to `9` and version manifests to `1.4.0`.

## [1.3.0] - 2026-12-22

### Fixed
- **Android Blank Top Black Bar:** Eliminated double safe-area top padding (removed global `padding-top: env(safe-area-inset-top)` from `src/index.css`) and configured matching `#0B0F14` status/nav bar colors in Android `themes.xml` and `MainActivity.kt` via `scripts/configure-android-release.py`.
- **Android Auth Persistence & Real Signed-Out State:** Added app-private `0600` session storage (`.ytmusic_session.json`) in `sanjevibe-core` so YouTube Music sessions persist on Android (fixing the hard failure in `import_ytmusic_session` where desktop `keyring` is unavailable). Replaced the fake signed-out `"S"` avatar in `MobileShell.tsx` with a real `User` icon and green sync badge when authenticated.
- **Strict Language + Era Taste & AutoPlay Engine:** Added Unicode script + artist/token language detection (`Tamil`, `Telugu`, `Kannada`, `Malayalam`, `Hindi`, `English`), `EraPreference` (`Modern` / `Balanced` / `Classic`), hard language locking (so modern Tamil sessions never jump to 90s Hindi), `< 20s` skip cooldown penalties, and language-safe fallback search queries.
- **Google Takeout Importer:** Added `parse_takeout_watch_history` and `import_takeout_history` IPC + mobile `Tools -> Smart Mix & Taste` importer for `watch-history.json`.

### Added
- **Smart Mix & Taste Controls:** Preferred Languages multi-select chips, Era Preference selector, `Lock AutoPlay to current language` toggle, `Reset` button, and Takeout `watch-history.json` import inside `MobileTools.tsx`.
- Bumped Android `versionCode` to `8` and version manifests to `1.3.0`.

## [1.2.1] - 2026-12-22

### Fixed
- **Mobile 2-Column Card Overflow:** Added `min-w-0 overflow-hidden` and `w-full truncate leading-[1.4]` across all mobile 2-column card grids (`MobileHome.tsx`, `MobileLibrary.tsx`, `MobileDetailViews.tsx`, `MobileSearch.tsx`) so long titles/subtitles truncate cleanly inside card bounds at `320px`, `360px`, `390px`, and `430px` without clipping Devanagari matras.
- **Unified Android CI Workflow:** Refactored `.github/workflows/release.yml` to invoke `.github/workflows/android-apk.yml` via `workflow_call` (single Android build + 16 KB + API 34/35 emulator verification per release tag) with Gradle caching and a transient retry safeguard, eliminating concurrent Maven Central HTTP `429` failures.
- Bumped Android `versionCode` to `7` and version manifests to `1.2.1`.

## [1.2.0] - 2026-12-22

### Added
- **Full Mobile UI (`< 768px`):** Implemented all 23 Stitch mobile screens under `src/components/mobile/` (`Home`, `Explore`, `Search`, `Library`, `Liked Songs`, `Playlists`, `Playlist/Album/Artist Detail`, `Now Playing`, `Queue`, `Vinyl Mode`, `Tools & Settings`, `Audio Modes`, `Custom Mixer`, `AutoMix`, `Engineer Studio`, `Audio & Playback`, `Appearance`, `Downloads & Storage`, `Performance`, `Privacy`, `About`) wired to real SanjeVibe state and Tauri IPC commands. Zero desktop (`>= 768px`) regressions.
- **Android Emulator Smoke Gate:** Extracted `scripts/emulator-smoke-test.sh` for API 34 & API 35 launch/background/force-stop/relaunch verification with screenshot capture and logcat crash checks.

## [1.1.0] - 2026-12-22

### Added
- **Signed & Verified Android APK:** Permanent 2048-bit RSA release keystore signing (`v1` + `v2` schemes, `compileSdk = 35`, `targetSdk = 35`, `versionCode = 2`), minimal manifest permissions audit, `zipalign` verification, and `apksigner verify` gate in CI.
- **iOS AudioToolbox/CoreAudio/AVFoundation Linkage:** Explicit framework linkage in `src-tauri/build.rs` for `target_os = "ios"` builds.
- **Inline Library Search, Filter & Sort:** `"Search in Your Library"` filter bar, `All / Liked / Playlists / Downloads` chips, and `Recent / A–Z / Artist` sorting.
- **Global Search Shortcuts:** `Cmd/Ctrl+K` and `Cmd/Ctrl+Shift+L` focus the global search bar from anywhere outside text inputs.
- **Collapsible & Resizable Panels:** Persisted collapse/width for the left Library sidebar (`192–340px`) and right **Now Playing / Lyrics** drawer (`280–440px`).
- **Drag-and-Drop Queue Reordering:** Pointer drag-and-drop reordering in `Next in queue` alongside Up/Down buttons.
- **In-App "What's New" Releases Bell:** On-demand public GitHub Releases popover with offline fallback.
- **Inline Playlist Editing:** Inline playlist rename (`rename_playlist`) and track removal (`remove_from_playlist`) directly from the playlist detail view.
- **Spotify / CSV Library Importer:** Guided CSV parser (`Exportify` / generic CSV) resolving tracks via InnerTube search with live progress and summary.

### Security & Dependencies
- Upgraded `rusqlite` `0.32` → `0.44` (`libsqlite3-sys` `0.41.0`, resolving `RUSTSEC-2026-0459`).
- Upgraded `ringbuf` `0.4` → `0.6.0` (resolving `RUSTSEC-2026-0293`).
- Documented `RUSTSEC-2026-0543` (`chrono` unmaintained informational notice) in `audit.toml` and `SECURITY.md`.

## [1.0.0] - 2026-12-22

First desktop release-gate build (`macOS` Apple Silicon `.dmg`, ready for tagged Windows `.msi`/`.exe` builds via CI).

### Added
- **Full Home Page Taste Sync & Auth Diagnostics:**
  - Multi-origin cookie extraction across `google.com`, `www.google.com`, and `music.youtube.com` without logging secret values.
  - `Origin`, `X-Origin`, `X-Goog-AuthUser`, `X-Goog-Visitor-Id` (captured from InnerTube responses), and optional `X-Goog-PageId` headers on InnerTube requests.
  - `get_auth_diagnostics()` IPC command and Settings diagnostics panel (key names only, zero secrets) plus OS Keychain status/error surfacing.
  - Full personalized Home shelf builder (`Quick Picks / Listen Again`, `From Your YouTube Music Library`, `More Like <Top Artist>` radio mixes, and taste-ranked `FEmusic_home` shelves suppressing unrelated regional filler).
  - Home-level **Refresh / Sync Taste** button updating both the Featured Selection hero card and all Home shelves atomically.
- **Offline Downloads (End-to-End):**
  - SQLite `downloads` table storing file path, byte size, codec, bitrate, timestamp, and track metadata.
  - Atomic temp `.part` write → rename downloads with throttled `sanjevibe://download-progress` events (`queued`, `downloading`, `completed`, `failed`).
  - Strict offline-first playback priority (checks local offline file before hitting InnerTube).
  - Download buttons across track rows, `PlayerBar`, and `LyricsDrawer`, `Download All` on Album/Playlist/Featured detail views, and an upgraded **Downloads** tab with storage usage, `"Offline Ready"` badge, codec/bitrate/size info, play offline, and delete.
- **Desktop Media Keys & System Controls (`souvlaki`):**
  - Desktop-gated `souvlaki = "0.9"` initialized on the main thread for macOS `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` (`F7`/`F8`/`F9`, Control Center, Lock Screen, Bluetooth controls) and Windows SMTC.
  - In-app keyboard shortcuts: `Space` (play/pause), `ArrowLeft`/`ArrowRight` (±5s seek), `Cmd/Ctrl+ArrowLeft`/`ArrowRight` (previous/next track), alongside `Cmd/Ctrl+Shift+E` (Engineer Studio).
- **Release Infrastructure:**
  - Added `README.md`, `CHANGELOG.md`, `docs/INSTALL-MAC.md`, and `.github/workflows/release.yml` for tagged desktop builds.
  - Bumped workspace version to `1.0.0` across `Cargo.toml`, `package.json`, and `src-tauri/tauri.conf.json`.

### Verified
- `cargo test --workspace` — 41 passed (40 in `sanjevibe-core`, 1 in `sanjevibe-desktop`), 0 failed.
- `cargo clippy --workspace --all-targets -- -D warnings` — 0 warnings.
- `npm run build` (`tsc && vite build`) — 0 errors.
- `impeccable detect` — `[]` (0 violations).

### Changed
- Aligned repository license consistently to **GPL-3.0** across `LICENSE`, `Cargo.toml`, `README.md`, and `docs/INSTALL-MAC.md`.
- Hardened `.github/workflows/release.yml` to build the macOS `.app` via `tauri build --target aarch64-apple-darwin --bundles app` and package/verify the `.dmg` directly with `hdiutil` (avoiding Finder AppleScript error `-10006`).

### Known Notes
- Mobile targets (`android` / `ios`) are planned as a next-phase follow-up.
