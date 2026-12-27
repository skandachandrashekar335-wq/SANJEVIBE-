# Security Architecture

This document describes SanjeVibe's trust boundaries, credential storage, network egress, and defensive controls.

## Trust Boundaries

1. **React UI (`src/`) ↔ Rust Core (`src-tauri` / `crates/sanjevibe-core`):**
   - Communicates exclusively over Tauri v2 IPC (`withGlobalTauri: false`) with a strict CSP (`script-src 'self'`, `object-src 'none'`, `base-uri 'self'`, no `unsafe-eval`).
   - Rust never returns raw YouTube Music session cookies, visitor tokens, or `data_sync_id` values to React. The frontend receives only the sanitized `AuthViewState` (`hasCookie`, `accountName`, `authUser`, `pageId`) and `AuthDiagnostics` (cookie key names and counts only).
   - `AUTH_EVENT_NAME` and `HOME_EVENT_NAME` are dispatched exclusively to the `main` window via `app.emit_to("main", ...)`, never broadcast globally to `external-display`.
2. **Tauri Windows & Capabilities:**
   - `main`: `core:default`, `core:event:default`, `core:window:allow-create`, `allow-close`, `allow-set-fullscreen`, `allow-set-focus`.
   - `external-display`: `core:default`, `core:event:default`, `core:window:allow-close`.
   - `google-signin`: **zero** Tauri capabilities, plus an `.on_navigation(...)` guard allowing only HTTPS Google/YouTube authentication origins.
3. **Android Native Bridge (`scripts/configure-android-release.py`):**
   - Uses Google Credential Manager (`GetSignInWithGoogleOption`) for optional Firebase Google Sign-In (`openid email profile` only).
   - Enforces Tauri app origin checks before accepting JS bridge calls (`http://tauri.localhost`, `https://tauri.localhost`, `tauri://localhost`).
   - The YouTube Music login `WebView` runs inside a separate dialog with `allowFileAccess = false`, `allowContentAccess = false`, `MIXED_CONTENT_NEVER_ALLOW`, no `JavascriptInterface`, HTTPS Google/YouTube host allowlisting in `shouldOverrideUrlLoading`, exact `Uri` scheme/host matching in `onPageFinished`, and explicit `destroy()` cleanup on close.
   - All strings passed into `evaluateJavascript` are escaped via `JSONObject.quote()`. Zero token logging occurs.
4. **Desktop Google OAuth (`src-tauri/src/desktop_oauth.rs`):**
   - Opens the system default browser to Google's OAuth 2.0 endpoint with PKCE (`S256`) and a 24-byte CSPRNG `state` verified in constant time.
   - Listens on an ephemeral `127.0.0.1:0` loopback socket with strict `GET /callback` matching, a 120-second deadline, and a 25-connection cap.
   - Uses `rundll32 url.dll,FileProtocolHandler` on Windows (avoiding `cmd.exe` query-string metacharacter interpretation).
   - Disables HTTP redirects on token exchange (`POST https://oauth2.googleapis.com/token`).
   - Note: Google's Desktop app OAuth client credentials embedded at build time via `option_env!` are classified as non-confidential installed-app identifiers under Google's OAuth 2.0 documentation; they do not grant access to the owner's Google account or server-side APIs.
5. **Session & Local Data Storage:**
   - Desktop and iOS session storage uses OS-native credential vaults via `keyring` (**macOS Keychain** / **iOS Keychain** via `apple-native`, **Windows Credential Manager**, **Linux Secret Service**). Silent downgrade to plaintext `.ytmusic_session.json` or SQLite `auth_state` is disabled; legacy plaintext records are migrated into Keychain and deleted on startup.
   - Android uses **Android Keystore (`AES/GCM/NoPadding`, 256-bit key)** inside `MODE_PRIVATE` `SharedPreferences` (`android:allowBackup="false"`), automatically migrates and deletes legacy `.ytmusic_session.json`, keeps active cookies strictly in Rust process memory (never writing plaintext cookies to disk/SQLite), and wipes Keystore + `CookieManager` on logout.
   - `sanjevibe.sqlite` (+ `-wal`/`-shm`) is restricted to mode `0600` on Unix. All SQL queries are parameterized.
   - Home feed caches are partitioned by a non-secret hashed `account_scope_key` and guarded by a monotonic `home_epoch` to prevent cross-account leakage.
6. **Optional Cloud Synchronization (`firestore.rules`):**
   - Firebase Analytics is not initialized.
   - Users optionally authenticate with Firebase Auth (`openid email profile`). Only sanitized music-taste metadata (no audio files, no cookies) is stored at `/users/{uid}/taste/profile`.
   - `firestore.rules` restricts access strictly to `request.auth != null && request.auth.uid == userId && docId == 'profile'`, validates allowed/required keys, numeric bounds, string sizes (`backupJson <= 950000`, `tastePreferencesJson <= 16384`), and denies all other paths by default.
7. **Media, Artwork & Import Safety:**
   - `svthumb://` enforces HTTPS-only Google/YouTube artwork hosts (`googleusercontent.com`, `ggpht.com`, `ytimg.com`), blocks private/loopback/IP literals, sniffs magic bytes, rejects `0×0` or `> 4096×4096` dimensions, limits downloads to 2 MiB, and caps disk cache at 25 MiB LRU.
   - Audio & HLS downloaders enforce HTTPS-only Google/YouTube CDN hosts, 200 MiB total file caps, 2 MiB range/manifest caps, 1,000-segment / 8 MiB-per-segment HLS caps, and `sync_all()` + atomic rename.
   - Offline paths are sanitized via `sanitize_video_id()` (`[A-Za-z0-9_-]`) and verified to remain canonically inside `data_dir`.
   - Backups, Takeout JSON, and Spotify CSV imports enforce byte/row caps and clamp DSP parameters before persistence.
8. **Supply Chain & Release Pipeline:**
   - GitHub Actions workflows use least-privilege `contents: read` (only `publish-release` grants `contents: write`), explicit secret forwarding (no `secrets: inherit`), SHA-pinned third-party actions, fail-closed `cargo-audit` and `npm audit --omit=dev`, `env:` keystore password passing in `apksigner`, `trap`-based temp key cleanup on macOS, and bounded artifact retention (`7–14` days).
