use crate::analysis::compute_beat_pulse;
use crate::audio::callback::{AudioCallbackProcessor, SharedAtomics};
use crate::audio::decoder::{spawn_deck_decoder, DecoderCmd};
use crate::cache::PreparedAudio;
use crate::dsp::smoothstep;
use crate::models::{
    AudioMode, DjDeckControls, EngineerParams, MixerConfig, SavedNormalProfile, StudioPreset,
    TrackAnalysis, TransitionPlan,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::Split;
use ringbuf::HeapRb;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const RING_SECONDS: usize = 3;
const RATE_EASE_SECONDS: f64 = 8.0;

#[derive(Debug, Clone)]
struct DeckMeta {
    song_id: Option<String>,
    analysis: Option<TrackAnalysis>,
    segment_start_sec: f64,
    base_frames_snapshot: u64,
    duration_sec: f64,
}

impl Default for DeckMeta {
    fn default() -> Self {
        Self {
            song_id: None,
            analysis: None,
            segment_start_sec: 0.0,
            base_frames_snapshot: 0,
            duration_sec: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
struct ScheduledTransition {
    track: PreparedAudio,
    plan: TransitionPlan,
}

#[derive(Debug, Clone)]
struct ActiveTransition {
    plan: TransitionPlan,
    started_at: Instant,
    swapped: bool,
}

#[derive(Debug, Clone)]
struct RateEase {
    from_rate: f64,
    started_at: Instant,
}

struct EngineInner {
    active: usize,
    decks: [DeckMeta; 2],
    scheduled: Option<ScheduledTransition>,
    transition: Option<ActiveTransition>,
    rate_ease: Option<RateEase>,
    paused_at: Option<Instant>,
    automix_enabled: bool,
    mixer_config: MixerConfig,
    engineer_params: EngineerParams,
    dj_controls: DjDeckControls,
    active_preset_id: Option<String>,
    previous_normal_profile: Option<SavedNormalProfile>,
    epochs: [u64; 2],
}

#[derive(Debug, Clone)]
pub enum EngineTickEvent {
    Swapped { new_song_id: String },
    Finished,
    DecodeFailed { song_id: String },
    MixingChanged(bool),
}

/// Cross-platform two-deck audio playback engine (`cpal` + `symphonia` + `ringbuf` + `f64` DSP).
/// `Send + Sync` safe; owns the OS audio stream on a dedicated host thread when hardware is present.
pub struct AudioEngine {
    sample_rate: u32,
    atomics: Arc<SharedAtomics>,
    decoder_txs: [Sender<DecoderCmd>; 2],
    inner: Mutex<EngineInner>,
    pending_host: Mutex<Option<(AudioCallbackProcessor, u32)>>,
    host_shutdown: Mutex<Option<Sender<()>>>,
}

impl AudioEngine {
    /// Initializes the two-deck engine. If no hardware audio output device is available
    /// (e.g., headless CI), gracefully falls back to headless processor mode.
    pub fn new() -> Self {
        Self::with_hardware(true)
    }

    pub fn new_headless() -> Self {
        Self::with_hardware(false)
    }

    fn with_hardware(open_device: bool) -> Self {
        let chosen_rate = 48_000u32;

        let cap_samples = chosen_rate as usize * 2 * RING_SECONDS;
        let rb0 = HeapRb::<f32>::new(cap_samples);
        let rb1 = HeapRb::<f32>::new(cap_samples);
        let (prod0, cons0) = rb0.split();
        let (prod1, cons1) = rb1.split();

        let atomics = SharedAtomics::new(chosen_rate);
        let tx0 = spawn_deck_decoder(0, prod0, atomics.clone(), chosen_rate);
        let tx1 = spawn_deck_decoder(1, prod1, atomics.clone(), chosen_rate);

        let mut processor = Some(AudioCallbackProcessor::new(
            [cons0, cons1],
            atomics.clone(),
            chosen_rate as f64,
        ));

        let (pending_host, host_shutdown) = if open_device {
            if cfg!(target_os = "android") {
                // Defer Oboe/AAudio stream creation until first Play/Resume so cold launch never blocks or probes audio early.
                (Some((processor.take().unwrap(), chosen_rate)), None)
            } else {
                let proc_owned = processor.take().unwrap();
                (None, Some(Self::spawn_cpal_host(proc_owned, chosen_rate, atomics.clone())))
            }
        } else {
            (None, None)
        };

        Self {
            sample_rate: chosen_rate,
            atomics,
            decoder_txs: [tx0, tx1],
            inner: Mutex::new(EngineInner {
                active: 0,
                decks: [DeckMeta::default(), DeckMeta::default()],
                scheduled: None,
                transition: None,
                rate_ease: None,
                paused_at: None,
                automix_enabled: true,
                mixer_config: MixerConfig::default(),
                engineer_params: EngineerParams::default(),
                dj_controls: DjDeckControls::default(),
                active_preset_id: None,
                previous_normal_profile: None,
                epochs: [0, 0],
            }),
            pending_host: Mutex::new(pending_host),
            host_shutdown: Mutex::new(host_shutdown),
        }
    }

    fn spawn_cpal_host(
        proc_owned: AudioCallbackProcessor,
        chosen_rate: u32,
        atomics: Arc<SharedAtomics>,
    ) -> Sender<()> {
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let _ = std::thread::Builder::new()
            .name("sanjevibe-cpal-host".into())
            .spawn(move || {
                // Probe and open hardware audio strictly off the UI thread with panic isolation.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if let Some(device) = cpal::default_host().default_output_device() {
                        if let Ok(default_cfg) = device.default_output_config() {
                            let mut preferred_cfg: cpal::StreamConfig = default_cfg.into();
                            preferred_cfg.sample_rate = cpal::SampleRate(chosen_rate);
                            let ch = (preferred_cfg.channels as usize).max(1);
                            let proc_cell = std::cell::RefCell::new(proc_owned);
                            if let Ok(stream) = device.build_output_stream(
                                &preferred_cfg,
                                move |data: &mut [f32], _| {
                                    // Safety: cpal guarantees serialized callback execution on the audio thread
                                    if let Ok(mut guard) = proc_cell.try_borrow_mut() {
                                        guard.process_block(data, ch);
                                    }
                                },
                                |err| {
                                    tracing::warn!("cpal output stream error: {err}");
                                },
                                None,
                            ) {
                                if stream.play().is_ok() {
                                    atomics.host_running.store(true, Ordering::Release);
                                    let _ = stop_rx.recv();
                                    atomics.host_running.store(false, Ordering::Release);
                                }
                            }
                        }
                    }
                }));
            });
        stop_tx
    }

    fn ensure_host_started(&self) {
        if let Some((proc_owned, chosen_rate)) = self.pending_host.lock().unwrap().take() {
            let tx = Self::spawn_cpal_host(proc_owned, chosen_rate, self.atomics.clone());
            *self.host_shutdown.lock().unwrap() = Some(tx);
        }
    }

    pub fn underrun_count(&self) -> u64 {
        self.atomics.underrun_count.load(Ordering::Relaxed)
    }

    pub fn start_track_with_cancel(
        &self,
        prepared: &PreparedAudio,
        start_sec: f64,
        cancel: Option<crate::perf::CancelToken>,
    ) {
        self.ensure_host_started();
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = None;
        inner.transition = None;
        inner.rate_ease = None;
        inner.paused_at = None;
        self.atomics.automix_active.store(false, Ordering::Release);

        for idx in 0..2 {
            self.stop_deck_locked(&mut inner, idx);
        }

        inner.active = 0;
        self.atomics.active_deck.store(0, Ordering::Release);
        self.load_and_play_locked_with_cancel(&mut inner, 0, prepared, start_sec, true, 1.0, cancel);
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn start_track(&self, prepared: &PreparedAudio, start_sec: f64) {
        self.ensure_host_started();
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = None;
        inner.transition = None;
        inner.rate_ease = None;
        inner.paused_at = None;
        self.atomics.automix_active.store(false, Ordering::Release);

        for idx in 0..2 {
            self.stop_deck_locked(&mut inner, idx);
        }

        inner.active = 0;
        self.atomics.active_deck.store(0, Ordering::Release);
        self.load_and_play_locked(&mut inner, 0, prepared, start_sec, true, 1.0);
    }

    /// Immediately silences and flushes both decks when switching tracks or clearing playback.
    pub fn stop(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = None;
        inner.transition = None;
        inner.rate_ease = None;
        inner.paused_at = None;
        self.atomics.automix_active.store(false, Ordering::Release);
        for idx in 0..2 {
            self.stop_deck_locked(&mut inner, idx);
        }
        inner.active = 0;
        self.atomics.active_deck.store(0, Ordering::Release);
    }

    /// Updates beat/BPM/duration analysis asynchronously once background analysis finishes
    /// without interrupting or delaying audio playback.
    pub fn update_analysis(&self, song_id: &str, analysis: TrackAnalysis) {
        let mut inner = self.inner.lock().unwrap();
        for deck in &mut inner.decks {
            if deck.song_id.as_deref() == Some(song_id) {
                if analysis.duration > 0.5 {
                    deck.duration_sec = analysis.duration;
                }
                deck.analysis = Some(analysis.clone());
            }
        }
        if let Some(ref mut sched) = inner.scheduled {
            if sched.track.song_id == song_id {
                sched.track.analysis = analysis;
            }
        }
    }

    pub fn pause(&self) {
        let mut inner = self.inner.lock().unwrap();
        if !self.is_playing_locked(&inner) {
            return;
        }
        inner.paused_at = Some(Instant::now());
        self.atomics.deck_playing[0].store(false, Ordering::Release);
        self.atomics.deck_playing[1].store(false, Ordering::Release);
    }

    pub fn resume(&self) {
        self.ensure_host_started();
        let mut inner = self.inner.lock().unwrap();
        if inner.decks[inner.active].song_id.is_none() {
            return;
        }
        if let Some(paused_at) = inner.paused_at.take() {
            let gap = paused_at.elapsed();
            if let Some(ref mut tr) = inner.transition {
                tr.started_at += gap;
            }
            if let Some(ref mut re) = inner.rate_ease {
                re.started_at += gap;
            }
        }
        let active = inner.active;
        self.atomics.deck_playing[active].store(true, Ordering::Release);
        if inner.transition.is_some() {
            self.atomics.deck_playing[1 - active].store(true, Ordering::Release);
        }
    }

    pub fn seek(&self, seconds: f64) {
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = None;
        inner.transition = None;
        inner.rate_ease = None;
        self.atomics.automix_active.store(false, Ordering::Release);

        let active = inner.active;
        let incoming = 1 - active;
        self.stop_deck_locked(&mut inner, incoming);

        let dur = inner.decks[active].duration_sec;
        let clamped = seconds.clamp(0.0, dur.max(0.0));
        let was_playing = self.atomics.deck_playing[active].load(Ordering::Relaxed);

        inner.epochs[active] += 1;
        let epoch = inner.epochs[active];
        self.atomics.deck_playing[active].store(false, Ordering::Release);
        self.atomics.deck_flush_epoch[active].store(epoch, Ordering::Release);
        inner.decks[active].segment_start_sec = clamped;
        inner.decks[active].base_frames_snapshot =
            self.atomics.deck_frames_consumed[active].load(Ordering::Relaxed);

        let _ = self.decoder_txs[active].send(DecoderCmd::Seek {
            start_sec: clamped,
            epoch,
        });
        self.atomics.deck_playing[active].store(was_playing, Ordering::Release);
    }

    pub fn schedule_next(&self, prepared: &PreparedAudio, plan: TransitionPlan) {
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = Some(ScheduledTransition {
            track: prepared.clone(),
            plan,
        });
    }

    pub fn cancel_scheduled(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = None;
    }

    /// Manual skip to scheduled/incoming track immediately. Returns new song ID if already staged.
    pub fn cut_to_scheduled(&self) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(ref tr) = inner.transition {
            if !tr.swapped {
                let incoming = 1 - inner.active;
                let prev = inner.active;
                inner.transition = None;
                inner.rate_ease = None;
                self.atomics.automix_active.store(false, Ordering::Release);
                self.stop_deck_locked(&mut inner, prev);
                inner.active = incoming;
                self.atomics.active_deck.store(incoming as u8, Ordering::Release);
                self.atomics.deck_tempo_rate_bits[incoming]
                    .store(1.0_f32.to_bits(), Ordering::Release);
                return inner.decks[incoming].song_id.clone();
            }
        }
        let sched = inner.scheduled.take()?;
        inner.transition = None;
        inner.rate_ease = None;
        self.atomics.automix_active.store(false, Ordering::Release);

        let prev = inner.active;
        let next_deck = 1 - prev;
        self.stop_deck_locked(&mut inner, prev);
        inner.active = next_deck;
        self.atomics
            .active_deck
            .store(next_deck as u8, Ordering::Release);
        self.load_and_play_locked(&mut inner, next_deck, &sched.track, sched.plan.start_b, true, 1.0);
        Some(sched.track.song_id)
    }

    pub fn set_volume(&self, volume: f32) {
        self.atomics
            .master_volume_bits
            .store(volume.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.atomics.master_volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_mixer_config(&self, cfg: &MixerConfig) {
        let mut inner = self.inner.lock().unwrap();
        inner.mixer_config = cfg.clone();
        inner.automix_enabled = cfg.automix_enabled;
        // Keep engineer params synced with common mixer controls
        for (i, band) in cfg.bands.iter().enumerate() {
            inner.engineer_params.eq_bands[i] = band.gain_db;
            inner.engineer_params.eq_q[i] = band.q;
        }
        inner.engineer_params.preamp_db = cfg.preamp_db;
        inner.engineer_params.gain_db = cfg.gain_db;
        inner.engineer_params.stereo_width = cfg.stereo_width;
        inner.engineer_params.balance = cfg.balance;
        inner.engineer_params.mode = cfg.audio_mode;
        inner.engineer_params.automix_enabled = cfg.automix_enabled;
        self.atomics.write_mixer_config(cfg);
        self.atomics.write_engineer_params(&inner.engineer_params);
    }

    pub fn mixer_config(&self) -> MixerConfig {
        self.inner.lock().unwrap().mixer_config.clone()
    }

    pub fn set_audio_mode(&self, mode: AudioMode) {
        let mut inner = self.inner.lock().unwrap();
        inner.mixer_config.audio_mode = mode;
        inner.engineer_params.mode = mode;
        self.atomics.write_mixer_config(&inner.mixer_config);
        self.atomics.write_engineer_params(&inner.engineer_params);
    }

    pub fn set_automix_enabled(&self, enabled: bool) {
        let mut inner = self.inner.lock().unwrap();
        inner.automix_enabled = enabled;
        inner.mixer_config.automix_enabled = enabled;
        inner.engineer_params.automix_enabled = enabled;
        if !enabled {
            inner.scheduled = None;
        }
    }

    /// Atomically updates all Sound Engineer mastering parameters (batched for smooth 60fps UI sliders).
    pub fn set_engineer_params(&self, params: &EngineerParams) {
        let mut inner = self.inner.lock().unwrap();
        let mut sanitized = params.clone();
        for i in 0..10 {
            sanitized.eq_bands[i] = if sanitized.eq_bands[i].is_finite() {
                sanitized.eq_bands[i].clamp(-12.0, 12.0)
            } else {
                0.0
            };
            sanitized.eq_q[i] = if sanitized.eq_q[i].is_finite() {
                sanitized.eq_q[i].clamp(0.2, 8.0)
            } else {
                1.0
            };
            inner.mixer_config.bands[i].gain_db = sanitized.eq_bands[i];
            inner.mixer_config.bands[i].q = sanitized.eq_q[i];
            inner.mixer_config.bands[i].enabled = true;
        }
        sanitized.bass_swap_hz = if sanitized.bass_swap_hz.is_finite() {
            sanitized.bass_swap_hz.clamp(100.0, 350.0)
        } else {
            200.0
        };
        sanitized.crossfade_sec = if sanitized.crossfade_sec.is_finite() {
            sanitized.crossfade_sec.clamp(1.0, 30.0)
        } else {
            8.0
        };
        sanitized.limiter_ceiling_db = if sanitized.limiter_ceiling_db.is_finite() {
            sanitized.limiter_ceiling_db.clamp(-18.0, -0.05)
        } else {
            -0.2
        };

        inner.mixer_config.preamp_db = sanitized.preamp_db;
        inner.mixer_config.gain_db = sanitized.gain_db;
        inner.mixer_config.stereo_width = sanitized.stereo_width;
        inner.mixer_config.balance = sanitized.balance;
        inner.mixer_config.audio_mode = sanitized.mode;
        inner.mixer_config.automix_enabled = sanitized.automix_enabled;
        inner.automix_enabled = sanitized.automix_enabled;
        inner.engineer_params = sanitized.clone();

        self.atomics.write_mixer_config(&inner.mixer_config);
        self.atomics.write_engineer_params(&sanitized);
    }

    pub fn engineer_params(&self) -> EngineerParams {
        self.inner.lock().unwrap().engineer_params.clone()
    }

    /// Atomically updates dual-deck DJ controls (`deck_a_gain`, `deck_b_gain`, `crossfade`,
    /// `bass_swap_hz` 100–350 Hz, `bass_swap_enabled`, and `tempo_nudge` ±8%).
    pub fn set_dj_deck_controls(&self, controls: &DjDeckControls) {
        let mut inner = self.inner.lock().unwrap();
        let clamped = DjDeckControls {
            manual_active: controls.manual_active,
            deck_a_gain: if controls.deck_a_gain.is_finite() {
                controls.deck_a_gain.clamp(0.0, 1.5)
            } else {
                1.0
            },
            deck_b_gain: if controls.deck_b_gain.is_finite() {
                controls.deck_b_gain.clamp(0.0, 1.5)
            } else {
                1.0
            },
            crossfade: if controls.crossfade.is_finite() {
                controls.crossfade.clamp(0.0, 1.0)
            } else {
                0.0
            },
            bass_swap_hz: if controls.bass_swap_hz.is_finite() {
                controls.bass_swap_hz.clamp(100.0, 350.0)
            } else {
                200.0
            },
            bass_swap_enabled: controls.bass_swap_enabled,
            tempo_nudge: if controls.tempo_nudge.is_finite() {
                controls.tempo_nudge.clamp(-0.08, 0.08)
            } else {
                0.0
            },
        };
        inner.dj_controls = clamped;
        inner.engineer_params.bass_swap_hz = clamped.bass_swap_hz;
        self.atomics.write_dj_controls(&clamped);
        self.atomics.write_engineer_params(&inner.engineer_params);
        // Apply tempo/pitch nudge directly to active deck's pre-allocated WSOLA stretcher
        let rate = (1.0 + clamped.tempo_nudge).clamp(0.92, 1.08);
        let active = inner.active;
        self.atomics.deck_tempo_rate_bits[active].store((rate as f32).to_bits(), Ordering::Release);
    }

    pub fn dj_deck_controls(&self) -> DjDeckControls {
        self.inner.lock().unwrap().dj_controls
    }

    /// Applies a `StudioPreset` atomically. Captures and returns `SavedNormalProfile` on the first
    /// switch away from normal listening so `revert_to_normal_profile()` can restore it verbatim.
    pub fn apply_studio_preset(&self, preset: &StudioPreset) -> Option<SavedNormalProfile> {
        let mut inner = self.inner.lock().unwrap();
        let mut newly_captured = None;
        if inner.previous_normal_profile.is_none() {
            let snapshot = SavedNormalProfile {
                mixer_config: inner.mixer_config.clone(),
                engineer_params: inner.engineer_params.clone(),
            };
            inner.previous_normal_profile = Some(snapshot.clone());
            newly_captured = Some(snapshot);
        }

        let eng = preset.to_engineer_params();
        let mixer = preset.to_mixer_config();
        inner.mixer_config = mixer.clone();
        inner.engineer_params = eng.clone();
        inner.automix_enabled = preset.automix_enabled;
        inner.active_preset_id = Some(preset.id.clone());
        inner.dj_controls.bass_swap_hz = preset.bass_swap_hz.clamp(100.0, 350.0);

        self.atomics.write_mixer_config(&mixer);
        self.atomics.write_engineer_params(&eng);
        self.atomics.write_dj_controls(&inner.dj_controls);
        newly_captured
    }

    /// Restores the previously captured normal listening profile verbatim.
    pub fn revert_to_normal_profile(&self) -> Option<SavedNormalProfile> {
        let mut inner = self.inner.lock().unwrap();
        let saved = inner.previous_normal_profile.take()?;
        inner.mixer_config = saved.mixer_config.clone();
        inner.engineer_params = saved.engineer_params.clone();
        inner.automix_enabled = saved.mixer_config.automix_enabled;
        inner.active_preset_id = None;
        inner.dj_controls.manual_active = false;
        inner.dj_controls.tempo_nudge = 0.0;
        inner.dj_controls.crossfade = 0.0;
        inner.dj_controls.deck_a_gain = 1.0;
        inner.dj_controls.deck_b_gain = 1.0;
        inner.dj_controls.bass_swap_hz = saved.engineer_params.bass_swap_hz.clamp(100.0, 350.0);

        let active = inner.active;
        self.atomics.write_mixer_config(&inner.mixer_config);
        self.atomics.write_engineer_params(&inner.engineer_params);
        self.atomics.write_dj_controls(&inner.dj_controls);
        self.atomics.deck_tempo_rate_bits[active].store(1.0_f32.to_bits(), Ordering::Release);
        Some(saved)
    }

    pub fn seed_previous_normal_profile(&self, profile: SavedNormalProfile) {
        let mut inner = self.inner.lock().unwrap();
        inner.previous_normal_profile = Some(profile);
    }

    pub fn active_preset_id(&self) -> Option<String> {
        self.inner.lock().unwrap().active_preset_id.clone()
    }

    pub fn has_previous_normal_profile(&self) -> bool {
        self.inner.lock().unwrap().previous_normal_profile.is_some()
    }

    /// Resets all audio/DSP/DJ/volume settings to factory defaults without touching playback queue,
    /// SQLite library/taste data, or account authentication.
    pub fn reset_all_settings(&self) {
        let mut inner = self.inner.lock().unwrap();
        let default_mixer = MixerConfig::default();
        let default_eng = EngineerParams::default();
        let default_dj = DjDeckControls::default();

        inner.mixer_config = default_mixer.clone();
        inner.engineer_params = default_eng.clone();
        inner.dj_controls = default_dj;
        inner.automix_enabled = default_mixer.automix_enabled;
        inner.active_preset_id = None;
        inner.previous_normal_profile = None;

        self.atomics
            .master_volume_bits
            .store(1.0_f32.to_bits(), Ordering::Relaxed);
        self.atomics.write_mixer_config(&default_mixer);
        self.atomics.write_engineer_params(&default_eng);
        self.atomics.write_dj_controls(&default_dj);
        let active = inner.active;
        self.atomics.deck_tempo_rate_bits[active].store(1.0_f32.to_bits(), Ordering::Release);
    }

    pub fn is_playing(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        self.is_playing_locked(&inner)
    }

    pub fn is_mixing(&self) -> bool {
        self.inner.lock().unwrap().transition.is_some()
    }

    pub fn current_position_sec(&self) -> f64 {
        let inner = self.inner.lock().unwrap();
        self.deck_position_locked(&inner, inner.active)
    }

    pub fn current_duration_sec(&self) -> f64 {
        let inner = self.inner.lock().unwrap();
        inner.decks[inner.active].duration_sec
    }

    pub fn current_analysis(&self) -> Option<TrackAnalysis> {
        let inner = self.inner.lock().unwrap();
        inner.decks[inner.active].analysis.clone()
    }

    pub fn rms_amplitude(&self) -> f32 {
        self.atomics.rms_amplitude()
    }

    pub fn current_beat_pulse(&self) -> f32 {
        let inner = self.inner.lock().unwrap();
        let pos = self.deck_position_locked(&inner, inner.active);
        compute_beat_pulse(pos, inner.decks[inner.active].analysis.as_ref())
    }

    /// 60 Hz step driver: arms beat-accurate AutoMix transitions, updates equal-power + bass-swap
    /// progress, eases tempo ratio back to 1.0, and surfaces track-swap / track-finished events.
    pub fn step(&self) -> Vec<EngineTickEvent> {
        let mut events = Vec::new();
        let mut inner = self.inner.lock().unwrap();
        let now = Instant::now();

        let active = inner.active;
        let incoming = 1 - active;

        // 1. Check if active deck finished naturally
        if self.atomics.deck_playing[active].load(Ordering::Relaxed)
            && self.atomics.deck_finished[active].load(Ordering::Acquire)
        {
            self.atomics.deck_playing[active].store(false, Ordering::Release);
            let consumed = self.atomics.deck_frames_consumed[active].load(Ordering::Relaxed);
            let base = inner.decks[active].base_frames_snapshot;
            let decoded_frames = consumed.saturating_sub(base);
            let dur_a = inner.decks[active].duration_sec;
            if decoded_frames < (self.sample_rate as u64 / 4) && dur_a > 5.0 {
                if let Some(song_id) = inner.decks[active].song_id.clone() {
                    tracing::warn!(
                        "Deck {active} finished prematurely for song={song_id} (decoded_frames={decoded_frames}, dur={dur_a:.1}s)"
                    );
                    events.push(EngineTickEvent::DecodeFailed { song_id });
                    return events;
                }
            }
            if let Some(ref mut tr) = inner.transition {
                if !tr.swapped {
                    tr.swapped = true;
                    inner.active = incoming;
                    self.atomics
                        .active_deck
                        .store(incoming as u8, Ordering::Release);
                    if let Some(id) = inner.decks[incoming].song_id.clone() {
                        events.push(EngineTickEvent::Swapped { new_song_id: id });
                    }
                    return events;
                } else {
                    inner.transition = None;
                    self.atomics.automix_active.store(false, Ordering::Release);
                    events.push(EngineTickEvent::MixingChanged(false));
                }
            }
            if inner.scheduled.is_none() {
                events.push(EngineTickEvent::Finished);
                return events;
            }
        }

        // 2. Arm scheduled blend when outgoing deck reaches `mix_start_a`
        if inner.transition.is_none() {
            if let Some(sched) = inner.scheduled.as_ref() {
                let pos_a = self.deck_position_locked(&inner, active);
                let dur_a = inner.decks[active].duration_sec;
                let target = if sched.plan.overlap <= 0.0 {
                    dur_a
                } else {
                    sched.plan.mix_start_a
                };

                // Never arm or swap on unknown/zero-duration tracks (prevents instant song skipping)
                if dur_a > 1.0
                    && sched.plan.mix_start_a.is_finite()
                    && (pos_a >= target - 0.015 || pos_a >= dur_a - 0.05)
                {
                    let sched = inner.scheduled.take().unwrap();
                    self.load_and_play_locked(
                        &mut inner,
                        incoming,
                        &sched.track,
                        sched.plan.start_b,
                        true,
                        sched.plan.rate_b,
                    );
                    if sched.plan.overlap > 0.0 {
                        self.atomics
                            .automix_progress_bits
                            .store(0.0_f32.to_bits(), Ordering::Release);
                        self.atomics.automix_active.store(true, Ordering::Release);
                        inner.transition = Some(ActiveTransition {
                            plan: sched.plan,
                            started_at: now,
                            swapped: false,
                        });
                        events.push(EngineTickEvent::MixingChanged(true));
                    } else {
                        // Gapless handover
                        self.stop_deck_locked(&mut inner, active);
                        inner.active = incoming;
                        self.atomics
                            .active_deck
                            .store(incoming as u8, Ordering::Release);
                        events.push(EngineTickEvent::Swapped {
                            new_song_id: sched.track.song_id,
                        });
                    }
                }
            }
        }

        // 3. Advance running transition progress & bass swap curve
        let mut finish_transition = false;
        let mut swapped_song: Option<String> = None;
        let mut ease_from: Option<f64> = None;
        let incoming_song_id = inner.decks[1 - inner.active].song_id.clone();

        if let Some(ref mut tr) = inner.transition {
            let elapsed = now.duration_since(tr.started_at).as_secs_f64();
            let p = if tr.plan.overlap > 0.0 {
                (elapsed / tr.plan.overlap).clamp(0.0, 1.0)
            } else {
                1.0
            };

            self.atomics
                .automix_progress_bits
                .store((p as f32).to_bits(), Ordering::Relaxed);

            if p >= 0.5 && !tr.swapped {
                tr.swapped = true;
                swapped_song = incoming_song_id;
            }
            if p >= 1.0 {
                finish_transition = true;
                if (tr.plan.rate_b - 1.0).abs() > 1e-4 {
                    ease_from = Some(tr.plan.rate_b);
                }
            }
        }

        if let Some(id) = swapped_song {
            events.push(EngineTickEvent::Swapped { new_song_id: id });
        }

        if finish_transition {
            let old_active = inner.active;
            let new_active = 1 - old_active;
            self.atomics.automix_active.store(false, Ordering::Release);
            self.stop_deck_locked(&mut inner, old_active);
            inner.active = new_active;
            self.atomics
                .active_deck
                .store(new_active as u8, Ordering::Release);
            inner.transition = None;
            if let Some(rate) = ease_from {
                inner.rate_ease = Some(RateEase {
                    from_rate: rate,
                    started_at: now,
                });
            }
            events.push(EngineTickEvent::MixingChanged(false));
        }

        // 4. Ease tempo ratio smoothly back to 1.0 after beat-matched blend finishes
        if let Some(ref re) = inner.rate_ease {
            let x = (now.duration_since(re.started_at).as_secs_f64() / RATE_EASE_SECONDS).clamp(0.0, 1.0);
            let cur_rate = re.from_rate + (1.0 - re.from_rate) * smoothstep(x);
            self.atomics.deck_tempo_rate_bits[inner.active]
                .store((cur_rate as f32).to_bits(), Ordering::Relaxed);
            if x >= 1.0 {
                inner.rate_ease = None;
            }
        }

        events
    }

    fn is_playing_locked(&self, inner: &EngineInner) -> bool {
        self.atomics.deck_playing[inner.active].load(Ordering::Relaxed)
    }

    fn deck_position_locked(&self, inner: &EngineInner, idx: usize) -> f64 {
        let meta = &inner.decks[idx];
        let consumed = self.atomics.deck_frames_consumed[idx].load(Ordering::Relaxed);
        let delta_frames = consumed.saturating_sub(meta.base_frames_snapshot);
        let pos = meta.segment_start_sec + (delta_frames as f64 / self.sample_rate as f64);
        if meta.duration_sec > 0.0 {
            pos.min(meta.duration_sec)
        } else {
            pos
        }
    }

    fn stop_deck_locked(&self, inner: &mut EngineInner, idx: usize) {
        self.atomics.deck_playing[idx].store(false, Ordering::Release);
        inner.epochs[idx] += 1;
        let epoch = inner.epochs[idx];
        self.atomics.deck_flush_epoch[idx].store(epoch, Ordering::Release);
        self.atomics.deck_eof_reached[idx].store(false, Ordering::Release);
        self.atomics.deck_finished[idx].store(false, Ordering::Release);
        self.atomics.deck_tempo_rate_bits[idx].store(1.0_f32.to_bits(), Ordering::Release);
        let _ = self.decoder_txs[idx].send(DecoderCmd::Stop { epoch });
        inner.decks[idx] = DeckMeta::default();
    }

    fn load_and_play_locked(
        &self,
        inner: &mut EngineInner,
        idx: usize,
        prepared: &PreparedAudio,
        start_sec: f64,
        autoplay: bool,
        tempo_rate: f64,
    ) {
        self.load_and_play_locked_with_cancel(
            inner,
            idx,
            prepared,
            start_sec,
            autoplay,
            tempo_rate,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn load_and_play_locked_with_cancel(
        &self,
        inner: &mut EngineInner,
        idx: usize,
        prepared: &PreparedAudio,
        start_sec: f64,
        autoplay: bool,
        tempo_rate: f64,
        cancel: Option<crate::perf::CancelToken>,
    ) {
        inner.epochs[idx] += 1;
        let epoch = inner.epochs[idx];
        self.atomics.deck_playing[idx].store(false, Ordering::Release);
        self.atomics.deck_flush_epoch[idx].store(epoch, Ordering::Release);
        self.atomics.deck_eof_reached[idx].store(false, Ordering::Release);
        self.atomics.deck_finished[idx].store(false, Ordering::Release);
        self.atomics.deck_tempo_rate_bits[idx]
            .store((tempo_rate as f32).to_bits(), Ordering::Release);

        inner.decks[idx] = DeckMeta {
            song_id: Some(prepared.song_id.clone()),
            analysis: Some(prepared.analysis.clone()),
            segment_start_sec: start_sec,
            base_frames_snapshot: self.atomics.deck_frames_consumed[idx].load(Ordering::Relaxed),
            duration_sec: prepared.analysis.duration,
        };

        tracing::info!(
            "Deck {idx} loading song={} start_sec={start_sec:.2} dur={:.2} progressive={}",
            prepared.song_id,
            prepared.analysis.duration,
            prepared.progressive.is_some()
        );
        let _ = self.decoder_txs[idx].send(DecoderCmd::Load {
            path: prepared.audio_path.clone(),
            progressive: prepared.progressive.clone(),
            cancel,
            start_sec,
            epoch,
        });
        if autoplay {
            self.atomics.deck_playing[idx].store(true, Ordering::Release);
        }
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.decoder_txs[0].send(DecoderCmd::Shutdown);
        let _ = self.decoder_txs[1].send(DecoderCmd::Shutdown);
    }
}
