# Playback Engine Architecture (`v2.0.0`)

SanjeVibe's playback engine separates high-priority playback state from network downloads, beat analysis, and UI rendering.

## Core Components

- **`PlaybackCoordinator` (`crates/sanjevibe-core/src/playback_coordinator.rs`)**
  - Holds `(generation, PlaybackPhase)` atomically under a single leaf mutex so `set_phase_if_current(gen, phase)` has no TOCTOU window.
  - Issues monotonic `seq` numbers and a process/instance-unique `core_epoch` stamped onto both `PlaybackStateEvent` and `PlaybackTelemetryEvent`.
  - Tracks `desired_playing` so pausing during `Resolving`/`Connecting`/`Buffering` persists instead of being overridden when audio opens.
  - Gates all background task slots (`load`, `prefetch`, `analysis`, `mix`) by `gen`; stale tasks abort their own handle and never cancel the active track.

- **`CancelToken` & `PlaybackMetrics` (`crates/sanjevibe-core/src/perf.rs`)**
  - Cooperative cancellation token waking both Tokio futures (`tokio::pin!(notified); notified.as_mut().enable()`) and synchronous reader waits.
  - Bounded 64-entry latency trace ring buffer and counters exposed via `get_perf_snapshot` (zero URLs, cookies, tokens, titles, or IDs).

- **`ProgressiveBuffer` & `ProgressiveReader` (`crates/sanjevibe-core/src/cache/progressive.rs`)**
  - Disk-backed streaming buffer with unique per-attempt temp paths (`{stem}.{gen}.{req_id}.{seq}.part`) to prevent rapid `A -> B -> A` skips from deleting active downloads.
  - Supports `set_cancel(next_token)` for safe prefetch promotion from Track A to Track B.
  - Distinguishes temporary starvation from failure/cancel/EOF; rejects truncated finalization when `total > 0 && written < total`; cleans up aborted `.part` files via RAII drop guard.

- **Stream Resolution & Downloads (`crates/sanjevibe-core/src/innertube/`, `cache/downloader.rs`, `cache/mod.rs`)**
  - Shares one keep-alive `reqwest::Client` (`connect_timeout = 6s`, per-request JSON timeouts, per-chunk streaming read timeouts — no global whole-body timeout killing long tracks).
  - Filters candidates to codecs Symphonia supports (skipping Opus/WebM/AC-3/EC-3).
  - Enforces HTTPS allowlists, redirect validation (including empty userinfo and port 443), `MAX_AUDIO_FILE_BYTES`, HTTP `200` rejection on non-zero Range offsets, and `sync_all()` error propagation.
  - Strips query URLs from `CoreError::Network` via `reqwest::Error::without_url()`.

- **Dual-Deck `AudioEngine` (`crates/sanjevibe-core/src/audio/`)**
  - Preserves `base_frames_snapshot` on `stop_deck_locked` and returns `0.0` when `song_id` is `None`.
  - Tracks `deck_open_failed` and `deck_has_first_frame` atomically for accurate failure reporting and rising-edge underrun counting.
  - Atomically finishes AutoMix transitions on premature outgoing EOF, aborts stalled incoming transitions leaving outgoing audio audible, and resets manual DJ crossfade on `start_track()`.
  - Fast-paths silence in the callback when idle and waits 50 ms on paused full-buffer decoder loops.
  - Supports `cpal` fallback sample rates and `F32`/`I16`/`U16` output formats while keeping `pending_host` retryable after init errors.

- **Tauri Driver & Frontend Sync (`src-tauri/src/`, `src/lib/playback-store.ts`, `src/lib/playback-change.ts`)**
  - Adaptive Tauri driver: 16 ms active, 80 ms loading/transitioning, pure `tick_notify` wait when `Idle`, wall-clock 80 ms telemetry gating.
  - Frontend rejects `generation < latest.generation` unconditionally (including `0`) and out-of-order same-generation `seq` updates, resets cleanly on `coreEpoch` change, and resets telemetry optimistically on track switches.
  - Single shared `deriveTransportUiState(playback, telemetry)` drives desktop `PlayerBar`, mobile mini-player, `MobileNowPlaying`, and `MobileVinylSheet` with retry/dismiss error states and drag-throttled seek/volume controls.
