# Privacy Policy

SanjeVibe is built around a **privacy-first, local-only** design: **zero ads, zero tracking cookies, zero telemetry, and zero analytics.**

## Outbound Network Endpoints

SanjeVibe communicates strictly with the following external endpoints:

1. **YouTube / YouTube Music (InnerTube)** — `https://music.youtube.com/youtubei/v1/*`, `https://www.youtube.com/youtubei/v1/*`, and audio streams served from `https://*.googlevideo.com` (plus artwork from `https://*.ytimg.com`, `https://*.ggpht.com`, `https://lh3.googleusercontent.com`).
2. **Google Search Suggestions** — `https://suggestqueries.google.com/complete/search` (for live autocomplete while typing in Search).
3. **Lyrics Providers** — **LyricsPlus** (primary word-synced lyrics) and **LRCLIB** (fallback synced/plain lyrics).
4. **Optional Firebase Auth & Cloud Firestore (Opt-In Only)** — Contacted **only** if you explicitly choose *Optional: Gmail Cloud Taste Backup*. Firebase Analytics is **not** initialized or bundled. Only your own music taste snapshot (liked tracks, playlists, play/skip counts, dislikes, and EQ/Studio presets) is stored under `/users/{uid}/taste/profile` protected by owner-only `firestore.rules`. Offline audio files and YouTube Music session cookies are **never** uploaded to Firebase.

## Local Credential & Data Storage

- **YouTube Music Session Cookies:** Stored strictly inside your operating system's secure credential store (**macOS Keychain**, **Windows Credential Manager**, or **Linux Secret Service** via `keyring`). On Android (where desktop `keyring` is unavailable), sessions are stored strictly in an app-private `0600` sandbox file (`.ytmusic_session.json`) with `android:allowBackup="false"`. Cookie values are **never** logged, never exposed to frontend `localStorage`, and never transmitted anywhere other than YouTube / YouTube Music InnerTube.
- **Library, Playlists, Downloads & Settings:** Stored locally on your device inside SQLite (`~/Library/Application Support/com.sanjevibe.app` on macOS, `%APPDATA%\com.sanjevibe.app` on Windows).
- **Diagnostics:** `Settings → YouTube Music Session Diagnostics` displays **cookie key names and item counts only** — never secret values.

## Deleting Your Data

- Disconnect YouTube Music at any time inside **YouTube Music Account Sync → Disconnect** (deletes OS Keychain entry immediately).
- Delete your optional cloud taste copy inside **Delete Cloud Copy** (removes `/users/{uid}/taste/profile` from Firestore).
- Uninstall SanjeVibe and delete its local Application Support / AppData folder to remove all SQLite records and offline audio files.
