use serde::{Deserialize, Serialize};

/// Canonical playable song model used across InnerTube, cache, library, lyrics, and audio engine.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail: Option<String>,
    /// Duration in seconds (`0` when unknown).
    pub duration: u32,
}

impl Song {
    /// Returns a sized YouTube artwork URL or upgraded high-res fallback thumbnail URL
    /// backed by the single canonical `crate::artwork` pipeline.
    pub fn artwork_url(&self, px: u32) -> String {
        crate::artwork::upgrade_artwork_url(self.thumbnail.as_deref(), Some(&self.id), px)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefKind {
    Album,
    Artist,
    Playlist,
    Category,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRef {
    pub kind: RefKind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub params: Option<String>,
    #[serde(default)]
    pub color: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BrowseItem {
    Song { song: Song },
    Page { page: PageRef },
}

impl BrowseItem {
    pub fn id(&self) -> String {
        match self {
            BrowseItem::Song { song } => format!("s:{}", song.id),
            BrowseItem::Page { page } => format!(
                "{:?}:{}{}",
                page.kind,
                page.id,
                page.params.as_deref().unwrap_or("")
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shelf {
    pub title: String,
    pub songs: Vec<Song>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseSection {
    pub title: String,
    pub items: Vec<BrowseItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchFilterChip {
    pub title: String,
    pub params: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub top: Option<BrowseItem>,
    pub items: Vec<BrowseItem>,
    pub filters: Vec<SearchFilterChip>,
}

/// High-level search filter tabs aligned with YouTube Music search chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchFilter {
    All,
    Songs,
    Albums,
    Artists,
    Videos,
    Playlists,
}

impl SearchFilter {
    /// Static YouTube Music InnerTube search `params` tokens matching Lumo / InnerTube web-remix.
    pub fn innertube_params(self) -> Option<&'static str> {
        match self {
            SearchFilter::All => None,
            SearchFilter::Songs => Some("EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D"),
            SearchFilter::Albums => Some("EgWKAQIYAWoKEAMQBBAJEAoQBQ%3D%3D"),
            SearchFilter::Artists => Some("EgWKAQIgAWoKEAMQBBAJEAoQBQ%3D%3D"),
            SearchFilter::Videos => Some("EgWKAQIQAWoKEAMQBBAJEAoQBQ%3D%3D"),
            SearchFilter::Playlists => Some("EgWKAQIoAWoKEAMQBBAJEAoQBQ%3D%3D"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseHeader {
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePage {
    pub header: Option<BrowseHeader>,
    pub sections: Vec<BrowseSection>,
}

/// Synced or unsynced lyric word for karaoke / word-synced playback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub time_sec: f64,
    pub duration_sec: f64,
    pub text: String,
}

/// A single lyric line (word-synced, line-synced, or plain text).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub id: usize,
    pub time_sec: Option<f64>,
    pub duration_sec: Option<f64>,
    pub text: String,
    pub romanized: Option<String>,
    #[serde(default)]
    pub words: Vec<LyricWord>,
}

/// Result of one-time beat/BPM & silence detection on a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackAnalysis {
    pub duration: f64,
    pub bpm: f64,
    pub beat_offset: f64,
    pub confidence: f64,
    pub leading_silence: f64,
    pub audio_end: f64,
    #[serde(default)]
    pub loudness_dbfs: Option<f64>,
}

/// AutoMix transition plan between outgoing track A and incoming track B.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionPlan {
    pub mix_start_a: f64,
    pub overlap: f64,
    pub start_b: f64,
    pub rate_b: f64,
    pub beat_matched: bool,
}

/// DSP audio modes unified in the single Rust real-time pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum AudioMode {
    #[default]
    #[serde(alias = "normal")]
    Standard = 0,
    VocalFocus = 1,
    BassMode = 2,
    NightMode = 3,
    Spatial = 4,
    Engineer = 5,
}

impl AudioMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => AudioMode::VocalFocus,
            2 => AudioMode::BassMode,
            3 => AudioMode::NightMode,
            4 => AudioMode::Spatial,
            5 => AudioMode::Engineer,
            _ => AudioMode::Standard,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum EqBandFilterType {
    #[default]
    Peaking = 0,
    LowShelf = 1,
    HighShelf = 2,
}

impl EqBandFilterType {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => EqBandFilterType::LowShelf,
            2 => EqBandFilterType::HighShelf,
            _ => EqBandFilterType::Peaking,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBandConfig {
    pub freq_hz: f64,
    pub q: f64,
    pub gain_db: f64,
    pub filter_type: EqBandFilterType,
    pub enabled: bool,
}

pub const ISO_EQ_FREQUENCIES: [f64; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// Full Custom Mixer + DSP preset configuration persisted to SQLite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerConfig {
    pub preset_name: String,
    pub preamp_db: f64,
    pub gain_db: f64,
    /// `0.0` = mono, `1.0` = natural stereo, `2.0` = wide stereo.
    pub stereo_width: f64,
    /// `-1.0` = full left, `0.0` = center, `+1.0` = full right.
    pub balance: f64,
    pub bands: [EqBandConfig; 10],
    pub audio_mode: AudioMode,
    pub automix_enabled: bool,
}

impl Default for MixerConfig {
    fn default() -> Self {
        let mut bands = [EqBandConfig {
            freq_hz: 1000.0,
            q: 1.0,
            gain_db: 0.0,
            filter_type: EqBandFilterType::Peaking,
            enabled: true,
        }; 10];
        for (idx, freq) in ISO_EQ_FREQUENCIES.iter().enumerate() {
            bands[idx].freq_hz = *freq;
            bands[idx].filter_type = if idx == 0 {
                EqBandFilterType::LowShelf
            } else if idx == 9 {
                EqBandFilterType::HighShelf
            } else {
                EqBandFilterType::Peaking
            };
        }
        Self {
            preset_name: "Flat Reference".to_string(),
            preamp_db: 0.0,
            gain_db: 0.0,
            stereo_width: 1.0,
            balance: 0.0,
            bands,
            audio_mode: AudioMode::Standard,
            automix_enabled: true,
        }
    }
}

/// Complete atomic Studio Preset persisted in SQLite (`studio_presets` table).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub is_builtin: bool,
    pub eq_bands: [f64; 10],
    #[serde(default = "default_eq_q")]
    pub eq_q: [f64; 10],
    pub preamp_db: f64,
    pub gain_db: f64,
    pub stereo_width: f64,
    pub balance: f64,
    pub bass_shelf_db: f64,
    pub vocal_presence_db: f64,
    #[serde(default)]
    pub vocal_hpf_hz: f64,
    #[serde(default)]
    pub spatial_air_db: f64,
    #[serde(default)]
    pub tape_drive: f64,
    pub comp_threshold_db: f64,
    pub comp_ratio: f64,
    #[serde(default = "default_comp_attack_ms")]
    pub comp_attack_ms: f64,
    #[serde(default = "default_comp_release_ms")]
    pub comp_release_ms: f64,
    pub limiter_ceiling_db: f64,
    pub crossfade_sec: f64,
    pub bass_swap_hz: f64,
    pub automix_enabled: bool,
    pub mode: AudioMode,
}

fn default_eq_q() -> [f64; 10] {
    [1.0; 10]
}

fn default_comp_attack_ms() -> f64 {
    10.0
}

fn default_comp_release_ms() -> f64 {
    120.0
}

impl StudioPreset {
    /// Converts this preset to its atomic `EngineerParams` DSP snapshot.
    pub fn to_engineer_params(&self) -> EngineerParams {
        EngineerParams {
            eq_bands: self.eq_bands,
            eq_q: self.eq_q,
            preamp_db: self.preamp_db,
            gain_db: self.gain_db,
            stereo_width: self.stereo_width,
            balance: self.balance,
            bass_shelf_db: self.bass_shelf_db,
            vocal_presence_db: self.vocal_presence_db,
            vocal_hpf_hz: self.vocal_hpf_hz,
            spatial_air_db: self.spatial_air_db,
            tape_drive: self.tape_drive,
            comp_threshold_db: self.comp_threshold_db,
            comp_ratio: self.comp_ratio,
            comp_attack_ms: self.comp_attack_ms,
            comp_release_ms: self.comp_release_ms,
            limiter_ceiling_db: self.limiter_ceiling_db,
            crossfade_sec: self.crossfade_sec,
            bass_swap_hz: self.bass_swap_hz,
            automix_enabled: self.automix_enabled,
            mode: self.mode,
        }
    }

    /// Projects this preset onto a `MixerConfig` so the Custom Mixer UI and DSP stay synchronized.
    pub fn to_mixer_config(&self) -> MixerConfig {
        let mut cfg = MixerConfig {
            preset_name: self.name.clone(),
            preamp_db: self.preamp_db,
            gain_db: self.gain_db,
            stereo_width: self.stereo_width,
            balance: self.balance,
            audio_mode: self.mode,
            automix_enabled: self.automix_enabled,
            ..Default::default()
        };
        for (i, band) in cfg.bands.iter_mut().enumerate() {
            band.gain_db = self.eq_bands[i].clamp(-12.0, 12.0);
            band.q = self.eq_q[i].clamp(0.2, 8.0);
            band.enabled = true;
        }
        cfg
    }
}

/// Real-time batched Sound Engineer mastering chain parameters sent atomically via SeqLock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineerParams {
    pub eq_bands: [f64; 10],
    #[serde(default = "default_eq_q")]
    pub eq_q: [f64; 10],
    pub preamp_db: f64,
    pub gain_db: f64,
    pub stereo_width: f64,
    pub balance: f64,
    pub bass_shelf_db: f64,
    pub vocal_presence_db: f64,
    #[serde(default)]
    pub vocal_hpf_hz: f64,
    #[serde(default)]
    pub spatial_air_db: f64,
    #[serde(default)]
    pub tape_drive: f64,
    pub comp_threshold_db: f64,
    pub comp_ratio: f64,
    #[serde(default = "default_comp_attack_ms")]
    pub comp_attack_ms: f64,
    #[serde(default = "default_comp_release_ms")]
    pub comp_release_ms: f64,
    pub limiter_ceiling_db: f64,
    pub crossfade_sec: f64,
    pub bass_swap_hz: f64,
    pub automix_enabled: bool,
    pub mode: AudioMode,
}

impl Default for EngineerParams {
    fn default() -> Self {
        Self {
            eq_bands: [0.0; 10],
            eq_q: [1.0; 10],
            preamp_db: 0.0,
            gain_db: 0.0,
            stereo_width: 1.0,
            balance: 0.0,
            bass_shelf_db: 0.0,
            vocal_presence_db: 0.0,
            vocal_hpf_hz: 0.0,
            spatial_air_db: 0.0,
            tape_drive: 0.0,
            comp_threshold_db: -18.0,
            comp_ratio: 1.0,
            comp_attack_ms: 10.0,
            comp_release_ms: 120.0,
            limiter_ceiling_db: -0.2,
            crossfade_sec: 8.0,
            bass_swap_hz: 200.0,
            automix_enabled: true,
            mode: AudioMode::Standard,
        }
    }
}

/// Real-time dual-deck DJ tuner controls transferred lock-free via SeqLock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DjDeckControls {
    pub manual_active: bool,
    pub deck_a_gain: f64,
    pub deck_b_gain: f64,
    /// `0.0` = full Deck A, `1.0` = full Deck B.
    pub crossfade: f64,
    /// Manual LR4 bass-swap crossover frequency in Hz (`100.0..=350.0`).
    pub bass_swap_hz: f64,
    pub bass_swap_enabled: bool,
    /// Relative tempo/pitch nudge (`-0.08..=0.08`, i.e. ±8%).
    pub tempo_nudge: f64,
}

impl Default for DjDeckControls {
    fn default() -> Self {
        Self {
            manual_active: false,
            deck_a_gain: 1.0,
            deck_b_gain: 1.0,
            crossfade: 0.0,
            bass_swap_hz: 200.0,
            bass_swap_enabled: true,
            tempo_nudge: 0.0,
        }
    }
}

/// Snapshot of the user's normal listening profile saved before applying a Studio Preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedNormalProfile {
    pub mixer_config: MixerConfig,
    pub engineer_params: EngineerParams,
}

/// Library track row persisted in SQLite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRecord {
    pub song: Song,
    pub liked: bool,
    pub liked_at: Option<String>,
    pub play_count: u32,
    pub skip_count: u32,
    pub last_played: Option<String>,
    pub disliked: bool,
    pub listened_seconds: f64,
    pub downloaded: bool,
    pub local_path: Option<String>,
}

/// Playlist row persisted in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRecord {
    pub id: i64,
    pub name: String,
    pub created_at: String,
    pub track_ids: Vec<String>,
}

/// Cross-platform JSON backup schema (Lumo v1 compatible + optional SanjeVibe mixer presets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryBackupFile {
    pub version: u32,
    pub exported: String,
    pub tracks: Vec<BackupTrackRecord>,
    pub playlists: Vec<BackupPlaylistRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mixer_presets: Vec<MixerConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub studio_presets: Vec<StudioPreset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupTrackRecord {
    pub song: Song,
    pub liked: bool,
    #[serde(default)]
    pub liked_at: Option<String>,
    pub play_count: u32,
    pub skip_count: u32,
    #[serde(default)]
    pub last_played: Option<String>,
    pub disliked: bool,
    pub listened_seconds: f64,
    pub downloaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPlaylistRecord {
    pub name: String,
    pub created_at: String,
    pub track_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub songs_imported: usize,
    pub playlists_imported: usize,
    pub presets_imported: usize,
    pub tracks_to_download: Vec<Song>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

/// Explicit playback lifecycle state owned by `PlaybackCoordinator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum PlaybackPhase {
    #[default]
    Idle = 0,
    Resolving = 1,
    Connecting = 2,
    Buffering = 3,
    Playing = 4,
    Paused = 5,
    Seeking = 6,
    Transitioning = 7,
    Recovering = 8,
    Failed = 9,
}

impl PlaybackPhase {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Resolving,
            2 => Self::Connecting,
            3 => Self::Buffering,
            4 => Self::Playing,
            5 => Self::Paused,
            6 => Self::Seeking,
            7 => Self::Transitioning,
            8 => Self::Recovering,
            9 => Self::Failed,
            _ => Self::Idle,
        }
    }
}

/// Compact telemetry event emitted at ~10–15 Hz only during active playback or mixing,
/// avoiding full queue serialization across Tauri IPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackTelemetryEvent {
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub core_epoch: String,
    pub generation: u64,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub rms_amplitude: f32,
    pub beat_pulse: f32,
    pub is_playing: bool,
    pub is_mixing: bool,
    pub buffer_ratio: f32,
    pub phase: PlaybackPhase,
}

/// Real-time playback state event streamed from Rust core to main UI & External Vinyl Display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStateEvent {
    pub track: Option<Song>,
    pub artwork_url: Option<String>,
    pub is_playing: bool,
    pub is_loading: bool,
    pub is_mixing: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub bpm: Option<f64>,
    pub beat_confidence: f64,
    pub rms_amplitude: f32,
    /// `0.0..=1.0` transient beat pulse decaying smoothly between detected beats.
    pub beat_pulse: f32,
    pub volume: f32,
    pub audio_mode: AudioMode,
    pub automix_enabled: bool,
    #[serde(default)]
    pub repeat_mode: RepeatMode,
    #[serde(default)]
    pub shuffle_enabled: bool,
    #[serde(default = "default_true")]
    pub autoplay_similar_songs: bool,
    #[serde(default)]
    pub active_preset_id: Option<String>,
    #[serde(default)]
    pub has_previous_normal_profile: bool,
    pub queue: Vec<Song>,
    pub queue_index: usize,
    /// Spotify-style priority manual queue (`Next in queue`) played before context `queue`.
    #[serde(default)]
    pub manual_queue: Vec<Song>,
    /// `true` while AutoPlay is actively fetching a replacement track after queue exhaustion.
    #[serde(default)]
    pub autoplay_finding: bool,
    #[serde(default)]
    pub mix_title: Option<String>,
    #[serde(default)]
    pub mix_subtitle: Option<String>,
    #[serde(default)]
    pub mix_source_label: Option<String>,
    #[serde(default)]
    pub phase: PlaybackPhase,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub core_epoch: String,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub buffer_ratio: f32,
    #[serde(default)]
    pub underruns: u64,
    pub error: Option<String>,
}

fn default_true() -> bool {
    true
}

impl Default for PlaybackStateEvent {
    fn default() -> Self {
        Self {
            track: None,
            artwork_url: None,
            is_playing: false,
            is_loading: false,
            is_mixing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            bpm: None,
            beat_confidence: 0.0,
            rms_amplitude: 0.0,
            beat_pulse: 0.0,
            volume: 1.0,
            audio_mode: AudioMode::Standard,
            automix_enabled: true,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            autoplay_similar_songs: true,
            active_preset_id: None,
            has_previous_normal_profile: false,
            queue: Vec::new(),
            queue_index: 0,
            manual_queue: Vec::new(),
            autoplay_finding: false,
            mix_title: None,
            mix_subtitle: None,
            mix_source_label: None,
            phase: PlaybackPhase::Idle,
            seq: 0,
            core_epoch: String::new(),
            generation: 0,
            buffer_ratio: 0.0,
            underruns: 0,
            error: None,
        }
    }
}

/// Local Google InnerTube account authentication state (stored only in OS keychain / local storage, never transmitted elsewhere).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LocalAuthState {
    pub cookie: Option<String>,
    pub visitor_data: Option<String>,
    pub data_sync_id: Option<String>,
    pub account_name: Option<String>,
    #[serde(default)]
    pub auth_user: Option<String>,
    /// Optional Brand Account channel ID sent via `X-Goog-PageId`.
    #[serde(default)]
    pub page_id: Option<String>,
}

/// Sanitized authentication view model safe for frontend IPC and window events.
/// Never carries raw session cookies, visitor tokens, or `data_sync_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuthViewState {
    pub has_cookie: bool,
    pub account_name: Option<String>,
    pub auth_user: Option<String>,
    pub page_id: Option<String>,
}

impl From<&LocalAuthState> for AuthViewState {
    fn from(s: &LocalAuthState) -> Self {
        Self {
            has_cookie: s.cookie.as_deref().is_some_and(|c| !c.trim().is_empty()),
            account_name: s.account_name.clone(),
            auth_user: s.auth_user.clone(),
            page_id: s.page_id.clone(),
        }
    }
}

/// Safe auth diagnostics payload (cookie key names & sync counts only — zero secret values).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuthDiagnostics {
    pub is_signed_in: bool,
    pub session_valid: bool,
    pub cookie_key_names: Vec<String>,
    pub has_sapisid: bool,
    pub account_label: Option<String>,
    pub auth_user: Option<String>,
    pub page_id: Option<String>,
    pub history_count: usize,
    pub liked_songs_count: usize,
    pub liked_playlists_count: usize,
    #[serde(default)]
    pub rdmm_count: usize,
    pub last_sync_at: Option<String>,
    pub last_error: Option<String>,
    pub keychain_status: String,
}

/// Personalized Explore feed payload separating compact category pills from ranked sections.
/// `global_sections` is suppressed from default Explore whenever taste/auth exists and tucked behind
/// a collapsed "Browse Global / Regional" toggle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExploreSyncPayload {
    pub categories: Vec<PageRef>,
    pub sections: Vec<BrowseSection>,
    #[serde(default)]
    pub global_sections: Vec<BrowseSection>,
    #[serde(default)]
    pub has_personalization: bool,
    #[serde(default)]
    pub epoch: u64,
    #[serde(default)]
    pub account_scope: String,
}

/// Full taste-synced Home response combining the hero card, ranked shelves, and auth diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HomeSyncPayload {
    pub featured: FeaturedSelection,
    pub sections: Vec<BrowseSection>,
    #[serde(default)]
    pub explore_shelves: Vec<BrowseSection>,
    #[serde(default)]
    pub top_languages: Vec<String>,
    pub diagnostics: AuthDiagnostics,
    #[serde(default)]
    pub epoch: u64,
    #[serde(default)]
    pub account_scope: String,
}

/// Explicit single-source-of-truth sync state machine for UI truthfulness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SyncState {
    SignedOutGuest,
    SigningIn,
    ConnectedSyncing,
    ConnectedSynced {
        last_sync_ms: i64,
        liked_count: usize,
        history_count: usize,
        playlists_count: usize,
        home_sections: usize,
        account_label: Option<String>,
        auth_user: String,
    },
    NeedsReconnect {
        reason: String,
    },
}

/// Offline download metadata stored in SQLite `downloads` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub song: Song,
    pub local_path: String,
    pub byte_size: u64,
    pub codec: String,
    pub bitrate_kbps: Option<u32>,
    pub downloaded_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Completed,
    Failed,
}

/// Throttled download progress event emitted to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressEvent {
    pub video_id: String,
    pub status: DownloadStatus,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}

/// Persisted lightweight taste summary derived from listening history and authenticated InnerTube.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtistWeight {
    pub name: String,
    pub score: f64,
    pub play_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TasteProfile {
    pub top_artists: Vec<ArtistWeight>,
    pub recent_tracks: Vec<Song>,
    pub excluded_track_ids: Vec<String>,
    pub excluded_artist_names: Vec<String>,
    pub last_synced_at: Option<String>,
    pub session_valid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FeaturedSource {
    HomePersonalized,
    TasteMix,
    #[default]
    RegionalFallback,
}

/// Resolved Home "Featured Selection" hero card backed by real tracks for `Open` & `AutoMix`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FeaturedSelection {
    pub badge: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
    pub source: FeaturedSource,
    pub page_ref: Option<PageRef>,
    pub seed_song: Option<Song>,
    pub tracks: Vec<Song>,
    pub session_valid: bool,
    pub last_synced_at: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_url_upgrades_google_and_ytimg_hosts() {
        let s1 = Song {
            id: "abc".into(),
            title: "Test".into(),
            artist: "Artist".into(),
            thumbnail: Some("https://lh3.googleusercontent.com/xyz=w120-h120-l90-rj".into()),
            duration: 180,
        };
        assert_eq!(
            s1.artwork_url(1200),
            "https://lh3.googleusercontent.com/xyz=w1200-h1200-l90-rj"
        );

        let s2 = Song {
            id: "jR3rWCBeO6M".into(),
            title: "Radhimaa".into(),
            artist: "Sai".into(),
            thumbnail: Some("https://i.ytimg.com/vi/jR3rWCBeO6M/hqdefault.jpg".into()),
            duration: 348,
        };
        assert_eq!(
            s2.artwork_url(1200),
            "https://i.ytimg.com/vi/jR3rWCBeO6M/maxresdefault.jpg"
        );
    }
}
