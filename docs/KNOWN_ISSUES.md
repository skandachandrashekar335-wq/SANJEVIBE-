# Known limitations for v2.0.0-rc2

| Area | What to expect |
| --- | --- |
| Physical Android device | No physical device (e.g., Samsung Galaxy A73) was attached during v2.0.0-rc2 development (`DEVICE TEST PENDING`). Real-device audio routing, Bluetooth, background playback, lock-screen controls, and sign-in still require on-device verification. |
| Android background playback | `SanjeVibeMediaService` (framework `MediaSession`, notification controls, `AudioFocusRequest`, `ACTION_AUDIO_BECOMING_NOISY`, bounded `PARTIAL_WAKE_LOCK`) is implemented and statically self-tested + CI-compiled, but has not yet been exercised on a physical phone. |
| Codec support | Supports AAC/M4A, ALAC, FLAC, MP3, WAV, PCM, Vorbis, and pure-Rust Opus (WebM/Ogg via `opus-decoder 0.1.1`). Proprietary Dolby `ac-3`/`ec-3` streams are filtered out. |
| End-to-end latency telemetry | `first_byte_ms` (TTFB), `decoder_open_ms`, and `first_sample_ms` trace fields exist in `LatencyTrace` but are not yet wired from the HTTP reader and audio callback into `PlaybackMetrics` (still reported as `0.0`). |
| Desktop | The Apple Silicon app is ad-hoc signed without notarization. The Windows x64 installers are unsigned. OS trust warnings are possible. |
| iOS | The experimental IPA requires user signing. Google Sign-In is disabled. |
| Accounts | Android sign-in briefly passes session data through the JavaScript bridge. Desktop OAuth client configuration is visible in distributed builds. |
| Recommendations | Automated evaluation uses synthetic/held-out fixtures (including the noisy A/B test in `recommendation_eval.rs`); real-world quality varies with listening history and upstream service changes. Lyrics and transliteration depend on provider coverage. |
| Toolchain | The macOS media controls dependency pulls in `block 0.1.6`, which produces a future-compatibility warning. |

[Installation](../README.md#install) · [Playback Engine](PLAYBACK_ENGINE.md) · [Recommendation Engine](RECOMMENDATION_ENGINE.md) · [Privacy](../PRIVACY.md) · [Report a bug](https://github.com/skandachandrashekar335-wq/SANJEVIBE-/issues/new/choose)