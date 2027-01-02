// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

#[cfg(desktop)]
mod desktop_oauth;
mod media_controls;

use sanjevibe_core::models::{
    AudioMode, AuthDiagnostics, AuthViewState, BrowsePage, BrowseSection, DjDeckControls,
    DownloadProgressEvent, DownloadRecord, EngineerParams, ExploreSyncPayload, FeaturedSelection,
    HomeSyncPayload, ImportSummary, LocalAuthState, LyricLine, MixerConfig, PlaybackStateEvent,
    PlaylistRecord, RefKind, RepeatMode, SearchFilter, SearchPage, Song, StudioPreset, SyncState,
    TasteProfile, TrackRecord,
};
use sanjevibe_core::SanjeVibeCore;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(desktop)]
use tauri::{WebviewUrl, WebviewWindowBuilder};

pub const PLAYBACK_EVENT_NAME: &str = "sanjevibe://playback-state";
pub const PLAYBACK_TELEMETRY_EVENT_NAME: &str = "sanjevibe://playback-telemetry";
pub const AUTH_EVENT_NAME: &str = "sanjevibe://auth-updated";
pub const HOME_EVENT_NAME: &str = "sanjevibe://home-updated";
pub const TASTE_EVENT_NAME: &str = "sanjevibe://taste-updated";
pub const DOWNLOAD_PROGRESS_EVENT_NAME: &str = "sanjevibe://download-progress";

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
    if query.chars().count() > 512 {
        return Err("Search query exceeds 512-character limit.".into());
    }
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
    if query.chars().count() > 256 {
        return Ok(Vec::new());
    }
    state.core.search_suggestions(&query).await.map_err(map_err)
}

#[tauri::command]
async fn home_feed(state: State<'_, AppState>) -> Result<Vec<BrowseSection>, String> {
    Ok(state.core.get_home_sections_cached().await)
}

#[tauri::command]
async fn explore_feed(state: State<'_, AppState>) -> Result<Vec<BrowseSection>, String> {
    state.core.explore().await.map_err(map_err)
}

#[tauri::command]
async fn explore_personalized(state: State<'_, AppState>) -> Result<ExploreSyncPayload, String> {
    state.core.explore_personalized().await.map_err(map_err)
}

#[tauri::command]
async fn set_autoplay_similar_songs(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_autoplay_similar_songs(enabled).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn get_autoplay_similar_songs(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.core.get_autoplay_similar_songs())
}

#[tauri::command]
async fn get_taste_preferences(
    state: State<'_, AppState>,
) -> Result<sanjevibe_core::taste::TastePreferences, String> {
    Ok(state.core.get_taste_preferences())
}

#[tauri::command]
async fn set_taste_preferences(
    state: State<'_, AppState>,
    prefs: sanjevibe_core::taste::TastePreferences,
) -> Result<(), String> {
    state.core.set_taste_preferences(&prefs).map_err(map_err)
}

#[tauri::command]
async fn reset_taste_preferences(
    state: State<'_, AppState>,
) -> Result<sanjevibe_core::taste::TastePreferences, String> {
    state.core.reset_taste_preferences().map_err(map_err)
}

#[tauri::command]
async fn import_takeout_history(
    state: State<'_, AppState>,
    raw_json: String,
) -> Result<usize, String> {
    if raw_json.len() > 25 * 1024 * 1024 {
        return Err("Takeout history JSON exceeds 25 MiB safety limit.".into());
    }
    state
        .core
        .import_takeout_history(&raw_json)
        .map_err(map_err)
}

#[tauri::command]
async fn set_repeat_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: RepeatMode,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_repeat_mode(mode).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn toggle_shuffle(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.toggle_shuffle().await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn set_brand_account_page_id(
    state: State<'_, AppState>,
    page_id: Option<String>,
) -> Result<AuthDiagnostics, String> {
    let mut auth = state.core.innertube.auth_state().await;
    auth.page_id = sanjevibe_core::settings_schema::normalize_brand_page_id(page_id.as_deref());
    state.core.set_auth(auth).await.map_err(map_err)?;
    Ok(state.core.get_auth_diagnostics().await)
}

#[tauri::command]
async fn import_ytmusic_session(
    app: AppHandle,
    state: State<'_, AppState>,
    raw_input: String,
    account_label: Option<String>,
    auth_user: Option<String>,
) -> Result<HomeSyncPayload, String> {
    if raw_input.len() > 256 * 1024 {
        return Err("Session input exceeds 256 KiB safety limit.".into());
    }
    let payload = state
        .core
        .import_ytmusic_session_with_user(&raw_input, account_label, auth_user)
        .await
        .map_err(map_err)?;
    let auth_view = AuthViewState::from(&state.core.innertube.auth_state().await);
    let _ = app.emit_to("main", AUTH_EVENT_NAME, &auth_view);
    let _ = app.emit_to("main", HOME_EVENT_NAME, &payload);
    Ok(payload)
}

#[tauri::command]
async fn play_next(
    app: AppHandle,
    state: State<'_, AppState>,
    song: Song,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.play_next(song).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn add_to_queue(
    app: AppHandle,
    state: State<'_, AppState>,
    song: Song,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.add_to_queue(song).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn clear_manual_queue(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.clear_manual_queue().await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn remove_manual_queue_at(
    app: AppHandle,
    state: State<'_, AppState>,
    index: usize,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.remove_manual_queue_at(index).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn move_manual_queue(
    app: AppHandle,
    state: State<'_, AppState>,
    from: usize,
    to: usize,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.move_manual_queue(from, to).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn remove_up_next_at(
    app: AppHandle,
    state: State<'_, AppState>,
    context_index: usize,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.remove_up_next_at(context_index).await;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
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
async fn get_auth_state(state: State<'_, AppState>) -> Result<AuthViewState, String> {
    Ok(AuthViewState::from(
        &state.core.innertube.auth_state().await,
    ))
}

#[tauri::command]
async fn clear_auth_state(state: State<'_, AppState>) -> Result<u64, String> {
    state.core.clear_auth().await.map_err(map_err)?;
    Ok(state.core.current_home_epoch().await)
}

/// Extracts cookies across `music.youtube.com`, `www.google.com`, and `google.com` so secure /
/// HttpOnly auth cookies (`SAPISID`, `__Secure-3PAPISID`, `__Secure-1PAPISID`, `SID`, `HSID`,
/// `SSID`, `APISID`, `LOGIN_INFO`) are never dropped. Never logs cookie values.
#[cfg(desktop)]
fn extract_ytmusic_cookie_header(app: &AppHandle) -> Option<String> {
    let win = app.get_webview_window("google-signin")?;
    let mut merged: HashMap<String, String> = HashMap::new();
    // Read Google/YouTube origins first, then music.youtube.com last so YT Music values win on conflicts
    for raw_url in [
        "https://google.com",
        "https://www.google.com",
        "https://accounts.google.com",
        "https://youtube.com",
        "https://www.youtube.com",
        "https://music.youtube.com",
    ] {
        if let Ok(url) = raw_url.parse() {
            if let Ok(cookies) = win.cookies_for_url(url) {
                for c in cookies {
                    let name = c.name().trim();
                    let val = c.value().trim();
                    if !name.is_empty() && !val.is_empty() {
                        merged.insert(name.to_string(), val.to_string());
                    }
                }
            }
        }
    }
    let has_sapisid = merged.contains_key("SAPISID")
        || merged.contains_key("__Secure-3PAPISID")
        || merged.contains_key("__Secure-1PAPISID");
    let has_session_id = merged.contains_key("SID")
        || merged.contains_key("__Secure-1PSID")
        || merged.contains_key("__Secure-3PSID");
    if !has_sapisid || !has_session_id {
        return None;
    }
    let mut pairs: Vec<String> = merged
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    pairs.sort();
    let header = pairs.join("; ");
    if header.is_empty() {
        None
    } else {
        Some(header)
    }
}

/// Validates that navigation inside the zero-capability `google-signin` WebView stays on
/// HTTPS Google/YouTube origins (supporting regional `google.<tld>` and `google.co.<cc>`).
#[cfg(any(desktop, test))]
pub(crate) fn is_allowed_signin_url(url: &tauri::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
        return false;
    };
    let is_suffix = |suffix: &str| host == suffix || host.ends_with(&format!(".{suffix}"));
    if is_suffix("youtube.com")
        || is_suffix("youtube-nocookie.com")
        || is_suffix("gstatic.com")
        || is_suffix("googleapis.com")
        || is_suffix("googleusercontent.com")
        || is_suffix("ggpht.com")
    {
        return true;
    }
    // Match google.com, *.google.com, and regional *.google.<cc> / *.google.co.<cc> / *.google.com.<cc>
    let parts: Vec<&str> = host.split('.').collect();
    if let Some(pos) = parts.iter().rposition(|p| *p == "google") {
        let tail = &parts[pos + 1..];
        let valid_tail = match tail {
            ["com"] => true,
            [cc] if cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_lowercase()) => true,
            ["co" | "com", cc] if cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_lowercase()) => {
                true
            }
            _ => false,
        };
        return valid_tail;
    }
    false
}

/// Opens a native Google / YouTube Music sign-in window so users never have to paste raw cookies.
/// Automatically captures session cookies once Google completes login, saves them only inside
/// OS Keychain / app-private `0600` storage, emits sanitized `AuthViewState` to `main`, and closes.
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
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15")
        .inner_size(960.0, 720.0)
        .resizable(true)
        .center()
        .visible(true)
        .on_navigation(is_allowed_signin_url)
        .build()
        .map_err(map_err)?;
        let _ = win.set_focus();

        let app_poll = app.clone();
        let core_poll = state.core.clone();
        tauri::async_runtime::spawn(async move {
            // Poll up to 5 minutes (250 * 1.2s) until WebView lands on music.youtube.com with SAPISID
            for _ in 0..250 {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                let Some(w) = app_poll.get_webview_window("google-signin") else {
                    break;
                };
                let landed = w.url().ok().is_some_and(|u| {
                    u.scheme() == "https" && u.host_str() == Some("music.youtube.com")
                });
                if !landed {
                    continue;
                }
                if let Some(cookie) = extract_ytmusic_cookie_header(&app_poll) {
                    if let Ok(payload) = core_poll
                        .import_ytmusic_session(&cookie, Some("Google Account".to_string()))
                        .await
                    {
                        if payload.diagnostics.session_valid {
                            let auth_view =
                                AuthViewState::from(&core_poll.innertube.auth_state().await);
                            let _ = app_poll.emit_to("main", AUTH_EVENT_NAME, &auth_view);
                            let _ = app_poll.emit_to("main", HOME_EVENT_NAME, &payload);
                            if let Some(w_close) = app_poll.get_webview_window("google-signin") {
                                let _ = w_close.close();
                            }
                            break;
                        }
                    }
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
) -> Result<AuthViewState, String> {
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
            auth_user: Some("0".to_string()),
            page_id: None,
        };
        let auth_view = AuthViewState::from(&auth);
        state.core.set_auth(auth).await.map_err(map_err)?;
        let _ = app.emit_to("main", AUTH_EVENT_NAME, &auth_view);
        let sync_core = state.core.clone();
        let sync_app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(payload) = sync_core.sync_home_taste().await {
                let _ = sync_app.emit_to("main", HOME_EVENT_NAME, &payload);
            }
        });
        if let Some(w) = app.get_webview_window("google-signin") {
            let _ = w.close();
        }
        Ok(auth_view)
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, state);
        Err("Google sign-in window is currently supported on desktop targets only.".into())
    }
}

#[tauri::command]
async fn desktop_google_sign_in() -> Result<String, String> {
    #[cfg(desktop)]
    {
        desktop_oauth::run_desktop_google_oauth().await
    }
    #[cfg(not(desktop))]
    {
        Err("Desktop loopback OAuth is only available on macOS, Windows, and Linux.".into())
    }
}

#[tauri::command]
async fn fetch_lyrics(state: State<'_, AppState>, song: Song) -> Result<Vec<LyricLine>, String> {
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
    media_controls::sync_snapshot(&app, &snap, true);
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
    media_controls::sync_snapshot(&app, &snap, true);
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn toggle_play_pause(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.toggle_play_pause().await;
    state.core.tick_notify().notify_one();
    media_controls::sync_snapshot(&app, &snap, true);
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn set_playing(
    app: AppHandle,
    state: State<'_, AppState>,
    playing: bool,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.set_playing(playing).await.map_err(map_err)?;
    state.core.tick_notify().notify_one();
    media_controls::sync_snapshot(&app, &snap, true);
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn stop_playback(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.stop_playback().await;
    state.core.tick_notify().notify_one();
    media_controls::sync_snapshot(&app, &snap, true);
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
    state.core.tick_notify().notify_one();
    media_controls::sync_snapshot(&app, &snap, true);
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn next_track(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.next_track().await.map_err(map_err)?;
    media_controls::sync_snapshot(&app, &snap, true);
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn previous_track(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.previous_track().await.map_err(map_err)?;
    media_controls::sync_snapshot(&app, &snap, true);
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
async fn get_perf_snapshot(
    state: State<'_, AppState>,
) -> Result<sanjevibe_core::perf::PerfSnapshot, String> {
    Ok(state.core.perf_snapshot())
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
    let clean = sanjevibe_core::settings_schema::sanitize_mixer_config(&config);
    let snap = state.core.set_mixer_config(clean).await;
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
async fn save_mixer_preset(state: State<'_, AppState>, config: MixerConfig) -> Result<(), String> {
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
    let snap = state
        .core
        .revert_to_normal_profile()
        .await
        .map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
}

#[tauri::command]
async fn set_engineer_params(
    app: AppHandle,
    state: State<'_, AppState>,
    params: EngineerParams,
) -> Result<PlaybackStateEvent, String> {
    let clean = sanjevibe_core::settings_schema::sanitize_engineer_params(&params);
    let snap = state.core.set_engineer_params(clean).await;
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
    let clean = sanjevibe_core::settings_schema::sanitize_dj_controls(&DjDeckControls {
        manual_active: manual_active.unwrap_or(false),
        deck_a_gain,
        deck_b_gain,
        crossfade,
        bass_swap_hz,
        bass_swap_enabled: bass_swap_enabled.unwrap_or(true),
        tempo_nudge,
    });
    let snap = state
        .core
        .set_dj_deck_controls(
            clean.deck_a_gain,
            clean.deck_b_gain,
            clean.crossfade,
            clean.bass_swap_hz,
            clean.tempo_nudge,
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
async fn reset_all_settings(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PlaybackStateEvent, String> {
    let snap = state.core.reset_all_settings().await.map_err(map_err)?;
    let _ = app.emit(PLAYBACK_EVENT_NAME, &snap);
    Ok(snap)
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
async fn list_offline_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadRecord>, String> {
    state.core.list_download_records().map_err(map_err)
}

#[tauri::command]
async fn get_download_status(
    state: State<'_, AppState>,
    video_id: String,
) -> Result<Option<DownloadRecord>, String> {
    state.core.get_download_status(&video_id).map_err(map_err)
}

#[tauri::command]
async fn remove_download(state: State<'_, AppState>, video_id: String) -> Result<(), String> {
    state.core.remove_download(&video_id).map_err(map_err)
}

#[tauri::command]
async fn download_track(
    app: AppHandle,
    state: State<'_, AppState>,
    song: Song,
) -> Result<DownloadRecord, String> {
    let app_cb = app.clone();
    let on_event: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = app_cb.emit(DOWNLOAD_PROGRESS_EVENT_NAME, &ev);
    });
    state
        .core
        .download_track_with_progress(&song, Some(on_event))
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn download_collection(
    app: AppHandle,
    state: State<'_, AppState>,
    songs: Vec<Song>,
) -> Result<Vec<DownloadRecord>, String> {
    let mut completed = Vec::new();
    for s in &songs {
        let _ = app.emit(
            DOWNLOAD_PROGRESS_EVENT_NAME,
            &DownloadProgressEvent {
                video_id: s.id.clone(),
                status: sanjevibe_core::models::DownloadStatus::Queued,
                bytes_downloaded: 0,
                total_bytes: 0,
                error: None,
            },
        );
    }
    let app_cb = app.clone();
    let on_event: Arc<dyn Fn(DownloadProgressEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = app_cb.emit(DOWNLOAD_PROGRESS_EVENT_NAME, &ev);
    });
    for s in songs {
        if let Ok(rec) = state
            .core
            .download_track_with_progress(&s, Some(Arc::clone(&on_event)))
            .await
        {
            completed.push(rec);
        }
    }
    Ok(completed)
}

#[tauri::command]
async fn download_offline(
    app: AppHandle,
    state: State<'_, AppState>,
    song: Song,
) -> Result<String, String> {
    let rec = download_track(app, state, song).await?;
    Ok(rec.local_path)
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
    if name.chars().count() > 200 || name.trim().is_empty() {
        return Err("Playlist name must be 1 to 200 characters.".into());
    }
    if songs.len() > 5_000 {
        return Err("Playlist exceeds 5,000-track safety limit.".into());
    }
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
async fn rename_playlist(
    state: State<'_, AppState>,
    id: i64,
    new_name: String,
) -> Result<(), String> {
    if new_name.chars().count() > 200 || new_name.trim().is_empty() {
        return Err("Playlist name must be 1 to 200 characters.".into());
    }
    state.core.rename_playlist(id, &new_name).map_err(map_err)
}

#[tauri::command]
async fn remove_from_playlist(
    state: State<'_, AppState>,
    playlist_id: i64,
    video_id: String,
) -> Result<(), String> {
    state
        .core
        .remove_from_playlist(playlist_id, &video_id)
        .map_err(map_err)
}

#[tauri::command]
async fn delete_playlist(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.core.delete_playlist(id).map_err(map_err)
}

#[tauri::command]
async fn export_backup_json(state: State<'_, AppState>) -> Result<String, String> {
    let core = state.core.clone();
    tokio::task::spawn_blocking(move || core.export_backup_json())
        .await
        .map_err(map_err)?
        .map_err(map_err)
}

#[tauri::command]
async fn import_backup_json(
    state: State<'_, AppState>,
    json: String,
) -> Result<ImportSummary, String> {
    if json.len() > 5 * 1024 * 1024 {
        return Err("Backup JSON exceeds 5 MiB safety limit.".into());
    }
    let core = state.core.clone();
    tokio::task::spawn_blocking(move || core.import_backup_json(&json))
        .await
        .map_err(map_err)?
        .map_err(map_err)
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

#[tauri::command]
async fn sync_taste_now(state: State<'_, AppState>) -> Result<FeaturedSelection, String> {
    state.core.sync_taste_now().await.map_err(map_err)
}

#[tauri::command]
async fn sync_home_taste(state: State<'_, AppState>) -> Result<HomeSyncPayload, String> {
    state.core.sync_home_taste().await.map_err(map_err)
}

#[tauri::command]
fn get_tiered_artwork(
    url: Option<String>,
    video_id: Option<String>,
) -> sanjevibe_core::artwork::TieredArtwork {
    sanjevibe_core::artwork::build_tiered_artwork(url.as_deref(), video_id.as_deref())
}

#[tauri::command]
async fn get_autoplay_diagnostics(
    state: State<'_, AppState>,
) -> Result<sanjevibe_core::taste::AutoPlayDiagnostics, String> {
    Ok(state.core.get_autoplay_diagnostics().await)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn compute_eq_curve_svg(
    eq_bands: [f64; 10],
    eq_q: Option<[f64; 10]>,
    preamp_db: f64,
    extras: Option<sanjevibe_core::eq_curve::EqCurveExtras>,
    width: f64,
    height: f64,
    range_db: f64,
    num_points: Option<usize>,
    sample_rate: Option<f64>,
) -> sanjevibe_core::eq_curve::EqCurveSvg {
    let bands = sanjevibe_core::eq_curve::build_eq_bands_from_arrays(&eq_bands, eq_q.as_ref());
    sanjevibe_core::eq_curve::compute_eq_curve_svg(
        &bands,
        sample_rate.unwrap_or(48_000.0),
        num_points.unwrap_or(128),
        preamp_db,
        extras,
        width,
        height,
        range_db,
    )
}

#[tauri::command]
fn parse_spotify_csv(csv_text: String) -> Vec<sanjevibe_core::view_models::CsvImportEntry> {
    sanjevibe_core::view_models::parse_spotify_csv(&csv_text)
}

#[tauri::command]
fn parse_github_releases(
    raw: serde_json::Value,
) -> Vec<sanjevibe_core::view_models::ReleaseSummary> {
    sanjevibe_core::view_models::parse_github_releases(&raw)
}

#[tauri::command]
fn merge_taste_preferences(
    local: sanjevibe_core::taste::TastePreferences,
    remote: Option<sanjevibe_core::taste::TastePreferences>,
    local_updated_at: Option<String>,
    remote_updated_at: Option<String>,
) -> sanjevibe_core::taste::TastePreferences {
    sanjevibe_core::view_models::merge_taste_preferences(
        &local,
        remote.as_ref(),
        local_updated_at.as_deref(),
        remote_updated_at.as_deref(),
    )
}

#[tauri::command]
fn classify_auth_error(
    status: Option<u16>,
    code: Option<String>,
    message: Option<String>,
    already_retried: Option<bool>,
) -> sanjevibe_core::auth_policy::RefreshDecision {
    sanjevibe_core::auth_policy::decide_refresh_action(
        status,
        code.as_deref(),
        message.as_deref(),
        already_retried.unwrap_or(false),
    )
}

#[tauri::command]
fn build_library_summary(
    tracks: Vec<TrackRecord>,
    playlists: Vec<PlaylistRecord>,
) -> sanjevibe_core::view_models::LibrarySummary {
    sanjevibe_core::view_models::build_library_summary(&tracks, &playlists)
}

#[tauri::command]
fn compute_feed_cache_key(
    mode: String,
    account_scope: Option<String>,
    session_valid: bool,
) -> String {
    sanjevibe_core::feed_cache::feed_cache_key(&mode, account_scope.as_deref(), session_valid)
}

#[tauri::command]
async fn get_sync_status(state: State<'_, AppState>) -> Result<SyncState, String> {
    Ok(state.core.get_sync_status().await)
}

#[tauri::command]
async fn more_like_this(
    app: AppHandle,
    state: State<'_, AppState>,
    song: Song,
) -> Result<(), String> {
    state.core.more_like_this(&song);
    let _ = app.emit(TASTE_EVENT_NAME, ());
    Ok(())
}

#[tauri::command]
async fn reset_taste_profile(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.core.reset_taste_profile().await.map_err(map_err)?;
    let _ = app.emit(TASTE_EVENT_NAME, ());
    Ok(())
}

#[tauri::command]
async fn export_compact_taste(
    state: State<'_, AppState>,
) -> Result<sanjevibe_core::taste::CompactTasteExport, String> {
    Ok(state.core.export_compact_taste())
}

#[tauri::command]
async fn get_auth_diagnostics(state: State<'_, AppState>) -> Result<AuthDiagnostics, String> {
    Ok(state.core.get_auth_diagnostics().await)
}

#[tauri::command]
async fn get_featured_selection(state: State<'_, AppState>) -> Result<FeaturedSelection, String> {
    Ok(state.core.get_featured_selection().await)
}

#[tauri::command]
async fn get_taste_profile(state: State<'_, AppState>) -> Result<TasteProfile, String> {
    state.core.get_taste_profile().await.map_err(map_err)
}

#[tauri::command]
async fn check_ytmusic_session(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.core.check_session_valid().await)
}

#[tauri::command]
async fn exclude_artist(
    state: State<'_, AppState>,
    artist: String,
) -> Result<FeaturedSelection, String> {
    state.core.exclude_artist(&artist).await.map_err(map_err)
}

static INIT_LOGGING: std::sync::Once = std::sync::Once::new();

/// `std::io::Write` sink that forwards formatted `tracing` records into the `log` crate so they
/// surface in Android logcat (stdout is a no-op on Android). Emits no cookie/session material —
/// only whatever the caller already put in the event message.
#[cfg(target_os = "android")]
struct AndroidLogWriter;

#[cfg(target_os = "android")]
impl std::io::Write for AndroidLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        for line in text.lines() {
            let line = line.trim();
            if !line.is_empty() {
                log::info!("{line}");
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn android_log_writer() -> AndroidLogWriter {
    AndroidLogWriter
}

/// Headless cross-platform self-check invoked via `sanjevibe-desktop --self-check`.
/// Proves SQLite RAM pragmas, atomic session write/read/overwrite/delete (critical on Windows
/// NTFS), client isolation (`VISIONOS` vs `WEB_REMIX`), and adaptive taste pivot/reset without
/// requiring a GUI or touching real user data. Returns `0` on success, `1` on failure.
pub fn run_headless_self_check() -> i32 {
    let report = (|| -> Result<serde_json::Value, String> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let tmp = std::env::temp_dir().join(format!(
            "sanjevibe-self-check-{}-{}",
            std::process::id(),
            ts
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| format!("create tempdir failed: {e}"))?;

        let core =
            SanjeVibeCore::new_headless(&tmp).map_err(|e| format!("core init failed: {e}"))?;

        // 1. SQLite RAM pragmas
        let cache_size = core
            .cache
            .db
            .read_pragma_i64("cache_size")
            .map_err(|e| e.to_string())?;
        let mmap_size = core
            .cache
            .db
            .read_pragma_i64("mmap_size")
            .map_err(|e| e.to_string())?;
        let temp_store = core
            .cache
            .db
            .read_pragma_i64("temp_store")
            .map_err(|e| e.to_string())?;
        if cache_size != -2048 || mmap_size != 0 || temp_store != 1 {
            return Err(format!(
                "unexpected pragmas: cache={cache_size} mmap={mmap_size} temp={temp_store}"
            ));
        }

        // 2. Atomic session file write -> read -> overwrite -> delete (catches Windows rename bugs)
        let s1 = LocalAuthState {
            cookie: Some("SAPISID=selfcheck1; SID=selfsid1".into()),
            auth_user: Some("0".into()),
            ..Default::default()
        };
        sanjevibe_core::innertube::auth::save_auth_to_private_file(&tmp, &s1)?;
        let loaded1 = sanjevibe_core::innertube::auth::load_auth_from_private_file(&tmp)
            .ok_or_else(|| "failed to load first session write".to_string())?;
        if loaded1.cookie != s1.cookie {
            return Err("first session roundtrip mismatch".into());
        }
        let s2 = LocalAuthState {
            cookie: Some("SAPISID=selfcheck2; SID=selfsid2".into()),
            auth_user: Some("1".into()),
            ..Default::default()
        };
        sanjevibe_core::innertube::auth::save_auth_to_private_file(&tmp, &s2)?;
        let loaded2 = sanjevibe_core::innertube::auth::load_auth_from_private_file(&tmp)
            .ok_or_else(|| "failed to load overwritten session".to_string())?;
        if loaded2.cookie != s2.cookie {
            return Err("overwrite session roundtrip mismatch".into());
        }
        sanjevibe_core::innertube::auth::clear_auth_from_private_file(&tmp);
        if sanjevibe_core::innertube::auth::load_auth_from_private_file(&tmp).is_some() {
            return Err("session file still present after delete".into());
        }

        // 3. Client isolation check (VISIONOS stream vs WEB_REMIX + WEB browse)
        if sanjevibe_core::innertube::client::VISIONOS.client_name != "VISIONOS"
            || !sanjevibe_core::innertube::client::VISIONOS.own_visitor_id
            || sanjevibe_core::innertube::client::WEB_REMIX.client_name != "WEB_REMIX"
            || sanjevibe_core::innertube::client::WEB.client_name != "WEB"
        {
            return Err("client isolation invariant failed".into());
        }

        // 3b. Modern YouTube WEB Mix / RDMM lockupViewModel parser smoke test
        let rdmm_fixture = serde_json::json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "playlist": {
                        "playlist": {
                            "contents": [{
                                "playlistPanelVideoRenderer": {
                                    "videoId": "scTest12345",
                                    "title": { "simpleText": "Self Check Mix Song" },
                                    "shortBylineText": { "runs": [{ "text": "Test Label" }] },
                                    "lengthText": { "simpleText": "3:00" }
                                }
                            }]
                        }
                    }
                }
            }
        });
        let parsed_mix = sanjevibe_core::innertube::parser::parse_youtube_web_mix(&rdmm_fixture);
        if parsed_mix.len() != 1 || parsed_mix[0].id != "scTest12345" {
            return Err("RDMM/WEB mix parser self-check failed".into());
        }

        // 4. Adaptive taste seed + vibe pivot + reset
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let ev_song = Song {
            id: "sc1".into(),
            title: "Self Check Beat".into(),
            artist: "Test Artist".into(),
            thumbnail: None,
            duration: 180,
        };
        core.cache
            .db
            .record_taste_event(&sanjevibe_core::taste::TasteEvent::new(
                &ev_song,
                sanjevibe_core::taste::TasteSignalKind::CompleteHigh,
                None,
                now,
            ))
            .map_err(|e| e.to_string())?;
        let events = core
            .cache
            .db
            .list_taste_events(10)
            .map_err(|e| e.to_string())?;
        if events.len() != 1 {
            return Err("expected 1 taste event".into());
        }
        core.cache
            .db
            .reset_taste_profile()
            .map_err(|e| e.to_string())?;
        let after_reset = core
            .cache
            .db
            .list_taste_events(10)
            .map_err(|e| e.to_string())?;
        if !after_reset.is_empty() {
            return Err("taste events not cleared on reset".into());
        }

        // 5. Thumbnail cache allowlist, atomic overwrite, and LRU eviction check
        sanjevibe_core::thumb_cache::run_thumb_cache_self_check(&tmp)
            .map_err(|e| format!("thumb_cache self-check failed: {e}"))?;

        drop(core);
        let _ = std::fs::remove_dir_all(&tmp);

        Ok(serde_json::json!({
            "ok": true,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "sqlitePragmas": {"cache_size": cache_size, "mmap_size": mmap_size, "temp_store": temp_store},
            "atomicSessionOverwrite": true,
            "clientIsolation": "VISIONOS/WEB_REMIX",
            "tasteEngineReset": true,
            "thumbCacheSelfCheck": true
        }))
    })();

    let out_path = std::env::temp_dir().join("sanjevibe-self-check.json");
    match report {
        Ok(val) => {
            let text = val.to_string();
            let _ = std::fs::write(&out_path, &text);
            println!("{text}");
            0
        }
        Err(err) => {
            let text = serde_json::json!({"ok": false, "error": err}).to_string();
            let _ = std::fs::write(&out_path, &text);
            eprintln!("{text}");
            1
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    INIT_LOGGING.call_once(|| {
        #[cfg(target_os = "android")]
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("SanjeVibe"),
        );

        std::panic::set_hook(Box::new(|info| {
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown".to_string());
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            #[cfg(target_os = "android")]
            log::error!("SanjeVibe panic at {loc}: {msg}");
            tracing::error!("SanjeVibe panic at {loc}: {msg}");
            eprintln!("SanjeVibe panic at {loc}: {msg}");
        }));

        // Android discards stdout, so a plain fmt subscriber would silently swallow every
        // `tracing` diagnostic (auth/sync status lines). Forward formatted records into the
        // `log` crate so they reach logcat under the `SanjeVibe` tag.
        #[cfg(target_os = "android")]
        let _ = tracing_subscriber::fmt()
            .with_env_filter("sanjevibe=info,sanjevibe_core=info")
            .with_writer(android_log_writer)
            .try_init();
        #[cfg(not(target_os = "android"))]
        let _ = tracing_subscriber::fmt()
            .with_env_filter("sanjevibe=info,sanjevibe_core=info")
            .try_init();
    });

    let thumb_slot: Arc<std::sync::OnceLock<Arc<sanjevibe_core::thumb_cache::ThumbCache>>> =
        Arc::new(std::sync::OnceLock::new());
    let thumb_slot_proto = thumb_slot.clone();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("svthumb", move |_ctx, req, responder| {
            let slot = thumb_slot_proto.clone();
            let query = req.uri().query().unwrap_or("").to_string();
            tauri::async_runtime::spawn(async move {
                let not_found = || {
                    tauri::http::Response::builder()
                        .status(404)
                        .header("X-Content-Type-Options", "nosniff")
                        .body(Vec::new())
                        .unwrap()
                };
                let Some(cache) = slot.get().cloned() else {
                    responder.respond(not_found());
                    return;
                };
                let (tier, raw_url, video_id) =
                    sanjevibe_core::thumb_cache::parse_svthumb_query(&query);
                match cache
                    .get_or_fetch(raw_url.as_deref(), video_id.as_deref(), tier)
                    .await
                {
                    Ok(thumb) => {
                        let resp = tauri::http::Response::builder()
                            .status(200)
                            .header("Content-Type", thumb.content_type)
                            .header("Cache-Control", "public, max-age=604800, immutable")
                            .header("X-Content-Type-Options", "nosniff")
                            .body(thumb.bytes)
                            .unwrap_or_else(|_| not_found());
                        responder.respond(resp);
                    }
                    Err(_) => responder.respond(not_found()),
                }
            });
        })
        .setup(move |app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("sanjevibe"));
            let core = Arc::new(SanjeVibeCore::new(&data_dir)?);
            let _ = thumb_slot.set(core.thumb_cache.clone());

            let restore_core = core.clone();
            tauri::async_runtime::spawn(async move {
                // Parallelize keychain/SQLite auth restore with VISIONOS + YT Music DNS/TLS prewarm.
                let (_, _) = tokio::join!(
                    restore_core.restore_auth(),
                    restore_core.innertube.prewarm()
                );
            });

            // Initialize OS MediaControls (macOS F7/F8/F9 & Control Center / Windows SMTC) on main thread
            media_controls::init_on_main_thread(
                app.handle().clone(),
                core.clone(),
                PLAYBACK_EVENT_NAME,
            );

            // Adaptive event-driven engine driver:
            // - 16 ms stepping while actively playing or AutoMix-transitioning
            // - 80 ms stepping while resolving/connecting/buffering/seeking/transitioning/recovering
            // - Pure `tick_notify.notified()` wait when Idle and inactive (no 4 Hz CPU/battery polling)
            // - 250 ms fallback sleep for other quiescent phases (Paused / Failed)
            // Emits full `sanjevibe://playback-state` ONLY on coarse state changes and compact
            // ~120 B `sanjevibe://playback-telemetry` throttled by 80 ms wall-clock time during
            // active playback/mixing or Buffering/Connecting/Recovering.
            // A locked Android WebView can stall event delivery. Never make
            // end-of-track processing wait on UI IPC. Keep one pending value
            // per stream so progress cannot overwrite track changes.
            let (state_tx, mut states) =
                tokio::sync::watch::channel(None::<Arc<PlaybackStateEvent>>);
            let (progress_tx, mut progress) =
                tokio::sync::watch::channel(None::<sanjevibe_core::models::PlaybackTelemetryEvent>);
            let ui = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        result = states.changed() => {
                            if result.is_err() { break; }
                            let snap = states.borrow_and_update().clone();
                            if let Some(snap) = snap {
                                let app = ui.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    // Update Android MediaSession / foreground-service handoff
                                    // BEFORE WebView emit so a locked/stalled WebView cannot delay
                                    // wake-lock renewal or media notification transitions.
                                    media_controls::sync_snapshot(&app, &snap, false);
                                    let _ = app.emit(PLAYBACK_EVENT_NAME, &*snap);
                                }).await;
                            }
                        }
                        result = progress.changed() => {
                            if result.is_err() { break; }
                            let tel = progress.borrow_and_update().clone();
                            if let Some(tel) = tel {
                                let app = ui.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    let _ = app.emit(PLAYBACK_TELEMETRY_EVENT_NAME, &tel);
                                }).await;
                            }
                        }
                    }
                }
            });
            let tick_core = core.clone();
            let tick_notify = core.tick_notify();
            tauri::async_runtime::spawn(async move {
                let mut last_telemetry_at: Option<std::time::Instant> = None;
                loop {
                    let phase = tick_core.coordinator.phase();
                    let active = tick_core.audio.is_playing() || tick_core.audio.is_mixing();
                    if active {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_millis(16)) => {}
                            _ = tick_notify.notified() => {}
                        }
                    } else if matches!(
                        phase,
                        sanjevibe_core::models::PlaybackPhase::Resolving
                            | sanjevibe_core::models::PlaybackPhase::Connecting
                            | sanjevibe_core::models::PlaybackPhase::Buffering
                            | sanjevibe_core::models::PlaybackPhase::Seeking
                            | sanjevibe_core::models::PlaybackPhase::Transitioning
                            | sanjevibe_core::models::PlaybackPhase::Recovering
                    ) {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                            _ = tick_notify.notified() => {}
                        }
                    } else if phase == sanjevibe_core::models::PlaybackPhase::Idle {
                        tick_notify.notified().await;
                    } else {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                            _ = tick_notify.notified() => {}
                        }
                    }
                    if let Some(snap) = tick_core.step_coarse_only().await {
                        state_tx.send_replace(Some(Arc::new(snap)));
                    } else {
                        let now_phase = tick_core.coordinator.phase();
                        let now_active =
                            tick_core.audio.is_playing() || tick_core.audio.is_mixing();
                        let now_loading = matches!(
                            now_phase,
                            sanjevibe_core::models::PlaybackPhase::Buffering
                                | sanjevibe_core::models::PlaybackPhase::Connecting
                                | sanjevibe_core::models::PlaybackPhase::Recovering
                        );
                        if (now_active || now_loading)
                            && last_telemetry_at
                                .is_none_or(|t| t.elapsed() >= Duration::from_millis(80))
                        {
                            last_telemetry_at = Some(std::time::Instant::now());
                            let tel = tick_core.telemetry_snapshot().await;
                            progress_tx.send_replace(Some(tel));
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
            explore_personalized,
            set_autoplay_similar_songs,
            get_autoplay_similar_songs,
            get_taste_preferences,
            set_taste_preferences,
            reset_taste_preferences,
            import_takeout_history,
            set_repeat_mode,
            toggle_shuffle,
            set_brand_account_page_id,
            import_ytmusic_session,
            play_next,
            add_to_queue,
            clear_manual_queue,
            remove_manual_queue_at,
            move_manual_queue,
            remove_up_next_at,
            browse_page,
            get_auth_state,
            clear_auth_state,
            open_google_signin,
            complete_google_signin,
            desktop_google_sign_in,
            fetch_lyrics,
            search_lyrics_manual,
            play_song,
            play_queue,
            toggle_play_pause,
            set_playing,
            stop_playback,
            seek_to,
            next_track,
            previous_track,
            set_volume,
            get_playback_state,
            get_perf_snapshot,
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
            reset_all_settings,
            toggle_like,
            set_disliked,
            list_liked,
            list_tracks,
            list_downloads,
            list_offline_downloads,
            get_download_status,
            remove_download,
            download_track,
            download_collection,
            download_offline,
            list_playlists,
            create_playlist,
            add_to_playlist,
            rename_playlist,
            remove_from_playlist,
            delete_playlist,
            export_backup_json,
            import_backup_json,
            open_external_display,
            close_external_display,
            get_monitor_count,
            sync_taste_now,
            sync_home_taste,
            get_tiered_artwork,
            get_autoplay_diagnostics,
            compute_eq_curve_svg,
            parse_spotify_csv,
            parse_github_releases,
            merge_taste_preferences,
            classify_auth_error,
            build_library_summary,
            compute_feed_cache_key,
            get_sync_status,
            more_like_this,
            reset_taste_profile,
            export_compact_taste,
            get_auth_diagnostics,
            get_featured_selection,
            get_taste_profile,
            check_ytmusic_session,
            exclude_artist,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SanjeVibe application");
}

#[cfg(test)]
mod security_tests {
    use super::is_allowed_signin_url;

    #[test]
    fn signin_navigation_guard_blocks_untrusted_and_non_https_urls() {
        for ok in [
            "https://accounts.google.com/ServiceLogin?service=youtube",
            "https://music.youtube.com/",
            "https://www.youtube.com/",
            "https://accounts.google.co.in/ServiceLogin",
            "https://ssl.gstatic.com/accounts/ui/logo.png",
        ] {
            let u: tauri::Url = ok.parse().unwrap();
            assert!(is_allowed_signin_url(&u), "expected allowed: {ok}");
        }
        for bad in [
            "http://accounts.google.com/",
            "https://evil.example/accounts.google.com",
            "https://google.evil.com/",
            "https://accounts.google.com.evil.example/",
            "https://notyoutube.com/",
            "file:///etc/passwd",
        ] {
            let u: tauri::Url = bad.parse().unwrap();
            assert!(!is_allowed_signin_url(&u), "expected blocked: {bad}");
        }
    }
}
