# Legal, Licensing & App Store Distribution Notes

## Why SanjeVibe Ships Direct Binaries (Not Play Store / App Store)

1. **Platform Terms & Unofficial Client Status:** Third-party ad-free YouTube Music streaming clients are generally not permitted on the Google Play Store or Apple App Store under platform media/ToS policies.
2. **GPL-3.0 vs Apple App Store DRM:** Apple App Store distribution applies proprietary FairPlay DRM restrictions that conflict with GNU GPL v3.0 copyleft requirements (no additional restrictions may be imposed on redistributing/running GPL-3.0 software).
3. **Recommended Distribution Channels:**
   - **macOS (`arm64` `.dmg`):** Direct GitHub Release download. Unsigned/ad-hoc builds require the one-time **System Settings → Privacy & Security → Open Anyway** Gatekeeper step (see [INSTALL-MAC.md](INSTALL-MAC.md)). Add Apple Developer ID certificates & notarization secrets later if desired.
   - **Windows (`x64` `.msi` / NSIS `.exe`):** Direct GitHub Release download. Unsigned installers trigger Windows SmartScreen (*More info → Run anyway*) unless Authenticode code-signing is configured.
   - **Android (`.apk`, experimental/beta):** Direct GitHub Release sideload or **Obtainium** tracking GitHub Releases. Sign with a backed-up keystore stored exclusively in GitHub Secrets (`ANDROID_KEYSTORE_*`), never committed to git.
   - **iOS (unsigned `.ipa`, experimental/beta):** Sideload via **SideStore**, **AltStore**, or **Sideloadly** using the repository's [altstore.json](../altstore.json) manifest template.

## Trademark & Artwork Hygiene

- No Spotify, YouTube, Google, or Apple logos are committed into the repo or bundled inside the app.
- Album artwork is loaded dynamically from upstream CDN URLs at runtime; no copyrighted album art screenshots are shipped inside the binary.

## GPL-3.0 Compliance Checklist

- Full GNU GPL v3.0 text at [LICENSE](../LICENSE).
- Consistent `GPL-3.0` metadata across `Cargo.toml`, `package.json`, `README.md`, and `docs/`.
- Complete dependency license inventory in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).
- Clear unofficial-client notice and credits in [DISCLAIMER.md](../DISCLAIMER.md).
