# Known limitations (`rebuild/rust-session-engine` / QA `vc31`)

| Area | What to expect |
| --- | --- |
| Physical device acceptance | Automated Rust (`221+` workspace tests, 100-track real PCM callback EOF & 100-transition single-seed AutoPlay), frontend (`33/33`), and API 34/35 emulator smoke tests pass on `cfac98a` / `vc31`. Physical Galaxy A73 (`vc31`) locked-screen Bluetooth transitions and interactive macOS (`791a494`) acceptance still require live device confirmation. |
| Android background playback | Native Rust ↔ Android `MediaSession` JNI bridge (`SanjeVibeMediaBridge`, `SanjeVibeMediaService`, `AudioFocusRequest`, `ACTION_AUDIO_BECOMING_NOISY`, bounded 15-min `PARTIAL_WAKE_LOCK`) is verified on API 34 & API 35 emulators; multi-track locked-screen Bluetooth transitions on physical hardware are pending `vc31` testing. |
| Codec support | Supports AAC/M4A, ALAC, FLAC, MP3, WAV, PCM, Vorbis, and pure-Rust Opus (WebM/Ogg via `opus-decoder 0.1.1`). Proprietary Dolby `ac-3`/`ec-3` streams are filtered out. |
| End-to-end latency telemetry | `decoder_open_ms`, `first_sample_ms`, `first_output_callback_ms`, `stabilized_ms` (250 ms underrun-free window), and separated cancellation timestamps (`cancel_requested_ms` / `cancel_dispatched_ms` / `cancel_completed_ms`) are wired end-to-end; missing measurements remain `None`. |
| Desktop | The Apple Silicon app is ad-hoc signed without notarization. The Windows x64 installers are unsigned. OS trust warnings are possible. |
| iOS | The experimental IPA requires user signing. Google Sign-In is disabled. |
| Accounts | Android sign-in uses Android Keystore `AES/GCM/NoPadding` (`MODE_PRIVATE`, `allowBackup="false"`), passing session data briefly through the origin-checked JavaScript bridge during login. Desktop uses the OS Keychain; desktop OAuth client configuration is visible in distributed builds. |
| Recommendations | Automated evaluation uses synthetic/held-out fixtures (including noisy `ExactYoutubeOrder` vs `AdaptiveTasteMix` A/B and 100-transition single-seed loopback tests); real-world quality varies with listening history and upstream service changes. Lyrics and transliteration depend on provider coverage. |
| Toolchain | The macOS media controls dependency pulls in `block 0.1.6`, which produces a future-compatibility warning. |

[Installation](../README.md#install) · [Playback Engine](PLAYBACK_ENGINE.md) · [Recommendation Engine](RECOMMENDATION_ENGINE.md) · [Privacy](../PRIVACY.md) · [Report a bug](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/issues/new/choose)