# SanjeVibe v1.0.0 vs Spotify Web Player — Feature Gap Report

> **Audit method:** Read-only inspection of `https://open.spotify.com/` (Home, Search, Library sidebar, and transport/utility controls) via `ego-browser` on 2026-12-22 (signed-in session; Privacy dialog dismissed/ignored, no playback mutated).
> **Scope rule:** Documentation only — **zero** gap features below were added to `v1.0.0`. Use this document to plan `v1.1.0` and `v1.2+`.

---

## Feature-by-Feature Comparison

| Area | Spotify Web Player (`open.spotify.com`) | SanjeVibe `v1.0.0` |
| --- | --- | --- |
| **Playback & Audio** | Standard adaptive streaming; no real-time EQ, bass swap, stereo width, or mastering chain on Web | Lock-free two-deck Rust engine (`symphonia` + `cpal` + `ringbuf`), `f64` biquad 10-band EQ, AutoMix with LR4 bass swap, VocalFocus/BassMode/NightMode/Spatial, hidden Engineer/DJ Studio, 6 Studio Presets |
| **Queue & AutoPlay** | Two-tier queue (`Next in queue` + `Next from:`), shuffle, repeat, clear queue, drag reorder | Two-tier queue (`Play Next` / `Add to Queue` / `Clear queue` / reorder / remove) + persistent `AutoPlay Similar Songs` with pre-fetch & non-idle empty-queue fallback + Repeat (`Off`/`All`/`One`) + Shuffle |
| **Discovery / Explore** | Home shelves (`Discover Weekly`, `Popular radio`, artist radios), Browse categories, onboarding checklist | Taste-synced Home hero + ranked shelves, Explore category pill bar (`New releases`, `Charts`, `Moods & genres`, `Podcasts`) with unrelated regional releases suppressed behind a toggle |
| **Search** | Global top bar (`Cmd/Ctrl+Shift+L` shortcut), live dropdown, filter pills, clear field, Browse button | Dedicated Search tab + top quick-search bar, debounced live search, `Enter` + suggestions dropdown, filter pills (`All`/`Songs`/`Albums`/`Artists`/`Videos`/`Playlists`), Recent Searches, Quick Taste Picks, Browse Moods |
| **Library / Playlists** | Collapsible/expandable left Library pane, inline `"Search in Your Library"` filter, `Playlists`/`Artists` filter chips, `Recents` sort dropdown, `Import library` CTA | Scrollable sidebar with `Your Library`, `Liked Songs`, `Playlists`, `Downloads`, `My Playlists`, plus cross-platform JSON Export/Import backup |
| **Synced Lyrics** | Line-synced lyrics view (full-screen toggle) | Word-synced LyricsPlus primary + LRCLIB fallback, automatic romanization/transliteration (Tamil, Hindi, Telugu, Korean, etc.), manual Search Lyrics |
| **Account Sync** | Seamless first-party Spotify OAuth, cross-device cloud sync, `Listening activity` / Friend Feed, `What's New` release bell | YouTube Music session import (`Cookie` header / Netscape `cookies.txt` → OS Keychain) + optional Firebase Gmail taste-only sync (zero analytics, zero tracking) |
| **Offline / Downloads** | Web player promotes *"Download Spotify for Mac"* — no offline downloads inside the browser | Built-in atomic `.part` → final offline downloads (`Downloads` tab, storage counter, `"Offline Ready"` badge, `Download All`, strict offline-first playback) |
| **Keyboard Shortcuts & OS Media Controls** | `Cmd/Ctrl+Shift+L` global search focus, standard web media session | Native desktop `souvlaki` (`F7`/`F8`/`F9`, Control Center, Lock Screen, Bluetooth) + `Space`, `←`/`→`, `Cmd/Ctrl+←`/`→`, `Cmd/Ctrl+Shift+E` (Engineer Studio) |
| **UI / UX Polish** | `Show Now Playing view` right sidebar, `Connect to a device`, `Enter Full screen`, resizable/collapsible panels, profile menu | Nocturnal Sonic dark slate UI, floating auto-dismissing toast, External Display Vinyl Mode (`open_external_display()`), high-res artwork upgrader |

---

## 1. SanjeVibe Already Beats Spotify

1. **Real-time Audiophile DSP & Dual-Deck AutoMix:** Spotify Web Player offers zero EQ, zero Vocal/Bass/Night/Spatial modes, zero beat-matched bass-swap AutoMix, and zero Sound Engineer / DJ Studio mastering chain.
2. **True Offline Downloads on Desktop:** Full atomic local downloads with codec/bitrate/size metadata, `Download All`, and offline-first playback — free and ad-free, without a subscription.
3. **Word-Synced Transliterated Lyrics:** LyricsPlus word-by-word highlighting + LRCLIB fallback + automatic romanization for non-Latin scripts + manual search.
4. **Privacy-First & Zero Telemetry:** No ads, no tracking cookies, no third-party ad-tech/analytics, and OS Keychain-only storage for YouTube Music session cookies.
5. **External Display Vinyl Mode:** Frameless fullscreen spinning vinyl disc on a secondary monitor driven by real-time RMS & beat-pulse telemetry.
6. **Ultra-Low Native RAM Footprint:** Single shared Rust core (`crates/sanjevibe-core`) with zero-lock, zero-allocation `cpal` callback and bounded ring buffers.

---

## 2. Missing Features (Target for `v1.1.0`)

High-impact gaps observed directly on Spotify Web Player:

1. **Inline Library Search & Sorting:** `"Search in Your Library"` filter box + `Recents / Alphabetical / Recently Added` sort dropdown + `Playlists / Artists` filter chips inside the Library sidebar.
2. **Global Search Shortcut (`Cmd/Ctrl+K` or `Cmd/Ctrl+Shift+L`):** Instant keyboard jump to focus the search bar from any view.
3. **Collapsible / Resizable Sidebar & Now Playing Right Panel:** Spotify's `Collapse Your Library` / `Expand Your Library` and persistent `Show Now Playing view` right drawer (large artwork, artist card, quick queue/lyrics switcher).
4. **True Pointer Drag-and-Drop Queue Reordering:** Upgrade Up/Down reorder buttons in the Queue drawer to smooth pointer drag-and-drop.
5. **In-App `What's New` / New Releases Bell:** Lightweight notification popover aggregating recent releases strictly from followed/top `TasteProfile` artists.
6. **Playlist & Album Metadata Editing:** Inline playlist rename, cover art picker, track removal directly from playlist view, and duplicate-track detection.
7. **Library Importer (`Spotify / Apple Music / CSV`):** Guided playlist importer similar to Spotify's `Import library` workflow (mapping tracks via InnerTube search).

---

## 3. Nice-to-Have / Future (`v1.2+`)

1. **Multi-Device Playback Handoff (`Connect to a device`):** Local-network LAN remote control (e.g., phone controlling macOS/Windows desktop SanjeVibe).
2. **Listening Activity / Opt-In Social Feed:** Strictly opt-in, privacy-preserving shared playlist links (no default public tracking).
3. **Podcast & Audiobook Chapters:** Dedicated playback speed control (`0.75×`–`2×`), resume positions, and chapter navigation.
4. **Mobile Targets (`Android` & `iOS`):** Ship Tauri v2 mobile builds powered by the exact same `sanjevibe-core` Rust crate (already prepared via desktop-gated `souvlaki`).
5. **Desktop Auto-Updater & Signed/Notarized Releases:** Apple Developer ID notarization + Windows Authenticode signing to eliminate Gatekeeper `Open Anyway`.
6. **Full-Screen Visualizer / Ambient Canvas:** Complement Vinyl Display Mode with shader-based audio-reactive visuals on desktop.
