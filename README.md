# SanjeVibe

[![Release](https://img.shields.io/github/v/release/skandachandrashekar335-wq/SANJEVIBE-?style=flat-square&label=release)](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/latest)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Android%20%7C%20iOS-269FD6?style=flat-square)](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/latest)

Cross-platform, ad-free YouTube Music client built on a single shared Rust core (`crates/sanjevibe-core`) with a Tauri v2 + React/TypeScript shell. Targets macOS (Apple Silicon), Windows (`x64`), Android (`arm64-v8a` + `armeabi-v7a`), and experimental unsigned iOS builds.

> Unofficial, independent open-source project. Not affiliated with YouTube, Google, Spotify, or Apple. See [DISCLAIMER.md](DISCLAIMER.md) and [PRIVACY.md](PRIVACY.md).

---

## Features

- **Shared Rust engine (`sanjevibe-core`):** InnerTube API client with startup DNS/TLS + `VISIONOS` `visitorData` pre-warming, 25-entry search LRU cache, 20-entry bounded `stream_cache`, `6 s` per-client stream timeouts, sequential range downloader (`256 KiB` first burst, `512 KiB` chunks), LRU disk cache, offline downloads, SQLite library, DPR-tiered artwork pipeline (`artwork.rs`), SSRF-guarded `25 MB` LRU disk thumbnail cache (`thumb_cache.rs` via `svthumb://` / `http://svthumb.localhost`), analytic EQ curve + SVG generator (`eq_curve.rs`), auth error policy (`auth_policy.rs`), feed cache epoch guards (`feed_cache.rs`), queue/search/settings sanitizers (`queue_vm.rs`, `search_vm.rs`, `settings_schema.rs`), CSV/release/view-model helpers (`view_models.rs`), lyrics client, beat/silence analysis, and lock-free dual-deck audio (`symphonia`, `cpal`, `ringbuf`).
- **One-tap YouTube Music sign-in:** Embedded native WebView login hands session cookies directly to OS Keychain (desktop) or `0600` app-private storage (Android), harvests across `music.youtube.com`, `www.youtube.com`, `youtube.com`, `www.google.com`, and `accounts.google.com`, passes `authuser`, clears stale guest `visitorData`, partitions caches by `account_scope_key`, guards updates with monotonic `home_epoch`, and emits live `sanjevibe://home-updated` refresh events.
- **Adaptive taste engine & dual-graph YouTube Mix AutoPlay:** Tracks listening signals (`complete`, `early/instant skip`, `double-skip cooldown`, `replay 1h/24h`, `queue add`, `playlist add`, `download`, `more like this`, `like`, `dislike`) in bounded SQLite storage (`taste_events` ≤ 2,000, `taste_weights` ≤ 500, `taste_transitions` ≤ 1,000). Fuses main YouTube `WEB` (`RD<seed>` + `RDMM` My Mix) with `WEB_REMIX` (`RDAMVM<seed>` + `"Related"` tab) and local transitions—including 2026 `lockupViewModel` / `playlistPanelVideoRenderer` parsing, official `Visualizer` / `Lyric Video` allowlisting, artist-aware deduplication, movie/album + artist interleaving, and controlled ~1-in-6 multi-language `RDMM` crossover for multilingual listeners. Playing any single song opens an instant named `Mix - <Seed>` queue (refilling at `<= 5` remaining) while preserving Tier 1 `manual_queue`. Personalized `MobileExplore`, `onResume()` catch-up sync, **Sync & Mix Diagnostics**, **More like this** / **Not interested**, **Recommendation Mode** (`Adaptive Feed`, `Balanced Mix`, `Exact YouTube Order`), and **Reset Taste Profile** work across Desktop and Mobile.
- **Real-time f64 DSP pipeline:** 10-band parametric EQ, AutoMix dual-deck crossfade with LR4 bass swap, Audio Modes (`Standard`, `VocalFocus`, `BassMode`, `NightMode`, `Spatial`, `Engineer`), 6 built-in Studio Presets, and a tucked-away Sound Engineer / DJ Tuner (`Cmd/Ctrl+Shift+E`).
- **Two-tier queue:** Manual priority queue (`Play Next` / `Add to Queue`) plays strictly ahead of AutoPlay radio.
- **Word-synced lyrics & Vinyl Mode:** LyricsPlus primary + LRCLIB fallback with non-Latin transliteration (Tamil, Hindi, Telugu, Korean, etc.) and external display fullscreen vinyl view.
- **Lean memory footprint & crisp artwork:** Bounded 6-minute mono analysis buffer (`MAX_ANALYSIS_MONO_SECS = 360`), capped SQLite pragmas (`cache_size = -2048`, `mmap_size = 0`), `25 MB` LRU disk thumbnail cache (`svthumb://`), deferred offscreen shelves/rows (`content-visibility: auto`), `contain: layout paint` on `ArtworkImage`, DPR-tiered Rust artwork (`64 px` ambient backdrop, `180 px` thumbs, `544 px` grids/vinyl label, `720 px` drawer, `1000 px` mobile Now Playing hero with `120×90` placeholder rejection), and release LTO + symbol stripping (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`).
- **Optional Firebase preference backup:** Separate from YouTube Music session cookies—backs up only EQ presets, language/era preferences, and SanjeVibe metadata across devices.

---

## Downloads & First-Launch Guide

Download the latest binaries from [GitHub Releases (`Latest`)](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/latest).

### Android (`.apk`, `arm64-v8a` + `armeabi-v7a`, `minSdk 24`, `targetSdk 35`, `versionCode 19`)

1. Download `SanjeVibe-v1.8.1-android.apk` from Releases.
2. Open the downloaded file and allow **Install unknown apps** (`Allow from this source`) for your browser or file manager.
3. If Google Play Protect prompts on sideload, tap **More details → Install anyway** (or **Install without scanning**).
4. Releases are signed with the same persistent 2048-bit RSA release keystore so future updates install in place without uninstalling.
   - Cert SHA-256 fingerprint: `38:C0:01:67:98:E0:14:D5:B4:E7:B0:99:EF:00:71:6A:A9:2D:07:F4:8C:CE:E3:13:AF:23:23:5F:E8:62:D8:C4`
   - *Note:* Google's Android developer verification requirements for sideloaded apps are expanding globally in 2027; future releases will track console verification requirements before enforcement.

### macOS (Apple Silicon `arm64` `.dmg`)

1. Download `SanjeVibe_1.8.1_aarch64.dmg` and verify its SHA-256 hash below.
2. Open the `.dmg` and drag **SanjeVibe.app** into `/Applications`.
3. Current free-tier releases are ad-hoc signed rather than Apple Developer ID notarized. On first launch, either:
   - Open **System Settings › Privacy & Security** and click **Open Anyway**, or
   - Run in Terminal:
     ```bash
     xattr -dr com.apple.quarantine /Applications/SanjeVibe.app
     ```
4. See [docs/INSTALL-MAC.md](docs/INSTALL-MAC.md) for troubleshooting. The release workflow (`.github/workflows/release.yml`) automatically switches to Developer ID signing and `notarytool` notarization once Apple signing secrets are configured.

### Windows (`x64` `.msi` / `.exe`)

1. Download `SanjeVibe_1.8.1_x64-setup.exe` (NSIS) or `SanjeVibe_1.8.1_x64_en-US.msi`.
2. If Windows SmartScreen appears on an unsigned installer, click **More info → Run anyway**.
3. Windows installers are built and verified natively on `windows-latest` CI via `cargo test --workspace` and headless `sanjevibe-desktop.exe --self-check`.

### iOS (unsigned `.ipa`, experimental)

1. Sideload `SanjeVibe-v1.8.1-ios-unsigned.ipa` using **AltStore** or **SideStore**, or add `altstore.json` from the release page as a custom source.
2. See [docs/LEGAL_AND_STORE_NOTES.md](docs/LEGAL_AND_STORE_NOTES.md) for platform caveats.

### Verify Downloads (SHA-256)

Download `SHA256SUMS.txt` alongside your installer into the same folder, then verify:

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing

# Windows (PowerShell)
Get-FileHash .\SanjeVibe_1.8.1_x64-setup.exe -Algorithm SHA256
```

---

## Account Modes: Connect YouTube Music vs Cloud Preferences Sync

SanjeVibe keeps both account layers strictly separate so the UI never implies YouTube Music is connected when it is not:

| Option | Purpose | Where stored | Avatar indicator |
| --- | --- | --- | --- |
| **Connect YouTube Music** (primary) | Syncs your real YouTube Music Likes (`VLLM` / `LM` / `FEmusic_liked_videos`), History (`FEmusic_history`), Playlists, and personalized Home/recommendations via Google's own sign-in page. | On-device only (OS Keychain or `0600` app-private `.ytmusic_session.json`). Never uploaded to Firebase. | Initials + green dot |
| **Cloud Preferences Sync (Optional)** | Backs up EQ presets, language/era preferences, and SanjeVibe metadata across devices via Firebase Auth + Firestore (`users/{uid}/taste/*`). | Google Firebase (scoped strictly to your UID; does not read Gmail, Drive, or Contacts). | Initials, muted ring (no green dot unless YT Music is also connected) |

No manual cookie copying is required in normal usage. The app also runs completely signed out in Guest mode for search, playback, playlists, DSP, and offline downloads.

---

## Why Rust Drives SanjeVibe

All core streaming, caching, DSP, artwork, `svthumb://` disk caching, taste scoring, AutoPlay fusion, auth classification, EQ curve evaluation, queue/search helpers, IPC parameter sanitization, and CSV/release parsing live in `crates/sanjevibe-core`, leaving React/TypeScript strictly as a thin view layer over Tauri v2 IPC. Across tracked `.rs` / `.ts(x)` / `.py` / `.css` / `.sh` / `.html` source files (excluding docs, images, lockfiles, and manifests), the codebase split is **Rust 58.7% (908,208 B) / TypeScript 38.9% (601,377 B) / Python + CSS + Shell + HTML 2.5% (38,130 B)**.

---

## Architecture

```text
React + TypeScript + Tailwind (src/)
        │  Tauri v2 IPC commands & events
        │  (playback-state, auth-updated, home-updated, download-progress)
        ▼
Tauri Host (src-tauri/)
  • desktop_oauth.rs (system browser loopback PKCE for Firebase on desktop)
  • media_controls.rs (OS media keys / metadata)
  • Android NativeAuthBridge (injected via scripts/configure-android-release.py)
        │
        ▼
sanjevibe-core (crates/sanjevibe-core/)  — zero UI dependencies
  • innertube/   InnerTube API, VISIONOS-first streams, SAPISIDHASH, Set-Cookie rotation
  • cache/       Sequential range downloader, LRU disk cache, SQLite library & taste_events
  • taste/       Language/era filters, Home/Explore ranking, adaptive.rs recency engine
  • lyrics/      LyricsPlus + LRCLIB with non-Latin transliteration
  • analysis/    Bounded 6-minute BPM/beat & silence detector
  • audio/       Lock-free dual-deck playback (symphonia + cpal + ringbuf)
  • dsp/         f64 biquad EQ, AutoMix LR4 bass swap, Audio Modes, Studio Presets
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for module details and threading boundaries.

---

## Build & Verify From Source

Prerequisites: Node.js 22+, Rust stable (`rustup`), and platform Tauri v2 dependencies (Xcode CLT on macOS, WebView2/MSVC on Windows, WebKit2GTK + ALSA on Linux).

```bash
npm ci
python3 scripts/configure-android-release.py --self-test
npx tsc --noEmit
npm run build
node --test src/lib/*.test.ts
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Run desktop dev or build a macOS `.app`:

```bash
npm run tauri dev
npx tauri build --target aarch64-apple-darwin --bundles app
```

Android APKs and iOS `.ipa` archives build cleanly via GitHub Actions (`.github/workflows/android-apk.yml`, `.github/workflows/release.yml`, `.github/workflows/ios-ipa.yml`).

---

## Documentation

- [CHANGELOG.md](CHANGELOG.md) — release history
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Rust core and Tauri bridge design
- [docs/youtube-algorithm-study.md](docs/youtube-algorithm-study.md) — sanitized YouTube Mix & Watch-Next study
- [docs/TEST_RESULTS.md](docs/TEST_RESULTS.md) — automated and device verification matrix
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md) — measured bundle and RAM benchmarks
- [docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md) — current platform limitations and pending hardware checks
- [docs/RELEASE_AUDIT_v1.8.1.md](docs/RELEASE_AUDIT_v1.8.1.md) — v1.8.1 release readiness audit
- [docs/INSTALL-MAC.md](docs/INSTALL-MAC.md) — macOS Gatekeeper guide
- [docs/LEGAL_AND_STORE_NOTES.md](docs/LEGAL_AND_STORE_NOTES.md) — sideload & distribution notes
- [PRIVACY.md](PRIVACY.md) — local storage and optional Firebase scope
- [SECURITY.md](SECURITY.md) — vulnerability reporting and signing notes
- [DISCLAIMER.md](DISCLAIMER.md) — unofficial client disclaimer
- [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — dependency licenses

## License

Licensed under **GPL-3.0-only**. See [LICENSE](LICENSE).
