# Performance Measurements — SanjeVibe v2.0.0

All figures are measured directly on macOS Apple Silicon (debug/dev Rust tests unless noted) or Vite production builds. No benchmark numbers are estimated or extrapolated.

## v2.0.0 Controlled Automated Measurements (`playback_stress`, `recommendation_eval`, `perf_bench`)

| Metric | Measured (debug profile) | Notes |
| --- | ---: | --- |
| Rapid burst `10` skips | `0.29 ms` total (`18` stale tasks cancelled) | `SanjeVibeCore::new_headless` |
| Rapid burst `30` skips | `0.61 ms` total (`78` stale tasks cancelled) | `SanjeVibeCore::new_headless` |
| Rapid burst `100` skips | `2.09 ms` total (`278` stale tasks cancelled) | `SanjeVibeCore::new_headless` |
| Cached track switch | `p50 = 0.12 ms`, `p95 = 0.40 ms`, `p99 = 0.40 ms` | 10 local WAV cache hits |
| Progressive buffer `time_to_playable` | `0.01 ms` | `ProgressiveBuffer::wait_for_bytes(192 KiB)` before delayed body |
| SQLite `10k`-row indexed query | `0.82 ms` | Uses `idx_tracks_disliked` index scan |
| Streaming analyzer (19 s WAV) | `100.91 ms` (`bpm = 120.09`, `lead = 1.50 s`, `end = 17.54 s`) | Hop-batched rolling FFT + RMS envelope |
| `perf_bench` (`10k` filter + `3.5k` rank) | `filter_10k = 195.10 ms`, `rank_3.5k = 113.46 ms`, `art_1k = 11.40 ms`, `eq_140 = 0.06 ms`, `csv_500 = 1.43 ms` | Unoptimized debug profile |
| Recommendation eval (9 profiles + pivot) | `0.87–1.65 ms` per profile | `P@5 = 1.00`, `NDCG@5 = 1.00`, `diversity = 1.00`, `lang = 1.00` |
| Frontend `npm run build` | `0.99 s` | Code-split Vite production bundle |

> Network-bound targets (real cold start to audible output over cellular/Wi-Fi, real Android process RSS on Samsung Galaxy A73) require physical-device testing (`DEVICE TEST PENDING`).

## Historical Baseline — v1.8.1

All figures below were measured directly on macOS Apple Silicon (M5, 16 GB RAM) or Vite production builds.

## Frontend Bundle Splitting (`npm run build`)

| Artifact | v1.8.0 (Single Bundle) | v1.8.1 (Code-Split) | Change |
| --- | ---: | ---: | ---: |
| Initial entry JS (`dist/assets/index-*.js`) | `1,282.29 kB` (`325.57 kB` gzip) | `456.05 kB` (`120.54 kB` gzip) | **-64.4%** raw / **-63.0%** gzip |
| `firebase-vendor-*.js` | inlined in entry | `712.74 kB` (`180.65 kB` gzip) | Split chunk |
| `icons-vendor-*.js` | inlined in entry | `40.26 kB` (`9.43 kB` gzip) | Split chunk |
| Lazy `EngineerModeView-*.js` | inlined in entry | `24.59 kB` (`5.98 kB` gzip) | Loaded on demand |
| Lazy `MixerPanel-*.js` | inlined in entry | `16.59 kB` (`4.41 kB` gzip) | Loaded on demand |
| Lazy `SettingsView-*.js` | inlined in entry | `13.59 kB` (`3.92 kB` gzip) | Loaded on demand |
| Lazy `LyricsDrawer-*.js` | inlined in entry | `9.70 kB` (`2.95 kB` gzip) | Loaded on demand |
| Lazy `CsvImportModal-*.js` | inlined in entry | `6.50 kB` (`2.39 kB` gzip) | Loaded on demand |
| Lazy `VinylDisplay-*.js` | inlined in entry | `5.65 kB` (`2.04 kB` gzip) | Loaded on demand |

## macOS Cold-Home Physical Footprint (12s Post-Launch, Release `.app`)

| Process | v1.8.0 Baseline | v1.8.1 Measured | Change |
| --- | ---: | ---: | ---: |
| `sanjevibe-desktop` | `47 MB` | `43 MB` | **-4 MB** |
| `com.apple.WebKit.WebContent` | `83 MB` | `50 MB` | **-33 MB (-39.8%)** |
| `com.apple.WebKit.GPU` | `23 MB` | `21 MB` | **-2 MB** |
| `com.apple.WebKit.Networking` | `6.1 MB` (`6,208 KB`) | `6.0 MB` (`6,129 KB`) | **-0.1 MB** |
| **Total** | **`~159 MB`** | **`~120 MB`** | **-39 MB (-24.5%)** |

## Test & Benchmark Notes

- `mock_innertube_e2e` runtime: dropped from hanging on host OS Keychain / real `music.youtube.com` / `accounts.google.com` in `v1.8.0` to **`0.05 s`** in `v1.8.1` after test Keychain & endpoint isolation.
- `perf_bench` (`10k` AutoPlay candidate scoring/filtering): **`0.23 s`** in debug profile.
- Rust core memory guards enforced by `regression_shield`: `MAX_ANALYSIS_MONO_SECS = 360`, SQLite `cache_size = -2048`, `temp_store = FILE`, `mmap_size = 0`, `stream_cache <= 20`, `thumb_cache <= 25 MB`.
