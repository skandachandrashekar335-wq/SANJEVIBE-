# Changelog

All notable changes to **SanjeVibe** are documented in this file.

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
