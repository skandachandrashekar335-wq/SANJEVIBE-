# SanjeVibe

A lightweight, ad-free, privacy-first cross-platform music streaming desktop app powered by a **single shared Rust audio & DSP core (`crates/sanjevibe-core`)** compiled with **Tauri v2**.

## Highlights

- **Single Rust Core (`crates/sanjevibe-core`)** — Zero UI dependencies, pure async InnerTube client, SQLite library/downloads, lyrics, beat analysis, lock-free two-deck `symphonia` + `cpal` + `ringbuf` playback engine, and real-time `f64` biquad DSP pipeline.
- **Zero-Lock Audio Callback** — No locks and no heap allocations inside the `cpal` callback thread. Bounded ring buffers stream audio without loading full tracks into RAM.
- **Full Taste-Synced Home Feed** — Blends local play history, liked songs/playlists, InnerTube `/next` radio mixes, and re-ranked `FEmusic_home` shelves while filtering out excluded tracks and artists. Includes an explicit **Refresh / Sync Taste** control and non-secret session diagnostics in Settings.
- **Real-Time DSP & AutoMix** — Beat-matching AutoMix with Linkwitz-Riley 4th-order bass swap, `VocalFocus`, `BassMode`, `NightMode`, `Spatial`, 10-band Parametric EQ Custom Mixer, and 6 built-in Studio Presets.
- **Hidden Sound Engineer / DJ Tuner Mode** — Tucked behind `Cmd/Ctrl+Shift+E` (or the Mixer/Settings toggle) with live Q/gain EQ, dynamics compressor, limiter ceiling, stereo width, balance, manual deck crossfader, tempo nudge, and bass-swap crossover frequency.
- **Offline Downloads** — Atomic `.part` → final file downloads tracked in SQLite (`downloads` table) with codec/bitrate/size metadata, progress events, collection **Download All**, a dedicated **Downloads** tab, and strict offline-first playback priority.
- **Native OS Media Keys (`souvlaki`)** — Integrates with macOS `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` (`F7` Previous, `F8` Play/Pause, `F9` Next, Control Center, Lock Screen, Bluetooth headphones) and Windows SMTC, gated cleanly to desktop targets so future Android/iOS builds stay unaffected.
- **External Display Vinyl Mode** — Frameless fullscreen spinning vinyl window (`open_external_display`) targeting an attached external monitor when available.
- **Privacy-First** — Talks only to YouTube/InnerTube, LyricsPlus/LRCLIB, Google search suggestions, and (only if you opt in) Firebase Auth/Firestore strictly for your own music taste. Zero analytics, zero ads, and OS Keychain storage for InnerTube session auth.

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Space` | Play / Pause (when no text input is focused) |
| `←` / `→` | Seek −5s / +5s |
| `Cmd/Ctrl + ←` / `→` | Previous / Next track |
| `Cmd/Ctrl + Shift + E` | Toggle Sound Engineer / DJ Tuner Mode |
| `F7` / `F8` / `F9` (macOS) | System Previous / Play-Pause / Next via `souvlaki` |

## Development & Verification

```bash
# Install frontend dependencies
npm install

# Run in Tauri desktop dev mode
source "$HOME/.cargo/env" && npm run tauri dev

# Run Rust tests and clippy
source "$HOME/.cargo/env" && cargo test --workspace
source "$HOME/.cargo/env" && cargo clippy --workspace --all-targets -- -D warnings

# Build frontend & production desktop bundle
npm run build
source "$HOME/.cargo/env" && npm run tauri build
```

## Documentation & Policies

- [docs/INSTALL-MAC.md](docs/INSTALL-MAC.md) — macOS Gatekeeper first-launch instructions for the unsigned/ad-hoc `.dmg`.
- [docs/LEGAL_AND_STORE_NOTES.md](docs/LEGAL_AND_STORE_NOTES.md) — Direct distribution notes for macOS, Windows, Android `.apk`, and iOS unsigned `.ipa` (SideStore/AltStore).
- [docs/SPOTIFY_FEATURE_GAP_REPORT.md](docs/SPOTIFY_FEATURE_GAP_REPORT.md) — Feature comparison & `v1.1.0+` roadmap.
- [PRIVACY.md](PRIVACY.md) — Exact outbound endpoints, OS Keychain credential storage, and data deletion.
- [SECURITY.md](SECURITY.md) — Coordinated vulnerability disclosure and Tauri v2 hardening summary.
- [DISCLAIMER.md](DISCLAIMER.md) — Unofficial-client notice and open-source credits.
- [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — Full Rust & npm dependency license inventory.

## License

Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.
Distributed under the **GNU General Public License v3.0 (GPL-3.0)**. See [LICENSE](LICENSE) for full terms.
