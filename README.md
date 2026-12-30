# SanjeVibe

![SanjeVibe • Open source music player](docs/sanjevibe.svg)

[![Latest release](https://img.shields.io/github/v/release/skandachandrashekar335-wq/SANJEVIBE-?color=087e97)](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/latest)
[![v1.8.2 pipeline](https://img.shields.io/badge/v1.8.2%20CI-9%2F9%20passed-238636)](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/actions/runs/52063950239)
[![License](https://img.shields.io/badge/license-GPL--3.0-315b94)](LICENSE)

SanjeVibe is an independent YouTube Music client for Android, Apple Silicon Macs, Windows and experimental iOS. Start in guest mode, build a queue and tune the sound with a 10-band equalizer. A shared Rust engine handles playback and mixing across devices.

**[Download](#download)** · [Install](#install) · [First listen](#first-listen) · [Features](#features) · [Build from source](#build-from-source) · [Troubleshooting](#troubleshooting)

## Download

Choose **one** installer for your device. These links are pinned to [v1.8.2](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/tag/v1.8.2). Check [Latest release](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/latest) for newer versions.

| Device | Download | Compatibility and signing |
| --- | --- | --- |
| Android | [APK](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/SanjeVibe-v1.8.2-android.apk) | ARM64 and ARMv7 · signed · version code 20 |
| macOS | [Disk image](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/SanjeVibe_1.8.2_aarch64.dmg) | Apple Silicon · ad-hoc signature · no notarization |
| Windows | [Setup EXE](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/SanjeVibe_1.8.2_x64-setup.exe) or [MSI](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/SanjeVibe_1.8.2_x64_en-US.msi) | x64 · unsigned |
| iOS | [IPA](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/SanjeVibe-v1.8.2-ios-unsigned.ipa) · [AltStore source](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/altstore.json) | Experimental · requires signing · Google Sign-In disabled |

GitHub’s **Source code** archives contain the project files. For normal installation, use the table above.

### Beta download (Pre-release)

Testing the latest fixes before the next stable release? Try the [v2.0.0-rc3 pre-release](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/tag/v2.0.0-rc3) (**v1.8.2 above remains the latest stable release**). Verify downloads with [SHA256SUMS.txt](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v2.0.0-rc3/SHA256SUMS.txt).

| Device | Download | Compatibility and signing |
| --- | --- | --- |
| Android (Beta) | [APK](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v2.0.0-rc3/SanjeVibe-v2.0.0-rc3-android.apk) | ARM64 and ARMv7 · signed (same key as v1.8.2) · version code 23 · MediaSession + Opus |
| macOS (Beta) | [DMG](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v2.0.0-rc3/SanjeVibe_2.0.0_aarch64.dmg) | Apple Silicon · ad-hoc signature · no notarization |
| Windows (Beta) | [Setup EXE](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v2.0.0-rc3/SanjeVibe_2.0.0_x64-setup.exe) or [MSI](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v2.0.0-rc3/SanjeVibe_2.0.0_x64_en-US.msi) | x64 · unsigned |

### Verify your download

Download [SHA256SUMS.txt](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/download/v1.8.2/SHA256SUMS.txt) from the same release. In your download folder, run the command for your file and compare the entire hash with its entry in the manifest.

```sh
# macOS
shasum -a 256 SanjeVibe_1.8.2_aarch64.dmg

# Linux, for an APK before transferring it to your phone
sha256sum SanjeVibe-v1.8.2-android.apk
```

```powershell
# Windows PowerShell
Get-FileHash .\SanjeVibe_1.8.2_x64-setup.exe -Algorithm SHA256
```

> [!IMPORTANT]
> Stop if the hashes differ. A match confirms consistency with the published manifest. It cannot independently verify the publisher. Keep device protections enabled. If you cannot establish trust, skip installation or review and build the source.

## Install

- **Android** — Open the APK from Downloads. If needed, grant installation permission only to the file manager you use, then revoke it afterward. Keep Play Protect on. For updates, install over the existing app and stop if Android reports a signing mismatch.
- **macOS** — Open the DMG, drag SanjeVibe into Applications, eject the image and launch from Applications. See the [Mac guide](docs/INSTALL-MAC.md) for verification and launch warnings.
- **Windows** — Run the EXE for a guided installation or use the MSI with Windows Installer. Choose one package. Launch SanjeVibe from Start.
- **iOS** — Import the IPA into your configured AltStore or SideStore installation and complete signing there. The IPA cannot be installed directly from Safari. Check your signing tool for refresh requirements.

## First listen

1. Start as a guest. Search for a song and select it to start playback. Streaming needs an internet connection.
2. Open another track’s menu and choose **Play Next**. Open the queue to see your selection ahead of automatically suggested tracks.
3. Open Now Playing for lyrics where available. Try a Studio Preset or adjust the equalizer.
4. To keep a permitted track offline, choose **Download** and wait for it to finish before disconnecting.

### Choose what to connect

| Mode | What changes |
| --- | --- |
| Guest | Search, play music and keep playlists and sound settings on this device. |
| Connect YouTube Music | Access your YouTube Music library, history and personalized recommendations. Use the in-app sign-in flow. Never paste cookies into issues or chat. |
| Optional cloud sync | Back up supported library and taste data, including likes, playlists, play counts and presets, through Firebase. This is a separate sign-in. Audio and YouTube session cookies are excluded. |

Use **Disconnect** to clear the YouTube Music connection. Use **Delete Cloud Copy** separately to remove the optional cloud snapshot. Read the [privacy guide](PRIVACY.md) before enabling sync.

## Features

| Goal | Try this |
| --- | --- |
| Shape recommendations | Use **More like this** or **Not interested**. Choose Adaptive Feed, Balanced Mix or Exact YouTube Order in recommendation settings. |
| Control transitions | Enable AutoMix for crossfades between tracks. Manually queued songs retain priority over AutoPlay. |
| Tune playback | Explore Vocal Focus, Bass and Night modes. On desktop, press **Ctrl+Shift+E** or **⌘+Shift+E** for advanced sound controls. |
| Follow a song | View synced lyrics and transliteration where supported. Try Vinyl Mode on a second display. |
| Manage your library | Organize playlists, import supported CSV exports and manage offline downloads. |

## Build from source

Install Git, Node.js 24 with npm, stable Rust via rustup and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. macOS needs Xcode Command Line Tools. Windows needs MSVC build tools and WebView2. Linux development also needs WebKitGTK and ALSA development packages.

```sh
git clone https://github.com/skandachandrashekar335-wq/SANJEVIBE-.git
cd SANJEVIBE-
npm ci
npm run tauri dev
```

The desktop command starts Vite and the Rust host together. **npm run dev** alone previews the frontend without native playback, storage or account commands. Guest development requires no release signing credentials. See [.env.example](.env.example) for optional build settings.

| Task | Command or reference |
| --- | --- |
| Type-check and build the UI | `npm run build` |
| Package for the host desktop | `npm run tauri build` |
| Run tests and lint | [Contributor guide](CONTRIBUTING.md) |
| Inspect mobile packaging | [Android](.github/workflows/android-apk.yml) · [iOS](.github/workflows/ios-ipa.yml) |

### Project layout

- [src](src) contains React and TypeScript views, player controls and cloud preferences.
- [src-tauri](src-tauri) connects the interface to native windows, commands and platform sign-in.
- [sanjevibe-core](crates/sanjevibe-core) handles streaming, decoding, audio processing, recommendations and the SQLite library.

## Troubleshooting

| Symptom | First check |
| --- | --- |
| Player opens in a browser but playback fails | Launch the installed app or use `npm run tauri dev`. |
| A song or lyrics are unavailable | Try a different track and check connectivity. Availability varies by provider and region. |
| Personalized content is missing | Check the YouTube Music connection separately from cloud sync. Look at session diagnostics in Settings. |
| Installer is blocked | Confirm architecture, source and checksum. Review [known limitations](docs/KNOWN_ISSUES.md) before proceeding. |

For reproducible bugs, [open an issue](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/issues/new/choose) with your app version and OS. For security concerns, follow the [private reporting instructions](SECURITY.md). Remove account details, tokens and device identifiers from any screenshots or logs.

## Project resources

[Changelog](CHANGELOG.md) · [Architecture](docs/ARCHITECTURE.md) · [Performance](docs/PERFORMANCE.md) · [Security design](docs/SECURITY_ARCHITECTURE.md) · [Security tests](docs/SECURITY_TESTS.md) · [Contributing](CONTRIBUTING.md)

SanjeVibe is an unofficial project independent of Google, YouTube, Spotify and Apple. Use content only where authorized. See the [disclaimer](DISCLAIMER.md), [distribution notes](docs/LEGAL_AND_STORE_NOTES.md), [GPL-3.0 license](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md).
