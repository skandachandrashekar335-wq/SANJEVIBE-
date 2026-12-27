# Security Verification & Regression Tests

This document summarizes the automated security checks protecting SanjeVibe across frontend, Rust core, Tauri IPC, Android bridge generation, and CI pipelines.

## Automated Checks

| Area | Command / Test | What It Verifies |
| --- | --- | --- |
| Auth IPC sanitization & CSP | `node --experimental-strip-types --test src/lib/*.test.ts` (`security-hardening.test.ts`) | `AuthViewState` excludes raw cookies; `set_auth_state` is absent; `AUTH_EVENT_NAME`/`HOME_EVENT_NAME` target `main` only; `firestore.rules` schema/size bounds; `script-src 'self'` CSP; fail-closed `cargo-audit`; `env:` APK signing passwords. |
| Token refresh & UI hygiene | `src/lib/auth-refresh.test.ts`, `src/lib/home-sync.test.ts` | Single silent refresh on `401`, no revocation on transient errors or `permission-denied`, zero Home session-expiry banners, monotonic `homeEpochRef`, account-scoped feed cache keys. |
| InnerTube auth & parsing | `cargo test --locked --workspace` (`innertube::auth::security_tests`) | `0600` private session file mode at creation, Netscape domain suffix validation, URL-parsed Takeout host validation, input byte caps. |
| Desktop OAuth loopback | `cargo test --locked --workspace` (`desktop_oauth::tests`) | RFC 7636 PKCE (`S256`), strict `GET /callback` parsing, constant-time `state` equality. |
| Sign-in navigation guard | `cargo test --locked --workspace` (`security_tests`) | `google-signin` WebView permits only HTTPS Google/YouTube origins (including regional `google.<tld>`). |
| Media & thumbnail SSRF guards | `cargo test --locked --workspace` (`thumb_cache::tests`, `cache::downloader::tests`) | Blocks `http://`, `file://`, IP literals, `localhost`, userinfo, non-443 ports, spoofed host substrings, oversized payloads, and invalid dimensions. |
| SQLite & backup safety | `cargo test --locked --workspace` (`cache::db::security_tests`, `cache::lru::tests`) | `0600` SQLite permissions on Unix, backup byte cap, `sanitize_video_id()` path-traversal rejection, DSP parameter clamping on import. |
| Android bridge hardening | `python3 scripts/configure-android-release.py --self-test` | Idempotent patcher, `allowBackup="false"`, `AndroidKeyStore` AES-256-GCM encryption, legacy migration/wipe, `isTrustedAppOrigin`, `isAllowedLoginUrl`, `shouldOverrideUrlLoading`, disabled file/content access & mixed content, exact `Uri` host check, `WebView.destroy()` cleanup, `JSONObject.quote()`. |
| Firestore Rules emulator | `tests/firestore.rules.test.mjs` (CI `firestore-rules` job) | Rejects Guest access, allows owner CRUD + preference sync, blocks cross-user access, rejects wrong docIds/paths/types/extra keys/oversized payloads against isolated `demo-sanjevibe`. |
| Release metadata & AltStore | `python3 scripts/test_altstore.py` | Bundle ID, version, IPA integrity, and exact asset byte size validation. |
| Headless platform self-check | `cargo run --locked -p sanjevibe-desktop -- --self-check` | SQLite RAM pragmas, atomic session overwrite/delete, `VISIONOS`/`WEB_REMIX` isolation, RDMM parser, taste reset, and thumbnail cache self-check. |
| Supply chain & advisories | `npm audit --omit=dev`, `cargo audit` (CI) | Zero production npm vulnerabilities; RustSec advisories fail CI unless explicitly documented in `audit.toml`. |
| Secret detection | `gitleaks detect --redact` | Scans repository, Git history, and built `dist/` for leaked credentials without echoing values. |

## Manual Verification Required (Provider Consoles)

Automated repository checks cannot inspect live cloud consoles. Project owners should verify directly in:

- **Firebase Console:** Deployed `firestore.rules` matches repository `firestore.rules`; Authentication sign-in providers restricted to Google only; authorized domains minimal; usage alerts configured.
- **Google Cloud Console:** Web API key restricted to required Firebase APIs and referrers/apps; OAuth consent screen scopes limited to `openid email profile`; billing status verified (Spark/no-billing for zero-cost hosting).
- **GitHub Repository Settings:** Branch protection enabled on `main`; Dependabot security updates enabled; Actions secrets kept scoped and rotated only if compromised.
