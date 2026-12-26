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

- **Least-Privilege Tauri v2 Capabilities:** Remote external windows (e.g. `google-signin`) receive **zero** Tauri window/IPC capabilities; `external-display` receives only close/event permissions.
- **Strict Content Security Policy (CSP):** No `unsafe-eval`, no wildcard `script-src`, explicit HTTPS artwork/font/Firebase origins only.
- **Path Traversal Prevention:** All cached and offline audio filenames are strictly validated via `sanitize_video_id()` (`[A-Za-z0-9_-]` only) with canonicalized directory containment checks on delete.
- **TLS Enforcement:** Outbound HTTP uses `reqwest` with `rustls` TLS verification enabled (no `danger_accept_invalid_certs`); HLS segment parsing enforces `https://` outside unit tests.
- **Dependency Advisories (`cargo-audit`):** `rusqlite` `0.44` (`libsqlite3-sys` `0.41.0`) and `ringbuf` `0.6.0` resolve `RUSTSEC-2026-0459` and `RUSTSEC-2026-0293`. `RUSTSEC-2026-0543` (`chrono` unmaintained informational notice) is documented in `audit.toml` pending upstream/future migration to `time` or `jiff`.
