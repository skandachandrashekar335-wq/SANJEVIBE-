# Known limitations for v1.8.2

| Area | What to expect |
| --- | --- |
| Desktop | The Apple Silicon app is ad-hoc signed without notarization. The Windows x64 installers are unsigned. OS trust warnings are possible. |
| iOS | The experimental IPA requires user signing. Google Sign-In is disabled. |
| Android | The release workflow smoke-tested API 34 and 35 emulators. Physical-device sign-in, audio routing and background playback still need device-specific testing. |
| Accounts | Android sign-in briefly passes session data through the JavaScript bridge. Desktop OAuth client configuration is visible in distributed builds. |
| Recommendations | Results vary with listening history and upstream service changes. Lyrics and transliteration depend on provider coverage. |
| Toolchain | The macOS media controls dependency pulls in `block 0.1.6`, which produces a future-compatibility warning. |

[Release checks](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/actions/runs/52063950239) · [Installation](../README.md#install) · [Privacy](../PRIVACY.md) · [Report a bug](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/issues/new/choose)
