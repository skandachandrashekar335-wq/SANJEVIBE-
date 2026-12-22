use sanjevibe_core::models::{PlaybackStateEvent, Song};

/// Platform-agnostic mapped media playback state used for unit testing and OS media bridges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MappedMediaState {
    Playing { progress_sec: f64 },
    Paused { progress_sec: f64 },
    Stopped,
}

pub fn map_playback_to_media_state(
    is_playing: bool,
    position_sec: f64,
    has_track: bool,
) -> MappedMediaState {
    if !has_track {
        return MappedMediaState::Stopped;
    }
    let progress_sec = if position_sec.is_finite() && position_sec >= 0.0 {
        position_sec
    } else {
        0.0
    };
    if is_playing {
        MappedMediaState::Playing { progress_sec }
    } else {
        MappedMediaState::Paused { progress_sec }
    }
}

pub fn format_media_metadata(track: &Song) -> (String, String) {
    let title = if track.title.trim().is_empty() {
        "SanjeVibe".to_string()
    } else {
        track.title.trim().to_string()
    };
    let artist = if track.artist.trim().is_empty() {
        "Unknown Artist".to_string()
    } else {
        track.artist.trim().to_string()
    };
    (title, artist)
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod desktop {
    use super::{format_media_metadata, map_playback_to_media_state, MappedMediaState};
    use sanjevibe_core::models::PlaybackStateEvent;
    use sanjevibe_core::SanjeVibeCore;
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig, SeekDirection,
    };
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::time::Duration;
    use tauri::{AppHandle, Emitter};

    thread_local! {
        static MAIN_THREAD_CONTROLS: RefCell<Option<MediaControls>> = const { RefCell::new(None) };
        static LAST_META_KEY: RefCell<String> = const { RefCell::new(String::new()) };
        static LAST_PLAY_STATE: RefCell<Option<(bool, bool, u64)>> = const { RefCell::new(None) };
    }

    /// Initializes `souvlaki::MediaControls` strictly on the main thread (required by macOS
    /// `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` for F7/F8/F9 & Control Center controls).
    pub fn init_on_main_thread(
        app: AppHandle,
        core: Arc<SanjeVibeCore>,
        playback_event_name: &'static str,
    ) {
        #[cfg(target_os = "windows")]
        let hwnd = {
            use tauri::Manager;
            app.get_webview_window("main")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as *mut std::ffi::c_void)
        };
        #[cfg(not(target_os = "windows"))]
        let hwnd = None;

        let config = PlatformConfig {
            display_name: "SanjeVibe",
            dbus_name: "sanjevibe",
            hwnd,
        };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!("Failed to initialize OS MediaControls: {err:?}");
                return;
            }
        };

        let app_ev = app.clone();
        let core_ev = core.clone();
        if let Err(err) = controls.attach(move |event: MediaControlEvent| {
            let app_t = app_ev.clone();
            let core_t = core_ev.clone();
            tauri::async_runtime::spawn(async move {
                let snap = match event {
                    MediaControlEvent::Play => {
                        if !core_t.audio.is_playing() {
                            Some(core_t.toggle_play_pause().await)
                        } else {
                            Some(core_t.snapshot().await)
                        }
                    }
                    MediaControlEvent::Pause => {
                        if core_t.audio.is_playing() {
                            Some(core_t.toggle_play_pause().await)
                        } else {
                            Some(core_t.snapshot().await)
                        }
                    }
                    MediaControlEvent::Toggle => Some(core_t.toggle_play_pause().await),
                    MediaControlEvent::Next => core_t.next_track().await.ok(),
                    MediaControlEvent::Previous => core_t.previous_track().await.ok(),
                    MediaControlEvent::Stop => {
                        core_t.audio.stop();
                        Some(core_t.snapshot().await)
                    }
                    MediaControlEvent::SetPosition(MediaPosition(dur)) => {
                        Some(core_t.seek(dur.as_secs_f64()).await)
                    }
                    MediaControlEvent::SeekBy(direction, dur) => {
                        let cur = core_t.audio.current_position_sec();
                        let delta = dur.as_secs_f64();
                        let target = match direction {
                            SeekDirection::Forward => cur + delta,
                            SeekDirection::Backward => (cur - delta).max(0.0),
                        };
                        Some(core_t.seek(target).await)
                    }
                    _ => None,
                };
                if let Some(s) = snap {
                    let _ = app_t.emit(playback_event_name, &s);
                    sync_snapshot(&app_t, &s, true);
                }
            });
        }) {
            tracing::warn!("Failed to attach OS MediaControls handler: {err:?}");
            return;
        }

        // Prime initial Stopped state so macOS registers SanjeVibe in Now Playing cleanly
        let _ = controls.set_playback(MediaPlayback::Stopped);
        MAIN_THREAD_CONTROLS.with(|slot| {
            *slot.borrow_mut() = Some(controls);
        });
        tracing::info!("Registered OS MediaControls (F7/F8/F9 & Now Playing)");
    }

    /// Updates OS Now Playing metadata & playback state safely on the main thread.
    pub fn sync_snapshot(app: &AppHandle, snap: &PlaybackStateEvent, force: bool) {
        let snap_clone = snap.clone();
        let _ = app.run_on_main_thread(move || {
            MAIN_THREAD_CONTROLS.with(|slot| {
                let mut guard = slot.borrow_mut();
                let Some(controls) = guard.as_mut() else {
                    return;
                };

                if let Some(ref track) = snap_clone.track {
                    let dur_whole = snap_clone.duration_sec.max(0.0).round() as u64;
                    let meta_key = format!(
                        "{}|{}|{}",
                        track.id,
                        snap_clone.artwork_url.as_deref().unwrap_or(""),
                        dur_whole
                    );
                    let meta_changed = LAST_META_KEY.with(|k| {
                        if *k.borrow() != meta_key {
                            *k.borrow_mut() = meta_key.clone();
                            true
                        } else {
                            false
                        }
                    });
                    if meta_changed || force {
                        let (title, artist) = format_media_metadata(track);
                        let duration = if snap_clone.duration_sec > 0.5 {
                            Some(Duration::from_secs_f64(snap_clone.duration_sec))
                        } else if track.duration > 0 {
                            Some(Duration::from_secs(track.duration as u64))
                        } else {
                            None
                        };
                        let _ = controls.set_metadata(MediaMetadata {
                            title: Some(&title),
                            artist: Some(&artist),
                            album: Some("SanjeVibe"),
                            cover_url: snap_clone.artwork_url.as_deref(),
                            duration,
                        });
                    }
                }

                let mapped = map_playback_to_media_state(
                    snap_clone.is_playing,
                    snap_clone.position_sec,
                    snap_clone.track.is_some(),
                );
                let sec_bucket = snap_clone.position_sec.max(0.0).floor() as u64;
                let state_sig = (snap_clone.track.is_some(), snap_clone.is_playing, sec_bucket);
                let should_send = force
                    || LAST_PLAY_STATE.with(|s| {
                        if *s.borrow() != Some(state_sig) {
                            *s.borrow_mut() = Some(state_sig);
                            true
                        } else {
                            false
                        }
                    });

                if should_send {
                    let pb = match mapped {
                        MappedMediaState::Playing { progress_sec } => MediaPlayback::Playing {
                            progress: Some(MediaPosition(Duration::from_secs_f64(progress_sec))),
                        },
                        MappedMediaState::Paused { progress_sec } => MediaPlayback::Paused {
                            progress: Some(MediaPosition(Duration::from_secs_f64(progress_sec))),
                        },
                        MappedMediaState::Stopped => MediaPlayback::Stopped,
                    };
                    let _ = controls.set_playback(pb);
                }
            });
        });
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub fn init_on_main_thread(
    app: tauri::AppHandle,
    core: std::sync::Arc<sanjevibe_core::SanjeVibeCore>,
    playback_event_name: &'static str,
) {
    desktop::init_on_main_thread(app, core, playback_event_name);
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub fn sync_snapshot(app: &tauri::AppHandle, snap: &PlaybackStateEvent, force: bool) {
    desktop::sync_snapshot(app, snap, force);
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub fn init_on_main_thread(
    _app: tauri::AppHandle,
    _core: std::sync::Arc<sanjevibe_core::SanjeVibeCore>,
    _playback_event_name: &'static str,
) {
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub fn sync_snapshot(_app: &tauri::AppHandle, _snap: &PlaybackStateEvent, _force: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_playback_state_and_metadata_cleanly() {
        assert_eq!(
            map_playback_to_media_state(false, 0.0, false),
            MappedMediaState::Stopped
        );
        assert_eq!(
            map_playback_to_media_state(true, 42.5, true),
            MappedMediaState::Playing { progress_sec: 42.5 }
        );
        assert_eq!(
            map_playback_to_media_state(false, -3.0, true),
            MappedMediaState::Paused { progress_sec: 0.0 }
        );
        let song = Song {
            id: "abc".into(),
            title: "  Radhimaa ".into(),
            artist: "".into(),
            thumbnail: None,
            duration: 348,
        };
        let (title, artist) = format_media_metadata(&song);
        assert_eq!(title, "Radhimaa");
        assert_eq!(artist, "Unknown Artist");
    }
}
