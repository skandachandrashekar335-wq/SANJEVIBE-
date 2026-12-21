pub mod analysis;
pub mod audio;
pub mod cache;
pub mod dsp;
pub mod error;
pub mod innertube;
pub mod lyrics;
pub mod models;

use crate::analysis::plan_transition_with_crossfade;
use crate::audio::{AudioEngine, EngineTickEvent};
use crate::cache::{CacheManager, PreparedAudio, DEFAULT_CACHE_LIMIT_BYTES};
use crate::error::Result;
use crate::innertube::InnerTubeClient;
use crate::lyrics::LyricsClient;
use crate::models::{
    AudioMode, BrowsePage, BrowseSection, DjDeckControls, EngineerParams, ImportSummary,
    LocalAuthState, LyricLine, MixerConfig, PlaybackStateEvent, PlaylistRecord, RefKind,
    SearchFilter, SearchPage, Song, StudioPreset, TrackRecord,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

struct QueueState {
    items: Vec<Song>,
    original_items: Vec<Song>,
    index: usize,
    repeat_mode: RepeatMode,
    current_prepared: Option<PreparedAudio>,
    next_prepared: Option<PreparedAudio>,
    is_loading: bool,
    last_error: Option<String>,
    listened_accum_sec: f64,
    play_recorded_for_current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

/// High-level shared SanjeVibe core orchestrator used identically across desktop & mobile platforms.
pub struct SanjeVibeCore {
    pub data_dir: PathBuf,
    pub innertube: Arc<InnerTubeClient>,
    pub cache: Arc<CacheManager>,
    pub lyrics: Arc<LyricsClient>,
    pub audio: Arc<AudioEngine>,
    queue: Arc<Mutex<QueueState>>,
    /// Monotonic generation token cancelling stale async downloads when users switch tracks rapidly.
    playback_gen: Arc<AtomicU64>,
}

impl SanjeVibeCore {
    pub fn new(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::with_options(data_dir, DEFAULT_CACHE_LIMIT_BYTES, true)
    }

    pub fn new_headless(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::with_options(data_dir, DEFAULT_CACHE_LIMIT_BYTES, false)
    }

    pub fn with_options(
        data_dir: impl AsRef<Path>,
        cache_limit_bytes: u64,
        open_audio_device: bool,
    ) -> Result<Self> {
        let dir = data_dir.as_ref().to_path_buf();
        let innertube = Arc::new(InnerTubeClient::new()?);
        let cache = Arc::new(CacheManager::new(&dir, cache_limit_bytes)?);
        let lyrics = Arc::new(LyricsClient::new()?);
        let audio = if open_audio_device {
            Arc::new(AudioEngine::new())
        } else {
            Arc::new(AudioEngine::new_headless())
        };

        // Hydrate saved normal profile snapshot if app closed while a Studio Preset was active
        if let Ok(Some(saved)) = cache.db.load_normal_profile() {
            audio.seed_previous_normal_profile(saved);
        }

        Ok(Self {
            data_dir: dir,
            innertube,
            cache,
            lyrics,
            audio,
            queue: Arc::new(Mutex::new(QueueState {
                items: Vec::new(),
                original_items: Vec::new(),
                index: 0,
                repeat_mode: RepeatMode::Off,
                current_prepared: None,
                next_prepared: None,
                is_loading: false,
                last_error: None,
                listened_accum_sec: 0.0,
                play_recorded_for_current: false,
            })),
            playback_gen: Arc::new(AtomicU64::new(0)),
        })
    }

    pub async fn restore_auth(&self) -> Result<LocalAuthState> {
        let auth = self.cache.db.load_auth_state()?;
        self.innertube.set_auth(auth.clone()).await;
        Ok(auth)
    }

    pub async fn set_auth(&self, state: LocalAuthState) -> Result<()> {
        self.innertube.set_auth(state.clone()).await;
        self.cache.db.save_auth_state(&state)?;
        Ok(())
    }

    pub async fn clear_auth(&self) -> Result<()> {
        self.innertube.set_auth(LocalAuthState::default()).await;
        self.cache.db.clear_auth_state()?;
        Ok(())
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
        self.innertube.explore().await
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
        self.lyrics.search_manual(title, artist, duration_secs).await
    }

    // --- Playback Queue & Two-Deck AutoMix Transport ---

    pub async fn play_queue(&self, songs: Vec<Song>, start_index: usize) -> Result<PlaybackStateEvent> {
        if songs.is_empty() {
            return Ok(self.snapshot().await);
        }
        let idx = start_index.min(songs.len() - 1);
        let gen = self.playback_gen.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut q = self.queue.lock().await;
            q.items = songs.clone();
            q.original_items = songs;
            q.index = idx;
            q.next_prepared = None;
            q.is_loading = true;
            q.last_error = None;
            q.listened_accum_sec = 0.0;
            q.play_recorded_for_current = false;
        }
        self.load_current_and_prefetch(gen).await;
        Ok(self.snapshot().await)
    }

    pub async fn play_song(&self, song: Song) -> Result<PlaybackStateEvent> {
        let mut queue = vec![song.clone()];
        if let Ok(mix) = self.innertube.up_next_mix(&song.id).await {
            for s in mix.into_iter().take(25) {
                if !self.is_disliked(&s.id) {
                    queue.push(s);
                }
            }
        }
        self.play_queue(queue, 0).await
    }

    pub async fn toggle_play_pause(&self) -> PlaybackStateEvent {
        if self.audio.is_playing() {
            self.audio.pause();
        } else {
            self.audio.resume();
        }
        self.snapshot().await
    }

    pub async fn seek(&self, seconds: f64) -> PlaybackStateEvent {
        self.audio.seek(seconds);
        let q = self.queue.lock().await;
        if let (Some(cur), Some(nxt)) = (q.current_prepared.as_ref(), q.next_prepared.as_ref()) {
            if self.audio.mixer_config().automix_enabled {
                let xfade = self.audio.engineer_params().crossfade_sec;
                let plan =
                    plan_transition_with_crossfade(&cur.analysis, &nxt.analysis, seconds, xfade);
                self.audio.schedule_next(nxt, plan);
            }
        }
        drop(q);
        self.snapshot().await
    }

    pub async fn next_track(&self) -> Result<PlaybackStateEvent> {
        if let Some(swapped_id) = self.audio.cut_to_scheduled() {
            let gen = self.playback_gen.fetch_add(1, Ordering::SeqCst) + 1;
            let mut q = self.queue.lock().await;
            if let Some(pos) = q.items.iter().position(|s| s.id == swapped_id) {
                q.index = pos;
                q.current_prepared = q.next_prepared.take();
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
            }
            drop(q);
            self.prefetch_next(gen).await;
            return Ok(self.snapshot().await);
        }

        let next_idx_opt = {
            let mut q = self.queue.lock().await;
            if let Some(cur_song) = q.items.get(q.index).cloned() {
                if !q.play_recorded_for_current {
                    let _ = self.cache.db.record_skip(&cur_song);
                }
            }
            if q.index + 1 < q.items.len() {
                q.index += 1;
                Some(q.index)
            } else if q.repeat_mode == RepeatMode::All && !q.items.is_empty() {
                q.index = 0;
                Some(0)
            } else {
                None
            }
        };

        if next_idx_opt.is_some() {
            let gen = self.playback_gen.fetch_add(1, Ordering::SeqCst) + 1;
            {
                let mut q = self.queue.lock().await;
                q.is_loading = true;
                q.next_prepared = None;
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
            }
            self.load_current_and_prefetch(gen).await;
        }
        Ok(self.snapshot().await)
    }

    pub async fn previous_track(&self) -> Result<PlaybackStateEvent> {
        if self.audio.current_position_sec() > 3.0 {
            return Ok(self.seek(0.0).await);
        }
        let prev_idx_opt = {
            let mut q = self.queue.lock().await;
            if q.index > 0 {
                q.index -= 1;
                Some(q.index)
            } else {
                None
            }
        };
        if prev_idx_opt.is_some() {
            let gen = self.playback_gen.fetch_add(1, Ordering::SeqCst) + 1;
            {
                let mut q = self.queue.lock().await;
                q.is_loading = true;
                q.next_prepared = None;
                q.listened_accum_sec = 0.0;
                q.play_recorded_for_current = false;
            }
            self.load_current_and_prefetch(gen).await;
        }
        Ok(self.snapshot().await)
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
            if let (Some(cur), Some(nxt)) = (q.current_prepared.as_ref(), q.next_prepared.as_ref()) {
                let pos = self.audio.current_position_sec();
                let xfade = self.audio.engineer_params().crossfade_sec;
                let plan =
                    plan_transition_with_crossfade(&cur.analysis, &nxt.analysis, pos, xfade);
                self.audio.schedule_next(nxt, plan);
            }
        }
        self.snapshot().await
    }

    pub async fn tick_60hz(&self) -> Option<PlaybackStateEvent> {
        let events = self.audio.step();
        let is_playing = self.audio.is_playing();
        {
            let mut q = self.queue.lock().await;
            if is_playing {
                q.listened_accum_sec += 1.0 / 60.0;
                if q.listened_accum_sec >= 30.0 && !q.play_recorded_for_current {
                    if let Some(song) = q.items.get(q.index).cloned() {
                        let _ = self.cache.db.record_play(&song, 30.0);
                        q.play_recorded_for_current = true;
                    }
                }
            }
        }

        for ev in events {
            match ev {
                EngineTickEvent::Swapped { new_song_id } => {
                    let gen = self.playback_gen.load(Ordering::SeqCst);
                    {
                        let mut q = self.queue.lock().await;
                        if let Some(pos) = q.items.iter().position(|s| s.id == new_song_id) {
                            q.index = pos;
                            q.current_prepared = q.next_prepared.take();
                            q.listened_accum_sec = 0.0;
                            q.play_recorded_for_current = false;
                        }
                    }
                    self.prefetch_next(gen).await;
                }
                EngineTickEvent::Finished => {
                    let _ = self.next_track().await;
                }
                EngineTickEvent::MixingChanged(_) => {}
            }
        }
        Some(self.snapshot().await)
    }

    pub async fn snapshot(&self) -> PlaybackStateEvent {
        let q = self.queue.lock().await;
        let track = q.items.get(q.index).cloned();
        let artwork_url = track.as_ref().map(|s| s.artwork_url(600));
        let analysis = self.audio.current_analysis();
        let duration_sec = {
            let d = self.audio.current_duration_sec();
            if d > 0.0 {
                d
            } else {
                track.as_ref().map(|t| t.duration as f64).unwrap_or(0.0)
            }
        };
        let cfg = self.audio.mixer_config();

        PlaybackStateEvent {
            track,
            artwork_url,
            is_playing: self.audio.is_playing(),
            is_loading: q.is_loading,
            is_mixing: self.audio.is_mixing(),
            position_sec: self.audio.current_position_sec(),
            duration_sec,
            bpm: analysis.as_ref().map(|a| a.bpm),
            beat_confidence: analysis.as_ref().map(|a| a.confidence).unwrap_or(0.0),
            rms_amplitude: self.audio.rms_amplitude(),
            beat_pulse: self.audio.current_beat_pulse(),
            volume: self.audio.volume(),
            audio_mode: cfg.audio_mode,
            automix_enabled: cfg.automix_enabled,
            active_preset_id: self.audio.active_preset_id(),
            has_previous_normal_profile: self.audio.has_previous_normal_profile(),
            queue: q.items.clone(),
            queue_index: q.index,
            error: q.last_error.clone(),
        }
    }

    // --- Library, Playlists, Offline Downloads, Presets & Backup ---

    pub fn toggle_like(&self, song: &Song) -> Result<bool> {
        self.cache.db.toggle_like(song)
    }

    pub fn set_disliked(&self, song: &Song, disliked: bool) -> Result<()> {
        self.cache.db.set_disliked(song, disliked)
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

    pub async fn download_offline(&self, song: &Song) -> Result<PathBuf> {
        self.cache
            .download_offline(song, &self.innertube, &self.data_dir)
            .await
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
        let preset = self
            .cache
            .db
            .get_studio_preset(id)?
            .ok_or_else(|| crate::error::CoreError::NotFound(format!("Studio preset not found: {id}")))?;
        if let Some(captured) = self.audio.apply_studio_preset(&preset) {
            self.cache.db.save_normal_profile(&captured)?;
        }
        if preset.automix_enabled {
            let q = self.queue.lock().await;
            if let (Some(cur), Some(nxt)) = (q.current_prepared.as_ref(), q.next_prepared.as_ref()) {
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

    pub fn export_backup_json(&self) -> Result<String> {
        self.cache.db.export_backup_json()
    }

    pub fn import_backup_json(&self, json: &str) -> Result<ImportSummary> {
        self.cache.db.import_backup_json(json)
    }

    async fn load_current_and_prefetch(&self, gen: u64) {
        let (song_opt, pinned) = {
            let q = self.queue.lock().await;
            let song = q.items.get(q.index).cloned();
            let mut p = HashSet::new();
            if let Some(ref s) = song {
                p.insert(s.id.clone());
            }
            if let Some(n) = q.items.get(q.index + 1) {
                p.insert(n.id.clone());
            }
            (song, p)
        };

        let Some(song) = song_opt else {
            if self.playback_gen.load(Ordering::SeqCst) == gen {
                self.queue.lock().await.is_loading = false;
            }
            return;
        };

        match self.cache.prepare_track(&song, &self.innertube, &pinned).await {
            Ok(prepared) => {
                // Drop stale download result if user already clicked a newer song
                if self.playback_gen.load(Ordering::SeqCst) != gen {
                    tracing::info!(
                        "Discarding stale load for song={} (gen={gen} != current)",
                        song.id
                    );
                    return;
                }
                self.audio
                    .start_track(&prepared, prepared.analysis.leading_silence);
                let mut q = self.queue.lock().await;
                q.current_prepared = Some(prepared);
                q.is_loading = false;
                q.last_error = None;
            }
            Err(err) => {
                if self.playback_gen.load(Ordering::SeqCst) != gen {
                    return;
                }
                let mut q = self.queue.lock().await;
                q.is_loading = false;
                q.last_error = Some(err.to_string());
            }
        }
        drop(pinned);
        self.prefetch_next(gen).await;
    }

    async fn prefetch_next(&self, gen: u64) {
        if self.playback_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let (cur_opt, next_song_opt, pinned) = {
            let q = self.queue.lock().await;
            let cur = q.current_prepared.clone();
            let next_song = q.items.get(q.index + 1).cloned();
            let mut p = HashSet::new();
            if let Some(ref c) = cur {
                p.insert(c.song_id.clone());
            }
            if let Some(ref n) = next_song {
                p.insert(n.id.clone());
            }
            (cur, next_song, p)
        };

        let Some(next_song) = next_song_opt else {
            return;
        };

        if let Ok(next_prep) = self
            .cache
            .prepare_track(&next_song, &self.innertube, &pinned)
            .await
        {
            if self.playback_gen.load(Ordering::SeqCst) != gen {
                tracing::info!(
                    "Discarding stale prefetch for song={} (gen={gen})",
                    next_song.id
                );
                return;
            }
            if let Some(cur_prep) = cur_opt {
                if self.audio.mixer_config().automix_enabled {
                    let pos = self.audio.current_position_sec();
                    let xfade = self.audio.engineer_params().crossfade_sec;
                    let plan = plan_transition_with_crossfade(
                        &cur_prep.analysis,
                        &next_prep.analysis,
                        pos,
                        xfade,
                    );
                    if plan.mix_start_a.is_finite() {
                        self.audio.schedule_next(&next_prep, plan);
                    }
                }
            }
            self.queue.lock().await.next_prepared = Some(next_prep);
        }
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
}
