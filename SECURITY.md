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
   [Start a private report](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/security/advisories/new). If unavailable, request a private reporting channel without disclosing details publicly.
3. Include a concise description, affected version/platform, steps to reproduce, and any suggested fix.

We aim to acknowledge reports within **72 hours** and release a patched build as soon as practical once verified.

## Release trust

Verify downloads with the [release manifest](README.md#verify-your-download). Android packages use a persistent signing key. The v1.8.2 Windows installers and experimental iOS IPA are unsigned. The Mac app is ad-hoc signed without notarization.

## What the app protects

- The Rust host returns sanitized account state. Android login passes a cookie through JavaScript once during import. Avoid recording sign-in traffic or sharing debug logs.
- Session storage uses Apple Keychain, Windows Credential Manager or Android Keystore-backed encryption. The local library database contains listening data. Protect access to your device.
- Desktop OAuth client configuration is recoverable from distributed apps. Never use it as proof of a trusted server. Keep privileged server and signing credentials outside client builds.
- [Firestore rules](firestore.rules) describe per-user cloud access. The [verification workflow](.github/workflows/verify.yml) exercises a demo emulator. Production rules must be published and checked separately.
- The release workflow runs dependency checks. See [audit.toml](audit.toml) for exceptions and [security tests](docs/SECURITY_TESTS.md) for scope.

Read the [architecture notes](docs/SECURITY_ARCHITECTURE.md) and [privacy guide](PRIVACY.md) for data flows and limitations.
