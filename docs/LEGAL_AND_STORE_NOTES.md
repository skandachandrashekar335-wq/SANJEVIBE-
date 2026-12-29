# Legal, Licensing & App Store Distribution Notes

## Direct distribution

Use the [release guide](../README.md#download) for package formats, verification and platform signing limitations. SanjeVibe distributes community builds through GitHub Releases. The mobile builds require sideloading. Review the applicable platform and service terms before distributing a build.

## Trademark & Artwork Hygiene

- No Spotify, YouTube, Google, or Apple logos are committed into the repo or bundled inside the app.
- Album artwork is loaded dynamically from upstream CDN URLs at runtime; no copyrighted album art screenshots are shipped inside the binary.

## GPL-3.0 Compliance Checklist

- Full GNU GPL v3.0 text at [LICENSE](../LICENSE).
- Consistent `GPL-3.0` metadata across `Cargo.toml`, `package.json`, `README.md`, and `docs/`.
- Complete dependency license inventory in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).
- Clear unofficial-client notice and credits in [DISCLAIMER.md](../DISCLAIMER.md).
