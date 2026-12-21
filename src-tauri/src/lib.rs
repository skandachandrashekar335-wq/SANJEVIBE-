use sanjevibe_core::models::{
    AudioMode, BrowsePage, BrowseSection, DjDeckControls, EngineerParams, ImportSummary,
    LocalAuthState, LyricLine, MixerConfig, PlaybackStateEvent, PlaylistRecord, RefKind,
    SearchFilter, SearchPage, Song, StudioPreset, TrackRecord,
};
use sanjevibe_core::SanjeVibeCore;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(desktop)]
use tauri::{WebviewUrl, WebviewWindowBuilder};

pub const PLAYBACK_EVENT_NAME: &str = "sanjevibe://playback-state";
pub const AUTH_EVENT_NAME: &str = "sanjevibe://auth-updated";

struct AppState {
    core: Arc<SanjeVibeCore>,
}

fn map_err(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[tauri::command]
async fn search(
    state: State<'_, AppState>,
    query: String,
    filter: SearchFilter,
    custom_params: Option<String>,
) -> Result<SearchPage, String> {
    state
        .core
        .search(&query, filter, custom_params.as_deref())
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn search_suggestions(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<String>, String> {
    state.core.search_suggestions(&query).await.map_err(map_err)
}

#[tauri::command]
async fn home_feed(state: State<'_, AppState>) -> Result<Vec<BrowseSection>, String> {
    state.core.home().await.map_err(map_err)
}

#[tauri::command]
async fn explore_feed(state: State<'_, AppState>) -> Result<Vec<BrowseSection>, String> {
    state.core.explore().await.map_err(map_err)
}

#[tauri::command]
async fn browse_page(
    state: State<'_, AppState>,
    kind: RefKind,
    id: String,
    params: Option<String>,
) -> Result<BrowsePage, String> {
    state
        .core
        .browse_page(kind, &id, params.as_deref())
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn get_auth_state(state: State<'_, AppState>) -> Result<LocalAuthState, String> {
    Ok(state.core.innertube.auth_state().await)
}

#[tauri::command]
async fn set_auth_state(
    state: State<'_, AppState>,
    auth: LocalAuthState,
) -> Result<(), String> {
    state.core.set_auth(auth).await.map_err(map_err)
}

#[tauri::command]
async fn clear_auth_state(state: State<'_, AppState>) -> Result<(), String> {
    state.core.clear_auth().await.map_err(map_err)
}

#[cfg(desktop)]
fn extract_ytmusic_cookie_header(app: &AppHandle) -> Option<String> {
    let win = app.get_webview_window("google-signin")?;
    let url = "https://music.youtube.com".parse().ok()?;
    let cookies = win.cookies_for_url(url).ok()?;
    let has_sapisid = cookies.iter().any(|c| {
        let name = c.name();
        name == "SAPISID" || name == "__Secure-3PAPISID" || name == "__Secure-1PAPISID"
    });
    if !has_sapisid {
        return None;
    }
    let header = cookies
        .iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ");
    if header.is_empty() { None } else { Some(header) }
}

/// Opens a native Google / YouTube Music sign-in window so users never have to paste raw cookies.
/// Automatically captures session cookies once Google completes login, saves them only inside
/// local SQLite, emits `sanjevibe://auth-updated`, and closes the window.
#[tauri::command]
async fn open_google_signin(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    #[cfg(desktop)]
    {
        if let Some(existing) = app.get_webview_window("google-signin") {
            let _ = existing.set_focus();
            return Ok(());
        }
        let login_url: tauri::Url =
            "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F"
                .parse()
                .map_err(map_err)?;

        let win = WebviewWindowBuilder::new(
            &app,
            "google-signin",
            WebviewUrl::External(login_url),
        )
        .title("Sign in with Google — SanjeVibe")
        .inner_size(960.0, 720.0)
        .resizable(true)
        .center()
        .visible(true)
        .build()
        .map_err(map_err)?;
        let _ = win.set_focus();

        let app_poll = app.clone();
        let core_poll = state.core.clone();
        tauri::async_runtime::spawn(async move {
            // Poll up to 5 minutes (250 * 1.2s) for YouTube Music SAPISID session cookie
            for _ in 0..250 {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                if app_poll.get_webview_window("google-signin").is_none() {
                    break;
                }
                if let Some(cookie) = extract_ytmusic_cookie_header(&app_poll) {
                    let auth = LocalAuthState {
                        cookie: Some(cookie),
                        visitor_data: None,
                        data_sync_id: None,
                        account_name: Some("Google Account".to_string()),
                    };
                    if core_poll.set_auth(auth.clone()).await.is_ok() {
                        let _ = app_poll.emit(AUTH_EVENT_NAME, &auth);
                    }
                    if let Some(w) = app_poll.get_webview_window("google-signin") {
                        let _ = w.close();
                    }
                    break;
                }
            }
        });
        Ok(())
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, state);
        Err("Google sign-in window is currently supported on desktop targets only.".into())
    }
}

/// Immediately reads cookies from an open `google-signin` window and persists the local session.
#[tauri::command]
async fn complete_google_signin(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LocalAuthState, String> {
    #[cfg(desktop)]
    {
        let cookie = extract_ytmusic_cookie_header(&app).ok_or_else(|| {
            "No YouTube Music session detected yet. Please complete Google sign-in in the open window first.".to_string()
        })?;
        let auth = LocalAuthState {
            cookie: Some(cookie),
            visitor_data: None,
            data_sync_id: None,
            account_name: Some("Google Account".to_string()),
        };
        state.core.set_auth(auth.clone()).await.map_err(map_err)?;
        let _ = app.emit(AUTH_EVENT_NAME, &auth);
        if let Some(w) = app.get_webview_window("google-signin") {
            let _ = w.close();
        }
        Ok(auth)
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, state);
        Err("Google sign-in window is currently supported on desktop targets only.".into())
    }
}

#[tauri::command]
async fn fetch_lyrics(
    state: State<'_, AppState>,
    song: Song,
) -> Result<Vec<LyricLine>, String> {
    state.core.fetch_lyrics(&song).await.map_err(map_err)
}

#[tauri::command]
async fn search_lyrics_manual(
    state: State<'_, AppState>,
    title: String,
    artist: String,
    duration: u32,
) -> Result<Vec<LyricLine>, String> {
    state
        .core
        .search_lyrics_manual(&title, &artist, duration)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn play_song(
    app: AppHandle,
    state: State<'_, AppState>,
    song: Song,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.play_song(song).await.map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn play_queue(
    app: AppHandle,
    state: State<'_, AppState>,
    songs: Vec<Song>,
    start_index: usize,
) -> Result<PlaybackStateEvent, String> {
    let snap = state
        .core
        .play_queue(songs, start_index)
        .await
        .map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn toggle_play_pause(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.toggle_play_pause().await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn seek_to(
    app: AppHandle,
    state: State<'_, AppState>,
    seconds: f64,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.seek(seconds).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn next_track(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.next_track().await.map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn previous_track(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.previous_track().await.map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn set_volume(
    app: AppHandle,
    state: State<'_, AppState>,
    volume: f32,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_volume(volume).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn get_playback_state(state: State<'_, AppState>) -> Result<PlaybackStateEvent, String> {
    Ok(state.core.snapshot().await)
}

#[tauri::command]
async fn set_audio_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: AudioMode,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_audio_mode(mode).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn set_mixer_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: MixerConfig,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_mixer_config(config).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn get_mixer_config(state: State<'_, AppState>) -> Result<MixerConfig, String> {
    Ok(state.core.audio.mixer_config())
}

#[tauri::command]
async fn list_mixer_presets(state: State<'_, AppState>) -> Result<Vec<MixerConfig>, String> {
    state.core.list_mixer_presets().map_err(map_err)
}

#[tauri::command]
async fn save_mixer_preset(
    state: State<'_, AppState>,
    config: MixerConfig,
) -> Result<(), String> {
    state.core.save_mixer_preset(&config).map_err(map_err)
}

#[tauri::command]
async fn delete_mixer_preset(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.core.delete_mixer_preset(&name).map_err(map_err)
}

#[tauri::command]
async fn list_studio_presets(state: State<'_, AppState>) -> Result<Vec<StudioPreset>, String> {
    state.core.list_studio_presets().map_err(map_err)
}

#[tauri::command]
async fn apply_studio_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.apply_studio_preset(&id).await.map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn save_studio_preset(
    state: State<'_, AppState>,
    preset: StudioPreset,
) -> Result<StudioPreset, String> {
    state.core.save_studio_preset(&preset).map_err(map_err)
}

#[tauri::command]
async fn delete_studio_preset(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.delete_studio_preset(&id).map_err(map_err)
}

#[tauri::command]
async fn revert_to_normal_profile(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.revert_to_normal_profile().await.map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn set_engineer_params(
    app: AppHandle,
    state: State<'_, AppState>,
    params: EngineerParams,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_engineer_params(params).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn get_engineer_params(state: State<'_, AppState>) -> Result<EngineerParams, String> {
    Ok(state.core.get_engineer_params())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn set_dj_deck_controls(
    app: AppHandle,
    state: State<'_, AppState>,
    deck_a_gain: f64,
    deck_b_gain: f64,
    crossfade: f64,
    bass_swap_hz: f64,
    tempo_nudge: f64,
    bass_swap_enabled: Option<bool>,
    manual_active: Option<bool>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state
        .core
        .set_dj_deck_controls(
            deck_a_gain,
            deck_b_gain,
            crossfade,
            bass_swap_hz,
            tempo_nudge,
            bass_swap_enabled,
            manual_active,
        )
        .await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn get_dj_deck_controls(state: State<'_, AppState>) -> Result<DjDeckControls, String> {
    Ok(state.core.get_dj_deck_controls())
}

#[tauri::command]
async fn toggle_like(state: State<'_, AppState>, song: Song) -> Result<bool, String> {
    state.core.toggle_like(&song).map_err(map_err)
}

#[tauri::command]
async fn set_disliked(
    state: State<'_, AppState>,
    song: Song,
    disliked: bool,
) -> Result<(), String> {
    state.core.set_disliked(&song, disliked).map_err(map_err)
}

#[tauri::command]
async fn list_liked(state: State<'_, AppState>) -> Result<Vec<TrackRecord>, String> {
    state.core.list_liked().map_err(map_err)
}

#[tauri::command]
async fn list_tracks(state: State<'_, AppState>) -> Result<Vec<TrackRecord>, String> {
    state.core.list_tracks().map_err(map_err)
}

#[tauri::command]
async fn list_downloads(state: State<'_, AppState>) -> Result<Vec<TrackRecord>, String> {
    state.core.list_downloads().map_err(map_err)
}

#[tauri::command]
async fn download_offline(state: State<'_, AppState>, song: Song) -> Result<String, String> {
    let p = state.core.download_offline(&song).await.map_err(map_err)?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
async fn list_playlists(state: State<'_, AppState>) -> Result<Vec<PlaylistRecord>, String> {
    state.core.list_playlists().map_err(map_err)
}

#[tauri::command]
async fn create_playlist(
    state: State<'_, AppState>,
    name: String,
    songs: Vec<Song>,
) -> Result<PlaylistRecord, String> {
    state.core.create_playlist(&name, &songs).map_err(map_err)
}

#[tauri::command]
async fn add_to_playlist(
    state: State<'_, AppState>,
    playlist_id: i64,
    song: Song,
) -> Result<(), String> {
    state
        .core
        .add_to_playlist(playlist_id, &song)
        .map_err(map_err)
}

#[tauri::command]
async fn delete_playlist(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.core.delete_playlist(id).map_err(map_err)
}

#[tauri::command]
async fn export_backup_json(state: State<'_, AppState>) -> Result<String, String> {
    state.core.export_backup_json().map_err(map_err)
}

#[tauri::command]
async fn import_backup_json(
    state: State<'_, AppState>,
    json: String,
) -> Result<ImportSummary, String> {
    state.core.import_backup_json(&json).map_err(map_err)
}

/// Spawns a frameless fullscreen second window (`external-display`) rendering Vinyl Disc Mode,
/// automatically targeting an attached external monitor when available.
#[tauri::command]
async fn open_external_display(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    {
        if let Some(existing) = app.get_webview_window("external-display") {
            let _ = existing.set_focus();
            return Ok(());
        }

        let primary = app.primary_monitor().map_err(map_err)?;
        let monitors = app.available_monitors().map_err(map_err)?;
        let target_monitor = monitors
            .into_iter()
            .find(|m| match (&primary, m.name()) {
                (Some(p), Some(name)) => p.name() != Some(name),
                (Some(p), None) => p.position() != m.position(),
                _ => false,
            })
            .or(primary);

        let mut builder = WebviewWindowBuilder::new(
            &app,
            "external-display",
            WebviewUrl::App("index.html?mode=vinyl".into()),
        )
        .title("SanjeVibe Vinyl Display")
        .decorations(false)
        .resizable(true)
        .visible(true);

        if let Some(mon) = target_monitor {
            let pos = mon.position();
            let size = mon.size();
            let sf = mon.scale_factor();
            builder = builder
                .position(pos.x as f64 / sf, pos.y as f64 / sf)
                .inner_size(size.width as f64 / sf, size.height as f64 / sf);
        }

        let win = builder.build().map_err(map_err)?;
        let _ = win.set_fullscreen(true);
        let _ = win.set_focus();
        Ok(())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("External monitor window spawning is only supported on desktop targets".into())
    }
}

#[tauri::command]
async fn close_external_display(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    {
        if let Some(win) = app.get_webview_window("external-display") {
            win.close().map_err(map_err)?;
        }
        Ok(())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Ok(())
    }
}

#[tauri::command]
async fn get_monitor_count(app: AppHandle) -> Result<usize, String> {
    #[cfg(desktop)]
    {
        let monitors = app.available_monitors().map_err(map_err)?;
        Ok(monitors.len())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Ok(1)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("sanjevibe=info,sanjevibe_core=info")
        .try_init();

    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("sanjevibe"));
            let core = Arc::new(SanjeVibeCore::new(&data_dir)?);

            let restore_core = core.clone();
            tauri::async_runtime::spawn(async move {
                let _ = restore_core.restore_auth().await;
            });

            // 60 Hz internal engine step + ~30 Hz playback/RMS/beat-pulse event broadcaster
            let tick_core = core.clone();
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_millis(16));
                let mut tick_count: u64 = 0;
                loop {
                    interval.tick().await;
                    tick_count = tick_count.wrapping_add(1);
                    if let Some(snap) = tick_core.tick_60hz().await {
                        if (snap.is_playing || snap.is_mixing) && tick_count.is_multiple_of(2) {
                            let _ = app_handle.emit(PLAYBACK_EVENT_NAME, &snap);
                        }
                    }
                }
            });

            app.manage(AppState { core });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            search,
            search_suggestions,
            home_feed,
            explore_feed,
            browse_page,
            get_auth_state,
            set_auth_state,
            clear_auth_state,
            open_google_signin,
            complete_google_signin,
            fetch_lyrics,
            search_lyrics_manual,
            play_song,
            play_queue,
            toggle_play_pause,
            seek_to,
            next_track,
            previous_track,
            set_volume,
            get_playback_state,
            set_audio_mode,
            set_mixer_config,
            get_mixer_config,
            list_mixer_presets,
            save_mixer_preset,
            delete_mixer_preset,
            list_studio_presets,
            apply_studio_preset,
            save_studio_preset,
            delete_studio_preset,
            revert_to_normal_profile,
            set_engineer_params,
            get_engineer_params,
            set_dj_deck_controls,
            get_dj_deck_controls,
            toggle_like,
            set_disliked,
            list_liked,
            list_tracks,
            list_downloads,
            download_offline,
            list_playlists,
            create_playlist,
            add_to_playlist,
            delete_playlist,
            export_backup_json,
            import_backup_json,
            open_external_display,
            close_external_display,
            get_monitor_count,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SanjeVibe application");
}
