# Known Issues & Limitations — SanjeVibe v1.8.1

- **Unsigned desktop installers:** macOS `.dmg` is ad-hoc signed (not Developer ID notarized) until Apple Developer secrets are configured; users open via **System Settings → Privacy & Security → Open Anyway** or `xattr -dr com.apple.quarantine`. Windows `.msi`/`.exe` are unsigned (SmartScreen *More info → Run anyway*).
- **Experimental iOS build:** Distributed strictly as an unsigned `.ipa` for SideStore / AltStore. Google Sign-In is disabled on iOS; offline library, DSP, and guest playback work normally.
- **Physical device coverage:** During the `v1.8.1` cycle, the Samsung Galaxy A73 (`R5CT42Y701R`) was unplugged (`adb devices -l` empty), and no physical Windows PC or iPhone was available. Android relies on API 34/35 CI emulators; Windows relies on native `windows-latest` CI compilation, Rust tests, and `--self-check`.
- **Android session storage:** Android uses an app-private `0600` `.ytmusic_session.json` file with `android:allowBackup="false"` rather than a desktop `keyring` daemon.
- **Recommendation quality:** SanjeVibe fuses authorized `WEB` (`RD<seed>`, `RDMM`), `WEB_REMIX` (`RDAMVM<seed>`, `"Related"`), and local SQLite transitions. It does not claim to replicate proprietary YouTube server-side ranking models.
- **Future-incompat warning:** Upstream transitive crate `block v0.1.6` emits a Rust future-incompatibility note during compilation on macOS.
