# Release Audit — SanjeVibe v1.8.1

**Date:** `2026-12-26`  
**Target:** `v1.8.1` (Android `versionCode = 19`)  
**Base Commit:** `344eba0` (`origin/main`, including PR #2 `cc4d9a1`)  
**Branch:** `feat/v1.8.1-reliability-perf-polish`

## Scope Verified

1. **PR #2 Preservation:** All commits from PR #2 (`c7edc36`, `8409456`, `3b6cd3e`, `cc4d9a1`) are preserved intact in `v1.8.1` release binaries (whereas `v1.8.0` binaries were built before PR #2 merged).
2. **Personalization & Sync:** `clear_auth()` removes cached `taste_profile` row without deleting local library/likes/playlists/downloads; `set_auth()` clears `search_cache`; `sync_home_taste()` checks `ensure_current()` before writing `taste_profile`; `ExploreSyncPayload` carries `epoch` and `account_scope` verified in desktop and mobile Explore views.
3. **Playback & Queue Reliability:** Fixed the `spawn_autoplay_find_and_play` language-safe retry branch hang; invalidated `next_prepared` and cancelled scheduled AutoMix transitions when manual queue index `0` is removed/reordered; fixed `previous_track()` returning from `active_manual_track` to context `index`; unified `play_queue()` / `next_track()` on `should_trigger_autoplay()` (`<= 5`); added `stop_playback()` for `MediaControlEvent::Stop`.
4. **Security & Privacy:** `npm audit --omit=dev` reported `0` vulnerabilities; zero hardcoded cookies/tokens/emails in source or diffs; loopback integration tests are isolated from host OS Keychain and live Google rotation endpoints; `google-signin` retains zero Tauri capabilities; CSP, `allowBackup="false"`, and `sanitize_video_id()` path guards remain intact.
5. **Release Packaging:** Single-source `__APP_VERSION__` from `package.json`, tag-pinned `ios-ipa.yml`, `scripts/prepare-altstore.py` verifying `.ipa` bundle/version/executable/byte count, permanent Android release keystore (`38:C0:01:67:98:E0:14:D5:B4:E7:B0:99:EF:00:71:6A:A9:2D:07:F4:8C:CE:E3:13:AF:23:23:5F:E8:62:D8:C4`) preserved.
6. **Hardware Gaps Honesty:** Galaxy A73 (`R5CT42Y701R`) unplugged during session; no physical Windows PC available. Verified via CI builds, native `windows-latest` tests + `--self-check`, `macos-15` `--self-check`, and Android API 34/35 emulators.
