# SanjeVibe

Ad-free, cross-platform music streaming client powered by a single shared Rust audio/DSP core (`crates/sanjevibe-core`) and Tauri v2. Queries YouTube Music directly via InnerTube with local `f64` biquad DSP, dual-deck AutoMix, atomic offline downloads, word-synced transliterated lyrics, and native OS media controls.

[![Release](https://img.shields.io/github/v/tag/skandachandrashekar335-wq/SANJEVIBE-?label=release&style=flat-square)](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Android*%20%7C%20iOS*-333333?style=flat-square)
[![CI](https://img.shields.io/github/actions/workflow/status/skandachandrashekar335-wq/SANJEVIBE-/release.yml?label=ci&style=flat-square)](.github/workflows/release.yml)

[Architecture](#system-architecture) · [Subsystems](#core-components--subsystems) · [Platforms](#platform-support--distribution) · [Quick Start](#quick-start) · [Documentation](#documentation) · [License](#disclaimer-privacy--license)

---

## System Architecture

```mermaid
flowchart LR
  subgraph IN["Client & Inputs"]
    UI["React + TypeScript UI (src/)"]
    KEYS["OS Media Keys (souvlaki: F7-F9)"]
    AUTH["YT Music Session (OS Keychain / keyring)"]
  end

  subgraph IPC["Tauri v2 Bridge"]
    BRIDGE["Commands & Events (src-tauri/src/lib.rs)"]
  end

  subgraph CORE["Shared Rust Core (crates/sanjevibe-core)"]
    IT["InnerTube WEB_REMIX (SAPISIDHASH/1P/3P, onBehalfOfUser)"]
    LYR["Lyrics Client (LyricsPlus / LRCLIB)"]
    TASTE["Taste Engine, Two-Tier Queue & AutoPlay"]
    STORE["Storage & Offline (rusqlite + atomic .part)"]
    AUDIO["Audio Engine (symphonia + ringbuf + cpal f64 DSP)"]
  end

  subgraph OUT["Outputs"]
    SPK["Native Audio Output"]
    VINYL["External Display Vinyl Mode"]
    DISK["SQLite Library & Offline Cache"]
  end

  UI <--> BRIDGE
  KEYS --> BRIDGE
  AUTH --> IT
  BRIDGE <--> IT
  BRIDGE <--> LYR
  BRIDGE <--> TASTE
  BRIDGE <--> STORE
  BRIDGE <--> AUDIO
  IT --> TASTE
  TASTE --> AUDIO
  STORE --> AUDIO
  AUDIO --> SPK
  AUDIO --> VINYL
  STORE <--> DISK
```

Detailed architectural notes are available in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

---

## Core Components & Subsystems

| Component | Role | Status |
| --- | --- | --- |
| `sanjevibe-core` | Zero-UI Rust library crate (`crates/sanjevibe-core/`) housing InnerTube, taste ranking, queue, cache, lyrics, beat analysis, playback engine, and `f64` DSP | Verified in v1.0.0 |
| Tauri Desktop Shell (`src-tauri`) | Manages `AppState`, 76 IPC commands, 60 Hz throttled event loop, CSP, least-privilege capabilities (`src-tauri/capabilities/`), and window spawning | Verified in v1.0.0 |
| Frontend UI (`src/`) | React 19 + TypeScript + Tailwind CSS shell routing all backend calls through `src/lib/sanjevibe-api.ts` with isolated telemetry stores (`playback-store.ts`, `downloads-store.ts`) | Verified in v1.0.0 |
| InnerTube Auth & Session Bridge | Parses `Cookie` headers or Netscape `cookies.txt` (`innertube/auth.rs`), emits `SAPISIDHASH` / `SAPISID1PHASH` / `SAPISID3PHASH`, supports Brand Account `onBehalfOfUser`, and checks signed-in state via canary | Active |
| Taste Sync & Explore Ranking | Builds weighted `TasteProfile` (`taste/mod.rs`), ranks personalized Home shelves, separates Explore category pills from taste-matched grids, and hides unrelated regional releases behind a toggle | Active |
| Two-Tier Queue & AutoPlay Radio | Implements priority `manual_queue` (`Play Next` / `Add to Queue` / `Clear queue`) ahead of context `Up Next`, persistent `autoplay_similar_songs`, `/next` pre-fetch, empty-queue fallback, and 30-track dedup | Active |
| Offline Downloads & Cache | Validates IDs with `sanitize_video_id()` (`cache/lru.rs`), streams atomically via `.part` rename (`cache/mod.rs`), stores metadata in SQLite `downloads`, and checks offline files before streaming | Active |
| Real-Time DSP & AutoMix Engine | Lock-free, zero-allocation `cpal` callback (`audio/callback.rs`) with `f64` biquads (`dsp/biquad.rs`), 10-band EQ (`dsp/mixer.rs`), 4 audio modes (`dsp/modes.rs`), LR4 bass-swap AutoMix (`dsp/automix.rs`), and 6 Studio Presets | Active |
| OS Media Controls (`souvlaki`) | Binds `F7`/`F8`/`F9`, Control Center, Lock Screen, and Bluetooth transport on macOS plus SMTC with real window `hwnd()` on Windows (`src-tauri/src/media_controls.rs`) | Desktop-gated |
| Lyrics & Transliteration | Fetches word-synced LyricsPlus with LRCLIB fallback (`lyrics/mod.rs`), manual search, and romanization for non-Latin scripts (`lyrics/transliterate.rs`) | Active |
| Local Persistence & Keychain | Stores library, playlists, presets, downloads, and settings in SQLite WAL mode (`cache/db.rs`); stores session cookies in OS Keychain (`keyring`), disabled for plaintext fallback on Android | Active |
| External Display Vinyl Mode | Spawns a frameless fullscreen secondary window (`open_external_display`) with restricted capability (`external-display.json`) driven by live RMS and beat-pulse events (`src/components/VinylDisplay.tsx`) | Desktop-gated |

---

## Platform Support & Distribution

| Platform | Artifact | Install / Signing | Status |
| --- | --- | --- | --- |
| macOS (Apple Silicon `arm64`) | `SanjeVibe_1.0.0_aarch64.dmg` | Unsigned / ad-hoc. On first launch use **System Settings -> Privacy & Security -> Open Anyway** (see [docs/INSTALL-MAC.md](docs/INSTALL-MAC.md)). | Local build & CI verified |
| Windows (`x86_64`) | `.msi` / NSIS `.exe` | Unsigned installer; click **More info -> Run anyway** if SmartScreen prompts. | CI configured (`release-windows`) |
| Android (`arm64` / `armv7`) | `.apk` | Direct sideload or Obtainium. Keystore signing uses optional GitHub Secrets; plaintext cookie fallback is disabled pending Android Keystore JNI. | Experimental CI (`continue-on-error: true`) |
| iOS (`arm64`) | `SanjeVibe_1.0.0_unsigned.ipa` | Unsigned `.ipa` for SideStore, AltStore, or Sideloadly using [altstore.json](altstore.json). Background audio mode configured in CI. | Experimental CI (`continue-on-error: true`) |

*\*Mobile targets are built under separate experimental CI jobs so desktop `v1.0.0` releases stay isolated from mobile SDK/signing blockers.*

---

## Key Capabilities

- **Playback & Audio:** `symphonia` decoding into bounded `ringbuf` buffers; `f64` 10-band ISO parametric EQ (`31 Hz`–`16 kHz`), preamp, gain, stereo width, balance, `VocalFocus`, `BassMode`, `NightMode`, `Spatial`, dual-deck LR4 bass-swap AutoMix, and tucked-away Sound Engineer / DJ Studio (`Cmd/Ctrl+Shift+E`).
- **Queue & AutoPlay:** Priority `Next in queue` (`Play Next`, `Add to Queue`, reorder, remove, `Clear queue`) ahead of context `Up Next`. Single persistent `AutoPlay Similar Songs` setting (default on) synchronized across Settings, Queue header, and Player Bar; respects `Repeat One` and `Repeat All`.
- **Taste Sync & Discovery:** Blends local play/skip history with authenticated YouTube Music `FEmusic_history`, `VLLM`, and `FEmusic_liked_playlists`. Unfiltered regional Explore releases remain collapsed behind **Browse Global / Regional**.
- **Offline & Privacy:** Atomic `.part` downloads with codec/bitrate/size tracking, `Download All` on collections, dedicated `Downloads` tab, and strict offline-first playback. Zero ads, zero analytics, zero tracking; optional Firebase Gmail backup stores music taste only under owner-only `firestore.rules`.

### Keyboard & Media Controls

| Shortcut | Action |
| --- | --- |
| `Space` | Play / Pause (ignored when typing in inputs) |
| `ArrowLeft` / `ArrowRight` | Seek -5s / +5s |
| `Cmd/Ctrl + ArrowLeft` / `ArrowRight` | Previous / Next track |
| `Cmd/Ctrl + Shift + E` | Toggle Sound Engineer / DJ Studio |
| `F7` / `F8` / `F9` (macOS) | System Previous / Play-Pause / Next (`souvlaki`) |

---

## Quick Start

### Install a Release Binary

Download the latest artifact from [GitHub Releases](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases) and verify checksums against `SHA256SUMS.txt`. macOS users should follow [docs/INSTALL-MAC.md](docs/INSTALL-MAC.md) for the one-time Gatekeeper step.

### Build from Source

Prerequisites:
- Rust stable toolchain (`rustup`, `cargo`)
- Node.js 22+ and `npm`
- Platform WebView/audio libraries (on macOS: Xcode Command Line Tools; on Linux CI: `libwebkit2gtk-4.1-dev`, `libasound2-dev`, `libdbus-1-dev`, `librsvg2-dev`, `patchelf`)

```bash
npm install

# Run desktop app in dev mode
npm run tauri dev

# Run unit tests, Clippy, and production frontend build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
npm run build

# Build macOS .app bundle
npm run tauri build -- --bundles app
```

*(Note: Tauri's `bundle_dmg.sh` hits Finder AppleScript error `-10006` on some macOS setups. The CI workflow packages `.app` into `.dmg` directly via `hdiutil create` + `hdiutil verify`; see [.github/workflows/release.yml](.github/workflows/release.yml).)*

### YouTube Music Session Setup

Open **YouTube Music Account Sync** from the sidebar footer and import a `Cookie` header or Netscape `cookies.txt` exported while signed in to `music.youtube.com`. Cookies are written only to the OS Keychain and validated immediately against `FEmusic_history` and `FEmusic_liked_playlists`.

**Settings -> YouTube Music Session Diagnostics** shows:
- Session validity, `SAPISID` presence, sorted cookie key names only (values are never logged or shown), Keychain status, and sync counts (`historyCount`, `likedSongsCount`, `likedPlaylistsCount`).
- An optional 21-digit Brand Account channel ID field (`onBehalfOfUser` / `X-Goog-PageId`) for accounts with multiple YouTube channels.

---

## Repository Layout

```text
crates/sanjevibe-core/   # Shared Rust audio, DSP, InnerTube, cache, lyrics, taste
src-tauri/               # Tauri v2 bridge, IPC commands, capabilities, icons
src/                     # React + TypeScript + Tailwind UI & pub/sub stores
docs/                    # Architecture, macOS install, legal, audit, gap report
.github/workflows/       # 4-platform draft release pipeline (release.yml)
```

---

## Roadmap

Planned follow-ups documented in [docs/SPOTIFY_FEATURE_GAP_REPORT.md](docs/SPOTIFY_FEATURE_GAP_REPORT.md):

- **v1.1.0:** Inline library search/sort/filter chips; global search focus shortcut (`Cmd/Ctrl+K`); collapsible/resizable sidebar and right Now Playing panel; pointer drag-and-drop queue reordering; in-app `What's New` releases bell; inline playlist editing/rename; guided Spotify/CSV library importer.
- **v1.2+:** Local-network multi-device handoff; opt-in shared playlist links; podcast/audiobook speed and chapters; production Android/iOS builds (including Android Keystore JNI); auto-updater and signed/notarized desktop installers; ambient shader visualizer.

---

## Documentation

| Document | Contents |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Process boundaries, auth headers, DSP/offline pipeline, SQLite schema, queue state machine, platform gates |
| [docs/INSTALL-MAC.md](docs/INSTALL-MAC.md) | macOS unsigned/ad-hoc `.dmg` installation and Gatekeeper steps |
| [docs/LEGAL_AND_STORE_NOTES.md](docs/LEGAL_AND_STORE_NOTES.md) | Direct distribution rationale (macOS, Windows, Android `.apk`, iOS `.ipa` / AltStore) |
| [docs/RELEASE_AUDIT_v1.0.0.md](docs/RELEASE_AUDIT_v1.0.0.md) | `v1.0.0` security, secrets, dependency, license, and git-hygiene audit results |
| [docs/SPOTIFY_FEATURE_GAP_REPORT.md](docs/SPOTIFY_FEATURE_GAP_REPORT.md) | Feature comparison against Spotify Web Player and roadmap inputs |
| [CHANGELOG.md](CHANGELOG.md) | Release history and changes |
| [DISCLAIMER.md](DISCLAIMER.md) | Unofficial-client notice and open-source credits |
| [PRIVACY.md](PRIVACY.md) | Outbound network endpoints, OS Keychain storage, and data deletion |
| [SECURITY.md](SECURITY.md) | Supported versions, disclosure process, and hardening summary |
| [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) | Generated Rust (`530` crates) and npm (`124` packages) license inventory |

---

## Disclaimer, Privacy & License

- **Disclaimer:** SanjeVibe is an independent, unofficial, open-source project for personal and educational use. It is not affiliated with, endorsed by, or connected to YouTube, Google, Spotify, or Apple. See [DISCLAIMER.md](DISCLAIMER.md).
- **Privacy:** Zero ads, zero analytics, and zero tracking. Outbound calls are limited to YouTube/InnerTube, Google search suggestions, LyricsPlus, LRCLIB, and optional opt-in Firebase taste backup. See [PRIVACY.md](PRIVACY.md).
- **License:** Copyright (C) 2026 Skanda Chandrashekhar and SanjeVibe contributors. Licensed under the **GNU General Public License v3.0 (GPL-3.0)**; see [LICENSE](LICENSE).
