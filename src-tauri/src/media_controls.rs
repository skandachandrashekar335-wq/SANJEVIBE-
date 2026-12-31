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
    pub is_loading: bool,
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
            is_loading: is_loading_snapshot(snap),
            sec_bucket,
        }
    }
}

/// Returns `true` when the snapshot represents an active loading/handoff/buffering state
/// where Android `SanjeVibeMediaService` should keep its foreground service and wake lock
/// alive rather than transitioning to paused/stopped.
pub fn is_loading_snapshot(snap: &PlaybackStateEvent) -> bool {
    snap.is_loading
        || matches!(
            snap.phase,
            PlaybackPhase::Resolving
                | PlaybackPhase::Connecting
                | PlaybackPhase::Buffering
                | PlaybackPhase::Recovering
        )
}

/// Normalized native media action dispatched from Android `MediaSession`, notification
/// controls, `AudioFocus`, or `ACTION_AUDIO_BECOMING_NOISY` directly into Rust.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NativeMediaAction {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    Seek { position_sec: f64 },
    Duck { factor: f32 },
    Unduck,
}

#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
pub fn parse_native_media_action(action: &str, value: f64) -> Option<NativeMediaAction> {
    match action {
        "play" => Some(NativeMediaAction::Play),
        "pause" => Some(NativeMediaAction::Pause),
        "toggle" => Some(NativeMediaAction::Toggle),
        "next" => Some(NativeMediaAction::Next),
        "previous" => Some(NativeMediaAction::Previous),
        "stop" => Some(NativeMediaAction::Stop),
        "seek" => {
            if value.is_finite() && value >= 0.0 {
                Some(NativeMediaAction::Seek {
                    position_sec: value,
                })
            } else {
                None
            }
        }
        "duck" => {
            let factor = if value.is_finite() {
                (value as f32).clamp(0.05, 1.0)
            } else {
                0.25
            };
            Some(NativeMediaAction::Duck { factor })
        }
        "unduck" => Some(NativeMediaAction::Unduck),
        _ => None,
    }
}

/// Resolves a bounded, HTTPS-only artwork URL for Android `MediaSession` / notification.
pub fn resolve_android_artwork_url(snap: &PlaybackStateEvent) -> String {
    if let Some(url) = snap.artwork_url.as_deref() {
        if url.starts_with("https://") {
            return url.chars().take(2048).collect();
        }
    }
    if let Some(ref track) = snap.track {
        if let Some(url) = track.thumbnail.as_deref() {
            if url.starts_with("https://") {
                return url.chars().take(2048).collect();
            }
        }
        let id = track.id.trim();
        if !id.is_empty()
            && id.len() <= 32
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
        }
    }
    String::new()
}

/// Computes the Android native snapshot payload `(track_id, title, artist, artwork_url,
/// is_playing, is_loading, has_track, position_ms, duration_ms, generation)`.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
pub struct AndroidMediaPayload {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub artwork_url: String,
    pub is_playing: bool,
    pub is_loading: bool,
    pub has_track: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub generation: i64,
}

#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
pub fn build_android_media_payload(snap: &PlaybackStateEvent) -> AndroidMediaPayload {
    let has_track = snap.track.is_some();
    let is_loading = has_track && is_loading_snapshot(snap);
    let is_playing = has_track && !is_loading && snap.is_playing;
    let (track_id, title, artist, track_dur_sec) = match snap.track.as_ref() {
        Some(track) => {
            let (t, a) = format_media_metadata(track);
            (
                track.id.chars().take(64).collect(),
                t.chars().take(256).collect(),
                a.chars().take(256).collect(),
                track.duration as f64,
            )
        }
        None => (String::new(), String::new(), String::new(), 0.0),
    };
    let artwork_url = if has_track {
        resolve_android_artwork_url(snap)
    } else {
        String::new()
    };
    let position_ms = if snap.position_sec.is_finite() && snap.position_sec >= 0.0 {
        (snap.position_sec * 1000.0).round() as i64
    } else {
        0
    };
    let raw_dur_sec = if snap.duration_sec.is_finite() && snap.duration_sec > 0.0 {
        snap.duration_sec
    } else {
        track_dur_sec
    };
    let duration_ms = (raw_dur_sec * 1000.0).round() as i64;
    let generation = i64::try_from(snap.generation).unwrap_or(i64::MAX);
    AndroidMediaPayload {
        track_id,
        title,
        artist,
        artwork_url,
        is_playing,
        is_loading,
        has_track,
        position_ms,
        duration_ms,
        generation,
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

#[cfg(target_os = "android")]
mod android {
    use super::{
        build_android_media_payload, parse_native_media_action, should_accept_dispatch,
        should_send_play_state, NativeMediaAction, PlayStateSignature,
    };
    use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
    use jni::sys::{jboolean, jdouble, JNI_FALSE, JNI_TRUE};
    use jni::{JNIEnv, JavaVM};
    use sanjevibe_core::models::PlaybackStateEvent;
    use sanjevibe_core::SanjeVibeCore;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use tauri::{AppHandle, Emitter};

    const BRIDGE_CLASS_NAME: &str = "com.sanjevibe.app.SanjeVibeMediaBridge";
    const APPLY_FROM_NATIVE_SIG: &str =
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZZZJJJJZ)V";

    static ANDROID_APP: OnceLock<AppHandle> = OnceLock::new();
    static ANDROID_CORE: OnceLock<Arc<SanjeVibeCore>> = OnceLock::new();
    static ANDROID_EVENT_NAME: OnceLock<&'static str> = OnceLock::new();
    static BRIDGE_CLASS: OnceLock<GlobalRef> = OnceLock::new();
    static NEXT_DISPATCH_SEQ: AtomicU64 = AtomicU64::new(0);
    static LAST_DISPATCH_GEN_SEQ: Mutex<Option<(u64, u64)>> = Mutex::new(None);
    static LAST_PLAY_STATE: Mutex<Option<PlayStateSignature>> = Mutex::new(None);
    static PRE_DUCK_VOLUME: Mutex<Option<f32>> = Mutex::new(None);

    fn clear_exception(env: &mut JNIEnv<'_>) {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }

    fn get_java_vm() -> Option<JavaVM> {
        let ctx = ndk_context::android_context();
        let vm_ptr = ctx.vm();
        if vm_ptr.is_null() {
            return None;
        }
        unsafe { JavaVM::from_raw(vm_ptr.cast()) }.ok()
    }

    fn ensure_bridge_class(env: &mut JNIEnv<'_>) -> Option<&'static GlobalRef> {
        if let Some(cls) = BRIDGE_CLASS.get() {
            return Some(cls);
        }
        let ctx = ndk_context::android_context();
        let context_ptr = ctx.context();
        if context_ptr.is_null() {
            return None;
        }
        let loaded = env.with_local_frame(16, |env| -> jni::errors::Result<GlobalRef> {
            // Borrowed global Context pointer managed by ndk_context (never delete).
            let context_obj = unsafe { JObject::from_raw(context_ptr.cast()) };
            let loader = env
                .call_method(
                    &context_obj,
                    "getClassLoader",
                    "()Ljava/lang/ClassLoader;",
                    &[],
                )?
                .l()?;
            let name = env.new_string(BRIDGE_CLASS_NAME)?;
            let cls_obj = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&name)],
                )?
                .l()?;
            env.new_global_ref(cls_obj)
        });
        match loaded {
            Ok(global) => {
                let _ = BRIDGE_CLASS.set(global);
                BRIDGE_CLASS.get()
            }
            Err(err) => {
                clear_exception(env);
                tracing::warn!("Failed to resolve {BRIDGE_CLASS_NAME} via app ClassLoader: {err}");
                None
            }
        }
    }

    pub fn init_on_main_thread(
        app: AppHandle,
        core: Arc<SanjeVibeCore>,
        playback_event_name: &'static str,
    ) {
        let _ = ANDROID_APP.set(app);
        let _ = ANDROID_CORE.set(core);
        let _ = ANDROID_EVENT_NAME.set(playback_event_name);
        if let Some(vm) = get_java_vm() {
            if let Ok(mut env) = vm.attach_current_thread_as_daemon() {
                let _ = ensure_bridge_class(&mut env);
            }
        }
        tracing::info!("Initialized native Android MediaSession JNI bridge");
    }

    pub fn sync_snapshot(_app: &AppHandle, snap: &PlaybackStateEvent, force: bool) {
        let state_sig = PlayStateSignature::from_snapshot(snap);
        let should_send = {
            let mut last = LAST_PLAY_STATE.lock().unwrap_or_else(|e| e.into_inner());
            if should_send_play_state(last.as_ref(), &state_sig, force) {
                *last = Some(state_sig);
                true
            } else {
                false
            }
        };
        if !should_send {
            return;
        }

        let dispatch_seq = NEXT_DISPATCH_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        let dispatch_key = (snap.generation, dispatch_seq);
        let accepted = {
            let mut last = LAST_DISPATCH_GEN_SEQ
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if should_accept_dispatch(*last, dispatch_key) {
                *last = Some(dispatch_key);
                true
            } else {
                false
            }
        };
        if !accepted {
            return;
        }

        let Some(vm) = get_java_vm() else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread_as_daemon() else {
            return;
        };
        let Some(bridge_cls_ref) = ensure_bridge_class(&mut env) else {
            return;
        };
        let payload = build_android_media_payload(snap);
        let seq_java = i64::try_from(dispatch_seq).unwrap_or(i64::MAX);

        let res = env.with_local_frame(24, |env| -> jni::errors::Result<()> {
            let track_id = env.new_string(&payload.track_id)?;
            let title = env.new_string(&payload.title)?;
            let artist = env.new_string(&payload.artist)?;
            let artwork_url = env.new_string(&payload.artwork_url)?;
            env.call_static_method(
                bridge_cls_ref,
                "applyFromNative",
                APPLY_FROM_NATIVE_SIG,
                &[
                    JValue::Object(&track_id),
                    JValue::Object(&title),
                    JValue::Object(&artist),
                    JValue::Object(&artwork_url),
                    JValue::Bool(if payload.is_playing {
                        JNI_TRUE
                    } else {
                        JNI_FALSE
                    }),
                    JValue::Bool(if payload.is_loading {
                        JNI_TRUE
                    } else {
                        JNI_FALSE
                    }),
                    JValue::Bool(if payload.has_track {
                        JNI_TRUE
                    } else {
                        JNI_FALSE
                    }),
                    JValue::Long(payload.position_ms),
                    JValue::Long(payload.duration_ms),
                    JValue::Long(payload.generation),
                    JValue::Long(seq_java),
                    JValue::Bool(JNI_FALSE),
                ],
            )?;
            Ok(())
        });
        if let Err(err) = res {
            clear_exception(&mut env);
            tracing::warn!("SanjeVibeMediaBridge.applyFromNative failed: {err}");
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_sanjevibe_app_SanjeVibeMediaBridge_nativeDispatchAction<
        'local,
    >(
        mut env: JNIEnv<'local>,
        class: JClass<'local>,
        action: JString<'local>,
        value: jdouble,
    ) -> jboolean {
        if BRIDGE_CLASS.get().is_none() {
            if let Ok(global) = env.new_global_ref(&class) {
                let _ = BRIDGE_CLASS.set(global);
            } else {
                clear_exception(&mut env);
            }
        }
        let action_str: String = match env.get_string(&action) {
            Ok(s) => s.into(),
            Err(_) => {
                clear_exception(&mut env);
                return JNI_FALSE;
            }
        };
        let Some(parsed) = parse_native_media_action(&action_str, value) else {
            return JNI_FALSE;
        };
        let (Some(app), Some(core), Some(event_name)) = (
            ANDROID_APP.get().cloned(),
            ANDROID_CORE.get().cloned(),
            ANDROID_EVENT_NAME.get().copied(),
        ) else {
            return JNI_FALSE;
        };

        tauri::async_runtime::spawn(async move {
            let (snap, sync_media) = match parsed {
                NativeMediaAction::Play => {
                    *PRE_DUCK_VOLUME.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    (core.set_playing(true).await.ok(), true)
                }
                NativeMediaAction::Pause => (core.set_playing(false).await.ok(), true),
                NativeMediaAction::Toggle => (Some(core.toggle_play_pause().await), true),
                NativeMediaAction::Next => (core.next_track().await.ok(), true),
                NativeMediaAction::Previous => (core.previous_track().await.ok(), true),
                NativeMediaAction::Stop => {
                    *PRE_DUCK_VOLUME.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    (Some(core.stop_playback().await), true)
                }
                NativeMediaAction::Seek { position_sec } => {
                    (Some(core.seek(position_sec).await), true)
                }
                NativeMediaAction::Duck { factor } => {
                    let target = {
                        let mut saved = PRE_DUCK_VOLUME.lock().unwrap_or_else(|e| e.into_inner());
                        let base = *saved.get_or_insert_with(|| core.audio.volume());
                        (base * factor).max(0.05)
                    };
                    (Some(core.set_volume(target).await), false)
                }
                NativeMediaAction::Unduck => {
                    let restore = PRE_DUCK_VOLUME
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take();
                    match restore {
                        Some(vol) => (Some(core.set_volume(vol).await), false),
                        None => (None, false),
                    }
                }
            };
            core.tick_notify().notify_one();
            if let Some(s) = snap {
                if sync_media {
                    sync_snapshot(&app, &s, true);
                }
                let _ = app.emit(event_name, &s);
            }
        });

        JNI_TRUE
    }
}

#[cfg(target_os = "android")]
pub fn init_on_main_thread(
    app: tauri::AppHandle,
    core: std::sync::Arc<sanjevibe_core::SanjeVibeCore>,
    playback_event_name: &'static str,
) {
    android::init_on_main_thread(app, core, playback_event_name);
}

#[cfg(target_os = "android")]
pub fn sync_snapshot(app: &tauri::AppHandle, snap: &PlaybackStateEvent, force: bool) {
    android::sync_snapshot(app, snap, force);
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android"
)))]
pub fn init_on_main_thread(
    _app: tauri::AppHandle,
    _core: std::sync::Arc<sanjevibe_core::SanjeVibeCore>,
    _playback_event_name: &'static str,
) {
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android"
)))]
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

    #[test]
    fn parses_all_native_media_actions_and_guards_values() {
        assert_eq!(
            parse_native_media_action("play", 0.0),
            Some(NativeMediaAction::Play)
        );
        assert_eq!(
            parse_native_media_action("pause", 0.0),
            Some(NativeMediaAction::Pause)
        );
        assert_eq!(
            parse_native_media_action("toggle", 0.0),
            Some(NativeMediaAction::Toggle)
        );
        assert_eq!(
            parse_native_media_action("next", 0.0),
            Some(NativeMediaAction::Next)
        );
        assert_eq!(
            parse_native_media_action("previous", 0.0),
            Some(NativeMediaAction::Previous)
        );
        assert_eq!(
            parse_native_media_action("stop", 0.0),
            Some(NativeMediaAction::Stop)
        );
        assert_eq!(
            parse_native_media_action("seek", 42.25),
            Some(NativeMediaAction::Seek {
                position_sec: 42.25
            })
        );
        assert_eq!(parse_native_media_action("seek", -1.0), None);
        assert_eq!(parse_native_media_action("seek", f64::NAN), None);
        assert_eq!(parse_native_media_action("seek", f64::INFINITY), None);
        assert_eq!(
            parse_native_media_action("duck", 0.25),
            Some(NativeMediaAction::Duck { factor: 0.25 })
        );
        assert_eq!(
            parse_native_media_action("duck", 0.0),
            Some(NativeMediaAction::Duck { factor: 0.05 })
        );
        assert_eq!(
            parse_native_media_action("duck", 5.0),
            Some(NativeMediaAction::Duck { factor: 1.0 })
        );
        assert_eq!(
            parse_native_media_action("duck", f64::NAN),
            Some(NativeMediaAction::Duck { factor: 0.25 })
        );
        assert_eq!(
            parse_native_media_action("unduck", 0.0),
            Some(NativeMediaAction::Unduck)
        );
        assert_eq!(parse_native_media_action("unknown", 0.0), None);
    }

    #[test]
    fn android_payload_preserves_handoff_loading_and_dedups_loading_change() {
        let playing = PlaybackStateEvent {
            track: Some(test_song("abc123XYZ_-")),
            generation: 7,
            is_playing: true,
            is_loading: false,
            position_sec: 120.4,
            duration_sec: 210.0,
            phase: PlaybackPhase::Playing,
            ..Default::default()
        };
        let handoff = PlaybackStateEvent {
            track: Some(test_song("next_9876")),
            generation: 8,
            is_playing: true,
            is_loading: true,
            position_sec: 0.0,
            duration_sec: 0.0,
            phase: PlaybackPhase::Resolving,
            ..Default::default()
        };
        let sig_playing = PlayStateSignature::from_snapshot(&playing);
        let sig_handoff = PlayStateSignature::from_snapshot(&handoff);
        assert!(should_send_play_state(
            Some(&sig_playing),
            &sig_handoff,
            false
        ));

        let same_gen_loading = PlaybackStateEvent {
            is_loading: true,
            phase: PlaybackPhase::Buffering,
            ..playing.clone()
        };
        let sig_same_gen_loading = PlayStateSignature::from_snapshot(&same_gen_loading);
        assert!(should_send_play_state(
            Some(&sig_playing),
            &sig_same_gen_loading,
            false
        ));

        let p_handoff = build_android_media_payload(&handoff);
        assert_eq!(p_handoff.track_id, "next_9876");
        assert_eq!(p_handoff.title, "Track next_9876");
        assert_eq!(p_handoff.artist, "Artist");
        assert_eq!(p_handoff.position_ms, 0);
        assert!(p_handoff.has_track);
        assert!(p_handoff.is_loading);
        assert!(!p_handoff.is_playing);
        assert_eq!(p_handoff.generation, 8);
        assert_eq!(p_handoff.duration_ms, 180_000);
        assert_eq!(
            p_handoff.artwork_url,
            "https://i.ytimg.com/vi/next_9876/hqdefault.jpg"
        );

        let unsafe_id = PlaybackStateEvent {
            track: Some(Song {
                id: "../evil?x=1".into(),
                title: "Bad".into(),
                artist: "Artist".into(),
                thumbnail: Some("http://insecure.example/a.jpg".into()),
                duration: 100,
            }),
            ..Default::default()
        };
        assert_eq!(resolve_android_artwork_url(&unsafe_id), "");

        let empty = PlaybackStateEvent::default();
        let p_empty = build_android_media_payload(&empty);
        assert!(!p_empty.has_track);
        assert!(!p_empty.is_playing);
        assert!(!p_empty.is_loading);
        assert_eq!(p_empty.artwork_url, "");
    }
}
