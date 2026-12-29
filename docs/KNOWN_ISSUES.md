# Known limitations for v2.0.0

| Area | What to expect |
| --- | --- |
| Physical Android device | No physical device (e.g., Samsung Galaxy A73) was attached during v2.0.0 development (`DEVICE TEST PENDING`). Real-device audio routing, Bluetooth, and sign-in still require on-device verification. |
| Android background playback | Android Foreground Service (`FOREGROUND_SERVICE_MEDIA_PLAYBACK`), `MediaSession` notification controls, `WAKE_LOCK`, and `AudioManager` audio-focus integration are not yet implemented; background/screen-off audio may be throttled by Android power management. |
| Codec support | Symphonia 0.5 does not include an Opus decoder. Stream resolution filters out Opus/WebM/AC-3/EC-3 candidates; tracks offering only those codecs cannot play until an Opus adapter is added. |
| Desktop | The Apple Silicon app is ad-hoc signed without notarization. The Windows x64 installers are unsigned. OS trust warnings are possible. |
| iOS | The experimental IPA requires user signing. Google Sign-In is disabled. |
| Accounts | Android sign-in briefly passes session data through the JavaScript bridge. Desktop OAuth client configuration is visible in distributed builds. |
| Recommendations | Automated evaluation uses synthetic listener profiles; real-world quality varies with listening history and upstream service changes. Lyrics and transliteration depend on provider coverage. |
| Toolchain | The macOS media controls dependency pulls in `block 0.1.6`, which produces a future-compatibility warning. |

[Installation](../README.md#install) · [Playback Engine](PLAYBACK_ENGINE.md) · [Recommendation Engine](RECOMMENDATION_ENGINE.md) · [Privacy](../PRIVACY.md) · [Report a bug](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/issues/new/choose)