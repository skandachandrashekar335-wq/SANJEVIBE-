use sanjevibe_core::models::{PlaybackPhase, PlaybackStateEvent, Song};

/// Platform-agnostic mapped media playback state used for unit testing and OS media bridges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MappedMediaState {
    Playing { progress_sec: f64 },
    Paused { progress_sec: f64 },
    Stopped,
}

/// Deduplication key for OS playback state updates.
/// Includes `track_id` and `generation` so track changes while both tracks are paused at `0s`
/// still emit an update even when `force == false`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayStateSignature {
    pub track_id: Option<String>,
    pub generation: u64,
    pub is_playing: bool,
    pub sec_bucket: u64,
}

impl PlayStateSignature {
    pub fn from_snapshot(snap: &PlaybackStateEvent) -> Self {
        let sec_bucket = if snap.position_sec.is_finite() && snap.position_sec >= 0.0 {
            snap.position_sec.floor() as u64
        } else {
            0
        };
        Self {
            track_id: snap.track.as_ref().map(|t| t.id.clone()),
            generation: snap.generation,
            is_playing: snap.is_playing,
            sec_bucket,
        }
    }
}

pub fn should_send_play_state(
    last: Option<&PlayStateSignature>,
    incoming: &PlayStateSignature,
    force: bool,
) -> bool {
    force || last != Some(incoming)
}

/// Monotonic `(generation, seq)` guard preventing stale or out-of-order main-thread updates.
pub fn should_accept_dispatch(last: Option<(u64, u64)>, incoming: (u64, u64)) -> bool {
    match last {
        None => true,
        Some(prev) => incoming > prev,
    }
}

/// Maps playback lifecycle fields to an OS media state.
/// Returns `None` during initial `Resolving` / `Connecting` when not yet playing so we do not
/// overwrite OS media controls with a fake `Paused at 0:00`.
pub fn map_snapshot_to_media_state(
    phase: PlaybackPhase,
    is_playing: bool,
    position_sec: f64,
    has_track: bool,
) -> Option<MappedMediaState> {
    if !has_track {
        return Some(MappedMediaState::Stopped);
    }
    if matches!(phase, PlaybackPhase::Resolving | PlaybackPhase::Connecting) && !is_playing {
        return None;
    }
    let progress_sec = if position_sec.is_finite() && position_sec >= 0.0 {
        position_sec
    } else {
        0.0
    };
    if is_playing {
        Some(MappedMediaState::Playing { progress_sec })
    } else {
        Some(MappedMediaState::Paused { progress_sec })
    }
}

#[cfg(test)]
pub fn map_playback_to_media_state(
    is_playing: bool,
    position_sec: f64,
    has_track: bool,
) -> MappedMediaState {
    let phase = if is_playing {
        PlaybackPhase::Playing
    } else {
        PlaybackPhase::Paused
    };
    map_snapshot_to_media_state(phase, is_playing, position_sec, has_track)
        .unwrap_or(MappedMediaState::Stopped)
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
    use super::{
        format_media_metadata, map_snapshot_to_media_state, should_accept_dispatch,
        should_send_play_state, MappedMediaState, PlayStateSignature,
    };
    use sanjevibe_core::models::PlaybackStateEvent;
    use sanjevibe_core::SanjeVibeCore;
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig, SeekDirection,
    };
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tauri::{AppHandle, Emitter};

    static NEXT_DISPATCH_SEQ: AtomicU64 = AtomicU64::new(0);

    thread_local! {
        static MAIN_THREAD_CONTROLS: RefCell<Option<MediaControls>> = const { RefCell::new(None) };
        static LAST_DISPATCH_GEN_SEQ: RefCell<Option<(u64, u64)>> = const { RefCell::new(None) };
        static LAST_META_KEY: RefCell<String> = const { RefCell::new(String::new()) };
        static LAST_PLAY_STATE: RefCell<Option<PlayStateSignature>> = const { RefCell::new(None) };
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
                    MediaControlEvent::Play => core_t.set_playing(true).await.ok(),
                    MediaControlEvent::Pause => core_t.set_playing(false).await.ok(),
                    MediaControlEvent::Toggle => Some(core_t.toggle_play_pause().await),
                    MediaControlEvent::Next => core_t.next_track().await.ok(),
                    MediaControlEvent::Previous => core_t.previous_track().await.ok(),
                    MediaControlEvent::Stop => Some(core_t.stop_playback().await),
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
        let dispatch_seq = NEXT_DISPATCH_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        let dispatch_key = (snap.generation, dispatch_seq);
        let snap_clone = snap.clone();
        let _ = app.run_on_main_thread(move || {
            MAIN_THREAD_CONTROLS.with(|slot| {
                let mut guard = slot.borrow_mut();
                let Some(controls) = guard.as_mut() else {
                    return;
                };

                let accepted = LAST_DISPATCH_GEN_SEQ.with(|last| {
                    let mut last = last.borrow_mut();
                    if should_accept_dispatch(*last, dispatch_key) {
                        *last = Some(dispatch_key);
                        true
                    } else {
                        false
                    }
                });
                if !accepted {
                    return;
                }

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
                } else {
                    let should_clear_meta = LAST_META_KEY.with(|k| {
                        if !k.borrow().is_empty() {
                            k.borrow_mut().clear();
                            true
                        } else {
                            false
                        }
                    });
                    if should_clear_meta || force {
                        let _ = controls.set_metadata(MediaMetadata::default());
                    }
                }

                let Some(mapped) = map_snapshot_to_media_state(
                    snap_clone.phase,
                    snap_clone.is_playing,
                    snap_clone.position_sec,
                    snap_clone.track.is_some(),
                ) else {
                    return;
                };

                let state_sig = PlayStateSignature::from_snapshot(&snap_clone);
                let should_send = LAST_PLAY_STATE.with(|s| {
                    let mut last = s.borrow_mut();
                    if should_send_play_state(last.as_ref(), &state_sig, force) {
                        *last = Some(state_sig);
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

    fn test_song(id: &str) -> Song {
        Song {
            id: id.into(),
            title: format!("Track {id}"),
            artist: "Artist".into(),
            thumbnail: None,
            duration: 180,
        }
    }

    #[test]
    fn track_change_while_paused_at_zero_triggers_update() {
        let a = PlaybackStateEvent {
            track: Some(test_song("track-a")),
            generation: 1,
            is_playing: false,
            position_sec: 0.0,
            phase: PlaybackPhase::Paused,
            ..Default::default()
        };
        let b = PlaybackStateEvent {
            track: Some(test_song("track-b")),
            generation: 1,
            is_playing: false,
            position_sec: 0.0,
            phase: PlaybackPhase::Paused,
            ..Default::default()
        };

        let sig_a = PlayStateSignature::from_snapshot(&a);
        let sig_b = PlayStateSignature::from_snapshot(&b);
        assert!(!should_send_play_state(Some(&sig_a), &sig_a, false));
        assert!(should_send_play_state(Some(&sig_a), &sig_b, false));
    }

    #[test]
    fn none_track_produces_stopped() {
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Idle, false, 0.0, false),
            Some(MappedMediaState::Stopped)
        );
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Resolving, false, 0.0, false),
            Some(MappedMediaState::Stopped)
        );
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Playing, true, 12.0, false),
            Some(MappedMediaState::Stopped)
        );
    }

    #[test]
    fn stale_generation_and_sequence_snapshots_are_dropped() {
        assert!(should_accept_dispatch(None, (1, 1)));
        assert!(!should_accept_dispatch(Some((2, 5)), (1, 6)));
        assert!(!should_accept_dispatch(Some((2, 5)), (2, 4)));
        assert!(!should_accept_dispatch(Some((2, 5)), (2, 5)));
        assert!(should_accept_dispatch(Some((2, 5)), (2, 6)));
        assert!(should_accept_dispatch(Some((2, 5)), (3, 1)));
    }

    #[test]
    fn resolving_and_connecting_do_not_report_paused_at_zero() {
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Resolving, false, 0.0, true),
            None
        );
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Connecting, false, 0.0, true),
            None
        );
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Resolving, true, 0.5, true),
            Some(MappedMediaState::Playing { progress_sec: 0.5 })
        );
        assert_eq!(
            map_snapshot_to_media_state(PlaybackPhase::Paused, false, 0.0, true),
            Some(MappedMediaState::Paused { progress_sec: 0.0 })
        );
    }
}
