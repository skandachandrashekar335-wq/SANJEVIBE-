# SanjeVibe Architecture

Developer notes covering process boundaries, authentication, audio/DSP execution, queue state, SQLite storage, and target-OS compilation gates. All paths are relative to the repository root.

## Process Boundary & IPC Flow

SanjeVibe splits UI, OS integration, and audio/data logic into three layers:

1. **Frontend (`src/`):** React 19 + TypeScript + Tailwind CSS rendered inside Tauri's WebView. All backend calls pass through `src/lib/sanjevibe-api.ts`. High-frequency playback telemetry (`positionSec`, `rmsAmplitude`, `beatPulse`) and download progress are isolated in external pub/sub stores (`src/lib/playback-store.ts`, `src/lib/downloads-store.ts`) so root views do not re-render at tick cadence.
2. **Tauri v2 Shell (`src-tauri/`):** `src-tauri/src/lib.rs` wraps a shared `Arc<SanjeVibeCore>` in `AppState`, registers IPC commands via `tauri::generate_handler!`, runs a 60 Hz internal step loop (`tick_60hz_throttled`) that emits `sanjevibe://playback-state` on coarse changes or throttled telemetry ticks, emits `sanjevibe://auth-updated` and `sanjevibe://download-progress`, and initializes desktop media controls (`src-tauri/src/media_controls.rs`) on the main thread.
3. **Shared Rust Core (`crates/sanjevibe-core/`):** Zero-UI library crate housing InnerTube, taste ranking, lyrics, beat analysis, cache/SQLite, decoding, playback engine, and real-time `f64` DSP.

### Window Capabilities & CSP

- `src-tauri/capabilities/default.json` scopes window management and event permissions strictly to the `main` window.
- `src-tauri/capabilities/external-display.json` restricts the secondary Vinyl Display window (`external-display`) to `core:default`, `core:event:default`, and `core:window:allow-close`.
- Remote sign-in windows (`google-signin`) receive zero Tauri capabilities.
- `src-tauri/tauri.conf.json` enforces a Content Security Policy allowing local assets (`'self'`, `asset:`, `https://asset.localhost`), YouTube/Google artwork hosts (`https://*.ytimg.com`, `https://*.ggpht.com`, `https://lh3.googleusercontent.com`, `https://*.googleusercontent.com`), Google Fonts, and optional Firebase endpoints. `withGlobalTauri` is `false`.

## Authentication Header Construction & Keychain Lifecycle

All authenticated YouTube Music InnerTube requests (`FEmusic_home`, `FEmusic_explore`, `FEmusic_history`, `FEmusic_liked_playlists`, `VLLM`, `search`, and `WEB_REMIX` `/next` radio) share `InnerTubeClient::post_innertube_with_visitor` in `crates/sanjevibe-core/src/innertube/mod.rs`.

- **Session import (`import_ytmusic_session`):** `parse_ytmusic_cookie_input()` in `crates/sanjevibe-core/src/innertube/auth.rs` accepts either a raw `Cookie` header or Netscape `cookies.txt` (including `#HttpOnly_` entries), restricts Netscape rows to `youtube.com` / `google.com`, and requires at least one of `SAPISID`, `__Secure-1PAPISID`, or `__Secure-3PAPISID`.
- **Credential storage:** `save_auth_to_keychain()` / `load_auth_from_keychain()` / `clear_auth_from_keychain()` use `keyring` (macOS Keychain, Windows Credential Manager, Linux Secret Service), falling back to an atomic `0600` app-private `.ytmusic_session.json` file on platforms without a desktop keyring daemon (e.g., Android with `android:allowBackup="false"`). `get_auth_diagnostics()` exposes sorted cookie key names and item counts (`historyCount`, `likedSongsCount`, `likedPlaylistsCount`, `rdmmCount`) only — never secret values. `clear_auth()` purges the cached `taste_profile` row and `search_cache` while keeping local playlists, likes, and downloads intact.
- **Authorization header (`crates/sanjevibe-core/src/innertube/client.rs`):** Computes all three SHA-1 variants in one header:
  - `SAPISIDHASH <unix_ts>_<sha1>`
  - `SAPISID1PHASH <unix_ts>_<sha1>`
  - `SAPISID3PHASH <unix_ts>_<sha1>`
  When `data_sync_id` is present, it is prefixed to the signed input before hashing.
- **Request headers & Brand Accounts:** Sends `Origin: https://music.youtube.com`, `X-Origin: https://music.youtube.com`, `X-Goog-AuthUser` (default `"0"`), `X-Goog-Visitor-Id` (captured from `responseContext.visitorData`), and `X-Goog-PageId` when configured. In `context.user.onBehalfOfUser`, `auth.page_id` (optional 21-digit Brand Account channel ID) takes precedence over `auth.data_sync_id`.
- **Session canary:** Because YouTube returns HTTP 200 with a logged-out `messageRenderer` on expired cookies, `is_innertube_response_signed_in()` inspects account header markers and `responseContext.serviceTrackingParams` (`logged_in == "1"`).

## Playback, DSP Pipeline, AutoMix & Offline-First Resolution

### Audio Resolution Order

Before hitting InnerTube, `CacheManager::prepare_audio_fast()` (`crates/sanjevibe-core/src/cache/mod.rs`) resolves audio in this order:

1. **Dedicated offline downloads (`downloads` SQLite table)** via `resolve_offline_file()` (checks file existence and non-zero byte size; immune to LRU eviction).
2. **Legacy `tracks.local_file` path** if present, existing, and non-empty.
3. **Compressed LRU audio cache (`cache/audio/<video_id>.{m4a,aac}`)** managed by `CacheLru` (`DEFAULT_CACHE_LIMIT_BYTES = 500 MiB`).
4. **Streaming download with client fallback** (`crates/sanjevibe-core/src/cache/downloader.rs`): requests matching client `User-Agent` and media headers, rotates across `ANDROID_VR` / `IOS` / `TVHTML5_SIMPLY_EMBEDDED_PLAYER` / `VISIONOS` on HTTP `403`, falls back from sequential `Range` chunks to single-GET and then `VISIONOS` HLS ADTS AAC (`itag 234`/`233`) when needed. HLS segment parsing enforces `https://` outside unit tests.

All local cache and download filenames pass `sanitize_video_id()` (`crates/sanjevibe-core/src/cache/lru.rs`), permitting strictly `[A-Za-z0-9_-]` up to 64 characters and rejecting `..`, `/`, and `\`. `remove_download()` canonicalizes target paths and refuses deletions outside `data_dir/downloads`.

### Atomic Offline Writes

`download_offline_with_progress()` writes incoming audio to a `.part` temporary file, atomically renames it into `downloads/<video_id>.{m4a,aac}`, records byte size, codec (`AAC/M4A` or `ADTS AAC`), estimated bitrate, and timestamp in SQLite `downloads`, and emits throttled `sanjevibe://download-progress` events (`queued`, `downloading`, `completed`, `failed`).

### Real-Time Audio & DSP Pipeline

- **Decoding & buffering:** `symphonia` decodes compressed audio on worker threads (`crates/sanjevibe-core/src/audio/decoder.rs`) into bounded `ringbuf` ring buffers; full uncompressed tracks are never held in RAM.
- **Audio callback (`crates/sanjevibe-core/src/audio/callback.rs`):** Runs on the `cpal` output thread with zero locks and zero heap allocations. Live parameter updates (10-band EQ gain/Q, preamp, gain, stereo width, balance, compressor, limiter ceiling, crossfade, bass-swap frequency, manual DJ deck controls) cross the thread boundary via lock-free atomics/SeqLock snapshots.
- **DSP modules (`crates/sanjevibe-core/src/dsp/`):**
  - `biquad.rs`: `f64` peaking/low-shelf/high-shelf biquads and Linkwitz-Riley 4th-order (`LR4`) crossover filters.
  - `mixer.rs`: 10-band ISO parametric EQ (`31 Hz`–`16 kHz`), preamp, gain, Mid/Side stereo width, and balance.
  - `modes.rs`: `VocalFocus` (Mid/Side side attenuation + presence lift), `BassMode` (low shelf + soft-clip limiter), `NightMode` (dynamic range compression), `Spatial` (subtle stereo widening).
  - `automix.rs`: Dual-deck blend with silence trimming, beat-matched tempo adjustment when BPMs align (`crates/sanjevibe-core/src/analysis/mod.rs`), and mid-blend `LR4` bass swap (high-pass fading deck A, low-pass entering deck B).
- **Fast start:** Playback starts as soon as audio prepares; beat/BPM analysis runs asynchronously via `compute_analysis_background()` and updates the scheduled AutoMix transition plan once complete.

## SQLite Schema Overview

Managed by `LibraryDb` in `crates/sanjevibe-core/src/cache/db.rs` (WAL mode, foreign keys enabled):

| Table | Purpose |
| --- | --- |
| `tracks` | Indexed song metadata, likes, play/skip counts, dislikes, listened seconds, legacy `local_file` |
| `playlists` | User playlists (`name`, `created_at`, `track_ids_json`) |
| `mixer_presets` | User and default Custom Mixer presets |
| `studio_presets` | Six built-in Studio Presets plus custom Sound Engineer presets |
| `normal_profile` | Single-row snapshot capturing listener settings before applying a Studio Preset |
| `taste_profile` | Cached weighted `TasteProfile` (`top_artists`, `recent_tracks`, exclusions, `session_valid`) |
| `excluded_artists` | Normalized lowercase artist names excluded from Home, Explore, and AutoPlay |
| `downloads` | Offline file metadata (`local_path`, `byte_size`, `codec`, `bitrate_kbps`, `downloaded_at`) |
| `auth_state` | Legacy fallback row cleared whenever OS Keychain storage succeeds |
| `app_settings` | Key/value persistent settings (stores `autoplay_similar_songs`, default `true`) |

## Two-Tier Queue & AutoPlay State Machine

`QueueState` in `crates/sanjevibe-core/src/lib.rs` implements a Spotify-style two-tier queue:

- **Tier 1 (`manual_queue`):** Priority tracks added via `play_next` (insert at index `0`) or `add_to_queue` (append to end). Supports `move_manual_queue`, `remove_manual_queue_at`, and `clear_manual_queue` (clears only manual additions without interrupting playback or `items`).
- **Tier 2 (`items` + `index`):** Active album, playlist, search, or AutoPlay context queue. When a manual track pops, it plays via `active_manual_track` so the context cursor `items[index]` stays intact.
- **Advancement priority (`next_track`):**
  1. If `repeat_mode == RepeatMode::One`: seek current track to `0.0`.
  2. Pop `manual_queue[0]` into `active_manual_track`.
  3. Else clear `active_manual_track` and advance `index + 1` in `items`.
  4. Else if `repeat_mode == RepeatMode::All`: wrap `index` to `0`.
  5. Else if `autoplay_similar_songs == true`: trigger `spawn_autoplay_find_and_play()`.
- **AutoPlay pre-fetch & dual-graph Mix engine:**
  - Single-track plays (`play_song`) immediately create a named `Mix - <Seed>` queue; any queue position with `<= 5` remaining tracks (`should_trigger_autoplay()`) while `repeat_mode == RepeatMode::Off` calls `innertube.up_next_dual_graph()` (`WEB` `RD<id>` + `RDMM` My Mix fused with `WEB_REMIX` `RDAMVM<id>` + `"Related"` tab + local SQLite transitions).
  - Manual queue head changes (`remove_manual_queue_at(0)`, `move_manual_queue` involving index `0`) invalidate `next_prepared`, cancel scheduled AutoMix transitions, and re-prefetch immediately.
  - `previous_track()` clears `active_manual_track` and returns to the active context cursor `items[index]` before stepping back.
  - If the queue runs empty at track end with AutoPlay enabled, `autoplay_finding` flips to `true`, `/next` runs with a 10-second timeout, and if empty/timed out it falls back to `innertube.search_similar_tracks()` (and a language-safe retry query that executes the same load/analysis/prefetch path).
  - `fuse_dual_graph_mix()` (`crates/sanjevibe-core/src/taste/ranker.rs`) applies junk filtering (allowing official `Visualizer` / `Lyric Video`), artist-aware canonical dedupe, movie/album + artist interleaving, controlled ~1-in-6 multi-language `RDMM` crossover only when user history spans >= 2 languages, and populates `AutoPlayDiagnostics` (`excluded_count`, `crossover_count`, `unique_artists`, `latency_ms`, `language_distribution`).

## Taste-Synced Home & Explore Pipeline

- **Home (`build_personalized_home_sections`):** Ranks sections in priority order: (1) `Quick Picks · Listen Again`, (2) `From Your YouTube Music Library`, (3) `More Like <Top Artist>` radio shelves, and (4) `FEmusic_home` shelves overlapping `TasteProfile`. Unrelated regional filler is dropped when personalized shelves exist.
- **Explore (`build_personalized_explore`):** Separates `RefKind::Category` navigation pills (`New releases`, `Charts`, `Moods & genres`, `Podcasts`) from album/track grids, selects the highest-resolution valid thumbnail by `width` (`crates/sanjevibe-core/src/innertube/parser.rs`), keeps default `sections` strictly taste-matched, and moves unmatched releases into `global_sections` behind a collapsed toggle. Guest mode with empty history sets `has_personalization = false` so the UI renders a Connect CTA.

## Desktop vs Mobile Compilation Gates

| Concern | Desktop (`macos` / `windows` / `linux`) | Mobile (`android` / `ios`) |
| --- | --- | --- |
| `souvlaki` OS media controls | Enabled in `src-tauri/Cargo.toml` under `cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))`. Windows passes real `main` window `hwnd()`. | Excluded at compile time; no-op stubs in `src-tauri/src/media_controls.rs`. |
| `keyring` credential storage | Enabled via `apple-native` (macOS), `windows-native` (Windows), `sync-secret-service` (Linux). | iOS uses `apple-native`; Android excludes `keyring` (`cfg(not(target_os = "android"))`) and returns a non-panicking error rather than writing plaintext cookies. |
| External Vinyl Display & login window | `WebviewWindowBuilder` enabled under `#[cfg(desktop)]`. | Returns a clean runtime error under `#[cfg(not(desktop))]`. |
| Viewport safe areas | Standard full-window layout. | `viewport-fit=cover` in `index.html` and `env(safe-area-inset-*)` padding in `src/index.css`. |
| CI build status | Required jobs (`release-macos`, `release-windows`). | Marked `experimental` (`continue-on-error: true`) in `.github/workflows/release.yml`. |
