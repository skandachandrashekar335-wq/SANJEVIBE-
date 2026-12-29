# Install SanjeVibe on Apple Silicon

1. Open **About This Mac** and check that the Chip field shows Apple silicon. The arm64 disk image does not support Intel Macs.
2. Get the DMG and SHA256SUMS.txt from the [same release](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/latest).
3. [Compare the SHA-256 value](../README.md#verify-your-download) before opening the image. If it differs, discard the file.
4. Drag SanjeVibe to Applications, eject the disk image and launch the copy in Applications. Quit the running app before replacing it during updates.

## If macOS blocks launch

The v1.8.2 app has an ad-hoc signature and lacks Developer ID notarization. A matching checksum alone cannot establish publisher identity. Keep Gatekeeper enabled. If macOS reports malware, damage or a revoked signature, stop and report the release version and warning without personal information.

See [Apple’s guidance on opening apps safely](https://support.apple.com/en-us/102445) or [review and build the project locally](../README.md#build-from-source).
