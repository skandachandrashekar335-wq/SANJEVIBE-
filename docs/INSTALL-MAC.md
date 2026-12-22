# Installing SanjeVibe on macOS

SanjeVibe desktop builds produced locally or from CI are currently **unsigned / ad-hoc signed** (not notarized with an Apple Developer ID certificate). Because of this, macOS Gatekeeper will warn you on the first launch.

## Installation Steps

1. Open the downloaded **`SanjeVibe_1.0.0_aarch64.dmg`** (Apple Silicon) disk image.
2. Drag **`SanjeVibe.app`** into your **`Applications`** folder.
3. Eject the disk image.

## First Launch (Bypassing the Gatekeeper Warning)

When you first double-click **SanjeVibe**, macOS may display:
> *"SanjeVibe cannot be opened because Apple cannot check it for malicious software."* (or *"is damaged / not verified"*)

To allow it:

1. Click **Done** / **Cancel** on the prompt.
2. Open **System Settings → Privacy & Security**.
3. Scroll down to the **Security** section.
4. Click **Open Anyway** next to the message mentioning **SanjeVibe**.
5. Confirm with your macOS password or Touch ID and click **Open**.

*(Alternative Terminal command if macOS flags the quarantine attribute on a local build:)*
```bash
xattr -dr com.apple.quarantine /Applications/SanjeVibe.app
```

## Notes for macOS Users

- **Media Keys (`F7`, `F8`, `F9`):** SanjeVibe registers with macOS `MPNowPlayingInfoCenter` and `MPRemoteCommandCenter` so keyboard media keys, Control Center, Lock Screen, and Bluetooth headsets route to SanjeVibe automatically once a track is loaded.
- **Keychain Prompts:** Because unsigned/ad-hoc rebuilds change the binary code signature, macOS may occasionally prompt once for Keychain access after replacing the app with a newer build. Open **Settings → YouTube Music Session Diagnostics** to verify Keychain status at any time.
- **Local Data & Offline Downloads:** Library metadata, playlists, and offline downloads are stored inside your macOS Application Support directory (`~/Library/Application Support/com.sanjevibe.app`).

## Disclaimer & License

- SanjeVibe is an **unofficial, independent music client** and is not affiliated with Google or YouTube Music.
- **License:** Distributed under the **GNU General Public License v3.0 (GPL-3.0)**. See [../LICENSE](../LICENSE) for full terms.
