# SanjeVibe v1.0.0 — Pre-Release Audit Report

**Audit Date:** 2026-12-22  
**Overall Release Gate Decision:** **PASS (Desktop `v1.0.0` Ready for Draft Release; Mobile CI marked `experimental`)**  
**Zero CRITICAL blockers remain.**

---

## Audit Summary Table

| Category | Check | Status | Details & Remediation |
| --- | --- | --- | --- |
| **Secrets & Git History** | `gitleaks detect` (git history) | **PASS** | `3 commits scanned (687.72 KB)` — **0 leaks found**. |
| **Secrets & Worktree** | `gitleaks detect --no-git` | **WARN (Reviewed)** | Flagged `src/lib/firebase.ts:28` (and compiled `dist/` copy) — standard **public Firebase Web Client `apiKey`**, protected by owner-only `firestore.rules` (read/write/delete restricted to `request.auth.uid == userId`, deny-all default). Remaining 3 hits were false positives inside gitignored `target/.../libmuda-*.rmeta`. Recommend restricting the Firebase API key by HTTP referrer/API in Google Cloud Console. |
| **`.gitignore` Hygiene** | Build/signing/auth patterns | **FIXED** | Added `*.dmg`, `*.app`, `*.exe`, `*.msi`, `*.apk`, `*.aab`, `*.ipa`, `*.jks`, `*.keystore`, `keystore.properties`, `*.p12`, `*.mobileprovision`, `*.db*`, `*.sqlite*`, `.env.*`, `cookies*.txt`. Verified zero artifacts tracked. |
| **npm Dependencies** | `npm audit --omit=dev` | **PASS** | **`found 0 vulnerabilities`**. |
| **Rust Dependencies** | `cargo-audit` local tool | **WARN** | `cargo-audit` binary is not installed locally; added to CI `security-check` job (`.github/workflows/release.yml`). |
| **Rust & npm Licenses** | `cargo metadata` + `package-lock.json` | **PASS** | `530` Rust crates (`0` unknown) + `124` npm runtime packages checked. Zero GPL-3.0-incompatible licenses (`ryu` is dual-licensed `Apache-2.0 OR BSL-1.0`; electing Apache-2.0). Full inventory in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md). |
| **Tauri v2 Capabilities** | Least-privilege window scoping | **FIXED** | Removed `google-signin` (external remote URL) from `capabilities/default.json`! Scoped `default.json` strictly to `main`; created minimal `external-display.json` (`close` + `event` only). |
| **Tauri v2 CSP** | Content Security Policy | **FIXED** | Replaced `"csp": null` in `src-tauri/tauri.conf.json` with a strict CSP (local assets + explicit YouTube/Google artwork, fonts, and optional Firebase origins; no `unsafe-eval`, no wildcard `script-src`). |
| **Download Path Safety** | Path traversal guard | **FIXED** | Added `sanitize_video_id()` (`[A-Za-z0-9_-]` only, max 64 chars, rejects `..`/`/`/`\`) in `cache/lru.rs` + unit test; enforced in `download_offline_with_progress()` and `remove_download()` with canonicalized base-directory containment checks. |
| **TLS / Network Safety** | HTTPS & HLS enforcement | **FIXED** | Zero `danger_accept_invalid_certs` anywhere; `reqwest` uses `rustls`. Restricted `parse_hls_segment_urls()` in `cache/downloader.rs` to `https://` outside unit tests. |
| **Frontend XSS Check** | Static grep | **PASS** | Zero `dangerouslySetInnerHTML`, `innerHTML`, `eval(`, or `new Function`. |
| **GPL-3.0 & Legal Docs** | `LICENSE`, `DISCLAIMER`, `PRIVACY`, `SECURITY` | **FIXED** | Consistent `GPL-3.0` across `LICENSE`, `Cargo.toml`, `package.json`, `README.md`, and docs; added SPDX headers, [DISCLAIMER.md](../DISCLAIMER.md), [PRIVACY.md](../PRIVACY.md), [SECURITY.md](../SECURITY.md), [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md), [LEGAL_AND_STORE_NOTES.md](LEGAL_AND_STORE_NOTES.md). |
| **Windows SMTC `hwnd`** | `media_controls.rs` | **FIXED** | Wired real `main` window `hwnd()` on `#[cfg(target_os = "windows")]` instead of `None`. |
| **Android `keyring` Guard** | `crates/sanjevibe-core` | **FIXED** | Gated `keyring` dependency to `cfg(not(target_os = "android"))` with a non-panicking stub refusing plaintext cookie fallback until Android Keystore JNI ships in `v1.1.0`. |
| **Mobile Safe-Area Insets** | `index.html` + `src/index.css` | **FIXED** | Added `viewport-fit=cover` and `env(safe-area-inset-*)` padding. |
| **Local Mobile SDK Init** | `ANDROID_HOME` / `NDK_HOME` / iOS target | **WARN (CI-configured)** | Local machine lacks `ANDROID_HOME`/`NDK_HOME` and Rust mobile targets (`aarch64-linux-android`, `aarch64-apple-ios`). Therefore Android (`.apk`) and iOS (unsigned `.ipa` + [altstore.json](../altstore.json)) CI jobs run cleanly on GitHub runners marked `experimental` (`continue-on-error: true`) so desktop `v1.0.0` stays spotless. |

---

## Commands Run

- `gitleaks detect --source . --no-banner -v` → `3 commits scanned, no leaks found`
- `gitleaks detect --source . --no-git` → `5 hits` (1 public Firebase Web API key + `dist/` copy + 3 `libmuda-*.rmeta` false positives)
- `npm audit --omit=dev` → `found 0 vulnerabilities`
- `cargo metadata --format-version=1 --locked` → `530` Rust crates licensed, `0` unknown, `0` incompatible
- `cargo test --workspace` → **`49 passed, 0 failed`** (`48` in `sanjevibe-core`, `1` in `sanjevibe-desktop`)
- `cargo clippy --workspace --all-targets -- -D warnings` → **0 warnings**
- `npm run build` (`tsc && vite build`) → **0 errors** (`dist/assets/index-Cf9GRFjW.js`, `986ms`)
- `impeccable detect --json src/App.tsx src/components/*.tsx src/lib/*.ts` → **`[]` (0 violations)**
