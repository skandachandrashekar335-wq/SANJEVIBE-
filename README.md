# SanjeVibe

**A local-first desktop music player and audio-tuning workspace built with React, Tauri 2, and a native Rust audio engine.**

SanjeVibe brings music discovery, playback, lyrics, a persistent local library, offline downloads, and hands-on audio engineering controls into one desktop application. The frontend is a React/TypeScript interface; playback, audio processing, caching, persistence, and music-service integration live in a shared Rust core.

> **Project status:** early development (`0.1.0`). Service integrations and playback depend on third-party endpoints that may change. Treat this repository as an actively evolving project, not a production-stability or service-availability guarantee.

## Contents

- [What it does](#what-it-does)
- [Highlights](#highlights)
- [Architecture](#architecture)
- [Repository layout](#repository-layout)
- [Technology](#technology)
- [Requirements](#requirements)
- [Run locally](#run-locally)
- [Build and test](#build-and-test)
- [How the main flows work](#how-the-main-flows-work)
- [Local data and privacy](#local-data-and-privacy)
- [Troubleshooting](#troubleshooting)
- [Known limitations](#known-limitations)
- [Contributing](#contributing)
- [License](#license)

## What it does

SanjeVibe is a desktop music experience with a deliberately local architecture:

1. Discover and search music through YouTube Music's InnerTube endpoints.
2. Resolve and prepare audio in the Rust core.
3. Decode and play audio through the native audio device.
4. Analyze tracks for tempo, beat position, silence, and loudness.
5. Use the analysis to support automatic transitions and DJ-style mixing.
6. Keep library metadata, playlists, likes, presets, and offline-download records in local SQLite storage.

A browser preview can render the React interface, but native playback, SQLite, downloads, and the Rust engine require the Tauri desktop runtime.

## Highlights

### Music discovery and playback

- YouTube Music home and explore feeds.
- Search suggestions and search filters for supported result types.
- Browse artist, album, and playlist pages.
- Queue playback, play/pause, previous/next, seeking, and volume control.
- Persistent liked/disliked tracks and a local listening library.
- Track artwork and duration metadata.

### Lyrics

- Automatic lyric lookup using LyricsPlus, with LRCLIB as a fallback.
- Synced and plain lyric line support.
- Word-level timing when the source provides it.
- Manual lyric search when a track title does not match the lyric catalogue.
- Romanization/transliteration support for supported scripts.

### Local library and offline use

- SQLite-backed track metadata, likes, playlists, and audio-engine presets.
- Create playlists, add tracks, and remove playlists.
- Download tracks for offline playback.
- A compressed-audio cache with a **500 MiB default LRU limit**; currently active tracks are protected from eviction.
- Export and import a portable JSON library backup.

### Audio modes and custom mixer

The Rust DSP pipeline exposes these modes:

| Mode | Intent |
| --- | --- |
| Standard | Neutral/default playback |
| Vocal Focus | Bring vocal presence forward |
| Bass Mode | Emphasize low frequencies |
| Night Mode | Reduce perceived dynamic range for quieter listening |
| Spatial | Adjust stereo width and spatial presentation |
| Engineer | Use the detailed mastering controls |

The Custom Mixer includes a 10-band EQ at **31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, and 16k Hz**, plus preamp, output gain, stereo width, balance, and saved presets.

### Sound Engineer / DJ Studio

The advanced studio provides:

- Parametric 10-band EQ with per-band Q controls.
- Compressor threshold, ratio, attack, and release.
- Output limiter ceiling and preamp/output gain.
- Bass shelf, vocal presence/high-pass, spatial-air, and tape-drive controls.
- Crossfade duration and bass-swap crossover configuration.
- Two-deck gain and crossfader controls, tempo nudging, and bass-swap options.
- Built-in and user-saved Studio Presets.
- A saved normal-profile snapshot so a temporary studio preset can be reverted.

**Shortcut:** `Cmd/Ctrl + Shift + E` opens the Sound Engineer Studio.

### AutoMix and vinyl display

- Track analysis estimates BPM, beat offset/confidence, leading silence, audio end, and loudness where available.
- AutoMix uses transition planning, beat matching, and configurable crossfade behavior.
- Vinyl Display opens a separate visual playback window; the frontend also supports the `?mode=vinyl` display route.

## Architecture

```text
React 19 + TypeScript + Vite
          |
          | Tauri commands / events
          v
Tauri 2 desktop shell (src-tauri)
          |
          v
sanjevibe-core (shared Rust library)
   |          |           |           |
   |          |           |           +-- LyricsPlus / LRCLIB client
   |          |           +-------------- YouTube Music InnerTube client
   |          +-------------------------- SQLite + audio cache + downloads
   +------------------------------------- Audio engine + DSP + analysis
          |
          v
      Native audio output (CPAL)
```

### Frontend-to-native communication

- `src/lib/sanjevibe-api.ts` is the typed frontend wrapper around Tauri `invoke` commands and event listeners.
- `src-tauri/src/lib.rs` registers the native commands and emits playback/auth state events.
- The UI checks whether it is running inside Tauri. In a regular browser it displays a preview notice instead of pretending native commands are available.

### Rust core

The `sanjevibe-core` crate is shared by the desktop shell and can also be instantiated in headless mode for tests.

- **Audio:** CPAL output, Symphonia decoding, ring-buffer based audio handoff, and real-time processing.
- **DSP:** equalization, audio modes, dynamics processing, stereo/spatial processing, and mixing.
- **Analysis:** streaming audio decode and FFT-based track analysis used by transition planning.
- **InnerTube:** YouTube Music discovery, search, browse, stream resolution, and response parsing.
- **Cache:** SQLite library database, LRU cache, stream downloads, and offline files.
- **Lyrics:** provider lookup, LRC parsing, title normalization, and transliteration.

## Repository layout

```text
.
├── crates/
│   └── sanjevibe-core/
│       ├── src/
│       │   ├── analysis/       # BPM, beat/silence/loudness analysis and transitions
│       │   ├── audio/          # Native output, callback and decoder pipeline
│       │   ├── cache/          # SQLite database, downloader and LRU cache
│       │   ├── dsp/            # EQ, audio modes, mixing and processing
│       │   ├── innertube/      # YouTube Music client, auth and parsers
│       │   ├── lyrics/         # Lyrics providers, parsing and transliteration
│       │   ├── error.rs        # Core error types
│       │   ├── models.rs       # Shared serializable application models
│       │   └── lib.rs          # SanjeVibeCore orchestration
│       └── Cargo.toml
├── src/
│   ├── components/             # React views and player components
│   ├── lib/sanjevibe-api.ts    # Typed Tauri API boundary
│   ├── App.tsx                 # Application state and view composition
│   ├── main.tsx                # React entry point
│   └── index.css               # Theme and global styles
├── src-tauri/
│   ├── capabilities/           # Tauri window capabilities
│   ├── icons/                  # Application icons
│   ├── src/lib.rs              # Tauri commands and app bootstrap
│   ├── src/main.rs             # Desktop entry point
│   └── tauri.conf.json         # Tauri build and window configuration
├── Cargo.toml                  # Rust workspace
├── package.json                # Frontend scripts and dependencies
└── vite.config.ts              # Vite configuration
```

## Technology

| Layer | Technology |
| --- | --- |
| Desktop shell | Tauri 2 |
| UI | React 19, TypeScript, Vite 6 |
| Styling | Tailwind CSS 4 |
| Icons | lucide-react |
| Core language | Rust 2021 |
| Audio output | CPAL |
| Audio decoding | Symphonia |
| DSP / analysis | Custom Rust DSP, realfft, ringbuf |
| HTTP | reqwest with Rustls |
| Persistence | SQLite via rusqlite (bundled SQLite) |
| Serialization | Serde / serde_json |
| Async runtime | Tokio |

## Requirements

Install the following tools before starting:

- **Node.js 20 or newer** and npm.
- **Rust stable** with the platform's native build toolchain.
- **Git**.
- Native dependencies required by Tauri and CPAL for your operating system.

Platform notes:

- **macOS:** Xcode Command Line Tools (`xcode-select --install`) and Rust.
- **Windows:** Microsoft C++ Build Tools (Visual Studio Build Tools with the C++ workload) and WebView2 Runtime.
- **Linux:** a C/C++ build toolchain, `pkg-config`, ALSA development headers, and the Tauri WebKitGTK/system libraries for your distribution. Consult the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/) for the exact package names.

## Run locally

Clone the repository:

```bash
git clone https://github.com/skandachandrashekar335-wq/SANJEVIBE-.git
cd SANJEVIBE-
```

Install frontend dependencies:

```bash
npm ci
```

Start the browser-only frontend preview:

```bash
npm run dev
```

Start the actual desktop application with the native Rust backend:

```bash
npm run tauri dev
```

The Vite development server is configured for `http://localhost:1420`. Use the Tauri command for real playback and native features; the browser preview does not provide the Rust audio engine or local SQLite integration.

## Build and test

Build and type-check the frontend:

```bash
npm run build
```

Preview the production frontend bundle:

```bash
npm run preview
```

Format-check the Rust workspace:

```bash
cargo fmt --all -- --check
```

Run Rust workspace tests:

```bash
cargo test --workspace
```

Build the desktop application in release mode:

```bash
npm run tauri build
```

The repository currently defines frontend development/build/preview and Tauri scripts in `package.json`; Rust unit tests live alongside the relevant modules. There is no separate frontend test script configured at this version.

## How the main flows work

### Search to playback

1. The React search view calls `sanjeVibeApi.search()`.
2. The Tauri command forwards the request to `SanjeVibeCore`.
3. `InnerTubeClient` sends the request and the parser converts the response into shared `Song`, page, and section models.
4. Selecting a song asks the core to prepare its audio.
5. The cache checks offline files and cached audio before resolving/downloading a stream.
6. The decoder prepares audio for the native engine, and playback snapshots are sent back to the UI through Tauri events.

### AutoMix

1. The core prepares the current and upcoming tracks.
2. Track analysis is loaded from its local analysis cache or computed from the audio file.
3. The transition planner uses timing/beat information and configured crossfade behavior to plan the handoff.
4. The audio engine blends the decks and publishes playback/mixing state to the UI.

### Backup and restore

1. Export asks the Rust core to serialize the local library into JSON.
2. The frontend downloads that JSON as a dated backup file.
3. Import passes a selected JSON file to the core.
4. The core merges supported track, playlist, and preset records and returns an import summary.

## Local data and privacy

SanjeVibe is designed around local persistence. The desktop shell uses Tauri's application data directory; the core stores its SQLite database as `sanjevibe.sqlite` and maintains cache/download files under that application data area.

Local data includes library and playlist records, likes/dislikes, mixer and Studio Presets, cache metadata, and optional local Google session state. **A backup or copy of the application data directory may therefore contain sensitive session information. Keep it private and do not publish it.**

The current settings UI describes the application as having no analytics, ads, or remote profiling. Network requests are used for the music/lyrics features described above. Optional Google sign-in is not required for guest browsing; personalized content may depend on a local session.

## Troubleshooting

- **The app opens but cannot play audio:** make sure you launched it with `npm run tauri dev`, not only `npm run dev`, and verify that the operating system has a working audio output device.
- **Linux build reports missing ALSA/GTK/WebKit libraries:** install the development packages listed in the Tauri v2 prerequisites for your distribution, then rerun the build.
- **Search or playback stops working unexpectedly:** YouTube Music InnerTube is not a stable public application API. A server-side response or stream-resolution change can require parser/client updates.
- **Lyrics are missing:** provider catalogues are incomplete; try the manual lyric search in the lyrics panel.
- **A feature does not work in a browser tab:** native commands are available only inside the Tauri desktop runtime.

## Known limitations

- The application is at version `0.1.0`; APIs, UI, and storage formats may evolve.
- YouTube Music InnerTube is an unofficial integration and can change without notice.
- Search, stream resolution, personalized feeds, and lyrics depend on external network services.
- Audio device availability and build prerequisites vary by platform.
- The browser preview is not a substitute for the desktop runtime.
- The repository does not currently define a dedicated frontend unit-test runner.

## Contributing

Issues and pull requests are welcome. Before submitting a change:

1. Keep the frontend/native API contract in `src/lib/sanjevibe-api.ts` and `src-tauri/src/lib.rs` synchronized.
2. Put reusable playback, parsing, caching, and DSP behavior in `crates/sanjevibe-core`, rather than duplicating it in the UI.
3. Run `npm run build`, `cargo fmt --all -- --check`, and `cargo test --workspace`.
4. Include a concise explanation of user-visible changes and any platform-specific validation.

A GitHub Actions workflow is included to run the frontend build and Rust formatting/tests on pushes and pull requests.

## License

This project is licensed under the GNU General Public License v3.0. See [LICENSE](LICENSE) for the full terms.
