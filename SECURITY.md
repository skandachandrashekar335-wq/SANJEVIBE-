# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `1.8.x` | Yes |
| `1.7.x` | Security fixes only |
| `< 1.7.0` | No |

## Reporting a Vulnerability

If you discover a security vulnerability in SanjeVibe (such as secret/cookie exposure, path traversal, CSP bypass, IPC privilege escalation, or dependency advisories):

1. **Please do NOT open a public GitHub issue** with exploit details or sensitive tokens.
2. Use **GitHub Security Advisories** (private vulnerability reporting) on this repository:
   `https://github.com/skandachandrashekar335-wq/SANJEVIBE-/security/advisories/new`
3. Include a concise description, affected version/platform, steps to reproduce, and any suggested fix.

We aim to acknowledge reports within **72 hours** and release a patched build as soon as practical once verified.

## Security Architecture Highlights

- **Least-Privilege Tauri v2 Capabilities & Sanitized Auth IPC:** Remote external windows (e.g. `google-signin`) receive **zero** Tauri window/IPC capabilities and restrict navigation to HTTPS Google/YouTube origins; `external-display` receives only close/event permissions. Raw YouTube session cookies stay strictly inside Rust/OS Keychain (`AuthViewState` omits cookies and events target the `main` window only).
- **Strict Content Security Policy (CSP):** `script-src 'self'`, `object-src 'none'`, `base-uri 'self'`, no `unsafe-eval`, explicit HTTPS artwork/font/Firebase origins only.
- **Path Traversal & SSRF Prevention:** All cached and offline audio filenames are strictly validated via `sanitize_video_id()` (`[A-Za-z0-9_-]` only) with canonicalized directory containment checks. `svthumb://`, audio, and HLS downloaders enforce HTTPS-only Google/YouTube host allowlists, dimension checks, and byte/segment limits.
- **Session & Local Database Protection:** Desktop sessions use OS Keychain (`keyring`); Android uses atomic `0600` app-private storage with `android:allowBackup="false"` and `usesCleartextTraffic="false"`. Plaintext SQLite fallback for new session writes is disabled, and `sanjevibe.sqlite` uses `0600` permissions on Unix.
- **TLS & Redirect Enforcement:** Outbound HTTP uses `reqwest` with `rustls` TLS verification enabled (no `danger_accept_invalid_certs`) and bounded allowlisted redirects.
- **Supply Chain & CI (`cargo-audit` / `npm audit`):** `release.yml` runs `cargo-audit` fail-closed (no `continue-on-error`), `verify.yml` runs `npm audit --omit=dev`, third-party actions are SHA-pinned, and `android-apk.yml` passes signing passwords via `env:`. `RUSTSEC-2026-0543` (`chrono` unmaintained informational notice) is documented in `audit.toml` pending upstream/future migration.
- **More Details:** See [docs/SECURITY_ARCHITECTURE.md](docs/SECURITY_ARCHITECTURE.md) and [docs/SECURITY_TESTS.md](docs/SECURITY_TESTS.md).
