// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

pub mod analysis;
pub mod artwork;
pub mod audio;
pub mod auth_policy;
pub mod cache;
pub mod dsp;
pub mod eq_curve;
pub mod error;
pub mod feed_cache;
pub mod innertube;
pub mod lyrics;
pub mod models;
pub mod perf;
pub mod pipeline;
pub mod playback_coordinator;
pub mod queue_vm;
mod radio;
pub mod search_vm;
pub mod settings_schema;
pub mod taste;
pub mod thumb_cache;
pub mod view_models;

use crate::analysis::plan_transition_with_crossfade;
use crate::audio::{AudioEngine, EngineTickEvent};
use crate::cache::{CacheManager, PrefetchPolicy, PreparedAudio, DEFAULT_CACHE_LIMIT_BYTES};
use crate::error::Result;
use crate::innertube::auth::{
    account_scope_key, clear_auth_from_keychain, clear_auth_from_private_file, cookie_key_names,
    extract_sapisid, load_auth_from_keychain, load_auth_from_private_file,
    parse_takeout_watch_history, parse_ytmusic_cookie_input, save_auth_to_keychain,
};
use crate::innertube::InnerTubeClient;
use crate::lyrics::LyricsClient;
pub use crate::models::RepeatMode;
use crate::models::{
    AudioMode, AuthDiagnostics, BrowsePage, BrowseSection, DjDeckControls, DownloadProgressEvent,
    DownloadRecord, EngineerParams, ExploreSyncPayload, FeaturedSelection, HomeSyncPayload,
    ImportSummary, LocalAuthState, LyricLine, MixerConfig, PlaybackPhase, PlaybackStateEvent,
    PlaybackTelemetryEvent, PlaylistRecord, RefKind, SearchFilter, SearchPage, Song, StudioPreset,
    SyncState, TasteProfile, TrackRecord,
};
use crate::perf::{CancelToken, PerfSnapshot, PlaybackMetrics};
use crate::playback_coordinator::PlaybackCoordinator;
use crate::taste::{
    apply_transition_boosts, build_language_safe_fallback_query, build_personalized_explore,
    build_personalized_home_sections, build_reels_home_shelves, build_seed_events_from_remote,
    build_taste_profile, compute_adaptive_snapshot, detect_track_language, rerank_tier2_on_skip,
    resolve_featured_selection, select_seed_song, AutoPlayDiagnostics, CompactTasteExport,
    PlaybackOutcome, RecommendationMode, TasteEvent, TastePreferences, TasteSignalKind,
    TrackLanguage, MAX_TASTE_EVENTS,
};
use chrono::Utc;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

const AUTOPLAY_SETTING_KEY: &str = "autoplay_similar_songs";
const MAX_RECENT_PLAYED: usize = 30;

struct QueueState {
    /// Context playlist / album / AutoPlay queue.
    items: Vec<Song>,
    original_items: Vec<Song>,
    /// Spotify-style priority manual queue (`Next in queue`) played before context `items`.
    manual_queue: Vec<Song>,
    /// Currently playing track popped from `manual_queue` (preserves context `items[index]`).
    active_manual_track: Option<Song>,
    recent_played_ids: VecDeque<String>,
    index: usize,
    repeat_mode: RepeatMode,
    shuffle_enabled: bool,
    current_prepared: Option<PreparedAudio>,
    next_prepared: Option<PreparedAudio>,
    is_loading: bool,
    autoplay_finding: bool,
    mix_title: Option<String>,
    mix_subtitle: Option<String>,
    mix_source_label: Option<String>,
    last_error: Option<String>,
    listened_accum_sec: f64,
    play_recorded_for_current: bool,
    replay_recorded_for_current: bool,
    pending_transition_from: Option<String>,
    last_progress_pos_sec: f64,
    last_progress_instant: Option<std::time::Instant>,
    queue_rev: u64,
}

impl QueueState {
    fn current_track(&self) -> Option<&Song> {
        self.active_manual_track
            .as_ref()
            .or_else(|| self.items.get(self.index))
    }

    fn peek_next_track(&self) -> Option<&Song> {
        self.manual_queue
            .first()
            .or_else(|| self.items.get(self.index + 1))
            .or_else(|| {
                if self.repeat_mode == RepeatMode::All && !self.items.is_empty() {
                    self.items.first()
                } else {
                    None
                }
            })
    }

    fn bump_rev(&mut self) {
        self.queue_rev = self.queue_rev.wrapping_add(1);
    }

    fn reset_progress_tracking(&mut self, pos_sec: f64) {
        self.last_progress_pos_sec = pos_sec.max(0.0);
        self.last_progress_instant = None;
    }

    fn trim_played_prefix(&mut self) {
        const MAX_HISTORY_KEEP: usize = 50;
        if self.repeat_mode == RepeatMode::Off && !self.shuffle_enabled && self.index > 100 {
            let drop_count = self.index - MAX_HISTORY_KEEP;
            let orig_aligned = self.original_items.len() == self.items.len();
            self.items.drain(0..drop_count);
            self.index -= drop_count;
            if orig_aligned && self.original_items.len() >= drop_count {
                self.original_items.drain(0..drop_count);
            } else if self.original_items.len() > 200 {
                let orig_drop = self.original_items.len() - 200;
                self.original_items.drain(0..orig_drop);
            }
            self.bump_rev();
        }
    }
}

fn push_recent_played(recent: &mut VecDeque<String>, song_id: &str) {
    recent.retain(|id| id != song_id);
    recent.push_back(song_id.to_string());
    while recent.len() > MAX_RECENT_PLAYED * 2 {
        recent.pop_front();
    }
}

fn push_recent_played_song(recent: &mut VecDeque<String>, song: &Song) {
    push_recent_played(recent, &song.id);
    let canon = crate::taste::canonical_track_key(song);
    if !canon.is_empty() && canon != song.id {
        push_recent_played(recent, &canon);
    }
}

pub fn should_trigger_autoplay(
    remaining_after_current: usize,
    autoplay_enabled: bool,
    repeat_mode: RepeatMode,
) -> bool {
    autoplay_enabled && repeat_mode == RepeatMode::Off && remaining_after_current <= 5
}

async fn sync_endpoint<T>(call: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(std::time::Duration::from_secs(8), call)
        .await
        .map_err(|_| crate::error::CoreError::InvalidState("Sync deadline exceeded".into()))?
}

/// Short, non-secret status tag for an InnerTube fetch result — HTTP status codes and error
/// kinds only, never response bodies or request material (which could echo account data).
fn fetch_status<T>(res: &Result<T>) -> String {
    match res {
        Ok(_) => "ok".to_string(),
        Err(crate::error::CoreError::Http { status, .. }) => format!("http_{status}"),
        Err(crate::error::CoreError::Network(_)) => "network".to_string(),
        Err(crate::error::CoreError::Json(_)) => "json".to_string(),
        Err(crate::error::CoreError::Database(_)) => "db".to_string(),
        Err(crate::error::CoreError::Io(_)) => "io".to_string(),
        Err(crate::error::CoreError::Url(_)) => "url".to_string(),
        Err(_) => "error".to_string(),
    }
}

/// High-level shared SanjeVibe core orchestrator used identically across desktop & mobile platforms.
type ScopedHomeCache = Option<(String, Vec<BrowseSection>)>;

pub struct SanjeVibeCore {
    pub data_dir: PathBuf,
    pub innertube: Arc<InnerTubeClient>,
    pub cache: Arc<CacheManager>,
    pub thumb_cache: Arc<thumb_cache::ThumbCache>,
    pub lyrics: Arc<LyricsClient>,
    pub audio: Arc<AudioEngine>,
    pub metrics: Arc<PlaybackMetrics>,
    pub coordinator: Arc<PlaybackCoordinator>,
    queue: Arc<Mutex<QueueState>>,
    last_coarse_sig: Arc<Mutex<Option<CoarseStateSig>>>,
    featured_selection: Arc<Mutex<Option<FeaturedSelection>>>,
    /// Account-scoped `(account_scope_key, sections)` cache so guest & accounts never leak.
    home_sections_cache: Arc<Mutex<ScopedHomeCache>>,
    /// Monotonic epoch bumped on every login/logout/sync so slow guest responses never win.
    home_epoch: Arc<AtomicU64>,
    last_auth_error: Arc<Mutex<Option<String>>>,
    keychain_status: Arc<Mutex<String>>,
    autoplay_similar_songs: Arc<AtomicBool>,
    history_count: Arc<AtomicUsize>,
    liked_songs_count: Arc<AtomicUsize>,
    liked_playlists_count: Arc<AtomicUsize>,
    rdmm_count: Arc<AtomicUsize>,
    last_sync_ms: Arc<Mutex<Option<i64>>>,
    active_syncs: Arc<AtomicUsize>,
    last_autoplay_diag: Arc<Mutex<AutoPlayDiagnostics>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CoarseStateSig {
    track_id: Option<String>,
    generation: u64,
    phase: PlaybackPhase,
    is_playing: bool,
    is_loading: bool,
    is_mixing: bool,
    duration_ms: u64,
    bpm_tenths: Option<u32>,
    queue_rev: u64,
    mix_source: Option<String>,
    queue_index: usize,
    repeat_mode: RepeatMode,
    shuffle_enabled: bool,
    autoplay_similar_songs: bool,
    active_preset_id: Option<String>,
    error: Option<String>,
}

impl CoarseStateSig {
    #[allow(clippy::too_many_arguments)]
    fn matches(
        &self,
        track_id: Option<&str>,
        generation: u64,
        phase: PlaybackPhase,
        is_playing: bool,
        is_loading: bool,
        is_mixing: bool,
        duration_ms: u64,
        bpm_tenths: Option<u32>,
        queue_rev: u64,
        mix_source: Option<&str>,
        queue_index: usize,
        repeat_mode: RepeatMode,
        shuffle_enabled: bool,
        autoplay_similar_songs: bool,
        active_preset_id: Option<&str>,
        error: Option<&str>,
    ) -> bool {
        self.generation == generation
            && self.phase == phase
            && self.is_playing == is_playing
            && self.is_loading == is_loading
            && self.is_mixing == is_mixing
            && self.duration_ms == duration_ms
            && self.bpm_tenths == bpm_tenths
            && self.queue_rev == queue_rev
            && self.queue_index == queue_index
            && self.repeat_mode == repeat_mode
            && self.shuffle_enabled == shuffle_enabled
            && self.autoplay_similar_songs == autoplay_similar_songs
            && self.track_id.as_deref() == track_id
            && self.mix_source.as_deref() == mix_source
            && self.active_preset_id.as_deref() == active_preset_id
            && self.error.as_deref() == error
    }

    fn from_snapshot(s: &PlaybackStateEvent, queue_rev: u64) -> Self {
        Self {
            track_id: s.track.as_ref().map(|t| t.id.clone()),
            generation: s.generation,
            phase: s.phase,
            is_playing: s.is_playing,
            is_loading: s.is_loading || s.autoplay_finding,
            is_mixing: s.is_mixing,
            duration_ms: (s.duration_sec.max(0.0) * 1000.0) as u64,
            bpm_tenths: s.bpm.map(|b| (b.max(0.0) * 10.0) as u32),
            queue_rev,
            mix_source: s.mix_source_label.clone(),
            queue_index: s.queue_index,
            repeat_mode: s.repeat_mode,
            shuffle_enabled: s.shuffle_enabled,
            autoplay_similar_songs: s.autoplay_similar_songs,
            active_preset_id: s.active_preset_id.clone(),
            error: s.error.clone(),
        }
    }
}

impl SanjeVibeCore {
    pub fn new(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::with_options(data_dir, DEFAULT_CACHE_LIMIT_BYTES, true)
    }

    pub fn new_headless(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::with_options(data_dir, DEFAULT_CACHE_LIMIT_BYTES, false)
    }

    #[cfg(test)]
    pub(crate) fn new_with_callback_harness(
        data_dir: impl AsRef<Path>,
    ) -> Result<(Self, crate::audio::callback::AudioCallbackProcessor)> {
        let (engine, proc) = AudioEngine::new_with_callback_harness();
        let core = Self::with_engine(data_dir, DEFAULT_CACHE_LIMIT_BYTES, Arc::new(engine))?;
        Ok((core, proc))
    }

    pub fn with_options(
        data_dir: impl AsRef<Path>,
        cache_limit_bytes: u64,
        open_audio_device: bool,
    ) -> Result<Self> {
        let audio = if open_audio_device {
            Arc::new(AudioEngine::new())
        } else {
            Arc::new(AudioEngine::new_headless())
        };
        Self::with_engine(data_dir, cache_limit_bytes, audio)
    }

    fn with_engine(
        data_dir: impl AsRef<Path>,
        cache_limit_bytes: u64,
        audio: Arc<AudioEngine>,
    ) -> Result<Self> {
        let dir = data_dir.as_ref().to_path_buf();
        let innertube = Arc::new(InnerTubeClient::new()?);
        innertube.set_app_dir_sync(dir.clone());
        // Share the single connection-pooled HTTP client between InnerTube API and audio downloads.
        let cache = Arc::new(CacheManager::with_http(
            &dir,
            cache_limit_bytes,
            innertube.http_client().clone(),
        )?);
        let thumb_cache = Arc::new(thumb_cache::ThumbCache::new(
            dir.join("thumbs"),
            thumb_cache::MAX_THUMB_CACHE_BYTES,
        )?);
        let lyrics = Arc::new(LyricsClient::new()?);
        let metrics = Arc::new(PlaybackMetrics::new());
        let coordinator = Arc::new(PlaybackCoordinator::new(metrics.clone()));

        // Hydrate saved normal profile snapshot if app closed while a Studio Preset was active
        if let Ok(Some(saved)) = cache.db.load_normal_profile() {
            audio.seed_previous_normal_profile(saved);
        }
        let autoplay = cache.db.get_bool_setting(AUTOPLAY_SETTING_KEY, true);

        Ok(Self {
            data_dir: dir,
            innertube,
            cache,
            thumb_cache,
            lyrics,
            audio,
            metrics,
            coordinator,
            queue: Arc::new(Mutex::new(QueueState {
                items: Vec::new(),
                original_items: Vec::new(),
                manual_queue: Vec::new(),
                active_manual_track: None,
                recent_played_ids: VecDeque::new(),
                index: 0,
                repeat_mode: RepeatMode::Off,
                shuffle_enabled: false,
                current_prepared: None,
                next_prepared: None,
                is_loading: false,
                autoplay_finding: false,
                mix_title: None,
                mix_subtitle: None,
                mix_source_label: None,
                last_error: None,
                listened_accum_sec: 0.0,
                play_recorded_for_current: false,
                replay_recorded_for_current: false,
                pending_transition_from: None,
                last_progress_pos_sec: 0.0,
                last_progress_instant: None,
                queue_rev: 0,
            })),
            last_coarse_sig: Arc::new(Mutex::new(None)),
            featured_selection: Arc::new(Mutex::new(None)),
            home_sections_cache: Arc::new(Mutex::new(None)),
            home_epoch: Arc::new(AtomicU64::new(0)),
            last_auth_error: Arc::new(Mutex::new(None)),
            keychain_status: Arc::new(Mutex::new("uninitialized".to_string())),
            autoplay_similar_songs: Arc::new(AtomicBool::new(autoplay)),
            history_count: Arc::new(AtomicUsize::new(0)),
            liked_songs_count: Arc::new(AtomicUsize::new(0)),
            liked_playlists_count: Arc::new(AtomicUsize::new(0)),
            rdmm_count: Arc::new(AtomicUsize::new(0)),
            last_sync_ms: Arc::new(Mutex::new(None)),
            active_syncs: Arc::new(AtomicUsize::new(0)),
            last_autoplay_diag: Arc::new(Mutex::new(AutoPlayDiagnostics::default())),
        })
    }

    pub async fn restore_auth(&self) -> Result<LocalAuthState> {
        #[cfg(target_os = "android")]
        let auth = {
            // Android persists sessions strictly in AndroidKeyStore AES-256-GCM via MainActivity.kt.
            // Never read or retain plaintext `.ytmusic_session.json` or SQLite `auth_state` rows.
            let _ = self.cache.db.clear_auth_state();
            *self.keychain_status.lock().await = "android-keystore".to_string();
            LocalAuthState::default()
        };

        #[cfg(not(target_os = "android"))]
        let auth = match load_auth_from_keychain() {
            Ok(Some(kc)) => {
                // Clean up any leftover legacy plaintext records once Keychain owns the session.
                clear_auth_from_private_file(&self.cache.data_dir);
                let _ = self.cache.db.clear_auth_state();
                *self.keychain_status.lock().await = "os-keychain".to_string();
                kc
            }
            Ok(None) => {
                // Safe one-time migration of legacy plaintext session files / SQLite rows into OS Keychain.
                let legacy = load_auth_from_private_file(&self.cache.data_dir).or_else(|| {
                    self.cache
                        .db
                        .load_auth_state()
                        .ok()
                        .filter(|a| a.cookie.is_some())
                });
                if let Some(leg_auth) = legacy {
                    if save_auth_to_keychain(&leg_auth).is_ok() {
                        clear_auth_from_private_file(&self.cache.data_dir);
                        let _ = self.cache.db.clear_auth_state();
                        *self.keychain_status.lock().await = "os-keychain".to_string();
                    } else {
                        // Never silently rewrite plaintext disk; keep only in memory for this run.
                        *self.keychain_status.lock().await =
                            "keychain-unavailable-memory".to_string();
                    }
                    leg_auth
                } else {
                    *self.keychain_status.lock().await = "ready".to_string();
                    LocalAuthState::default()
                }
            }
            Err(err) => {
                *self.keychain_status.lock().await = "keychain-unavailable".to_string();
                *self.last_auth_error.lock().await = Some(err);
                LocalAuthState::default()
            }
        };
        self.innertube
            .set_app_dir(self.cache.data_dir.clone())
            .await;
        self.innertube.set_auth(auth.clone()).await;
        Ok(auth)
    }

    pub async fn set_auth(&self, state: LocalAuthState) -> Result<()> {
        self.innertube
            .set_app_dir(self.cache.data_dir.clone())
            .await;
        #[cfg(target_os = "android")]
        {
            // Android encrypted persistence lives in AndroidKeyStore (MainActivity.kt); never write plaintext.
            let _ = self.cache.db.clear_auth_state();
            *self.keychain_status.lock().await = "android-keystore-memory".to_string();
            *self.last_auth_error.lock().await = None;
            self.innertube.set_auth(state.clone()).await;
        }
        #[cfg(not(target_os = "android"))]
        {
            save_auth_to_keychain(&state).map_err(|kc_err| {
                crate::error::CoreError::InvalidState(format!(
                    "OS Keychain unavailable — refusing to persist session in plaintext: {kc_err}"
                ))
            })?;
            clear_auth_from_private_file(&self.cache.data_dir);
            let _ = self.cache.db.clear_auth_state();
            *self.keychain_status.lock().await = "os-keychain".to_string();
            *self.last_auth_error.lock().await = None;
            self.innertube.set_auth(state.clone()).await;
        }
        if state.cookie.is_some() {
            self.home_epoch.fetch_add(1, Ordering::SeqCst);
            *self.home_sections_cache.lock().await = None;
            *self.featured_selection.lock().await = None;
        }
        Ok(())
    }

    /// Clears all persisted authentication state from OS Keychain (desktop) and legacy local
    /// stores. On Android, encrypted session persistence lives in AndroidKeyStore AES-256-GCM
    /// (managed in `MainActivity.kt`), which the Android host clears alongside this call.
    pub async fn clear_auth(&self) -> Result<()> {
        // Cancel in-flight authenticated loads/prefetches and wipe cached prefetch across accounts.
        let _ = self.coordinator.cancel_all();
        self.audio.stop();
        self.cache.clear_prefetch(Some(&self.metrics)).await;
        self.home_epoch.fetch_add(1, Ordering::SeqCst);
        self.innertube.set_auth(LocalAuthState::default()).await;
        self.history_count.store(0, Ordering::Relaxed);
        self.liked_songs_count.store(0, Ordering::Relaxed);
        self.liked_playlists_count.store(0, Ordering::Relaxed);
        self.rdmm_count.store(0, Ordering::Relaxed);
        clear_auth_from_keychain();
        clear_auth_from_private_file(&self.cache.data_dir);
        self.cache.db.clear_auth_state()?;
        let _ = self.cache.db.clear_cached_taste_profile();
        *self.featured_selection.lock().await = None;
        *self.home_sections_cache.lock().await = None;
        *self.last_auth_error.lock().await = None;
        *self.last_sync_ms.lock().await = None;
        *self.keychain_status.lock().await = "ready".to_string();
        Ok(())
    }

    /// Parses a YouTube Music `Cookie` header or Netscape `cookies.txt`, stores it in OS Keychain
    /// (desktop) or AndroidKeyStore AES-256-GCM via `MainActivity.kt` (Android — never plaintext
    /// SQLite, never logged), and immediately validates against `FEmusic_history` and
    /// `FEmusic_liked_playlists`.
    pub async fn import_ytmusic_session(
        &self,
        raw_input: &str,
        account_label: Option<String>,
    ) -> Result<HomeSyncPayload> {
        self.import_ytmusic_session_with_user(raw_input, account_label, None)
            .await
    }

    pub async fn import_ytmusic_session_with_user(
        &self,
        raw_input: &str,
        account_label: Option<String>,
        auth_user: Option<String>,
    ) -> Result<HomeSyncPayload> {
        let cookie =
            parse_ytmusic_cookie_input(raw_input).map_err(crate::error::CoreError::InvalidState)?;
        let normalized_user = auth_user
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty() && u.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or_else(|| "0".to_string());
        let auth = LocalAuthState {
            cookie: Some(cookie),
            visitor_data: None,
            data_sync_id: None,
            account_name: Some(
                account_label
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "YouTube Music".to_string()),
            ),
            auth_user: Some(normalized_user),
            page_id: None,
        };
        #[cfg(target_os = "android")]
        let storage_mode = {
            // Encrypted persistence is handled in AndroidKeyStore (MainActivity.kt).
            // Never write plaintext session cookies to disk or SQLite on Android.
            let _ = self.cache.db.clear_auth_state();
            "android-keystore-memory".to_string()
        };
        #[cfg(not(target_os = "android"))]
        let storage_mode = {
            save_auth_to_keychain(&auth).map_err(|kc_err| {
                crate::error::CoreError::InvalidState(format!(
                    "OS Keychain unavailable — refusing to persist session in plaintext: {kc_err}"
                ))
            })?;
            clear_auth_from_private_file(&self.cache.data_dir);
            let _ = self.cache.db.clear_auth_state();
            "os-keychain".to_string()
        };
        *self.keychain_status.lock().await = storage_mode;
        *self.last_auth_error.lock().await = None;
        // Bump epoch and drop any stale guest/seasonal Home feed cached before this login so
        // an in-flight guest fetch can never overwrite this authenticated sync.
        self.home_epoch.fetch_add(1, Ordering::SeqCst);
        *self.home_sections_cache.lock().await = None;
        *self.featured_selection.lock().await = None;
        self.innertube.set_auth(auth).await;
        let payload = self.sync_home_taste().await?;
        if !payload.diagnostics.session_valid {
            *self.last_auth_error.lock().await = Some(
                "Session imported, but YouTube Music returned a logged-out response. Re-export fresh cookies while signed in on music.youtube.com."
                    .to_string(),
            );
        }
        Ok(HomeSyncPayload {
            diagnostics: self.get_auth_diagnostics().await,
            ..payload
        })
    }

    /// Imports Google Takeout `watch-history.json` into local SQLite listening history.
    pub fn import_takeout_history(&self, raw_json: &str) -> Result<usize> {
        let songs =
            parse_takeout_watch_history(raw_json).map_err(crate::error::CoreError::InvalidState)?;
        let count = songs.len();
        for song in &songs {
            let _ = self.cache.db.record_play(song, 120.0);
        }
        Ok(count)
    }

    /// Returns user-configurable Taste Preferences persisted in SQLite.
    pub fn get_taste_preferences(&self) -> TastePreferences {
        self.cache
            .db
            .get_setting("taste_preferences_json")
            .and_then(|raw| serde_json::from_str::<TastePreferences>(&raw).ok())
            .unwrap_or_default()
    }

    /// Saves user-configurable Taste Preferences into SQLite.
    pub fn set_taste_preferences(&self, prefs: &TastePreferences) -> Result<()> {
        let raw = serde_json::to_string(prefs)
            .map_err(|e| crate::error::CoreError::InvalidState(e.to_string()))?;
        self.cache.db.set_setting("taste_preferences_json", &raw)?;
        Ok(())
    }

    /// Resets Taste Preferences back to defaults without deleting user playlists or auth.
    pub fn reset_taste_preferences(&self) -> Result<TastePreferences> {
        let defaults = TastePreferences::default();
        self.set_taste_preferences(&defaults)?;
        Ok(defaults)
    }

    pub async fn get_auth_diagnostics(&self) -> AuthDiagnostics {
        let auth = self.innertube.auth_state().await;
        let is_signed_in = auth.cookie.is_some();
        let (cookie_names, has_sapisid) = match auth.cookie.as_deref() {
            Some(c) => (cookie_key_names(c), extract_sapisid(c).is_some()),
            None => (Vec::new(), false),
        };
        let profile = self.cache.db.load_taste_profile().ok().flatten();
        let session_valid = if is_signed_in {
            profile.as_ref().map(|p| p.session_valid).unwrap_or(false)
        } else {
            false
        };
        let last_sync_at = profile.and_then(|p| p.last_synced_at);
        let last_error = self.last_auth_error.lock().await.clone();
        let keychain_status = self.keychain_status.lock().await.clone();

        AuthDiagnostics {
            is_signed_in,
            session_valid,
            cookie_key_names: cookie_names,
            has_sapisid,
            account_label: auth.account_name,
            auth_user: auth.auth_user,
            page_id: auth.page_id,
            history_count: self.history_count.load(Ordering::Relaxed),
            liked_songs_count: self.liked_songs_count.load(Ordering::Relaxed),
            liked_playlists_count: self.liked_playlists_count.load(Ordering::Relaxed),
            rdmm_count: self.rdmm_count.load(Ordering::Relaxed),
            last_sync_at,
            last_error,
            keychain_status,
        }
    }

    pub async fn check_session_valid(&self) -> bool {
        self.innertube.is_session_valid().await
    }

    pub async fn get_autoplay_diagnostics(&self) -> AutoPlayDiagnostics {
        self.last_autoplay_diag.lock().await.clone()
    }

    pub async fn get_sync_status(&self) -> SyncState {
        let diag = self.get_auth_diagnostics().await;
        if !diag.is_signed_in {
            return SyncState::SignedOutGuest;
        }
        if self.active_syncs.load(Ordering::Relaxed) > 0 {
            return SyncState::ConnectedSyncing;
        }
        if !diag.session_valid {
            return SyncState::NeedsReconnect {
                reason: diag
                    .last_error
                    .unwrap_or_else(|| "Session requires reconnect.".to_string()),
            };
        }
        let home_sections = self
            .home_sections_cache
            .lock()
            .await
            .as_ref()
            .map(|(_, s)| s.len())
            .unwrap_or(0);
        SyncState::ConnectedSynced {
            last_sync_ms: self.last_sync_ms.lock().await.unwrap_or(0),
            liked_count: diag.liked_songs_count,
            history_count: diag.history_count,
            playlists_count: diag.liked_playlists_count,
            home_sections,
            account_label: diag.account_label,
            auth_user: diag.auth_user.unwrap_or_else(|| "0".to_string()),
        }
    }

    pub async fn current_home_epoch(&self) -> u64 {
        self.home_epoch.load(Ordering::SeqCst)
    }

    /// Refreshes the full taste-synced Home experience: hero card + ranked personalized shelves +
    /// safe auth diagnostics (cookie key names only). Guarded by monotonic `home_epoch` and
    /// `account_scope_key` so stale guest responses can never overwrite authenticated views.
    pub async fn sync_home_taste(&self) -> Result<HomeSyncPayload> {
        let epoch = self.home_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        // Count concurrent requests and release on cancellation or early return.
        struct SyncGuard<'a>(&'a AtomicUsize);
        impl Drop for SyncGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::Relaxed);
            }
        }
        self.active_syncs.fetch_add(1, Ordering::Relaxed);
        let _guard = SyncGuard(&self.active_syncs);
        let ensure_current = || {
            if self.home_epoch.load(Ordering::SeqCst) == epoch {
                Ok(())
            } else {
                Err(crate::error::CoreError::InvalidState(
                    "Home sync superseded".into(),
                ))
            }
        };
        let auth = self.innertube.auth_state().await;
        let scope_key = account_scope_key(&auth);
        let has_cookie = auth.cookie.is_some();
        let has_sapisid = auth.cookie.as_deref().and_then(extract_sapisid).is_some();
        let has_sid = auth
            .cookie
            .as_deref()
            .map(|c| {
                let names = cookie_key_names(c);
                names
                    .iter()
                    .any(|n| matches!(n.as_str(), "SID" | "__Secure-1PSID" | "__Secure-3PSID"))
            })
            .unwrap_or(false);
        let has_page_id = auth
            .page_id
            .as_deref()
            .map(|p| !p.trim().is_empty())
            .unwrap_or(false);
        // Independent calls share one bounded wall-clock window. Keep partial successes.
        let (canary_valid, home_res, library) = tokio::join!(
            async {
                has_cookie
                    && tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        self.innertube.is_session_valid(),
                    )
                    .await
                    .unwrap_or(false)
            },
            sync_endpoint(self.innertube.home()),
            async {
                if !has_cookie {
                    return None;
                }
                Some(tokio::join!(
                    sync_endpoint(self.innertube.history()),
                    sync_endpoint(self.innertube.liked_songs()),
                    sync_endpoint(self.innertube.liked_playlists())
                ))
            }
        );
        ensure_current()?;
        let home_status = fetch_status(&home_res);
        let home_sections = home_res.unwrap_or_default();
        let mut remote_history: Vec<Song> = Vec::new();
        let mut liked_songs: Vec<Song> = Vec::new();
        let mut liked_playlists: Vec<BrowseSection> = Vec::new();
        let mut history_status = "skipped_no_cookie".to_string();
        let mut liked_status = "skipped_no_cookie".to_string();
        let mut playlists_status = "skipped_no_cookie".to_string();

        // Always attempt authenticated fetches when cookies are present — never let a single
        // `account_menu` canary quirk hide the user's real history, likes, or playlists.
        if let Some((hist, likes, pls)) = library {
            history_status = fetch_status(&hist);
            liked_status = fetch_status(&likes);
            playlists_status = fetch_status(&pls);
            if let Ok(h) = hist {
                remote_history = h;
            }
            if let Ok(l) = likes {
                liked_songs = l;
            }
            if let Ok(p) = pls {
                liked_playlists = p;
            }
        }
        let session_valid = canary_valid
            || !remote_history.is_empty()
            || !liked_songs.is_empty()
            || !liked_playlists.is_empty();

        ensure_current()?;
        // Persist authenticated results into the local library so Favorites and Recently played
        // reflect the real YouTube Music account. Guest/logged-out responses never touch rows.
        let mut persisted_liked = 0usize;
        let mut persisted_history = 0usize;
        if session_valid {
            if !liked_songs.is_empty() {
                match self.cache.db.mark_remote_liked(&liked_songs) {
                    Ok(n) => persisted_liked = n,
                    Err(e) => tracing::warn!("persisting remote liked songs failed: {e}"),
                }
            }
            if !remote_history.is_empty() {
                match self.cache.db.record_remote_history(&remote_history, 6) {
                    Ok(n) => persisted_history = n,
                    Err(e) => tracing::warn!("persisting remote history failed: {e}"),
                }
            }
        }

        self.history_count
            .store(remote_history.len(), Ordering::Relaxed);
        self.liked_songs_count
            .store(liked_songs.len(), Ordering::Relaxed);
        let playlist_item_count: usize = liked_playlists.iter().map(|s| s.items.len()).sum();
        self.liked_playlists_count
            .store(playlist_item_count, Ordering::Relaxed);

        // Why Home is falling back to the raw (guest/seasonal) feed. Always non-empty so silent
        // fallbacks are diagnosable from logcat without leaking any secret values.
        let fallback_reason = if !has_cookie {
            "no_cookie"
        } else if !session_valid {
            "session_invalid"
        } else if home_sections.is_empty() {
            "home_empty"
        } else {
            "none"
        };
        tracing::info!(
            "sync_home_taste diagnostics: auth_connected={has_cookie} has_sapisid={has_sapisid} has_sid={has_sid} auth_user={} has_page_id={has_page_id} canary_valid={canary_valid} session_valid={session_valid} home_status={home_status} home_sections={} liked_status={liked_status} liked_count={} history_status={history_status} history_count={} playlists_status={playlists_status} playlists_count={playlist_item_count} persisted_liked={persisted_liked} persisted_history={persisted_history} fallback_reason={fallback_reason}",
            auth.auth_user.as_deref().unwrap_or("none"),
            home_sections.len(),
            liked_songs.len(),
            remote_history.len(),
        );

        // Surface a signed-in-but-logged-out session instead of silently showing guest mixes.
        if has_cookie {
            let last_error = if session_valid {
                None
            } else {
                Some(format!(
                    "YouTube Music answered as signed out (home={home_status}, history={history_status}, liked={liked_status}, playlists={playlists_status}). Reconnect your YouTube Music account to refresh."
                ))
            };
            let mut error = self.last_auth_error.lock().await;
            ensure_current()?;
            *error = last_error;
        }

        let cache = self.cache.clone();
        let (profile, remote_history) = tokio::task::spawn_blocking(move || {
            let local = cache.db.list_tracks()?;
            let excluded = cache.db.list_excluded_artists()?;
            Ok::<_, crate::error::CoreError>((
                build_taste_profile(
                    &local,
                    &remote_history,
                    &excluded,
                    session_valid,
                    Utc::now(),
                ),
                remote_history,
            ))
        })
        .await
        .map_err(|_| {
            crate::error::CoreError::InvalidState("Profile worker interrupted".into())
        })??;
        ensure_current()?;
        let _ = self.cache.db.save_taste_profile(&profile);
        let seed_song = select_seed_song(&profile);
        let (hero_radio_tracks, artist_radio_shelves, rdmm_songs) = radio::shelves(
            self.innertube.clone(),
            seed_song.as_ref(),
            &profile.recent_tracks,
            has_cookie,
        )
        .await;
        ensure_current()?;
        self.rdmm_count.store(rdmm_songs.len(), Ordering::Relaxed);

        let prefs = self.get_taste_preferences();
        let now_epoch = Utc::now().timestamp();
        let mut adaptive_events = self
            .cache
            .db
            .list_taste_events(MAX_TASTE_EVENTS)
            .unwrap_or_default();

        // Suggestions are candidates, never evidence of listening.
        if adaptive_events.is_empty() && (!liked_songs.is_empty() || !remote_history.is_empty()) {
            let seeded = build_seed_events_from_remote(&liked_songs, &remote_history, now_epoch);
            ensure_current()?;
            self.cache.db.seed_empty_taste(&seeded)?;
            adaptive_events = self.cache.db.list_taste_events(MAX_TASTE_EVENTS)?;
        }

        let mut adaptive_snapshot = compute_adaptive_snapshot(&adaptive_events, now_epoch);
        if let Some(ref seed) = adaptive_snapshot.dominant_seed.clone() {
            let trans = self.cache.db.list_transitions_from(&seed.id, 12);
            apply_transition_boosts(&mut adaptive_snapshot, &trans);
        }

        // Real candidate generation: blend hero radio mix + artist radio shelves + transitions
        let mut discovery_tracks: Vec<Song> = hero_radio_tracks.clone();
        for (_, ts) in &artist_radio_shelves {
            for s in ts {
                if !discovery_tracks.iter().any(|d| d.id == s.id) {
                    discovery_tracks.push(s.clone());
                }
            }
        }

        let featured =
            resolve_featured_selection(&profile, &home_sections, hero_radio_tracks, seed_song);
        let base_sections = build_personalized_home_sections(
            &profile,
            &remote_history,
            &liked_songs,
            &liked_playlists,
            &home_sections,
            artist_radio_shelves,
        );
        let mut sections =
            if prefs.home_recommendation_mode != RecommendationMode::ExactYoutubeOrder {
                let excl_tracks_set: HashSet<String> =
                    profile.excluded_track_ids.iter().cloned().collect();
                let excl_artists_set: HashSet<String> = profile
                    .excluded_artist_names
                    .iter()
                    .map(|a| a.to_lowercase())
                    .collect();
                let mut reels_shelves = build_reels_home_shelves(
                    &profile.recent_tracks,
                    &remote_history,
                    &liked_songs,
                    &discovery_tracks,
                    &adaptive_snapshot,
                    &excl_tracks_set,
                    &excl_artists_set,
                    prefs.home_recommendation_mode,
                );
                for sec in base_sections {
                    if !reels_shelves.iter().any(|r| r.title == sec.title)
                        && sec.title != "Quick Picks · Listen Again"
                    {
                        reels_shelves.push(sec);
                    }
                }
                if reels_shelves.is_empty() {
                    home_sections.clone()
                } else {
                    reels_shelves
                }
            } else {
                base_sections
            };

        // Surface real YouTube `RDMM` My Mix directly on Home & Explore when signed in!
        if !rdmm_songs.is_empty() {
            let rdmm_shelf = BrowseSection {
                title: "Your YouTube My Mix (RDMM)".to_string(),
                items: rdmm_songs
                    .iter()
                    .take(15)
                    .cloned()
                    .map(|song| crate::models::BrowseItem::Song { song })
                    .collect(),
            };
            if !sections.iter().any(|s| s.title == rdmm_shelf.title) {
                let insert_at = usize::from(!sections.is_empty());
                sections.insert(insert_at, rdmm_shelf);
            }
        }

        // Compute top languages from real synced graph for diagnostics & Explore ordering.
        let mut lang_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for s in liked_songs
            .iter()
            .chain(remote_history.iter())
            .chain(rdmm_songs.iter())
            .take(100)
        {
            let l = detect_track_language(&s.title, &s.artist);
            if l != TrackLanguage::Unknown {
                *lang_counts.entry(l.as_str().to_string()).or_insert(0) += 1;
            }
        }
        let mut lang_pairs: Vec<(String, usize)> = lang_counts.into_iter().collect();
        lang_pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let top_languages: Vec<String> = lang_pairs.into_iter().take(3).map(|(k, _)| k).collect();

        // Build personalized Explore shelves immediately during Home sync so Mobile & Desktop
        // Explore update with zero guest placeholder flash after login.
        let mut explore_shelves: Vec<BrowseSection> = Vec::new();
        if session_valid {
            if !rdmm_songs.is_empty() {
                explore_shelves.push(BrowseSection {
                    title: "Your YouTube My Mix (RDMM)".to_string(),
                    items: rdmm_songs
                        .iter()
                        .take(15)
                        .cloned()
                        .map(|song| crate::models::BrowseItem::Song { song })
                        .collect(),
                });
            }
            if !liked_songs.is_empty() {
                explore_shelves.push(BrowseSection {
                    title: "More Like Your Favorites".to_string(),
                    items: liked_songs
                        .iter()
                        .take(15)
                        .cloned()
                        .map(|song| crate::models::BrowseItem::Song { song })
                        .collect(),
                });
            }
            if !discovery_tracks.is_empty() {
                explore_shelves.push(BrowseSection {
                    title: "Fresh Picks For Your Taste".to_string(),
                    items: discovery_tracks
                        .iter()
                        .take(15)
                        .cloned()
                        .map(|song| crate::models::BrowseItem::Song { song })
                        .collect(),
                });
            }
        }

        let diagnostics = self.get_auth_diagnostics().await;
        {
            let mut selection = self.featured_selection.lock().await;
            let mut home = self.home_sections_cache.lock().await;
            let mut last_sync = self.last_sync_ms.lock().await;
            ensure_current()?;
            *selection = Some(featured.clone());
            *home = Some((scope_key.clone(), sections.clone()));
            *last_sync = Some(Utc::now().timestamp_millis());
        }

        Ok(HomeSyncPayload {
            featured,
            sections,
            explore_shelves,
            top_languages,
            diagnostics,
            epoch,
            account_scope: scope_key,
        })
    }

    pub async fn sync_taste_now(&self) -> Result<FeaturedSelection> {
        Ok(self.sync_home_taste().await?.featured)
    }

    pub async fn get_home_sections_cached(&self) -> Vec<BrowseSection> {
        let active_scope = account_scope_key(&self.innertube.auth_state().await);
        if let Some((cached_scope, cached)) = self.home_sections_cache.lock().await.clone() {
            if cached_scope == active_scope {
                return cached;
            }
        }
        let local_tracks = self.cache.db.list_tracks().unwrap_or_default();
        let excluded_artists = self.cache.db.list_excluded_artists().unwrap_or_default();
        let profile = build_taste_profile(&local_tracks, &[], &excluded_artists, false, Utc::now());
        if !profile.recent_tracks.is_empty() {
            return build_personalized_home_sections(&profile, &[], &[], &[], &[], Vec::new());
        }
        self.innertube.home().await.unwrap_or_default()
    }

    pub async fn get_featured_selection(&self) -> FeaturedSelection {
        if let Some(cached) = self.featured_selection.lock().await.clone() {
            return cached;
        }
        // Build instant local-only preview without network blocking if not synced yet
        let local_tracks = self.cache.db.list_tracks().unwrap_or_default();
        let excluded_artists = self.cache.db.list_excluded_artists().unwrap_or_default();
        let session_valid = self
            .cache
            .db
            .load_taste_profile()
            .ok()
            .flatten()
            .map(|p| p.session_valid)
            .unwrap_or(false);
        let profile = build_taste_profile(
            &local_tracks,
            &[],
            &excluded_artists,
            session_valid,
            Utc::now(),
        );
        let seed_song = select_seed_song(&profile);
        resolve_featured_selection(&profile, &[], Vec::new(), seed_song)
    }

    pub async fn get_taste_profile(&self) -> Result<TasteProfile> {
        if let Some(saved) = self.cache.db.load_taste_profile()? {
            return Ok(saved);
        }
        let local_tracks = self.cache.db.list_tracks().unwrap_or_default();
        let excluded_artists = self.cache.db.list_excluded_artists().unwrap_or_default();
        Ok(build_taste_profile(
            &local_tracks,
            &[],
            &excluded_artists,
            false,
            Utc::now(),
        ))
    }

    pub async fn exclude_artist(&self, artist_name: &str) -> Result<FeaturedSelection> {
        self.cache.db.exclude_artist(artist_name)?;
        self.sync_taste_now().await
    }

    // --- InnerTube Discovery & Browse ---

    pub async fn search(
        &self,
        query: &str,
        filter: SearchFilter,
        custom_params: Option<&str>,
    ) -> Result<SearchPage> {
        self.innertube.search(query, filter, custom_params).await
    }

    pub async fn search_suggestions(&self, query: &str) -> Result<Vec<String>> {
        self.innertube.suggestions(query).await
    }

    pub async fn home(&self) -> Result<Vec<BrowseSection>> {
        self.innertube.home().await
    }

    pub async fn explore(&self) -> Result<Vec<BrowseSection>> {
        Ok(self.explore_personalized().await?.sections)
    }

    pub async fn explore_personalized(&self) -> Result<ExploreSyncPayload> {
        let epoch = self.home_epoch.load(Ordering::SeqCst);
        let auth = self.innertube.auth_state().await;
        let scope_key = account_scope_key(&auth);
        let has_cookie = auth.cookie.is_some();
        let raw = self.innertube.explore().await?;
        let (likes, pls) = if has_cookie {
            let (l, p) = tokio::join!(
                self.innertube.liked_songs(),
                self.innertube.liked_playlists()
            );
            (l.unwrap_or_default(), p.unwrap_or_default())
        } else {
            (Vec::new(), Vec::new())
        };
        let profile = self.get_taste_profile().await.unwrap_or_default();
        let mut payload = build_personalized_explore(&profile, &raw, &likes, &pls);
        payload.epoch = epoch;
        payload.account_scope = scope_key;
        Ok(payload)
    }

    pub async fn set_autoplay_similar_songs(&self, enabled: bool) -> PlaybackStateEvent {
        self.autoplay_similar_songs.store(enabled, Ordering::SeqCst);
        let _ = self
            .cache
            .db
            .set_bool_setting(AUTOPLAY_SETTING_KEY, enabled);
        self.snapshot().await
    }

    pub fn get_autoplay_similar_songs(&self) -> bool {
        self.autoplay_similar_songs.load(Ordering::SeqCst)
    }

    pub async fn set_repeat_mode(&self, mode: RepeatMode) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let next_changed = {
            let mut q = self.queue.lock().await;
            let prev_mode = q.repeat_mode;
            if prev_mode == mode {
                false
            } else {
                let prev_next = q.peek_next_track().map(|s| s.id.clone());
                q.repeat_mode = mode;
                q.bump_rev();
                let at_end = q.manual_queue.is_empty() && q.index + 1 >= q.items.len();
                let changed = mode == RepeatMode::One
                    || prev_mode == RepeatMode::One
                    || (at_end && (mode == RepeatMode::All || prev_mode == RepeatMode::All))
                    || prev_next != q.peek_next_track().map(|s| s.id.clone());
                if changed {
                    q.next_prepared = None;
                }
                changed
            }
        };
        if next_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            if mode != RepeatMode::One {
                self.spawn_prefetch_next(gen, token).await;
            }
        }
        self.snapshot().await
    }

    pub async fn toggle_shuffle(&self) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let next_changed = {
            let mut q = self.queue.lock().await;
            let prev_next = q.peek_next_track().map(|s| s.id.clone());
            q.shuffle_enabled = !q.shuffle_enabled;
            if let Some(current) = q.items.get(q.index).cloned() {
                if q.shuffle_enabled && q.items.len() > 2 {
                    let mut rest: Vec<Song> = q
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != q.index)
                        .map(|(_, s)| s.clone())
                        .collect();
                    // Deterministic time-seeded Fisher-Yates shuffle without adding rand dependency
                    let mut seed = Utc::now().timestamp_nanos_opt().unwrap_or(1) as u64;
                    for i in (1..rest.len()).rev() {
                        seed = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        let j = (seed as usize) % (i + 1);
                        rest.swap(i, j);
                    }
                    let mut new_items = Vec::with_capacity(rest.len() + 1);
                    new_items.push(current);
                    new_items.extend(rest);
                    q.items = new_items;
                    q.index = 0;
                } else if !q.shuffle_enabled && !q.original_items.is_empty() {
                    let orig = q.original_items.clone();
                    let pos = orig.iter().position(|s| s.id == current.id).unwrap_or(0);
                    q.items = orig;
                    q.index = pos;
                }
            }
            q.bump_rev();
            let new_next = q.peek_next_track().map(|s| s.id.clone());
            if prev_next != new_next {
                q.next_prepared = None;
                true
            } else {
                false
            }
        };
        if next_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            self.spawn_prefetch_next(gen, token).await;
        }
        self.snapshot().await
    }

    pub async fn browse_page(
        &self,
        kind: RefKind,
        id: &str,
        params: Option<&str>,
    ) -> Result<BrowsePage> {
        self.innertube.browse_ref(kind, id, params).await
    }

    // --- Lyrics ---

    pub async fn fetch_lyrics(&self, song: &Song) -> Result<Vec<LyricLine>> {
        self.lyrics.fetch_for_song(song).await
    }

    pub async fn search_lyrics_manual(
        &self,
        title: &str,
        artist: &str,
        duration_secs: u32,
    ) -> Result<Vec<LyricLine>> {
        self.lyrics
            .search_manual(title, artist, duration_secs)
            .await
    }

    // --- Playback Queue & Two-Deck AutoMix Transport ---

    fn record_taste_signal(&self, song: &Song, signal: TasteSignalKind) {
        let now = Utc::now().timestamp();
        let _ = self
            .cache
            .db
            .record_taste_event(&TasteEvent::new(song, signal, None, now));
    }

    /// Boosts a track and adds it to the active session seed vector ("More like this").
    pub fn more_like_this(&self, song: &Song) {
        self.record_taste_signal(song, TasteSignalKind::MoreLikeThis);
    }

    /// Resets ONLY behavioral taste events, weights, transitions, and cooldowns.
    /// Leaves YouTube Music login, playlists, likes, and offline downloads untouched.
    pub async fn reset_taste_profile(&self) -> Result<()> {
        self.cache.db.reset_taste_profile()?;
        self.home_epoch.fetch_add(1, Ordering::SeqCst);
        *self.featured_selection.lock().await = None;
        *self.home_sections_cache.lock().await = None;
        Ok(())
    }

    /// Exports a compact, secret-free taste summary (top 50 weights + mode + timestamp).
    pub fn export_compact_taste(&self) -> CompactTasteExport {
        let prefs = self.get_taste_preferences();
        CompactTasteExport {
            weights: self.cache.db.export_compact_taste_weights(50),
            recommendation_mode: prefs.home_recommendation_mode,
            updated_at_ms: Utc::now().timestamp_millis(),
        }
    }

    pub fn perf_snapshot(&self) -> PerfSnapshot {
        self.metrics.snapshot(self.audio.underrun_count())
    }

    pub fn tick_notify(&self) -> Arc<tokio::sync::Notify> {
        self.coordinator.tick_notify()
    }

    pub async fn telemetry_snapshot(&self) -> PlaybackTelemetryEvent {
        let (duration_hint, buffer_ratio) = {
            let q = self.queue.lock().await;
            let dur = q.current_track().map(|t| t.duration as f64).unwrap_or(0.0);
            let br = q
                .current_prepared
                .as_ref()
                .and_then(|p| p.progressive.as_ref())
                .map(|b| b.buffer_ratio())
                .unwrap_or_else(|| {
                    if q.current_prepared.is_some() {
                        1.0
                    } else {
                        0.0
                    }
                });
            (dur, br)
        };
        let status = self.audio.status_snapshot();
        let phase = self.coordinator.phase();
        PlaybackTelemetryEvent {
            seq: self.coordinator.next_seq(),
            core_epoch: self.coordinator.core_epoch().to_string(),
            generation: self.coordinator.current_gen(),
            position_sec: status.position_sec,
            duration_sec: if status.duration_sec > 0.0 {
                status.duration_sec
            } else {
                duration_hint
            },
            rms_amplitude: status.rms_amplitude,
            beat_pulse: status.beat_pulse,
            is_playing: status.is_playing
                && status.output_ready
                && matches!(phase, PlaybackPhase::Playing | PlaybackPhase::Transitioning),
            is_mixing: status.is_mixing,
            buffer_ratio,
            phase,
        }
    }

    fn flush_previous_track_signal_async(&self, prev: Option<(Song, f64, PlaybackOutcome)>) {
        let Some((prev_song, listened_sec, outcome)) = prev else {
            return;
        };
        let db = self.cache.db.clone();
        tokio::task::spawn_blocking(move || {
            let now = Utc::now().timestamp();
            if let Some(sig) =
                TasteSignalKind::from_playback_outcome(outcome, listened_sec, prev_song.duration)
            {
                let _ = db.record_taste_event(&TasteEvent::new(&prev_song, sig, None, now));
            }
        });
    }

    fn record_transition_async(&self, from_id: String, to_id: String) {
        if from_id == to_id {
            return;
        }
        let db = self.cache.db.clone();
        tokio::task::spawn_blocking(move || {
            let now = Utc::now().timestamp();
            let _ = db.record_transition(&from_id, &to_id, now);
        });
    }

    fn record_replay_signal_async(&self, song: Song) {
        let db = self.cache.db.clone();
        tokio::task::spawn_blocking(move || {
            let now_ts = Utc::now().timestamp();
            if db.has_positive_event_within(&song.id, 1, now_ts) {
                let _ = db.record_taste_event(&TasteEvent::new(
                    &song,
                    TasteSignalKind::Replay1h,
                    None,
                    now_ts,
                ));
            } else if db.has_positive_event_within(&song.id, 24, now_ts) {
                let _ = db.record_taste_event(&TasteEvent::new(
                    &song,
                    TasteSignalKind::Replay24h,
                    None,
                    now_ts,
                ));
            }
        });
    }

    pub async fn play_queue(
        &self,
        songs: Vec<Song>,
        start_index: usize,
    ) -> Result<PlaybackStateEvent> {
        let ack_t0 = std::time::Instant::now();
        if songs.is_empty() {
            return Ok(self.snapshot().await);
        }
        let idx = start_index.min(songs.len() - 1);
        let target_song = songs[idx].clone();
        let guard = self.queue.lock().await;
        let (gen, token) = self
            .coordinator
            .begin_selection(Some(target_song.id.clone()));
        self.audio.stop();
        let (prev, seed_for_autoplay) = {
            let mut q = guard;
            if !self.coordinator.is_current(gen) || token.is_cancelled() {
                drop(q);
                return Ok(self.snapshot().await);
            }
            let prev = q.current_track().cloned().map(|s| {
                let outcome = if q.last_error.is_some() {
                    PlaybackOutcome::Failure
                } else if q.is_loading || q.listened_accum_sec < 3.0 {
                    PlaybackOutcome::RapidBrowse
                } else {
                    PlaybackOutcome::IntentionalSkip
                };
                (s, q.listened_accum_sec, outcome)
            });
            if let Some((ref prev_song, prev_listened, prev_outcome)) = prev {
                if prev_listened >= 3.0 {
                    push_recent_played_song(&mut q.recent_played_ids, prev_song);
                }
                q.pending_transition_from =
                    if prev_listened >= 25.0 && prev_outcome != PlaybackOutcome::Failure {
                        Some(prev_song.id.clone())
                    } else {
                        None
                    };
            } else {
                q.pending_transition_from = None;
            }
            q.original_items = songs.clone();
            let is_single = songs.len() == 1;
            q.items = songs;
            q.active_manual_track = None;
            q.index = idx;
            q.current_prepared = None;
            q.next_prepared = None;
            q.is_loading = true;
            q.autoplay_finding = false;
            if is_single
                && q.repeat_mode == RepeatMode::Off
                && self.autoplay_similar_songs.load(Ordering::SeqCst)
            {
                q.mix_title = Some(format!("Mix - {}", target_song.title));
                q.mix_subtitle = Some("Personalized mix made for your taste".to_string());
                q.mix_source_label = Some("Building mix...".to_string());
            } else {
                q.mix_title = None;
                q.mix_subtitle = None;
                q.mix_source_label = None;
            }
            q.last_error = None;
            q.listened_accum_sec = 0.0;
            q.play_recorded_for_current = false;
            q.replay_recorded_for_current = false;
            q.reset_progress_tracking(0.0);
            q.bump_rev();
            let rem = q.items.len().saturating_sub(q.index + 1) + q.manual_queue.len();
            let seed = if should_trigger_autoplay(
                rem,
                self.autoplay_similar_songs.load(Ordering::SeqCst),
                q.repeat_mode,
            ) {
                q.items
                    .last()
                    .or_else(|| q.current_track())
                    .map(|s| s.id.clone())
            } else {
                None
            };
            (prev, seed)
        };
        let coord_ack_ms = ack_t0.elapsed().as_secs_f64() * 1000.0;
        // P0 launches immediately with zero synchronous SQLite taste writes or AutoPlay contention.
        self.spawn_load_current_and_prefetch(gen, token.clone(), coord_ack_ms)
            .await;
        self.flush_previous_track_signal_async(prev);
        if let Some(seed_id) = seed_for_autoplay {
            self.spawn_up_next_mix(gen, token, seed_id, true).await;
        }
        Ok(self.snapshot().await)
    }

    pub async fn play_song(&self, song: Song) -> Result<PlaybackStateEvent> {
        let ack_t0 = std::time::Instant::now();
        let guard = self.queue.lock().await;
        let (gen, token) = self.coordinator.begin_selection(Some(song.id.clone()));
        self.audio.stop();
        let (prev, should_prefetch_radio) = {
            let mut q = guard;
            if !self.coordinator.is_current(gen) || token.is_cancelled() {
                drop(q);
                return Ok(self.snapshot().await);
            }
            let prev = q.current_track().cloned().map(|s| {
                let outcome = if q.last_error.is_some() {
                    PlaybackOutcome::Failure
                } else if q.is_loading || q.listened_accum_sec < 3.0 {
                    PlaybackOutcome::RapidBrowse
                } else {
                    PlaybackOutcome::IntentionalSkip
                };
                (s, q.listened_accum_sec, outcome)
            });
            if let Some((ref prev_song, prev_listened, prev_outcome)) = prev {
                if prev_listened >= 3.0 {
                    push_recent_played_song(&mut q.recent_played_ids, prev_song);
                }
                q.pending_transition_from =
                    if prev_listened >= 25.0 && prev_outcome != PlaybackOutcome::Failure {
                        Some(prev_song.id.clone())
                    } else {
                        None
                    };
            } else {
                q.pending_transition_from = None;
            }
            q.items = vec![song.clone()];
            q.original_items = vec![song.clone()];
            q.active_manual_track = None;
            q.index = 0;
            q.current_prepared = None;
            q.next_prepared = None;
            q.is_loading = true;
            q.autoplay_finding = false;
            let do_radio = q.repeat_mode == RepeatMode::Off
                && self.autoplay_similar_songs.load(Ordering::SeqCst);
            if do_radio {
                q.mix_title = Some(format!("Mix - {}", song.title));
                q.mix_subtitle = Some("Personalized mix made for your taste".to_string());
                q.mix_source_label = Some("Building mix...".to_string());
            } else {
                q.mix_title = None;
                q.mix_subtitle = None;
                q.mix_source_label = None;
            }
            q.last_error = None;
            q.listened_accum_sec = 0.0;
            q.play_recorded_for_current = false;
            q.replay_recorded_for_current = false;
            q.reset_progress_tracking(0.0);
            q.bump_rev();
            (prev, do_radio)
        };
        let coord_ack_ms = ack_t0.elapsed().as_secs_f64() * 1000.0;
        self.spawn_load_current_and_prefetch(gen, token.clone(), coord_ack_ms)
            .await;
        self.flush_previous_track_signal_async(prev);
        if should_prefetch_radio {
            self.spawn_up_next_mix(gen, token, song.id, true).await;
        }
        Ok(self.snapshot().await)
    }

    /// Inserts a track at the FRONT of the manual priority queue (`Next in queue`).
    pub async fn play_next(&self, song: Song) -> PlaybackStateEvent {
        self.record_taste_signal(&song, TasteSignalKind::QueueAdd);
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let (head_changed, has_current) = {
            let mut q = self.queue.lock().await;
            let prev_next = q.peek_next_track().map(|s| s.id.clone());
            q.manual_queue.retain(|s| s.id != song.id);
            q.manual_queue.insert(0, song);
            q.bump_rev();
            let changed = prev_next != q.peek_next_track().map(|s| s.id.clone());
            if changed {
                q.next_prepared = None;
            }
            (changed, q.current_prepared.is_some())
        };
        if head_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            if has_current {
                self.spawn_prefetch_next(gen, token).await;
            }
        }
        self.snapshot().await
    }

    /// Appends a track to the END of the manual priority queue (`Next in queue`).
    pub async fn add_to_queue(&self, song: Song) -> PlaybackStateEvent {
        self.record_taste_signal(&song, TasteSignalKind::QueueAdd);
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let (head_changed, has_current) = {
            let mut q = self.queue.lock().await;
            let prev_next = q.peek_next_track().map(|s| s.id.clone());
            q.manual_queue.retain(|s| s.id != song.id);
            q.manual_queue.push(song);
            q.bump_rev();
            let changed = prev_next != q.peek_next_track().map(|s| s.id.clone());
            if changed {
                q.next_prepared = None;
            }
            (changed, q.current_prepared.is_some())
        };
        if head_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            if has_current {
                self.spawn_prefetch_next(gen, token).await;
            }
        }
        self.snapshot().await
    }

    /// Clears manual priority queue additions WITHOUT stopping the current song or losing `Up Next`.
    pub async fn clear_manual_queue(&self) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let had_manual = {
            let mut q = self.queue.lock().await;
            if q.manual_queue.is_empty() {
                false
            } else {
                q.manual_queue.clear();
                q.next_prepared = None;
                q.bump_rev();
                true
            }
        };
        if had_manual {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            self.spawn_prefetch_next(gen, token).await;
        }
        self.snapshot().await
    }

    pub async fn remove_manual_queue_at(&self, idx: usize) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let head_changed = {
            let mut q = self.queue.lock().await;
            if idx < q.manual_queue.len() {
                q.manual_queue.remove(idx);
                q.bump_rev();
                if idx == 0 {
                    q.next_prepared = None;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if head_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            self.spawn_prefetch_next(gen, token).await;
        }
        self.snapshot().await
    }

    pub async fn move_manual_queue(&self, from: usize, to: usize) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let head_changed = {
            let mut q = self.queue.lock().await;
            let len = q.manual_queue.len();
            if from < len && to < len && from != to {
                let item = q.manual_queue.remove(from);
                q.manual_queue.insert(to, item);
                q.bump_rev();
                if from == 0 || to == 0 {
                    q.next_prepared = None;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if head_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            self.spawn_prefetch_next(gen, token).await;
        }
        self.snapshot().await
    }

    pub async fn remove_up_next_at(&self, context_index: usize) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let token = self.coordinator.active_token();
        let next_changed = {
            let mut q = self.queue.lock().await;
            if context_index < q.items.len() && context_index != q.index {
                let prev_next = q.peek_next_track().map(|s| s.id.clone());
                let removed = q.items.remove(context_index);
                if let Some(orig_pos) = q.original_items.iter().position(|s| s.id == removed.id) {
                    q.original_items.remove(orig_pos);
                }
                if context_index < q.index {
                    q.index = q.index.saturating_sub(1);
                }
                q.bump_rev();
                if prev_next != q.peek_next_track().map(|s| s.id.clone()) {
                    q.next_prepared = None;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if next_changed {
            self.coordinator.cancel_prefetch();
            self.audio.cancel_scheduled();
            self.spawn_prefetch_next(gen, token).await;
        }
        self.snapshot().await
    }

    fn output_phase(&self) -> PlaybackPhase {
        if !self.coordinator.desired_playing() {
            PlaybackPhase::Paused
        } else if self.audio.status_snapshot().output_ready {
            PlaybackPhase::Playing
        } else {
            PlaybackPhase::Buffering
        }
    }

    /// Idempotent play/pause control suitable for OS media controls and UI toggles.
    pub async fn set_playing(&self, playing: bool) -> Result<PlaybackStateEvent> {
        let mut q = self.queue.lock().await;
        let gen = self.coordinator.current_gen();
        self.coordinator.set_desired_playing(playing);
        if playing {
            self.audio.resume();
            if self.audio.is_playing() {
                self.coordinator
                    .set_phase_if_current(gen, self.output_phase());
            }
        } else {
            self.audio.pause();
            q.last_progress_instant = None;
            let phase = self.coordinator.phase();
            if phase != PlaybackPhase::Idle && phase != PlaybackPhase::Failed {
                self.coordinator
                    .set_phase_if_current(gen, PlaybackPhase::Paused);
            }
        }
        drop(q);
        Ok(self.snapshot().await)
    }

    pub async fn toggle_play_pause(&self) -> PlaybackStateEvent {
        let currently_loading_and_wanted = {
            let is_loading = self.queue.lock().await.is_loading;
            is_loading && self.coordinator.desired_playing()
        };
        let want_play = !self.audio.is_playing() && !currently_loading_and_wanted;
        let _ = self.set_playing(want_play).await;
        self.snapshot().await
    }

    pub async fn seek(&self, seconds: f64) -> PlaybackStateEvent {
        let gen = self.coordinator.current_gen();
        let was_playing = self.audio.is_playing();
        let want_playing = if was_playing {
            true
        } else {
            self.coordinator.desired_playing()
        };
        self.coordinator
            .set_phase_if_current(gen, PlaybackPhase::Seeking);
        self.audio.seek(seconds);
        let mut q = self.queue.lock().await;
        q.reset_progress_tracking(seconds);
        if let (Some(cur), Some(nxt)) = (q.current_prepared.as_ref(), q.next_prepared.as_ref()) {
            if self.audio.mixer_config().automix_enabled {
                let xfade = self.audio.engineer_params().crossfade_sec;
                let plan =
                    plan_transition_with_crossfade(&cur.analysis, &nxt.analysis, seconds, xfade);
                self.audio.schedule_next(nxt, plan);
            }
        }
        drop(q);
        self.coordinator.set_desired_playing(want_playing);
        self.coordinator.set_phase_if_current(
            gen,
            if want_playing {
                self.output_phase()
            } else {
                PlaybackPhase::Paused
            },
        );
        self.snapshot().await
    }

    pub async fn next_track(&self) -> Result<PlaybackStateEvent> {
        self.next_track_inner(false).await
    }

    async fn next_track_natural(&self) -> Result<PlaybackStateEvent> {
        self.next_track_inner(true).await
    }

    async fn next_track_inner(&self, is_natural_finish: bool) -> Result<PlaybackStateEvent> {
        let ack_t0 = std::time::Instant::now();
        // Queue mutation, selection generation and audio handoff share a single
        // critical section. Never await IO or a snapshot inside it.
        let mut q = self.queue.lock().await;
        if let Some(swapped_id) = self.audio.cut_to_scheduled() {
            let (gen, token) = self.coordinator.begin_selection(Some(swapped_id.clone()));
            let (prev_info, seed_for_autoplay) = {
                let prev = q.current_track().cloned().map(|s| {
                    let outcome = if is_natural_finish {
                        PlaybackOutcome::Completed
                    } else if q.last_error.is_some() {
                        PlaybackOutcome::Failure
                    } else if q.is_loading || q.listened_accum_sec < 3.0 {
                        PlaybackOutcome::RapidBrowse
                    } else {
                        PlaybackOutcome::IntentionalSkip
                    };
                    (s, q.listened_accum_sec, outcome)
                });
                if let Some((ref prev_song, prev_listened, prev_outcome)) = prev {
                    if prev_listened >= 3.0 {
                        push_recent_played_song(&mut q.recent_played_ids, prev_song);
                    }
                    q.pending_transition_from =
                        if prev_listened >= 25.0 && prev_outcome != PlaybackOutcome::Failure {
                            Some(prev_song.id.clone())
                        } else {
                            None
                        };
                } else {
                    q.pending_transition_from = None;
                }
                if q.manual_queue.first().map(|s| s.id.as_str()) == Some(swapped_id.as_str()) {
                    let m = q.manual_queue.remove(0);
                    q.active_manual_track = Some(m);
                } else if let Some(pos) = q.items.iter().position(|s| s.id == swapped_id) {
                    q.active_manual_track = None;
                    q.index = pos;
                    q.trim_played_prefix();
                }
                q.current_prepared = q.next_prepared.take();
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
                q.replay_recorded_for_current = false;
                q.reset_progress_tracking(0.0);
                q.bump_rev();
                let rem = q.items.len().saturating_sub(q.index + 1) + q.manual_queue.len();
                let seed = if should_trigger_autoplay(
                    rem,
                    self.autoplay_similar_songs.load(Ordering::SeqCst),
                    q.repeat_mode,
                ) {
                    q.items
                        .last()
                        .or_else(|| q.current_track())
                        .map(|s| s.id.clone())
                } else {
                    None
                };
                drop(q);
                (prev, seed)
            };
            self.coordinator
                .set_phase_if_current(gen, self.output_phase());
            self.flush_previous_track_signal_async(prev_info);
            self.spawn_prefetch_next(gen, token.clone()).await;
            if let Some(seed_id) = seed_for_autoplay {
                self.spawn_up_next_mix(gen, token, seed_id, true).await;
            }
            return Ok(self.snapshot().await);
        }

        // Capture skipped track metadata and target_id inside the single first lock.
        let (advanced, replay_one, target_id, empty_queue_seed, bg_autoplay_seed, prev_skipped) = {
            if q.repeat_mode == RepeatMode::One && q.current_track().is_some() {
                (false, true, None, None, None, None)
            } else {
                let prev_info = q.current_track().cloned().map(|s| {
                    let outcome = if q.last_error.is_some() {
                        PlaybackOutcome::Failure
                    } else if is_natural_finish {
                        PlaybackOutcome::Completed
                    } else if q.is_loading || q.listened_accum_sec < 3.0 {
                        PlaybackOutcome::RapidBrowse
                    } else {
                        PlaybackOutcome::IntentionalSkip
                    };
                    (
                        s,
                        q.listened_accum_sec,
                        outcome,
                        q.play_recorded_for_current,
                    )
                });
                let mut did_advance = false;
                if !q.manual_queue.is_empty() {
                    let next_manual = q.manual_queue.remove(0);
                    q.active_manual_track = Some(next_manual);
                    did_advance = true;
                } else if q.index + 1 < q.items.len() {
                    q.active_manual_track = None;
                    q.index += 1;
                    q.trim_played_prefix();
                    did_advance = true;
                } else if q.repeat_mode == RepeatMode::All && !q.items.is_empty() {
                    q.active_manual_track = None;
                    q.index = 0;
                    did_advance = true;
                }

                if did_advance {
                    if let Some((ref prev_song, prev_listened, prev_outcome, _)) = prev_info {
                        if prev_listened >= 3.0 {
                            push_recent_played_song(&mut q.recent_played_ids, prev_song);
                        }
                        q.pending_transition_from =
                            if prev_listened >= 25.0 && prev_outcome != PlaybackOutcome::Failure {
                                Some(prev_song.id.clone())
                            } else {
                                None
                            };
                    } else {
                        q.pending_transition_from = None;
                    }
                    q.bump_rev();
                }

                let autoplay_on = self.autoplay_similar_songs.load(Ordering::SeqCst)
                    && q.repeat_mode == RepeatMode::Off;
                if !did_advance && autoplay_on {
                    let seed = q.current_track().cloned();
                    if seed.is_some() {
                        q.autoplay_finding = true;
                        q.bump_rev();
                    }
                    (false, false, None, seed, None, prev_info)
                } else {
                    let tid = if did_advance {
                        q.current_track().map(|s| s.id.clone())
                    } else {
                        None
                    };
                    let rem = q.items.len().saturating_sub(q.index + 1) + q.manual_queue.len();
                    let bg_seed = if should_trigger_autoplay(
                        rem,
                        self.autoplay_similar_songs.load(Ordering::SeqCst),
                        q.repeat_mode,
                    ) {
                        q.items
                            .last()
                            .or_else(|| q.current_track())
                            .map(|s| s.id.clone())
                    } else {
                        None
                    };
                    (did_advance, false, tid, None, bg_seed, prev_info)
                }
            }
        };

        if replay_one {
            drop(q);
            return Ok(self.seek(0.0).await);
        }

        if advanced {
            let (gen, token) = self.coordinator.begin_selection(target_id);
            self.audio.stop();
            {
                q.is_loading = true;
                q.autoplay_finding = false;
                q.last_error = None;
                q.current_prepared = None;
                q.next_prepared = None;
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
                q.replay_recorded_for_current = false;
                q.reset_progress_tracking(0.0);
            }
            drop(q);
            let coord_ack_ms = ack_t0.elapsed().as_secs_f64() * 1000.0;
            self.spawn_load_current_and_prefetch(gen, token.clone(), coord_ack_ms)
                .await;

            // Record skip & Tier-2 rerank strictly against the ACTUAL skipped track, asynchronously.
            if let Some((skipped, listened, outcome, played)) = prev_skipped {
                if outcome == PlaybackOutcome::IntentionalSkip && !played {
                    let db_skip = self.cache.db.clone();
                    let skipped_c = skipped.clone();
                    tokio::task::spawn_blocking(move || {
                        let _ = db_skip.record_skip(&skipped_c);
                    });
                }
                self.flush_previous_track_signal_async(Some((skipped.clone(), listened, outcome)));
                if outcome == PlaybackOutcome::IntentionalSkip {
                    if let Some(TasteSignalKind::EarlySkip | TasteSignalKind::InstantSkip) =
                        TasteSignalKind::from_playback_outcome(outcome, listened, skipped.duration)
                    {
                        let queue_r = self.queue.clone();
                        let db_r = self.cache.db.clone();
                        let coord_r = self.coordinator.clone();
                        tokio::spawn(async move {
                            let events = tokio::task::spawn_blocking(move || {
                                db_r.list_taste_events(MAX_TASTE_EVENTS).unwrap_or_default()
                            })
                            .await
                            .unwrap_or_default();
                            if !coord_r.is_current(gen) {
                                return;
                            }
                            let snap = compute_adaptive_snapshot(&events, Utc::now().timestamp());
                            let mut q = queue_r.lock().await;
                            // Never mutate user playlists or albums — only dynamic AutoMix queues.
                            if !coord_r.is_current(gen) || q.mix_title.is_none() {
                                return;
                            }
                            let cur_idx = q.index;
                            rerank_tier2_on_skip(&mut q.items, cur_idx, &skipped, &snap);
                            q.bump_rev();
                        });
                    }
                }
            }
            if let Some(seed_id) = bg_autoplay_seed {
                self.spawn_up_next_mix(gen, token, seed_id, true).await;
            }
        } else if let Some(seed_song) = empty_queue_seed {
            let (gen, token) = self.coordinator.begin_selection(Some(seed_song.id.clone()));
            drop(q);
            self.spawn_autoplay_find_and_play(gen, token, seed_song)
                .await;
        } else {
            drop(q);
        }
        Ok(self.snapshot().await)
    }

    pub async fn previous_track(&self) -> Result<PlaybackStateEvent> {
        let ack_t0 = std::time::Instant::now();
        if self.audio.current_position_sec() > 3.0 {
            return Ok(self.seek(0.0).await);
        }
        let mut q = self.queue.lock().await;
        let prev_song_id = {
            if q.active_manual_track.take().is_some() && q.index < q.items.len() {
                q.bump_rev();
                q.items.get(q.index).map(|s| s.id.clone())
            } else if q.index > 0 {
                q.index -= 1;
                q.bump_rev();
                q.items.get(q.index).map(|s| s.id.clone())
            } else {
                None
            }
        };
        if prev_song_id.is_some() {
            let (gen, token) = self.coordinator.begin_selection(prev_song_id);
            self.audio.stop();
            {
                q.is_loading = true;
                q.autoplay_finding = false;
                q.last_error = None;
                q.current_prepared = None;
                q.next_prepared = None;
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
                q.replay_recorded_for_current = false;
                q.pending_transition_from = None;
                q.reset_progress_tracking(0.0);
            }
            drop(q);
            let coord_ack_ms = ack_t0.elapsed().as_secs_f64() * 1000.0;
            self.spawn_load_current_and_prefetch(gen, token, coord_ack_ms)
                .await;
        } else {
            drop(q);
        }
        Ok(self.snapshot().await)
    }

    pub async fn stop_playback(&self) -> PlaybackStateEvent {
        {
            let mut q = self.queue.lock().await;
            let _ = self.coordinator.cancel_all();
            self.audio.stop();
            q.is_loading = false;
            q.autoplay_finding = false;
            q.current_prepared = None;
            q.next_prepared = None;
            q.reset_progress_tracking(0.0);
            q.bump_rev();
        }
        self.snapshot().await
    }

    pub async fn set_volume(&self, vol: f32) -> PlaybackStateEvent {
        self.audio.set_volume(vol);
        self.snapshot().await
    }

    pub async fn set_audio_mode(&self, mode: AudioMode) -> PlaybackStateEvent {
        self.audio.set_audio_mode(mode);
        self.snapshot().await
    }

    pub async fn set_mixer_config(&self, cfg: MixerConfig) -> PlaybackStateEvent {
        self.audio.set_mixer_config(&cfg);
        if cfg.automix_enabled {
            let q = self.queue.lock().await;
            if let (Some(cur), Some(nxt)) = (q.current_prepared.as_ref(), q.next_prepared.as_ref())
            {
                let pos = self.audio.current_position_sec();
                let xfade = self.audio.engineer_params().crossfade_sec;
                let plan = plan_transition_with_crossfade(&cur.analysis, &nxt.analysis, pos, xfade);
                self.audio.schedule_next(nxt, plan);
            }
        }
        self.snapshot().await
    }

    pub async fn tick_60hz(&self) -> Option<PlaybackStateEvent> {
        self.tick_60hz_throttled(true).await
    }

    /// 60 Hz internal engine step that emits immediately on coarse state/event changes and
    /// skips cloning full `PlaybackStateEvent` snapshots on non-telemetry ticks.
    pub async fn tick_60hz_throttled(&self, allow_telemetry: bool) -> Option<PlaybackStateEvent> {
        let events = self.audio.step();
        let status = self.audio.status_snapshot();
        let cur_gen = self.coordinator.current_gen();
        let timing = self.audio.active_deck_timing();
        if timing.generation > 0 && timing.generation == cur_gen {
            if let Some(ms) = timing.decoder_open_ms {
                self.metrics.record_decoder_open_ms(timing.generation, ms);
            }
            if let Some(ms) = timing.first_sample_ms {
                self.metrics.record_first_sample_ms(timing.generation, ms);
            }
            if let Some(ms) = timing.first_output_callback_ms {
                self.metrics.record_first_callback_ms(timing.generation, ms);
            }
            if let Some(reason) = timing.failure_reason {
                self.metrics
                    .record_failure_reason(timing.generation, reason);
            }
            // Record true stabilization latency measured after a continuous 250 ms
            // underrun-free frame-progression window (never copied from first_sample_ms).
            if let Some(stab_ms) = timing.stabilized_ms {
                self.metrics
                    .record_stabilized_ms(timing.generation, stab_ms);
            }
        }

        // Scheduled decks may be prepared without a metrics trace. The segment's
        // consumed frame count still proves readiness after a seek or swap.
        if status.is_playing
            && status.output_ready
            && self.coordinator.desired_playing()
            && self.coordinator.phase() == PlaybackPhase::Buffering
            && (timing.generation == cur_gen || timing.generation == 0)
        {
            self.coordinator
                .set_phase_if_current(cur_gen, PlaybackPhase::Playing);
        }

        // Accumulate listened time strictly from actual monotonic elapsed playback delta
        // while playing & position advances (never a hardcoded 1/60s assumption).
        let (play_to_record, replay_to_record, transition_to_record) = {
            let mut q = self.queue.lock().await;
            let now = std::time::Instant::now();
            if status.is_playing {
                if status.position_sec > q.last_progress_pos_sec + 1e-4 {
                    if let Some(prev_t) = q.last_progress_instant {
                        let wall_dt = now.duration_since(prev_t).as_secs_f64();
                        let pos_dt = (status.position_sec - q.last_progress_pos_sec).max(0.0);
                        let dt = pos_dt.min(wall_dt.max(0.0) * 1.5 + 0.05).min(2.0);
                        q.listened_accum_sec += dt;
                    }
                    q.last_progress_pos_sec = status.position_sec;
                    q.last_progress_instant = Some(now);
                } else if status.position_sec + 1e-4 < q.last_progress_pos_sec {
                    // Backward seek or deck reset: re-baseline without counting time.
                    q.last_progress_pos_sec = status.position_sec;
                    q.last_progress_instant = Some(now);
                } else if q.last_progress_instant.is_none() {
                    q.last_progress_instant = Some(now);
                }
            } else {
                q.last_progress_pos_sec = status.position_sec;
                q.last_progress_instant = None;
            }

            let replay_song = if status.is_playing
                && q.listened_accum_sec >= 3.0
                && !q.replay_recorded_for_current
            {
                q.replay_recorded_for_current = true;
                let cur = q.current_track().cloned();
                if let Some(ref s) = cur {
                    push_recent_played_song(&mut q.recent_played_ids, s);
                }
                cur
            } else {
                None
            };

            let transition = if let Some(ref cur) = replay_song {
                q.pending_transition_from
                    .take()
                    .map(|from_id| (from_id, cur.id.clone()))
            } else {
                None
            };

            let play_song = if status.is_playing
                && q.listened_accum_sec >= 30.0
                && !q.play_recorded_for_current
            {
                if let Some(song) = q.current_track().cloned() {
                    q.play_recorded_for_current = true;
                    Some(song)
                } else {
                    None
                }
            } else {
                None
            };

            (play_song, replay_song, transition)
        };

        if let Some(song) = replay_to_record {
            self.record_replay_signal_async(song);
        }
        if let Some((from_id, to_id)) = transition_to_record {
            self.record_transition_async(from_id, to_id);
        }
        if let Some(song) = play_to_record {
            let db = self.cache.db.clone();
            let fs = self.featured_selection.clone();
            tokio::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || db.record_play(&song, 30.0)).await;
                // Invalidate cached featured selection so the next refresh reflects this play.
                *fs.lock().await = None;
            });
        }

        let mut had_event = false;
        for ev in events {
            had_event = true;
            match ev {
                EngineTickEvent::Swapped { new_song_id } => {
                    if !self.coordinator.is_current(cur_gen) {
                        continue;
                    }
                    let gen = self.coordinator.current_gen();
                    let token = self.coordinator.active_token();
                    let (prev_completed, seed_for_autoplay) = {
                        let mut q = self.queue.lock().await;
                        // Ignore duplicate Swapped events for the already-active track so
                        // we never overwrite current_prepared or double-record Completed.
                        if q.current_track().map(|s| s.id.as_str()) == Some(new_song_id.as_str()) {
                            (None, None)
                        } else {
                            let matches_manual = q.manual_queue.first().map(|s| s.id.as_str())
                                == Some(new_song_id.as_str());
                            let matches_prepared =
                                q.next_prepared.as_ref().map(|p| p.song_id.as_str())
                                    == Some(new_song_id.as_str());
                            let item_pos = q
                                .items
                                .iter()
                                .enumerate()
                                .skip(q.index + 1)
                                .find(|(_, s)| s.id == new_song_id)
                                .map(|(i, _)| i)
                                .or_else(|| q.items.iter().position(|s| s.id == new_song_id));

                            if !matches_manual && !matches_prepared && item_pos.is_none() {
                                tracing::warn!(
                                    "Ignoring unexpected EngineTickEvent::Swapped for '{new_song_id}'"
                                );
                                (None, None)
                            } else {
                                // Flush Completed outcome for the outgoing track BEFORE resetting accumulators.
                                let prev = q
                                    .current_track()
                                    .cloned()
                                    .map(|s| (s, q.listened_accum_sec, PlaybackOutcome::Completed));
                                if let Some((ref prev_song, prev_listened, _)) = prev {
                                    if prev_listened >= 3.0 {
                                        push_recent_played_song(
                                            &mut q.recent_played_ids,
                                            prev_song,
                                        );
                                    }
                                    q.pending_transition_from = if prev_listened >= 25.0 {
                                        Some(prev_song.id.clone())
                                    } else {
                                        None
                                    };
                                } else {
                                    q.pending_transition_from = None;
                                }

                                if matches_manual {
                                    let m = q.manual_queue.remove(0);
                                    q.active_manual_track = Some(m);
                                } else if let Some(pos) = item_pos {
                                    q.active_manual_track = None;
                                    q.index = pos;
                                    q.trim_played_prefix();
                                }
                                q.current_prepared = q.next_prepared.take();
                                q.listened_accum_sec = 0.0;
                                q.play_recorded_for_current = false;
                                q.replay_recorded_for_current = false;
                                q.reset_progress_tracking(0.0);
                                q.bump_rev();
                                let rem = q.items.len().saturating_sub(q.index + 1)
                                    + q.manual_queue.len();
                                let seed = if should_trigger_autoplay(
                                    rem,
                                    self.autoplay_similar_songs.load(Ordering::SeqCst),
                                    q.repeat_mode,
                                ) {
                                    q.items
                                        .last()
                                        .or_else(|| q.current_track())
                                        .map(|s| s.id.clone())
                                } else {
                                    None
                                };
                                (prev, seed)
                            }
                        }
                    };
                    if let Some(prev) = prev_completed {
                        self.coordinator
                            .set_phase_if_current(gen, self.output_phase());
                        self.flush_previous_track_signal_async(Some(prev));
                        self.spawn_prefetch_next(gen, token.clone()).await;
                        if let Some(seed_id) = seed_for_autoplay {
                            self.spawn_up_next_mix(gen, token, seed_id, true).await;
                        }
                        break;
                    }
                }
                EngineTickEvent::Finished => {
                    if self.coordinator.is_current(cur_gen) && self.coordinator.desired_playing() {
                        tracing::info!("playback_natural_end gen={cur_gen}");
                        match self.next_track_natural().await {
                            Ok(snap) => tracing::info!(
                                "playback_handoff gen={} next_gen={} loading={} finding={} failed={}",
                                cur_gen,
                                snap.generation,
                                snap.is_loading,
                                snap.autoplay_finding,
                                snap.error.is_some()
                            ),
                            Err(_) => tracing::warn!("playback_handoff_failed gen={cur_gen}"),
                        }
                        break;
                    }
                }
                EngineTickEvent::OutputStalled { song_id } => {
                    let mut q = self.queue.lock().await;
                    if self.coordinator.is_current(cur_gen)
                        && q.current_track().is_some_and(|t| t.id == song_id)
                    {
                        q.is_loading = false;
                        q.autoplay_finding = false;
                        q.last_error=Some("Audio output stalled. Check your audio device or connection and retry.".into());
                        q.current_prepared = None;
                        q.next_prepared = None;
                        q.bump_rev();
                        self.metrics
                            .record_failure_reason(cur_gen, "output_stalled");
                        self.metrics.failed_loads.fetch_add(1, Ordering::Relaxed);
                        self.coordinator.set_desired_playing(false);
                        self.coordinator
                            .set_phase_if_current(cur_gen, PlaybackPhase::Failed);
                    }
                }
                EngineTickEvent::DecodeFailed { song_id } => {
                    let matched = {
                        let mut q = self.queue.lock().await;
                        if self.coordinator.is_current(cur_gen)
                            && q.current_track().map(|s| s.id.as_str()) == Some(song_id.as_str())
                        {
                            q.is_loading = false;
                            q.last_error = Some(format!("Playback failed to decode '{song_id}'"));
                            true
                        } else {
                            false
                        }
                    };
                    if matched {
                        self.metrics.failed_loads.fetch_add(1, Ordering::Relaxed);
                        self.coordinator
                            .set_phase_if_current(cur_gen, PlaybackPhase::Failed);
                    }
                }
                EngineTickEvent::MixingChanged(mixing) => {
                    if mixing {
                        self.coordinator
                            .set_phase_if_current(cur_gen, PlaybackPhase::Transitioning);
                    } else if status.is_playing {
                        self.coordinator
                            .set_phase_if_current(cur_gen, self.output_phase());
                    }
                }
            }
        }

        // Fast check without allocating any Strings on quiet idle ticks.
        let post_gen = self.coordinator.current_gen();
        let post_phase = self.coordinator.phase();
        let post_status = if had_event {
            self.audio.status_snapshot()
        } else {
            status
        };
        let autoplay_on = self.autoplay_similar_songs.load(Ordering::SeqCst);
        let coarse_changed = {
            let q = self.queue.lock().await;
            let track_id = q.current_track().map(|t| t.id.as_str());
            let dur = if post_status.duration_sec > 0.0 {
                post_status.duration_sec
            } else {
                q.current_track().map(|t| t.duration as f64).unwrap_or(0.0)
            };
            let is_loading =
                q.is_loading || q.autoplay_finding || post_phase == PlaybackPhase::Buffering;
            let output_playing = post_status.is_playing
                && post_status.output_ready
                && matches!(
                    post_phase,
                    PlaybackPhase::Playing | PlaybackPhase::Transitioning
                );
            let dur_ms = (dur.max(0.0) * 1000.0) as u64;
            let bpm_tenths = post_status
                .analysis
                .as_ref()
                .map(|a| (a.bpm.max(0.0) * 10.0) as u32);
            let mut last = self.last_coarse_sig.lock().await;
            let is_same = last.as_ref().is_some_and(|prev| {
                prev.matches(
                    track_id,
                    post_gen,
                    post_phase,
                    output_playing,
                    is_loading,
                    post_status.is_mixing,
                    dur_ms,
                    bpm_tenths,
                    q.queue_rev,
                    q.mix_source_label.as_deref(),
                    q.index,
                    q.repeat_mode,
                    q.shuffle_enabled,
                    autoplay_on,
                    post_status.active_preset_id.as_deref(),
                    q.last_error.as_deref(),
                )
            });
            if !is_same {
                *last = Some(CoarseStateSig {
                    track_id: track_id.map(str::to_string),
                    generation: post_gen,
                    phase: post_phase,
                    is_playing: output_playing,
                    is_loading,
                    is_mixing: post_status.is_mixing,
                    duration_ms: dur_ms,
                    bpm_tenths,
                    queue_rev: q.queue_rev,
                    mix_source: q.mix_source_label.clone(),
                    queue_index: q.index,
                    repeat_mode: q.repeat_mode,
                    shuffle_enabled: q.shuffle_enabled,
                    autoplay_similar_songs: autoplay_on,
                    active_preset_id: post_status.active_preset_id.clone(),
                    error: q.last_error.clone(),
                });
                true
            } else {
                false
            }
        };

        if had_event
            || coarse_changed
            || (allow_telemetry && (post_status.is_playing || post_status.is_mixing))
        {
            let (snap, rev) = self.snapshot_with_rev().await;
            *self.last_coarse_sig.lock().await = Some(CoarseStateSig::from_snapshot(&snap, rev));
            Some(snap)
        } else {
            None
        }
    }

    /// Returns a coarse `PlaybackStateEvent` **only** when state/track/queue/phase changed,
    /// avoiding full `queue` clones on 15 Hz telemetry ticks.
    pub async fn step_coarse_only(&self) -> Option<PlaybackStateEvent> {
        self.tick_60hz_throttled(false).await
    }

    pub async fn snapshot(&self) -> PlaybackStateEvent {
        self.snapshot_with_rev().await.0
    }

    async fn snapshot_with_rev(&self) -> (PlaybackStateEvent, u64) {
        let q = self.queue.lock().await;
        let track = q.current_track().cloned();
        let artwork_url = track.as_ref().map(|s| s.artwork_url(1200));
        let status = self.audio.status_snapshot();
        let duration_sec = if status.duration_sec > 0.0 {
            status.duration_sec
        } else {
            track.as_ref().map(|t| t.duration as f64).unwrap_or(0.0)
        };
        let buffer_ratio = q
            .current_prepared
            .as_ref()
            .and_then(|p| p.progressive.as_ref())
            .map(|b| b.buffer_ratio())
            .unwrap_or_else(|| {
                if q.current_prepared.is_some() {
                    1.0
                } else {
                    0.0
                }
            });
        let rev = q.queue_rev;

        let phase = self.coordinator.phase();
        let event = PlaybackStateEvent {
            track,
            artwork_url,
            is_playing: status.is_playing
                && status.output_ready
                && matches!(phase, PlaybackPhase::Playing | PlaybackPhase::Transitioning),
            is_loading: q.is_loading || phase == PlaybackPhase::Buffering,
            is_mixing: status.is_mixing,
            position_sec: status.position_sec,
            duration_sec,
            bpm: status.analysis.as_ref().map(|a| a.bpm),
            beat_confidence: status
                .analysis
                .as_ref()
                .map(|a| a.confidence)
                .unwrap_or(0.0),
            rms_amplitude: status.rms_amplitude,
            beat_pulse: status.beat_pulse,
            volume: status.volume,
            audio_mode: status.mixer_config.audio_mode,
            automix_enabled: status.mixer_config.automix_enabled,
            repeat_mode: q.repeat_mode,
            shuffle_enabled: q.shuffle_enabled,
            autoplay_similar_songs: self.autoplay_similar_songs.load(Ordering::SeqCst),
            active_preset_id: status.active_preset_id,
            has_previous_normal_profile: status.has_previous_normal_profile,
            queue: q.items.clone(),
            queue_index: q.index,
            manual_queue: q.manual_queue.clone(),
            autoplay_finding: q.autoplay_finding,
            mix_title: q.mix_title.clone(),
            mix_subtitle: q.mix_subtitle.clone(),
            mix_source_label: q.mix_source_label.clone(),
            phase,
            seq: self.coordinator.next_seq(),
            core_epoch: self.coordinator.core_epoch().to_string(),
            generation: self.coordinator.current_gen(),
            buffer_ratio,
            underruns: status.underrun_count,
            error: q.last_error.clone(),
        };
        (event, rev)
    }

    // --- Library, Playlists, Offline Downloads, Presets & Backup ---

    pub fn toggle_like(&self, song: &Song) -> Result<bool> {
        let liked = self.cache.db.toggle_like(song)?;
        if liked {
            self.record_taste_signal(song, TasteSignalKind::Like);
        }
        Ok(liked)
    }

    pub fn set_disliked(&self, song: &Song, disliked: bool) -> Result<()> {
        self.cache.db.set_disliked(song, disliked)?;
        if disliked {
            self.record_taste_signal(song, TasteSignalKind::Dislike);
        }
        Ok(())
    }

    pub fn is_disliked(&self, video_id: &str) -> bool {
        self.cache
            .db
            .get_track(video_id)
            .ok()
            .flatten()
            .is_some_and(|t| t.disliked)
    }

    pub fn list_liked(&self) -> Result<Vec<TrackRecord>> {
        self.cache.db.list_liked()
    }

    pub fn list_tracks(&self) -> Result<Vec<TrackRecord>> {
        self.cache.db.list_tracks()
    }

    pub fn list_downloads(&self) -> Result<Vec<TrackRecord>> {
        self.cache.db.list_downloads()
    }

    pub fn list_download_records(&self) -> Result<Vec<DownloadRecord>> {
        self.cache.db.list_download_records()
    }

    pub fn get_download_status(&self, video_id: &str) -> Result<Option<DownloadRecord>> {
        self.cache.db.get_download_record(video_id)
    }

    pub fn remove_download(&self, video_id: &str) -> Result<()> {
        self.cache.remove_download(video_id, &self.data_dir)
    }

    pub async fn download_offline(&self, song: &Song) -> Result<PathBuf> {
        let path = self
            .cache
            .download_offline(song, &self.innertube, &self.data_dir)
            .await?;
        self.record_taste_signal(song, TasteSignalKind::Download);
        Ok(path)
    }

    pub async fn download_track_with_progress(
        &self,
        song: &Song,
        on_event: Option<Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>>,
    ) -> Result<DownloadRecord> {
        let rec = self
            .cache
            .download_offline_with_progress(song, &self.innertube, &self.data_dir, on_event)
            .await?;
        self.record_taste_signal(song, TasteSignalKind::Download);
        Ok(rec)
    }

    pub fn create_playlist(&self, name: &str, songs: &[Song]) -> Result<PlaylistRecord> {
        self.cache.db.create_playlist(name, songs)
    }

    pub fn list_playlists(&self) -> Result<Vec<PlaylistRecord>> {
        self.cache.db.list_playlists()
    }

    pub fn add_to_playlist(&self, playlist_id: i64, song: &Song) -> Result<()> {
        self.cache.db.add_to_playlist(playlist_id, song)
    }

    pub fn rename_playlist(&self, id: i64, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(crate::error::CoreError::InvalidState(
                "Playlist name cannot be empty".into(),
            ));
        }
        self.cache.db.rename_playlist(id, trimmed)
    }

    pub fn remove_from_playlist(&self, playlist_id: i64, video_id: &str) -> Result<()> {
        self.cache.db.remove_from_playlist(playlist_id, video_id)
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.cache.db.delete_playlist(id)
    }

    pub fn save_mixer_preset(&self, cfg: &MixerConfig) -> Result<()> {
        self.cache.db.save_mixer_preset(cfg)
    }

    pub fn list_mixer_presets(&self) -> Result<Vec<MixerConfig>> {
        self.cache.db.list_mixer_presets()
    }

    pub fn delete_mixer_preset(&self, name: &str) -> Result<()> {
        self.cache.db.delete_mixer_preset(name)
    }

    // --- Sound Engineer / DJ Tuner Mode & Studio Presets ---

    pub fn list_studio_presets(&self) -> Result<Vec<StudioPreset>> {
        self.cache.db.list_studio_presets()
    }

    pub async fn apply_studio_preset(&self, id: &str) -> Result<PlaybackStateEvent> {
        let preset = self.cache.db.get_studio_preset(id)?.ok_or_else(|| {
            crate::error::CoreError::NotFound(format!("Studio preset not found: {id}"))
        })?;
        if let Some(captured) = self.audio.apply_studio_preset(&preset) {
            self.cache.db.save_normal_profile(&captured)?;
        }
        if preset.automix_enabled {
            let q = self.queue.lock().await;
            if let (Some(cur), Some(nxt)) = (q.current_prepared.as_ref(), q.next_prepared.as_ref())
            {
                let pos = self.audio.current_position_sec();
                let plan = plan_transition_with_crossfade(
                    &cur.analysis,
                    &nxt.analysis,
                    pos,
                    preset.crossfade_sec,
                );
                self.audio.schedule_next(nxt, plan);
            }
        }
        Ok(self.snapshot().await)
    }

    pub fn save_studio_preset(&self, preset: &StudioPreset) -> Result<StudioPreset> {
        self.cache.db.save_studio_preset(preset)
    }

    pub fn delete_studio_preset(&self, id: &str) -> Result<()> {
        self.cache.db.delete_studio_preset(id)
    }

    pub async fn revert_to_normal_profile(&self) -> Result<PlaybackStateEvent> {
        if self.audio.revert_to_normal_profile().is_some() {
            let _ = self.cache.db.clear_normal_profile();
        } else if let Some(saved) = self.cache.db.load_normal_profile()? {
            self.audio.seed_previous_normal_profile(saved);
            let _ = self.audio.revert_to_normal_profile();
            let _ = self.cache.db.clear_normal_profile();
        }
        Ok(self.snapshot().await)
    }

    pub async fn set_engineer_params(&self, params: EngineerParams) -> PlaybackStateEvent {
        self.audio.set_engineer_params(&params);
        self.snapshot().await
    }

    pub fn get_engineer_params(&self) -> EngineerParams {
        self.audio.engineer_params()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn set_dj_deck_controls(
        &self,
        deck_a_gain: f64,
        deck_b_gain: f64,
        crossfade: f64,
        bass_swap_hz: f64,
        tempo_nudge: f64,
        bass_swap_enabled: Option<bool>,
        manual_active: Option<bool>,
    ) -> PlaybackStateEvent {
        let cur = self.audio.dj_deck_controls();
        let next = DjDeckControls {
            manual_active: manual_active.unwrap_or(true),
            deck_a_gain,
            deck_b_gain,
            crossfade,
            bass_swap_hz,
            bass_swap_enabled: bass_swap_enabled.unwrap_or(cur.bass_swap_enabled),
            tempo_nudge,
        };
        self.audio.set_dj_deck_controls(&next);
        self.snapshot().await
    }

    pub fn get_dj_deck_controls(&self) -> DjDeckControls {
        self.audio.dj_deck_controls()
    }

    /// Resets all audio, EQ, DSP, AutoMix, DJ deck, AutoPlay, and volume settings to factory defaults.
    /// Preserves all music taste (`tracks`, `playlists`, `downloads`) and account auth data.
    pub async fn reset_all_settings(&self) -> Result<PlaybackStateEvent> {
        self.audio.reset_all_settings();
        self.autoplay_similar_songs.store(true, Ordering::SeqCst);
        let _ = self.cache.db.set_bool_setting(AUTOPLAY_SETTING_KEY, true);
        let _ = self.cache.db.clear_normal_profile();
        Ok(self.snapshot().await)
    }

    pub fn export_backup_json(&self) -> Result<String> {
        self.cache.db.export_backup_json()
    }

    pub fn import_backup_json(&self, json: &str) -> Result<ImportSummary> {
        self.cache.db.import_backup_json(json)
    }

    async fn spawn_up_next_mix(
        &self,
        gen: u64,
        cancel: CancelToken,
        seed_song_id: String,
        defer_for_p0: bool,
    ) {
        let innertube = self.innertube.clone();
        let cache = self.cache.clone();
        let queue = self.queue.clone();
        let coord = self.coordinator.clone();
        let audio = self.audio.clone();
        let autoplay_flag = self.autoplay_similar_songs.clone();
        let autoplay_diag_slot = self.last_autoplay_diag.clone();
        let metrics = self.metrics.clone();

        let worker = cancel.register_worker();
        let task = tokio::spawn(async move {
            let Some(_worker) = worker else { return };
            if !autoplay_flag.load(Ordering::SeqCst) || cancel.is_cancelled() {
                return;
            }
            // Defer P2 AutoPlay fetch so rapid-skip bursts trigger zero wasted InnerTube calls
            // and never compete with P0 stream resolution / initial audio buffering.
            if defer_for_p0 {
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_millis(350)) => {}
                    _ = cancel.cancelled() => return,
                }
                if !coord.is_current(gen) || cancel.is_cancelled() {
                    return;
                }
            }
            let seed = {
                let q = queue.lock().await;
                let Some(seed) = q
                    .items
                    .iter()
                    .chain(q.current_track())
                    .find(|s| s.id == seed_song_id)
                else {
                    return;
                };
                seed.clone()
            };
            let title = seed.title.clone();
            let plan = tokio::select! {
                _ = cancel.cancelled()=>return,
                p=radio::plan(&innertube,cache.clone(),&queue,seed,false)=>p,
            };
            let (songs, mut diag) = plan.unwrap_or_default();
            let added = {
                let mut q = queue.lock().await;
                if !coord.is_current(gen)
                    || cancel.is_cancelled()
                    || q.repeat_mode != RepeatMode::Off
                    || !autoplay_flag.load(Ordering::SeqCst)
                {
                    return;
                }
                let filtered = radio::admit(&q, songs);
                diag.final_count = filtered.len();
                if filtered.is_empty() {
                    if q.mix_source_label.as_deref() == Some("Building mix...") {
                        q.mix_source_label = Some("No new recommendations".into());
                        q.mix_subtitle = Some("Mix unavailable".into());
                        q.bump_rev();
                        coord.notify_tick();
                    }
                    return;
                }
                q.mix_source_label = Some(diag.source_label.clone());
                if q.mix_title.is_none() {
                    q.mix_title = Some(format!("Mix - {title}"));
                    q.mix_subtitle = Some("Personalized mix made for your taste".to_string());
                }
                let count = filtered.len();
                for s in filtered {
                    q.items.push(s.clone());
                    q.original_items.push(s);
                }
                q.bump_rev();
                count
            };
            if added > 0 && coord.is_current(gen) {
                *autoplay_diag_slot.lock().await = diag;
                coord.notify_tick();
                Self::spawn_prefetch_next_inner(
                    gen, cancel, innertube, cache, audio, queue, coord, metrics,
                )
                .await;
            }
        });
        self.coordinator.replace_mix_abort(gen, task.abort_handle());
    }

    async fn spawn_load_current_and_prefetch(
        &self,
        gen: u64,
        cancel: CancelToken,
        coord_ack_ms: f64,
    ) {
        let innertube = self.innertube.clone();
        let cache = self.cache.clone();
        let audio = self.audio.clone();
        let queue = self.queue.clone();
        let coord = self.coordinator.clone();
        let metrics = self.metrics.clone();

        let worker = cancel.register_worker();
        let task = tokio::spawn(async move {
            let Some(_worker) = worker else { return };
            let (song_opt, pinned) = {
                let q = queue.lock().await;
                let song = q.current_track().cloned();
                let mut p = HashSet::new();
                if let Some(ref s) = song {
                    p.insert(s.id.clone());
                }
                if let Some(n) = q.peek_next_track() {
                    p.insert(n.id.clone());
                }
                (song, p)
            };

            let Some(song) = song_opt else {
                if coord.is_current(gen) {
                    queue.lock().await.is_loading = false;
                    coord.set_phase_if_current(gen, PlaybackPhase::Idle);
                }
                return;
            };

            let req_id = metrics.next_request_id();
            let scope = account_scope_key(&innertube.auth_state().await);
            coord.set_phase_if_current(gen, PlaybackPhase::Connecting);

            match cache
                .prepare_audio_progressive(
                    &song,
                    &innertube,
                    &pinned,
                    &scope,
                    gen,
                    req_id,
                    coord_ack_ms,
                    cancel.clone(),
                    Some(metrics.clone()),
                )
                .await
            {
                Ok(prepared) => {
                    if !coord.is_current(gen) || cancel.is_cancelled() {
                        tracing::info!(
                            "Discarding stale progressive load for gen={gen} (current={})",
                            coord.current_gen()
                        );
                        return;
                    }
                    coord.set_phase_if_current(gen, PlaybackPhase::Buffering);
                    let audio_path = prepared.audio_path.clone();
                    let prog_opt = prepared.progressive.clone();
                    let want_play = {
                        let mut q = queue.lock().await;
                        if !coord.is_current(gen) || cancel.is_cancelled() {
                            tracing::info!(
                                "Discarding stale progressive load inside queue lock for gen={gen} (current={})",
                                coord.current_gen()
                            );
                            return;
                        }
                        let desired_play = coord.desired_playing();
                        audio.start_track_for_generation(
                            &prepared,
                            prepared.analysis.leading_silence,
                            Some(cancel.clone()),
                            gen,
                        );
                        if !desired_play {
                            audio.pause();
                        }
                        if !coord.is_current(gen) || cancel.is_cancelled() {
                            audio.stop();
                            return;
                        }
                        q.current_prepared = Some(prepared);
                        q.is_loading = false;
                        q.last_error = None;
                        q.reset_progress_tracking(0.0);
                        desired_play
                    };
                    // Remain in Buffering until the decoder actually emits PCM frames
                    // (tick_60hz promotes Buffering -> Playing once first_sample_ms/callback arrives).
                    coord.set_phase_if_current(
                        gen,
                        if want_play {
                            PlaybackPhase::Buffering
                        } else {
                            PlaybackPhase::Paused
                        },
                    );

                    // Run streaming rolling-window beat/BPM/silence analysis strictly after
                    // playback starts AND after download finishes (never fights P0 progressive IO!).
                    let cache_a = cache.clone();
                    let audio_a = audio.clone();
                    let queue_a = queue.clone();
                    let coord_a = coord.clone();
                    let cancel_a = cancel.clone();
                    let song_id_a = song.id.clone();
                    let worker = cancel_a.register_worker();
                    let analysis_task = tokio::spawn(async move {
                        let Some(_worker) = worker else { return };
                        let ap = if let Some(pb) = prog_opt {
                            // Wait cleanly until progressive download completes before analysis scan.
                            if pb.wait_for_bytes(u64::MAX).await.is_err() {
                                return;
                            }
                            if audio_path.exists() {
                                audio_path
                            } else {
                                pb.active_path().to_path_buf()
                            }
                        } else {
                            audio_path
                        };
                        if !coord_a.is_current(gen) || cancel_a.is_cancelled() {
                            return;
                        }
                        let ap_json = cache_a.lru.analysis_path(&song_id_a);
                        let cancel_b = cancel_a.clone();
                        let worker = cancel_b.register_worker();
                        let analysis_res = tokio::task::spawn_blocking(move || {
                            let _worker = worker?;
                            if cancel_b.is_cancelled() {
                                return None;
                            }
                            if let Ok(bytes) = std::fs::read(&ap_json) {
                                if let Ok(parsed) =
                                    serde_json::from_slice::<crate::models::TrackAnalysis>(&bytes)
                                {
                                    if parsed.duration > 0.5
                                        && parsed.audio_end > 0.5
                                        && parsed.confidence > 0.0
                                    {
                                        return Some(parsed);
                                    }
                                }
                            }
                            if cancel_b.is_cancelled() {
                                return None;
                            }
                            let a = match crate::analysis::analyze_file_with_cancel(
                                &ap,
                                Some(&cancel_b),
                            ) {
                                Ok(a) if !cancel_b.is_cancelled() => a,
                                _ => return None,
                            };
                            if a.duration > 0.5 && a.confidence > 0.0 {
                                if let Ok(json) = serde_json::to_vec(&a) {
                                    let _ = std::fs::write(&ap_json, json);
                                }
                            }
                            Some(a)
                        })
                        .await;
                        if let Ok(Some(analysis)) = analysis_res {
                            if !coord_a.is_current(gen) || cancel_a.is_cancelled() {
                                return;
                            }
                            audio_a.update_analysis(&song_id_a, analysis.clone());
                            let mut q = queue_a.lock().await;
                            if !coord_a.is_current(gen) || cancel_a.is_cancelled() {
                                return;
                            }
                            if let Some(ref mut cur) = q.current_prepared {
                                if cur.song_id == song_id_a {
                                    cur.analysis = analysis.clone();
                                }
                            }
                            if let (Some(cur), Some(nxt)) =
                                (q.current_prepared.as_ref(), q.next_prepared.as_ref())
                            {
                                if cur.song_id == song_id_a
                                    && audio_a.mixer_config().automix_enabled
                                {
                                    let pos = audio_a.current_position_sec();
                                    let xfade = audio_a.engineer_params().crossfade_sec;
                                    let plan = plan_transition_with_crossfade(
                                        &cur.analysis,
                                        &nxt.analysis,
                                        pos,
                                        xfade,
                                    );
                                    if plan.mix_start_a.is_finite() {
                                        audio_a.schedule_next(nxt, plan);
                                    }
                                }
                            }
                        }
                    });
                    coord.replace_analysis_abort(gen, analysis_task.abort_handle());
                }
                Err(err) => {
                    if !coord.is_current(gen) || cancel.is_cancelled() {
                        return;
                    }
                    metrics.failed_loads.fetch_add(1, Ordering::Relaxed);
                    coord.set_phase_if_current(gen, PlaybackPhase::Failed);
                    let mut q = queue.lock().await;
                    if coord.is_current(gen) {
                        q.is_loading = false;
                        q.last_error = Some(err.to_string());
                    }
                    return;
                }
            }
            drop(pinned);

            // Schedule bounded P1 prefetch strictly AFTER P0 starts playing.
            Self::spawn_prefetch_next_inner(
                gen, cancel, innertube, cache, audio, queue, coord, metrics,
            )
            .await;
        });

        self.coordinator
            .replace_load_abort(gen, task.abort_handle());
    }

    async fn spawn_prefetch_next(&self, gen: u64, cancel: CancelToken) {
        Self::spawn_prefetch_next_inner(
            gen,
            cancel,
            self.innertube.clone(),
            self.cache.clone(),
            self.audio.clone(),
            self.queue.clone(),
            self.coordinator.clone(),
            self.metrics.clone(),
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_prefetch_next_inner(
        gen: u64,
        cancel: CancelToken,
        innertube: Arc<InnerTubeClient>,
        cache: Arc<CacheManager>,
        audio: Arc<AudioEngine>,
        queue: Arc<Mutex<QueueState>>,
        coord: Arc<PlaybackCoordinator>,
        metrics: Arc<PlaybackMetrics>,
    ) {
        if !coord.is_current(gen) || cancel.is_cancelled() {
            return;
        }
        let coord_slot = coord.clone();
        let worker = cancel.register_worker();
        let task = tokio::spawn(async move {
            let Some(_worker) = worker else { return };
            let (cur_opt, next_song_opt) = {
                let q = queue.lock().await;
                (q.current_prepared.clone(), q.peek_next_track().cloned())
            };
            let Some(next_song) = next_song_opt else {
                return;
            };
            let scope = account_scope_key(&innertube.auth_state().await);
            // Bounded P1 prebuffer (256 KiB): never starves active playback or wastes whole tracks.
            let _ = cache
                .prefetch_next_bounded(
                    &next_song,
                    &innertube,
                    &scope,
                    PrefetchPolicy::default(),
                    cancel.clone(),
                    Some(metrics.clone()),
                )
                .await;
            if !coord.is_current(gen) || cancel.is_cancelled() {
                return;
            }
            // If next song is already completely cached locally, also stage it for AutoMix blending.
            if let Some(local_path) = cache
                .resolve_offline_file(&next_song.id)
                .or_else(|| cache.lru.existing_audio_path(&next_song.id))
            {
                let analysis = std::fs::read(cache.lru.analysis_path(&next_song.id))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or(crate::models::TrackAnalysis {
                        duration: next_song.duration as f64,
                        bpm: 120.0,
                        beat_offset: 0.0,
                        confidence: 0.0,
                        leading_silence: 0.0,
                        audio_end: next_song.duration as f64,
                        loudness_dbfs: None,
                    });
                let next_prep = PreparedAudio {
                    song_id: next_song.id.clone(),
                    audio_path: local_path,
                    analysis,
                    progressive: None,
                };
                let mut q = queue.lock().await;
                if !coord.is_current(gen)
                    || cancel.is_cancelled()
                    || q.repeat_mode == RepeatMode::One
                    || q.peek_next_track().map(|s| s.id.as_str()) != Some(next_song.id.as_str())
                {
                    return;
                }
                if let Some(cur_prep) = q.current_prepared.as_ref().or(cur_opt.as_ref()) {
                    if audio.mixer_config().automix_enabled {
                        let pos = audio.current_position_sec();
                        let xfade = audio.engineer_params().crossfade_sec;
                        let plan = plan_transition_with_crossfade(
                            &cur_prep.analysis,
                            &next_prep.analysis,
                            pos,
                            xfade,
                        );
                        if plan.mix_start_a.is_finite() {
                            audio.schedule_next(&next_prep, plan);
                        }
                    }
                }
                q.next_prepared = Some(next_prep);
            }
        });
        coord_slot.replace_prefetch_abort(gen, task.abort_handle());
    }

    /// End-of-track AutoPlay safety net with bounded timeouts & cooperative cancellation.
    async fn spawn_autoplay_find_and_play(&self, gen: u64, cancel: CancelToken, seed_song: Song) {
        let innertube = self.innertube.clone();
        let cache = self.cache.clone();
        let audio = self.audio.clone();
        let queue = self.queue.clone();
        let coord = self.coordinator.clone();
        let autoplay_flag = self.autoplay_similar_songs.clone();
        let metrics = self.metrics.clone();

        let diagnostics = self.last_autoplay_diag.clone();
        let worker = cancel.register_worker();
        let task = tokio::spawn(async move {
            let Some(_worker) = worker else { return };
            // One shared budget for discovery and all three attempts. Never wait
            // for three independent 18-second network deadlines in sequence.
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(18);
            let plan = tokio::select! {
                _=cancel.cancelled()=>return,
                p=radio::plan(&innertube,cache.clone(),&queue,seed_song,true)=>p,
            };
            let (songs, mut diag) = plan.unwrap_or_default();
            let added_candidates = {
                let mut q = queue.lock().await;
                if !coord.is_current(gen) || cancel.is_cancelled() {
                    return;
                }
                q.autoplay_finding = false;
                let candidates =
                    if !autoplay_flag.load(Ordering::SeqCst) || q.repeat_mode != RepeatMode::Off {
                        if !q.manual_queue.is_empty() {
                            let manual = q.manual_queue.remove(0);
                            q.active_manual_track = Some(manual.clone());
                            vec![manual]
                        } else {
                            q.is_loading = false;
                            coord.set_phase_if_current(gen, PlaybackPhase::Idle);
                            return;
                        }
                    } else {
                        let picks = radio::admit(&q, songs);
                        diag.final_count = picks.len();
                        let start = q.items.len();
                        q.items.extend(picks.iter().cloned());
                        q.original_items.extend(picks.iter().cloned());
                        if !q.manual_queue.is_empty() {
                            let manual = q.manual_queue.remove(0);
                            q.active_manual_track = Some(manual.clone());
                            vec![manual]
                        } else if !picks.is_empty() {
                            q.active_manual_track = None;
                            q.index = start;
                            q.trim_played_prefix();
                            picks
                        } else {
                            q.is_loading = false;
                            q.last_error =
                                Some("No playable recommendations. Try another track.".into());
                            q.bump_rev();
                            coord.set_phase_if_current(gen, PlaybackPhase::Failed);
                            return;
                        }
                    };
                q.is_loading = true;
                q.current_prepared = None;
                q.next_prepared = None;
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
                q.replay_recorded_for_current = false;
                q.reset_progress_tracking(0.0);
                q.bump_rev();
                candidates
            };
            *diagnostics.lock().await = diag;
            coord.notify_tick();
            let scope = account_scope_key(&innertube.auth_state().await);
            let mut last_err: Option<String> = None;
            for song in added_candidates.into_iter().take(3) {
                if !coord.is_current(gen) || cancel.is_cancelled() {
                    return;
                }
                let pinned: HashSet<String> = [song.id.clone()].into_iter().collect();
                let req_id = metrics.next_request_id();
                let preparation = cache.prepare_audio_progressive(
                    &song,
                    &innertube,
                    &pinned,
                    &scope,
                    gen,
                    req_id,
                    0.0,
                    cancel.clone(),
                    Some(metrics.clone()),
                );
                let result = match tokio::time::timeout_at(deadline, preparation).await {
                    Ok(result) => result,
                    Err(_) => {
                        // Do NOT cancel the coordinator's active token on timeout — future
                        // queue mutations / prefetch on this generation must still work.
                        last_err =
                            Some("Autoplay timed out. Check your connection and retry.".into());
                        break;
                    }
                };
                match result {
                    Ok(prepared) => {
                        if !coord.is_current(gen) || cancel.is_cancelled() {
                            return;
                        }
                        let want_play = {
                            let mut q = queue.lock().await;
                            if !coord.is_current(gen) || cancel.is_cancelled() {
                                return;
                            }
                            if q.active_manual_track.is_none()
                                && !autoplay_flag.load(Ordering::SeqCst)
                            {
                                q.is_loading = false;
                                coord.set_phase_if_current(gen, PlaybackPhase::Idle);
                                return;
                            }
                            let desired_play = coord.desired_playing();
                            audio.start_track_for_generation(
                                &prepared,
                                prepared.analysis.leading_silence,
                                Some(cancel.clone()),
                                gen,
                            );
                            if !desired_play {
                                audio.pause();
                            }
                            if !coord.is_current(gen) || cancel.is_cancelled() {
                                audio.stop();
                                return;
                            }
                            if let Some(pos) = q
                                .items
                                .iter()
                                .position(|s| s.id == song.id)
                                .filter(|_| q.active_manual_track.is_none())
                            {
                                q.index = pos;
                                q.bump_rev();
                            }
                            q.current_prepared = Some(prepared);
                            q.is_loading = false;
                            q.autoplay_finding = false;
                            q.last_error = None;
                            q.reset_progress_tracking(0.0);
                            desired_play
                        };
                        // Remain in Buffering until the decoder actually emits PCM frames
                        // (tick_60hz promotes Buffering -> Playing once first_sample_ms/callback arrives).
                        coord.set_phase_if_current(
                            gen,
                            if want_play {
                                PlaybackPhase::Buffering
                            } else {
                                PlaybackPhase::Paused
                            },
                        );
                        Self::spawn_prefetch_next_inner(
                            gen, cancel, innertube, cache, audio, queue, coord, metrics,
                        )
                        .await;
                        return;
                    }
                    Err(err) => {
                        if !coord.is_current(gen) || cancel.is_cancelled() {
                            return;
                        }
                        tracing::warn!("AutoPlay candidate '{}' failed to prepare: {err}", song.id);
                        last_err = Some(err.to_string());
                    }
                }
            }

            if coord.is_current(gen) {
                metrics.failed_loads.fetch_add(1, Ordering::Relaxed);
                let mut q = queue.lock().await;
                if coord.is_current(gen) {
                    q.autoplay_finding = false;
                    q.is_loading = false;
                    q.last_error =
                        last_err.or_else(|| Some("AutoPlay candidates failed to load".into()));
                }
                coord.set_phase_if_current(gen, PlaybackPhase::Failed);
            }
        });
        self.coordinator
            .replace_load_abort(gen, task.abort_handle());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn apply_studio_preset_and_revert_restores_normal_profile_verbatim() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();

        let mut normal = MixerConfig {
            preset_name: "Listener Custom".into(),
            preamp_db: -2.5,
            gain_db: 1.0,
            stereo_width: 1.25,
            balance: -0.15,
            audio_mode: AudioMode::Spatial,
            automix_enabled: false,
            ..Default::default()
        };
        normal.bands[3].gain_db = -3.0;
        normal.bands[3].q = 1.8;
        normal.bands[8].gain_db = 2.5;
        core.set_mixer_config(normal.clone()).await;

        let expected_mixer = core.audio.mixer_config();
        let expected_eng = core.get_engineer_params();

        // First switch captures normal profile
        let s1 = core.apply_studio_preset("deep-bass-studio").await.unwrap();
        assert_eq!(s1.active_preset_id.as_deref(), Some("deep-bass-studio"));
        assert!(s1.has_previous_normal_profile);
        assert_eq!(s1.audio_mode, AudioMode::Engineer);

        // Second preset switch must NOT overwrite captured normal profile
        let s2 = core.apply_studio_preset("vocal-clarity").await.unwrap();
        assert_eq!(s2.active_preset_id.as_deref(), Some("vocal-clarity"));
        assert!(s2.has_previous_normal_profile);

        // Adjust DJ deck controls too, then verify revert clears manual DJ state
        core.set_dj_deck_controls(0.8, 0.9, 0.4, 240.0, 0.05, Some(true), Some(true))
            .await;

        let reverted = core.revert_to_normal_profile().await.unwrap();
        assert_eq!(reverted.active_preset_id, None);
        assert!(!reverted.has_previous_normal_profile);
        assert_eq!(core.audio.mixer_config(), expected_mixer);
        assert_eq!(core.get_engineer_params(), expected_eng);
        assert!(!core.get_dj_deck_controls().manual_active);
        assert!((core.get_dj_deck_controls().tempo_nudge).abs() < 1e-6);
    }

    #[tokio::test]
    async fn rapid_play_queue_switch_only_keeps_latest_track() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();

        let track_a = Song {
            id: "b68HETiNO98".into(),
            title: "Pavazha Malli".into(),
            artist: "Sai Abhyankkar".into(),
            thumbnail: Some("https://i.ytimg.com/vi/b68HETiNO98/hqdefault.jpg".into()),
            duration: 309,
        };
        let track_b = Song {
            id: "jR3rWCBeO6M".into(),
            title: "Radhimaa".into(),
            artist: "Sai Abhyankkar".into(),
            thumbnail: Some("https://i.ytimg.com/vi/jR3rWCBeO6M/hqdefault.jpg".into()),
            duration: 348,
        };

        let start = std::time::Instant::now();
        let snap_a = core.play_queue(vec![track_a.clone()], 0).await.unwrap();
        let snap_b = core.play_queue(vec![track_b.clone()], 0).await.unwrap();
        let elapsed = start.elapsed();

        assert!(
            elapsed.as_millis() < 200,
            "play_queue must return optimistically under 200ms, took {:?}",
            elapsed
        );
        assert_eq!(
            snap_a.track.as_ref().map(|t| t.id.as_str()),
            Some("b68HETiNO98")
        );
        assert_eq!(
            snap_b.track.as_ref().map(|t| t.id.as_str()),
            Some("jR3rWCBeO6M")
        );
        assert!(snap_b.is_loading);
        assert_eq!(
            snap_b.artwork_url.as_deref(),
            Some("https://i.ytimg.com/vi/jR3rWCBeO6M/maxresdefault.jpg")
        );

        let cur = core.snapshot().await;
        assert_eq!(
            cur.track.as_ref().map(|t| t.id.as_str()),
            Some("jR3rWCBeO6M")
        );
        assert_eq!(cur.queue.len(), 1);
    }

    #[tokio::test]
    async fn reset_all_settings_preserves_music_taste_and_auth() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();

        // Seed music taste (liked song + playlist) and local auth state
        let song = Song {
            id: "jR3rWCBeO6M".into(),
            title: "Radhimaa".into(),
            artist: "Sai Abhyankkar".into(),
            thumbnail: None,
            duration: 348,
        };
        assert!(core.toggle_like(&song).unwrap());
        core.create_playlist("Favorites", std::slice::from_ref(&song))
            .unwrap();
        // In unit tests, OS Keychain is disabled; confirm set_auth fails closed without writing plaintext,
        // then populate in-memory auth directly for the settings-reset check.
        let sample_auth = LocalAuthState {
            cookie: Some("SAPISID=test".into()),
            visitor_data: None,
            data_sync_id: None,
            account_name: Some("Skanda".into()),
            auth_user: Some("0".into()),
            page_id: None,
        };
        assert!(core.set_auth(sample_auth.clone()).await.is_err());
        assert!(!core.cache.data_dir.join(".ytmusic_session.json").exists());
        assert!(core.cache.db.load_auth_state().unwrap().cookie.is_none());
        core.innertube.set_auth(sample_auth).await;

        // Mutate audio/DSP/DJ/volume/preset settings
        core.set_volume(0.42).await;
        core.apply_studio_preset("deep-bass-studio").await.unwrap();
        core.set_dj_deck_controls(0.5, 0.8, 0.6, 280.0, 0.04, Some(false), Some(true))
            .await;

        let reset = core.reset_all_settings().await.unwrap();
        assert!((reset.volume - 1.0).abs() < 1e-6);
        assert_eq!(reset.audio_mode, AudioMode::Standard);
        assert!(reset.automix_enabled);
        assert_eq!(reset.active_preset_id, None);
        assert!(!reset.has_previous_normal_profile);
        assert_eq!(core.audio.mixer_config(), MixerConfig::default());
        assert_eq!(core.get_engineer_params(), EngineerParams::default());
        assert_eq!(core.get_dj_deck_controls(), DjDeckControls::default());

        // Verify music taste and account auth remain completely intact
        assert_eq!(core.list_liked().unwrap().len(), 1);
        assert_eq!(core.list_playlists().unwrap().len(), 1);
        assert_eq!(
            core.innertube.auth_state().await.account_name.as_deref(),
            Some("Skanda")
        );
    }

    #[tokio::test]
    async fn offline_download_record_has_playback_priority_and_removes_cleanly() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let dl_dir = tmp.path().join("downloads");
        std::fs::create_dir_all(&dl_dir).unwrap();
        let file_path = dl_dir.join("offline123.m4a");
        std::fs::write(&file_path, b"FAKE_OFFLINE_AUDIO_BYTES").unwrap();

        let song = Song {
            id: "offline123".into(),
            title: "Offline Track".into(),
            artist: "Local Artist".into(),
            thumbnail: None,
            duration: 180,
        };
        let rec = DownloadRecord {
            song: song.clone(),
            local_path: file_path.to_string_lossy().to_string(),
            byte_size: 24,
            codec: "AAC/M4A".into(),
            bitrate_kbps: Some(128),
            downloaded_at: Utc::now().to_rfc3339(),
        };
        core.cache.db.upsert_download(&rec).unwrap();

        // Offline file lookup must find the local file immediately without network
        let resolved = core.cache.resolve_offline_file(&song.id);
        assert_eq!(resolved, Some(file_path.clone()));
        assert_eq!(core.list_download_records().unwrap().len(), 1);
        assert!(core.get_download_status(&song.id).unwrap().is_some());

        // Remove download deletes disk file + DB record
        core.remove_download(&song.id).unwrap();
        assert!(!file_path.exists());
        assert!(core.cache.resolve_offline_file(&song.id).is_none());
        assert!(core.list_download_records().unwrap().is_empty());
    }

    #[tokio::test]
    async fn autoplay_setting_persists_and_respects_repeat_one_guard() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();

        // Default is true
        assert!(core.get_autoplay_similar_songs());
        assert!(should_trigger_autoplay(0, true, RepeatMode::Off));
        assert!(should_trigger_autoplay(5, true, RepeatMode::Off));
        assert!(!should_trigger_autoplay(6, true, RepeatMode::Off));
        assert!(!should_trigger_autoplay(0, true, RepeatMode::One));
        assert!(!should_trigger_autoplay(0, true, RepeatMode::All));
        assert!(!should_trigger_autoplay(0, false, RepeatMode::Off));

        // Toggle off & confirm SQLite persistence across reload
        let snap = core.set_autoplay_similar_songs(false).await;
        assert!(!snap.autoplay_similar_songs);
        let reloaded = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        assert!(!reloaded.get_autoplay_similar_songs());

        // RepeatMode round-trip
        let rep = core.set_repeat_mode(RepeatMode::One).await;
        assert_eq!(rep.repeat_mode, RepeatMode::One);
        let shuf = core.toggle_shuffle().await;
        assert!(shuf.shuffle_enabled);
    }

    #[tokio::test]
    async fn two_tier_queue_play_next_add_and_clear_preserve_current_and_context() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let mk = |id: &str| Song {
            id: id.into(),
            title: format!("Track {id}"),
            artist: "Artist".into(),
            thumbnail: None,
            duration: 180,
        };

        let a = mk("A");
        let b = mk("B");
        let m1 = mk("M1");
        let m2 = mk("M2");
        core.play_queue(vec![a.clone(), b.clone()], 0)
            .await
            .unwrap();

        // Add to end, then Play Next inserts at front
        let s1 = core.add_to_queue(m1.clone()).await;
        assert_eq!(
            s1.manual_queue
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec!["M1"]
        );
        let s2 = core.play_next(m2.clone()).await;
        assert_eq!(
            s2.manual_queue
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec!["M2", "M1"]
        );

        // Reorder manual queue
        let s3 = core.move_manual_queue(1, 0).await;
        assert_eq!(
            s3.manual_queue
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec!["M1", "M2"]
        );

        // Clear manual queue preserves current track `A` and context queue `[A, B]`
        let cleared = core.clear_manual_queue().await;
        assert!(cleared.manual_queue.is_empty());
        assert_eq!(cleared.track.as_ref().map(|t| t.id.as_str()), Some("A"));
        assert_eq!(cleared.queue.len(), 2);
    }

    #[tokio::test]
    async fn parses_cookie_header_and_netscape_cookies_txt_and_reports_guest_diagnostics() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let guest = core.get_auth_diagnostics().await;
        assert!(!guest.is_signed_in);
        assert!(!guest.session_valid);
        assert_eq!(guest.history_count, 0);

        // Raw Cookie header (with optional "Cookie:" prefix)
        let raw = "Cookie: SID=s1; __Secure-3PAPISID=p3; SAPISID=sap123";
        let parsed = parse_ytmusic_cookie_input(raw).expect("valid cookie header");
        assert!(parsed.contains("SAPISID=sap123"));

        // Netscape cookies.txt format (including #HttpOnly_)
        let netscape = "\
# Netscape HTTP Cookie File
#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t1893456000\tSID\tsid_val
.youtube.com\tTRUE\t/\tTRUE\t1893456000\t__Secure-3PAPISID\tp3_val
.example.com\tTRUE\t/\tFALSE\t1893456000\tOTHER\tignored
";
        let parsed_ns = parse_ytmusic_cookie_input(netscape).expect("valid netscape");
        assert!(parsed_ns.contains("SID=sid_val"));
        assert!(parsed_ns.contains("__Secure-3PAPISID=p3_val"));
        assert!(!parsed_ns.contains("OTHER=ignored"));

        // Missing SAPISID must return clear error
        assert!(parse_ytmusic_cookie_input("SID=only_sid").is_err());
    }

    #[test]
    fn fetch_status_reports_only_non_secret_failure_kinds() {
        let ok: Result<Vec<String>> = Ok(vec![]);
        assert_eq!(fetch_status(&ok), "ok");

        // HTTP responses are reduced to the status code — bodies can echo account material.
        let unauthorized: Result<Vec<String>> = Err(crate::error::CoreError::Http {
            status: 401,
            message: "SENSITIVE_BODY".into(),
        });
        let tag = fetch_status(&unauthorized);
        assert_eq!(tag, "http_401");
        assert!(!tag.contains("SENSITIVE"));

        // Local error text (which may describe stored session material) is never surfaced.
        let invalid: Result<Vec<String>> = Err(crate::error::CoreError::InvalidState(
            "cookie material".into(),
        ));
        assert_eq!(fetch_status(&invalid), "error");

        let json_err: Result<Vec<String>> = Err(crate::error::CoreError::from(
            serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
        ));
        assert_eq!(fetch_status(&json_err), "json");
    }

    #[tokio::test]
    async fn play_song_creates_named_mix_preserving_manual_queue_tier1() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let seed = Song {
            id: "seed_1".into(),
            title: "Midnight Groove".into(),
            artist: "Test Artist".into(),
            thumbnail: None,
            duration: 210,
        };
        let manual = Song {
            id: "manual_1".into(),
            title: "Pinned Track".into(),
            artist: "Other Artist".into(),
            thumbnail: None,
            duration: 185,
        };
        let _ = core.add_to_queue(manual.clone()).await;
        let snap = core.play_song(seed.clone()).await.unwrap();
        assert_eq!(snap.mix_title.as_deref(), Some("Mix - Midnight Groove"));
        assert_eq!(
            snap.mix_subtitle.as_deref(),
            Some("Personalized mix made for your taste")
        );
        assert_eq!(snap.manual_queue.len(), 1);
        assert_eq!(snap.manual_queue[0].id, "manual_1");

        let mut changed = snap.clone();
        changed.mix_source_label = Some("No new recommendations".into());
        assert_ne!(
            CoarseStateSig::from_snapshot(&snap, 1),
            CoarseStateSig::from_snapshot(&changed, 1)
        );
        assert_ne!(
            CoarseStateSig::from_snapshot(&snap, 1),
            CoarseStateSig::from_snapshot(&snap, 2)
        );
    }

    #[tokio::test]
    async fn manual_queue_head_mutation_and_previous_track_preserve_context() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let mk = |id: &str| Song {
            id: id.into(),
            title: format!("Track {id}"),
            artist: "Artist".into(),
            thumbnail: None,
            duration: 180,
        };
        core.play_queue(vec![mk("c0"), mk("c1")], 1).await.unwrap();
        core.add_to_queue(mk("m1")).await;
        core.add_to_queue(mk("m2")).await;
        let prep = crate::cache::PreparedAudio {
            song_id: "m1".into(),
            audio_path: tmp.path().join("m1.m4a"),
            analysis: crate::models::TrackAnalysis {
                duration: 180.0,
                bpm: 120.0,
                beat_offset: 0.0,
                confidence: 0.8,
                leading_silence: 0.0,
                audio_end: 180.0,
                loudness_dbfs: None,
            },
            progressive: None,
        };
        core.queue.lock().await.next_prepared = Some(prep.clone());
        core.move_manual_queue(1, 0).await;
        assert!(core.queue.lock().await.next_prepared.is_none());

        core.queue.lock().await.next_prepared = Some(prep);
        core.remove_manual_queue_at(0).await;
        assert!(core.queue.lock().await.next_prepared.is_none());

        // Returning via previous_track from active_manual_track lands on context index (c1), not c0
        core.queue.lock().await.active_manual_track = Some(mk("m1"));
        core.previous_track().await.unwrap();
        let snap = core.snapshot().await;
        assert_eq!(snap.track.as_ref().map(|s| s.id.as_str()), Some("c1"));
        assert!(core.queue.lock().await.active_manual_track.is_none());
    }

    #[tokio::test]
    async fn clear_auth_removes_cached_taste_profile_while_keeping_library() {
        let tmp = tempdir().unwrap();
        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        let song = Song {
            id: "lib_1".into(),
            title: "Saved Song".into(),
            artist: "Saved Artist".into(),
            thumbnail: None,
            duration: 190,
        };
        core.toggle_like(&song).unwrap();
        core.create_playlist("Keep Me", std::slice::from_ref(&song))
            .unwrap();
        core.cache
            .db
            .save_taste_profile(&TasteProfile {
                session_valid: true,
                recent_tracks: vec![song.clone()],
                ..Default::default()
            })
            .unwrap();
        core.clear_auth().await.unwrap();
        assert!(core.cache.db.load_taste_profile().unwrap().is_none());
        assert_eq!(core.list_liked().unwrap().len(), 1);
        assert_eq!(core.list_playlists().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn ten_consecutive_natural_ends_advance_without_webview_consumer() {
        // Real valid PCM WAV decoded by Symphonia on the actual AudioEngine worker threads.
        let tmp = tempdir().unwrap();
        let sr: u32 = 48_000;
        let frames: u32 = 4_800; // 100 ms per track
        let channels: u16 = 2;
        let data_len = frames * channels as u32 * 2;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * channels as u32 * 2).to_le_bytes());
        wav.extend_from_slice(&(channels * 2).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(44 + data_len as usize, 0);

        let mk_song = |i: usize| Song {
            id: format!("nat_{i}"),
            title: format!("Natural Track {i}"),
            artist: format!("Artist {i}"),
            thumbnail: None,
            duration: 180,
        };
        let mk_prepared = |i: usize| {
            let p = tmp.path().join(format!("nat_{i}.wav"));
            std::fs::write(&p, &wav).unwrap();
            crate::cache::PreparedAudio {
                song_id: format!("nat_{i}"),
                audio_path: p,
                analysis: crate::models::TrackAnalysis {
                    duration: 180.0,
                    bpm: 120.0,
                    beat_offset: 0.0,
                    confidence: 0.9,
                    leading_silence: 0.0,
                    audio_end: 180.0,
                    loudness_dbfs: Some(-12.0),
                },
                progressive: None,
            }
        };

        let total_transitions = 10usize;
        let songs: Vec<Song> = (0..=total_transitions).map(mk_song).collect();
        let preps: Vec<crate::cache::PreparedAudio> =
            (0..=total_transitions).map(mk_prepared).collect();

        let core = SanjeVibeCore::new_headless(tmp.path()).unwrap();
        core.play_queue(songs.clone(), 0).await.unwrap();

        let mut seen = vec!["nat_0".to_string()];
        let mut prev_gen = core.coordinator.current_gen();

        for i in 0..total_transitions {
            let cur_id = format!("nat_{i}");
            let next_id = format!("nat_{}", i + 1);
            // Seed real decoded WAV for current & next track so no external network is touched.
            core.audio.start_track_for_generation(
                &preps[i],
                0.0,
                Some(crate::perf::CancelToken::new()),
                prev_gen,
            );
            {
                let mut q = core.queue.lock().await;
                q.current_prepared = Some(preps[i].clone());
                q.next_prepared = Some(preps[i + 1].clone());
                q.is_loading = false;
                q.last_error = None;
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                if core.audio.active_deck_timing().first_sample_ms.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(
                core.audio.active_deck_timing().first_sample_ms.is_some(),
                "decoder must produce PCM for {cur_id}"
            );

            // Simulate natural EOF with ZERO UI/WebView consumer reading snapshots.
            // Use duration <= 5.0 so headless mode (where no cpal callback advances
            // deck_frames_consumed) exercises EngineTickEvent::Finished rather than
            // the premature-EOF DecodeFailed guard.
            core.audio.simulate_natural_end_for_test(&cur_id, 1.0);
            let emitted = core.step_coarse_only().await;
            let snap = emitted.unwrap_or(core.snapshot().await);

            let actual_id = snap.track.as_ref().map(|t| t.id.as_str());
            assert_eq!(
                actual_id,
                Some(next_id.as_str()),
                "transition {i} must advance {cur_id} -> {next_id}"
            );
            assert!(
                snap.generation > prev_gen,
                "generation must strictly increase on transition {i}: prev={prev_gen} next={}",
                snap.generation
            );
            assert!(
                snap.error.is_none(),
                "unexpected error on transition {i}: {:?}",
                snap.error
            );
            prev_gen = snap.generation;
            seen.push(next_id);
        }

        assert_eq!(seen.len(), total_transitions + 1);
        let unique: std::collections::HashSet<&str> = seen.iter().map(|s| s.as_str()).collect();
        assert_eq!(unique.len(), total_transitions + 1, "no duplicate tracks");
    }

    #[tokio::test]
    async fn full_core_auto_advances_100_tracks_with_real_callback_and_zero_ui() {
        // Exercises full SanjeVibeCore -> PlaybackCoordinator -> AudioEngine -> Symphonia WAV
        // decoder -> AudioCallbackProcessor::process_block -> ring drain -> EngineTickEvent::Finished
        // -> next_track_natural() across 100 transitions (including RepeatAll wrap, manual queue,
        // inflated/missing durations, AutoMix off/on, and 44.1/48 kHz) with ZERO simulate_natural_end
        // and ZERO UI/WebView consumer.
        let tmp = tempdir().unwrap();
        let make_wav = |sr: u32, frames: u32, freq: f32| {
            let ch: u16 = 2;
            let data_len = frames * ch as u32 * 2;
            let mut wav = Vec::with_capacity(44 + data_len as usize);
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data_len).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&ch.to_le_bytes());
            wav.extend_from_slice(&sr.to_le_bytes());
            wav.extend_from_slice(&(sr * ch as u32 * 2).to_le_bytes());
            wav.extend_from_slice(&(ch * 2).to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&data_len.to_le_bytes());
            for f in 0..frames {
                let s = ((2.0 * std::f32::consts::PI * freq * f as f32 / sr as f32).sin()
                    * 0.4
                    * 32767.0) as i16;
                wav.extend_from_slice(&s.to_le_bytes());
                wav.extend_from_slice(&s.to_le_bytes());
            }
            wav
        };
        // 270 ms real stereo PCM fixtures (>= 0.25s minimum decoded-frames guard for 3:00 tracks).
        let wav_48_bytes = make_wav(48_000, 12_960, 440.0);
        let wav_44_bytes = make_wav(44_100, 11_907, 523.25);

        let (core, mut proc) = SanjeVibeCore::new_with_callback_harness(tmp.path()).unwrap();
        core.audio.set_host_running_for_test(true);
        let cb_stop = Arc::new(AtomicBool::new(false));
        let cb_stop_t = cb_stop.clone();
        let cb_thread = std::thread::spawn(move || {
            let mut buf = vec![0.0f32; 256 * 2];
            while !cb_stop_t.load(Ordering::Relaxed) {
                proc.process_block(&mut buf, 2);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });

        let total = 100usize;
        let cache_dir = tmp.path().join("cache").join("audio");
        std::fs::create_dir_all(&cache_dir).unwrap();
        let songs: Vec<Song> = (0..=total)
            .map(|i| {
                // Valid 11-char IDs for CacheLru::existing_audio_path.
                let id = format!("fc_trk_{i:04}");
                let bytes = if i.is_multiple_of(2) {
                    &wav_48_bytes
                } else {
                    &wav_44_bytes
                };
                std::fs::write(cache_dir.join(format!("{id}.m4a")), bytes).unwrap();
                Song {
                    id,
                    title: format!("Full Core {i}"),
                    artist: format!("Artist {}", i % 10),
                    thumbnail: None,
                    duration: if i.is_multiple_of(5) { 0 } else { 1 },
                }
            })
            .collect();

        // Start playback ONCE and let the production engine advance independently 100 times.
        core.play_queue(songs, 0).await.unwrap();
        let mut prev_gen = core.coordinator.current_gen();
        let mut advanced_tracks = 0usize;
        let mut expected_idx = 1usize;

        while advanced_tracks < total {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let mut moved = false;
            while std::time::Instant::now() < deadline {
                if let Some(snap) = core.step_coarse_only().await {
                    let cur_id = snap.track.as_ref().map(|t| t.id.as_str());
                    let expected_id = format!("fc_trk_{expected_idx:04}");
                    if cur_id == Some(expected_id.as_str()) && snap.generation > prev_gen {
                        assert!(
                            snap.error.is_none(),
                            "unexpected error on transition {expected_idx}: {:?}",
                            snap.error
                        );
                        prev_gen = snap.generation;
                        advanced_tracks += 1;
                        expected_idx += 1;
                        moved = true;
                        break;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            assert!(
                moved,
                "core failed to naturally advance to fc_trk_{expected_idx:04} (completed={advanced_tracks})"
            );
        }

        cb_stop.store(true, Ordering::Relaxed);
        let _ = cb_thread.join();
        core.audio.set_host_running_for_test(false);
        assert_eq!(advanced_tracks, total);
    }

    #[tokio::test]
    async fn single_seed_empty_queue_autoplay_discovers_and_advances_100_transitions() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        let tmp = tempdir().unwrap();
        let make_wav = |sr: u32, frames: u32, freq: f32| {
            let ch: u16 = 2;
            let data_len = frames * ch as u32 * 2;
            let mut wav = Vec::with_capacity(44 + data_len as usize);
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data_len).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&ch.to_le_bytes());
            wav.extend_from_slice(&sr.to_le_bytes());
            wav.extend_from_slice(&(sr * ch as u32 * 2).to_le_bytes());
            wav.extend_from_slice(&(ch * 2).to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&data_len.to_le_bytes());
            for f in 0..frames {
                let s = ((2.0 * std::f32::consts::PI * freq * f as f32 / sr as f32).sin()
                    * 0.4
                    * 32767.0) as i16;
                wav.extend_from_slice(&s.to_le_bytes());
                wav.extend_from_slice(&s.to_le_bytes());
            }
            wav
        };
        // 270 ms real stereo PCM fixtures (>= 0.25s minimum decoded-frames guard for 3:00 tracks).
        let wav_48_bytes = make_wav(48_000, 12_960, 440.0);
        let wav_44_bytes = make_wav(44_100, 11_907, 523.25);

        let cache_dir = tmp.path().join("cache").join("audio");
        std::fs::create_dir_all(&cache_dir).unwrap();
        // Seed + 140 discoverable AutoPlay pool tracks cached as real playable audio
        // (note: NONE of them are added to the queue; only the 1 seed track starts!).
        std::fs::write(cache_dir.join("ap_seed_000.m4a"), &wav_48_bytes).unwrap();
        for i in 1..=140usize {
            let id = format!("ap_trk_{i:04}");
            let bytes = if i.is_multiple_of(2) {
                &wav_48_bytes
            } else {
                &wav_44_bytes
            };
            std::fs::write(cache_dir.join(format!("{id}.m4a")), bytes).unwrap();
        }

        // Loopback mock InnerTube server returning batches of 10 tracks with duplicates,
        // periodic transient 500s, slow responses, and an unavailable uncached track.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}/youtubei/v1");
        let server_stop = Arc::new(AtomicBool::new(false));
        let server_stop_t = server_stop.clone();
        let next_cursor = Arc::new(AtomicUsize::new(1));
        let next_reqs = Arc::new(AtomicUsize::new(0));
        let next_reqs_dbg = next_reqs.clone();
        let server_handle = std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            while !server_stop_t.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0u8; 32768];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            continue;
                        }
                        let raw = String::from_utf8_lossy(&buf[..n]);
                        let first = raw.lines().next().unwrap_or("");
                        let path = first
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/")
                            .split('?')
                            .next()
                            .unwrap_or("/");
                        let (status, json_body) = if path.ends_with("/next") {
                            let req_n = next_reqs.fetch_add(1, Ordering::Relaxed);
                            if req_n == 2 {
                                // Simulated transient provider 500 error (must recover via other sources/retry)
                                (500u16, serde_json::json!({"error": "transient"}))
                            } else {
                                if req_n % 4 == 1 {
                                    std::thread::sleep(std::time::Duration::from_millis(80));
                                }
                                let start = next_cursor.fetch_add(8, Ordering::Relaxed);
                                let mut items = Vec::new();
                                for offset in 0..8usize {
                                    let idx = ((start + offset - 1) % 140) + 1;
                                    let vid = format!("ap_trk_{idx:04}");
                                    items.push(serde_json::json!({
                                        "playlistPanelVideoRenderer": {
                                            "videoId": vid,
                                            "title": { "runs": [{ "text": format!("AutoPlay Song {idx}") }] },
                                            "longBylineText": { "runs": [{ "text": format!("Artist {}", idx % 18) }] },
                                            "lengthText": { "simpleText": "3:00" }
                                        }
                                    }));
                                }
                                // Inject a duplicate candidate inside every batch (must be deduped cleanly)
                                if let Some(first_item) = items.first().cloned() {
                                    items.push(first_item);
                                }
                                (
                                    200u16,
                                    serde_json::json!({
                                        "contents": {
                                            "twoColumnWatchNextResults": {
                                                "playlist": {
                                                    "playlist": {
                                                        "contents": items
                                                    }
                                                }
                                            }
                                        }
                                    }),
                                )
                            }
                        } else {
                            (500u16, serde_json::json!({"error": "unavailable"}))
                        };
                        let body_bytes = serde_json::to_vec(&json_body).unwrap();
                        let resp = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body_bytes.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&body_bytes);
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let (core, mut proc) = SanjeVibeCore::new_with_callback_harness(tmp.path()).unwrap();
        core.innertube
            .set_api_base_url_for_tests(Some(base_url))
            .await;
        core.audio.set_host_running_for_test(true);
        let cb_stop = Arc::new(AtomicBool::new(false));
        let cb_stop_t = cb_stop.clone();
        let cb_thread = std::thread::spawn(move || {
            let mut buf = vec![0.0f32; 256 * 2];
            while !cb_stop_t.load(Ordering::Relaxed) {
                proc.process_block(&mut buf, 2);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });

        // Start playback with EXACTLY ONE track and an EMPTY upcoming queue!
        let seed = Song {
            id: "ap_seed_000".into(),
            title: "Seed Track".into(),
            artist: "Seed Artist".into(),
            thumbnail: None,
            duration: 1,
        };
        let initial_snap = core.play_song(seed).await.unwrap();
        assert_eq!(initial_snap.queue.len(), 1);
        assert!(initial_snap.autoplay_similar_songs);

        let target_transitions = 100usize;
        let mut transitions = 0usize;
        let mut prev_gen = initial_snap.generation;
        let mut prev_track_id = "ap_seed_000".to_string();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(55);

        while transitions < target_transitions && std::time::Instant::now() < deadline {
            if let Some(snap) = core.step_coarse_only().await {
                if let Some(ref tr) = snap.track {
                    if snap.generation > prev_gen && tr.id != prev_track_id {
                        assert!(
                            snap.error.is_none(),
                            "unexpected error during true autoplay transition {}: {:?}",
                            transitions + 1,
                            snap.error
                        );
                        prev_gen = snap.generation;
                        prev_track_id = tr.id.clone();
                        transitions += 1;
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }

        let diag_snap = core.snapshot().await;
        let diag_autoplay = core.last_autoplay_diag.lock().await.clone();
        let reqs_seen = next_reqs_dbg.load(Ordering::Relaxed);
        cb_stop.store(true, Ordering::Relaxed);
        let _ = cb_thread.join();
        core.audio.set_host_running_for_test(false);
        server_stop.store(true, Ordering::Relaxed);
        let _ = server_handle.join();
        core.innertube.set_api_base_url_for_tests(None).await;

        assert_eq!(
            transitions, target_transitions,
            "true 1-track AutoPlay only reached {transitions}/{target_transitions} (reqs={reqs_seen}, phase={:?}, err={:?}, queue_len={}, cur={:?}, diag={diag_autoplay:?})",
            diag_snap.phase,
            diag_snap.error,
            diag_snap.queue.len(),
            diag_snap.track.as_ref().map(|t| t.id.as_str())
        );
    }
}
