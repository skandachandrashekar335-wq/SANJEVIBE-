use crate::dsp::{AudioModeProcessor, AutoMixProcessor, CustomMixerProcessor};
use crate::models::{
    AudioMode, DjDeckControls, EngineerParams, EqBandConfig, EqBandFilterType, MixerConfig,
};
use ringbuf::traits::{Consumer, Observer};
use ringbuf::HeapCons;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

/// Lock-free atomic bridge between the controller/decoders and the real-time `cpal` audio callback.
/// Every parameter uses relaxed/acquire-release atomics or a wait-free SeqLock.
pub struct SharedAtomics {
    pub sample_rate_hz: AtomicU32,
    pub active_deck: AtomicU8,
    pub deck_playing: [AtomicBool; 2],
    pub deck_eof_reached: [AtomicBool; 2],
    pub deck_finished: [AtomicBool; 2],
    pub deck_open_failed: [AtomicBool; 2],
    pub deck_has_first_frame: [AtomicBool; 2],
    pub deck_frames_consumed: [AtomicU64; 2],
    pub deck_flush_epoch: [AtomicU64; 2],
    pub deck_flushed_ack: [AtomicU64; 2],
    pub deck_tempo_rate_bits: [AtomicU32; 2],

    // Lock-free monotonic playback observability timestamps (`0` = unset, never conflated with 0.0 ms).
    pub deck_generation: [AtomicU64; 2],
    pub deck_load_origin_ns: [AtomicU64; 2],
    pub deck_decoder_open_ns: [AtomicU64; 2],
    pub deck_first_sample_ns: [AtomicU64; 2],
    pub deck_first_callback_ns: [AtomicU64; 2],
    pub deck_failure_code: [AtomicU8; 2],

    pub master_volume_bits: AtomicU32,
    pub automix_active: AtomicBool,
    pub automix_progress_bits: AtomicU32,
    pub audio_mode: AtomicU8,

    // SeqLock for atomic 10-band CustomMixerConfig handoff to callback
    pub mixer_seq: AtomicU64,
    pub mixer_preamp_bits: AtomicU32,
    pub mixer_gain_bits: AtomicU32,
    pub mixer_width_bits: AtomicU32,
    pub mixer_balance_bits: AtomicU32,
    pub mixer_band_freq_bits: [AtomicU32; 10],
    pub mixer_band_q_bits: [AtomicU32; 10],
    pub mixer_band_gain_bits: [AtomicU32; 10],
    pub mixer_band_type: [AtomicU8; 10],
    pub mixer_band_enabled: [AtomicBool; 10],

    // SeqLock for atomic EngineerParams mastering chain handoff to callback
    pub eng_seq: AtomicU64,
    pub eng_bass_shelf_bits: AtomicU32,
    pub eng_vocal_presence_bits: AtomicU32,
    pub eng_vocal_hpf_bits: AtomicU32,
    pub eng_spatial_air_bits: AtomicU32,
    pub eng_tape_drive_bits: AtomicU32,
    pub eng_comp_threshold_bits: AtomicU32,
    pub eng_comp_ratio_bits: AtomicU32,
    pub eng_comp_attack_bits: AtomicU32,
    pub eng_comp_release_bits: AtomicU32,
    pub eng_limiter_ceiling_bits: AtomicU32,
    pub eng_crossfade_sec_bits: AtomicU32,
    pub eng_bass_swap_hz_bits: AtomicU32,

    // SeqLock for atomic dual-deck DJ controls
    pub dj_seq: AtomicU64,
    pub dj_manual_active: AtomicBool,
    pub dj_deck_a_gain_bits: AtomicU32,
    pub dj_deck_b_gain_bits: AtomicU32,
    pub dj_crossfade_bits: AtomicU32,
    pub dj_bass_swap_enabled: AtomicBool,
    pub dj_bass_swap_hz_bits: AtomicU32,
    pub dj_tempo_nudge_bits: AtomicU32,

    // Lock-free telemetry back to UI / Vinyl Display
    pub telemetry_rms_bits: AtomicU32,
    pub underrun_count: AtomicU64,
    pub host_running: AtomicBool,
}

impl SharedAtomics {
    pub fn new(sample_rate_hz: u32) -> Arc<Self> {
        let default_cfg = MixerConfig::default();
        let default_eng = EngineerParams::default();
        let default_dj = DjDeckControls::default();
        let atomics = Arc::new(Self {
            sample_rate_hz: AtomicU32::new(sample_rate_hz),
            active_deck: AtomicU8::new(0),
            deck_playing: [AtomicBool::new(false), AtomicBool::new(false)],
            deck_eof_reached: [AtomicBool::new(false), AtomicBool::new(false)],
            deck_finished: [AtomicBool::new(false), AtomicBool::new(false)],
            deck_open_failed: [AtomicBool::new(false), AtomicBool::new(false)],
            deck_has_first_frame: [AtomicBool::new(false), AtomicBool::new(false)],
            deck_frames_consumed: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_flush_epoch: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_flushed_ack: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_tempo_rate_bits: [
                AtomicU32::new(1.0_f32.to_bits()),
                AtomicU32::new(1.0_f32.to_bits()),
            ],
            deck_generation: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_load_origin_ns: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_decoder_open_ns: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_first_sample_ns: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_first_callback_ns: [AtomicU64::new(0), AtomicU64::new(0)],
            deck_failure_code: [AtomicU8::new(0), AtomicU8::new(0)],
            master_volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            automix_active: AtomicBool::new(false),
            automix_progress_bits: AtomicU32::new(0.0_f32.to_bits()),
            audio_mode: AtomicU8::new(default_cfg.audio_mode as u8),
            mixer_seq: AtomicU64::new(0),
            mixer_preamp_bits: AtomicU32::new((default_cfg.preamp_db as f32).to_bits()),
            mixer_gain_bits: AtomicU32::new((default_cfg.gain_db as f32).to_bits()),
            mixer_width_bits: AtomicU32::new((default_cfg.stereo_width as f32).to_bits()),
            mixer_balance_bits: AtomicU32::new((default_cfg.balance as f32).to_bits()),
            mixer_band_freq_bits: std::array::from_fn(|i| {
                AtomicU32::new((default_cfg.bands[i].freq_hz as f32).to_bits())
            }),
            mixer_band_q_bits: std::array::from_fn(|i| {
                AtomicU32::new((default_cfg.bands[i].q as f32).to_bits())
            }),
            mixer_band_gain_bits: std::array::from_fn(|i| {
                AtomicU32::new((default_cfg.bands[i].gain_db as f32).to_bits())
            }),
            mixer_band_type: std::array::from_fn(|i| {
                AtomicU8::new(default_cfg.bands[i].filter_type as u8)
            }),
            mixer_band_enabled: std::array::from_fn(|i| {
                AtomicBool::new(default_cfg.bands[i].enabled)
            }),
            eng_seq: AtomicU64::new(0),
            eng_bass_shelf_bits: AtomicU32::new((default_eng.bass_shelf_db as f32).to_bits()),
            eng_vocal_presence_bits: AtomicU32::new(
                (default_eng.vocal_presence_db as f32).to_bits(),
            ),
            eng_vocal_hpf_bits: AtomicU32::new((default_eng.vocal_hpf_hz as f32).to_bits()),
            eng_spatial_air_bits: AtomicU32::new((default_eng.spatial_air_db as f32).to_bits()),
            eng_tape_drive_bits: AtomicU32::new((default_eng.tape_drive as f32).to_bits()),
            eng_comp_threshold_bits: AtomicU32::new(
                (default_eng.comp_threshold_db as f32).to_bits(),
            ),
            eng_comp_ratio_bits: AtomicU32::new((default_eng.comp_ratio as f32).to_bits()),
            eng_comp_attack_bits: AtomicU32::new((default_eng.comp_attack_ms as f32).to_bits()),
            eng_comp_release_bits: AtomicU32::new((default_eng.comp_release_ms as f32).to_bits()),
            eng_limiter_ceiling_bits: AtomicU32::new(
                (default_eng.limiter_ceiling_db as f32).to_bits(),
            ),
            eng_crossfade_sec_bits: AtomicU32::new((default_eng.crossfade_sec as f32).to_bits()),
            eng_bass_swap_hz_bits: AtomicU32::new((default_eng.bass_swap_hz as f32).to_bits()),
            dj_seq: AtomicU64::new(0),
            dj_manual_active: AtomicBool::new(default_dj.manual_active),
            dj_deck_a_gain_bits: AtomicU32::new((default_dj.deck_a_gain as f32).to_bits()),
            dj_deck_b_gain_bits: AtomicU32::new((default_dj.deck_b_gain as f32).to_bits()),
            dj_crossfade_bits: AtomicU32::new((default_dj.crossfade as f32).to_bits()),
            dj_bass_swap_enabled: AtomicBool::new(default_dj.bass_swap_enabled),
            dj_bass_swap_hz_bits: AtomicU32::new((default_dj.bass_swap_hz as f32).to_bits()),
            dj_tempo_nudge_bits: AtomicU32::new((default_dj.tempo_nudge as f32).to_bits()),
            telemetry_rms_bits: AtomicU32::new(0.0_f32.to_bits()),
            underrun_count: AtomicU64::new(0),
            host_running: AtomicBool::new(false),
        });
        atomics.write_mixer_config(&default_cfg);
        atomics.write_engineer_params(&default_eng);
        atomics.write_dj_controls(&default_dj);
        atomics
    }

    /// Writes a new `MixerConfig` via wait-free SeqLock protocol (called from controller thread).
    pub fn write_mixer_config(&self, cfg: &MixerConfig) {
        let cur = self.mixer_seq.load(Ordering::Relaxed);
        let odd = cur.wrapping_add(1) | 1;
        self.mixer_seq.store(odd, Ordering::Release);

        self.audio_mode
            .store(cfg.audio_mode as u8, Ordering::Relaxed);
        self.mixer_preamp_bits
            .store((cfg.preamp_db as f32).to_bits(), Ordering::Relaxed);
        self.mixer_gain_bits
            .store((cfg.gain_db as f32).to_bits(), Ordering::Relaxed);
        self.mixer_width_bits
            .store((cfg.stereo_width as f32).to_bits(), Ordering::Relaxed);
        self.mixer_balance_bits
            .store((cfg.balance as f32).to_bits(), Ordering::Relaxed);

        for i in 0..10 {
            let b = &cfg.bands[i];
            self.mixer_band_freq_bits[i].store((b.freq_hz as f32).to_bits(), Ordering::Relaxed);
            self.mixer_band_q_bits[i].store((b.q as f32).to_bits(), Ordering::Relaxed);
            self.mixer_band_gain_bits[i].store((b.gain_db as f32).to_bits(), Ordering::Relaxed);
            self.mixer_band_type[i].store(b.filter_type as u8, Ordering::Relaxed);
            self.mixer_band_enabled[i].store(b.enabled, Ordering::Relaxed);
        }

        self.mixer_seq.store(odd.wrapping_add(1), Ordering::Release);
    }

    /// Non-blocking SeqLock read inside the audio callback. Returns `None` only on concurrent write
    /// (in which case the callback keeps its previous coefficients for one ~5ms buffer).
    #[inline]
    pub fn try_read_mixer_config(&self) -> Option<(u64, MixerConfig)> {
        let seq1 = self.mixer_seq.load(Ordering::Acquire);
        if seq1 & 1 == 1 {
            return None;
        }
        let mut cfg = MixerConfig {
            audio_mode: AudioMode::from_u8(self.audio_mode.load(Ordering::Relaxed)),
            preamp_db: f32::from_bits(self.mixer_preamp_bits.load(Ordering::Relaxed)) as f64,
            gain_db: f32::from_bits(self.mixer_gain_bits.load(Ordering::Relaxed)) as f64,
            stereo_width: f32::from_bits(self.mixer_width_bits.load(Ordering::Relaxed)) as f64,
            balance: f32::from_bits(self.mixer_balance_bits.load(Ordering::Relaxed)) as f64,
            ..Default::default()
        };

        for i in 0..10 {
            cfg.bands[i] = EqBandConfig {
                freq_hz: f32::from_bits(self.mixer_band_freq_bits[i].load(Ordering::Relaxed))
                    as f64,
                q: f32::from_bits(self.mixer_band_q_bits[i].load(Ordering::Relaxed)) as f64,
                gain_db: f32::from_bits(self.mixer_band_gain_bits[i].load(Ordering::Relaxed))
                    as f64,
                filter_type: EqBandFilterType::from_u8(
                    self.mixer_band_type[i].load(Ordering::Relaxed),
                ),
                enabled: self.mixer_band_enabled[i].load(Ordering::Relaxed),
            };
        }

        let seq2 = self.mixer_seq.load(Ordering::Acquire);
        if seq1 == seq2 {
            Some((seq1, cfg))
        } else {
            None
        }
    }

    /// Writes mastering chain `EngineerParams` via wait-free SeqLock protocol.
    pub fn write_engineer_params(&self, p: &EngineerParams) {
        let cur = self.eng_seq.load(Ordering::Relaxed);
        let odd = cur.wrapping_add(1) | 1;
        self.eng_seq.store(odd, Ordering::Release);

        self.eng_bass_shelf_bits
            .store((p.bass_shelf_db as f32).to_bits(), Ordering::Relaxed);
        self.eng_vocal_presence_bits
            .store((p.vocal_presence_db as f32).to_bits(), Ordering::Relaxed);
        self.eng_vocal_hpf_bits
            .store((p.vocal_hpf_hz as f32).to_bits(), Ordering::Relaxed);
        self.eng_spatial_air_bits
            .store((p.spatial_air_db as f32).to_bits(), Ordering::Relaxed);
        self.eng_tape_drive_bits
            .store((p.tape_drive as f32).to_bits(), Ordering::Relaxed);
        self.eng_comp_threshold_bits
            .store((p.comp_threshold_db as f32).to_bits(), Ordering::Relaxed);
        self.eng_comp_ratio_bits
            .store((p.comp_ratio as f32).to_bits(), Ordering::Relaxed);
        self.eng_comp_attack_bits
            .store((p.comp_attack_ms as f32).to_bits(), Ordering::Relaxed);
        self.eng_comp_release_bits
            .store((p.comp_release_ms as f32).to_bits(), Ordering::Relaxed);
        self.eng_limiter_ceiling_bits
            .store((p.limiter_ceiling_db as f32).to_bits(), Ordering::Relaxed);
        self.eng_crossfade_sec_bits
            .store((p.crossfade_sec as f32).to_bits(), Ordering::Relaxed);
        self.eng_bass_swap_hz_bits
            .store((p.bass_swap_hz as f32).to_bits(), Ordering::Relaxed);

        self.eng_seq.store(odd.wrapping_add(1), Ordering::Release);
    }

    #[inline]
    pub fn try_read_engineer_params(&self) -> Option<(u64, EngineerParams)> {
        let seq1 = self.eng_seq.load(Ordering::Acquire);
        if seq1 & 1 == 1 {
            return None;
        }
        let params = EngineerParams {
            bass_shelf_db: f32::from_bits(self.eng_bass_shelf_bits.load(Ordering::Relaxed)) as f64,
            vocal_presence_db: f32::from_bits(self.eng_vocal_presence_bits.load(Ordering::Relaxed))
                as f64,
            vocal_hpf_hz: f32::from_bits(self.eng_vocal_hpf_bits.load(Ordering::Relaxed)) as f64,
            spatial_air_db: f32::from_bits(self.eng_spatial_air_bits.load(Ordering::Relaxed))
                as f64,
            tape_drive: f32::from_bits(self.eng_tape_drive_bits.load(Ordering::Relaxed)) as f64,
            comp_threshold_db: f32::from_bits(self.eng_comp_threshold_bits.load(Ordering::Relaxed))
                as f64,
            comp_ratio: f32::from_bits(self.eng_comp_ratio_bits.load(Ordering::Relaxed)) as f64,
            comp_attack_ms: f32::from_bits(self.eng_comp_attack_bits.load(Ordering::Relaxed))
                as f64,
            comp_release_ms: f32::from_bits(self.eng_comp_release_bits.load(Ordering::Relaxed))
                as f64,
            limiter_ceiling_db: f32::from_bits(
                self.eng_limiter_ceiling_bits.load(Ordering::Relaxed),
            ) as f64,
            crossfade_sec: f32::from_bits(self.eng_crossfade_sec_bits.load(Ordering::Relaxed))
                as f64,
            bass_swap_hz: f32::from_bits(self.eng_bass_swap_hz_bits.load(Ordering::Relaxed)) as f64,
            ..Default::default()
        };
        let seq2 = self.eng_seq.load(Ordering::Acquire);
        if seq1 == seq2 {
            Some((seq1, params))
        } else {
            None
        }
    }

    /// Writes dual-deck DJ controls via wait-free SeqLock protocol.
    pub fn write_dj_controls(&self, dj: &DjDeckControls) {
        let cur = self.dj_seq.load(Ordering::Relaxed);
        let odd = cur.wrapping_add(1) | 1;
        self.dj_seq.store(odd, Ordering::Release);

        self.dj_manual_active
            .store(dj.manual_active, Ordering::Relaxed);
        self.dj_deck_a_gain_bits.store(
            (dj.deck_a_gain.clamp(0.0, 1.5) as f32).to_bits(),
            Ordering::Relaxed,
        );
        self.dj_deck_b_gain_bits.store(
            (dj.deck_b_gain.clamp(0.0, 1.5) as f32).to_bits(),
            Ordering::Relaxed,
        );
        self.dj_crossfade_bits.store(
            (dj.crossfade.clamp(0.0, 1.0) as f32).to_bits(),
            Ordering::Relaxed,
        );
        self.dj_bass_swap_enabled
            .store(dj.bass_swap_enabled, Ordering::Relaxed);
        self.dj_bass_swap_hz_bits.store(
            (dj.bass_swap_hz.clamp(100.0, 350.0) as f32).to_bits(),
            Ordering::Relaxed,
        );
        self.dj_tempo_nudge_bits.store(
            (dj.tempo_nudge.clamp(-0.08, 0.08) as f32).to_bits(),
            Ordering::Relaxed,
        );

        self.dj_seq.store(odd.wrapping_add(1), Ordering::Release);
    }

    #[inline]
    pub fn try_read_dj_controls(&self) -> Option<(u64, DjDeckControls)> {
        let seq1 = self.dj_seq.load(Ordering::Acquire);
        if seq1 & 1 == 1 {
            return None;
        }
        let dj = DjDeckControls {
            manual_active: self.dj_manual_active.load(Ordering::Relaxed),
            deck_a_gain: f32::from_bits(self.dj_deck_a_gain_bits.load(Ordering::Relaxed)) as f64,
            deck_b_gain: f32::from_bits(self.dj_deck_b_gain_bits.load(Ordering::Relaxed)) as f64,
            crossfade: f32::from_bits(self.dj_crossfade_bits.load(Ordering::Relaxed)) as f64,
            bass_swap_hz: f32::from_bits(self.dj_bass_swap_hz_bits.load(Ordering::Relaxed)) as f64,
            bass_swap_enabled: self.dj_bass_swap_enabled.load(Ordering::Relaxed),
            tempo_nudge: f32::from_bits(self.dj_tempo_nudge_bits.load(Ordering::Relaxed)) as f64,
        };
        let seq2 = self.dj_seq.load(Ordering::Acquire);
        if seq1 == seq2 {
            Some((seq1, dj))
        } else {
            None
        }
    }

    pub fn rms_amplitude(&self) -> f32 {
        f32::from_bits(self.telemetry_rms_bits.load(Ordering::Relaxed))
    }
}

/// Real-time audio callback state owned exclusively by the `cpal` audio thread (or headless tests).
/// Strictly zero locks and zero heap allocations during `process_block`.
pub struct AudioCallbackProcessor {
    consumers: [HeapCons<f32>; 2],
    atomics: Arc<SharedAtomics>,
    automix: AutoMixProcessor,
    mode_proc: AudioModeProcessor,
    mixer_proc: CustomMixerProcessor,
    local_flush_epoch: [u64; 2],
    local_mixer_seq: u64,
    local_eng_seq: u64,
    local_dj_seq: u64,
    local_mode: u8,
    local_eng_bass_swap_hz: f64,
    local_dj: DjDeckControls,
    in_underrun: [bool; 2],
    smoothed_rms: f32,
}

impl AudioCallbackProcessor {
    pub fn new(
        consumers: [HeapCons<f32>; 2],
        atomics: Arc<SharedAtomics>,
        sample_rate_hz: f64,
    ) -> Self {
        Self {
            consumers,
            atomics,
            automix: AutoMixProcessor::new(sample_rate_hz),
            mode_proc: AudioModeProcessor::new(sample_rate_hz),
            mixer_proc: CustomMixerProcessor::new(sample_rate_hz),
            local_flush_epoch: [0, 0],
            local_mixer_seq: u64::MAX,
            local_eng_seq: u64::MAX,
            local_dj_seq: u64::MAX,
            local_mode: 0,
            local_eng_bass_swap_hz: 200.0,
            local_dj: DjDeckControls::default(),
            in_underrun: [false, false],
            smoothed_rms: 0.0,
        }
    }

    /// Processes a single audio hardware callback buffer.
    /// Zero locks, zero heap allocations, zero blocking operations.
    pub fn process_block(&mut self, output: &mut [f32], channels: usize) {
        if channels == 0 || output.is_empty() {
            return;
        }

        // 1. Wait-free ring buffer drain if controller requested a flush (seek/stop)
        let active_for_flush = (self.atomics.active_deck.load(Ordering::Relaxed) as usize) & 1;
        for idx in 0..2 {
            let target_epoch = self.atomics.deck_flush_epoch[idx].load(Ordering::Acquire);
            if target_epoch != self.local_flush_epoch[idx] {
                let avail = self.consumers[idx].occupied_len();
                if avail > 0 {
                    self.consumers[idx].skip(avail);
                }
                self.local_flush_epoch[idx] = target_epoch;
                self.in_underrun[idx] = false;
                self.atomics.deck_flushed_ack[idx].store(target_epoch, Ordering::Release);
                if idx == active_for_flush {
                    self.automix.reset();
                }
            }
        }

        // 2. Non-blocking DSP configuration updates via SeqLocks
        let cur_seq = self.atomics.mixer_seq.load(Ordering::Acquire);
        if cur_seq != self.local_mixer_seq {
            if let Some((seq, cfg)) = self.atomics.try_read_mixer_config() {
                self.mixer_proc.apply_config(&cfg);
                self.local_mixer_seq = seq;
            }
        }

        let cur_eng_seq = self.atomics.eng_seq.load(Ordering::Acquire);
        if cur_eng_seq != self.local_eng_seq {
            if let Some((seq, eng)) = self.atomics.try_read_engineer_params() {
                self.mode_proc.apply_engineer_params(&eng);
                self.mixer_proc
                    .set_limiter_ceiling_db(eng.limiter_ceiling_db);
                self.local_eng_bass_swap_hz = eng.bass_swap_hz;
                if !self.local_dj.manual_active {
                    self.automix.set_crossover_hz(eng.bass_swap_hz);
                }
                self.local_eng_seq = seq;
            }
        }

        let cur_dj_seq = self.atomics.dj_seq.load(Ordering::Acquire);
        if cur_dj_seq != self.local_dj_seq {
            if let Some((seq, dj)) = self.atomics.try_read_dj_controls() {
                self.local_dj = dj;
                if dj.manual_active {
                    self.automix.set_crossover_hz(dj.bass_swap_hz);
                } else {
                    self.automix.set_crossover_hz(self.local_eng_bass_swap_hz);
                }
                self.local_dj_seq = seq;
            }
        }

        let mode_raw = self.atomics.audio_mode.load(Ordering::Relaxed);
        if mode_raw != self.local_mode {
            self.mode_proc.set_mode(AudioMode::from_u8(mode_raw));
            self.local_mode = mode_raw;
        }

        let active = (self.atomics.active_deck.load(Ordering::Relaxed) as usize) & 1;
        let incoming = 1 - active;
        let active_playing = self.atomics.deck_playing[active].load(Ordering::Relaxed);
        let incoming_playing = self.atomics.deck_playing[incoming].load(Ordering::Relaxed);

        // Fast-path silence bypass: skip biquad/compressor/limiter DSP when both decks are idle.
        if !active_playing && !incoming_playing {
            output.fill(0.0);
            self.in_underrun[active] = false;
            self.in_underrun[incoming] = false;
            self.smoothed_rms *= 0.65;
            self.atomics
                .telemetry_rms_bits
                .store(self.smoothed_rms.to_bits(), Ordering::Relaxed);
            return;
        }

        let automix_active = self.atomics.automix_active.load(Ordering::Relaxed);
        let mix_progress =
            f32::from_bits(self.atomics.automix_progress_bits.load(Ordering::Relaxed)) as f64;
        let master_vol =
            f32::from_bits(self.atomics.master_volume_bits.load(Ordering::Relaxed)) as f64;
        let dj_active = self.local_dj.manual_active && !automix_active && incoming_playing;

        let mut consumed_a: u64 = 0;
        let mut consumed_b: u64 = 0;
        let mut underruns: u64 = 0;
        let mut sq_sum: f64 = 0.0;
        let mut frame_count: u64 = 0;
        let active_eof = self.atomics.deck_eof_reached[active].load(Ordering::Acquire);
        let active_has_first_frame =
            self.atomics.deck_has_first_frame[active].load(Ordering::Acquire);
        let mut was_underrun = self.in_underrun[active];

        for frame in output.chunks_exact_mut(channels) {
            let (al, ar) = if active_playing {
                match Self::pop_stereo_frame(&mut self.consumers[active], &mut consumed_a) {
                    Some(pair) => {
                        was_underrun = false;
                        pair
                    }
                    None => {
                        if !active_eof && active_has_first_frame && !was_underrun {
                            underruns += 1;
                            was_underrun = true;
                        }
                        (0.0, 0.0)
                    }
                }
            } else {
                was_underrun = false;
                (0.0, 0.0)
            };

            let (bl, br) = if (automix_active || (dj_active && self.local_dj.crossfade > 0.0))
                && incoming_playing
            {
                Self::pop_stereo_frame(&mut self.consumers[incoming], &mut consumed_b)
                    .unwrap_or((0.0, 0.0))
            } else {
                (0.0, 0.0)
            };

            let (ml, mr) = if automix_active {
                self.automix.mix_decks(al, ar, bl, br, mix_progress)
            } else if dj_active {
                self.automix.mix_decks_manual(
                    al,
                    ar,
                    bl,
                    br,
                    self.local_dj.deck_a_gain,
                    self.local_dj.deck_b_gain,
                    self.local_dj.crossfade,
                    self.local_dj.bass_swap_enabled,
                )
            } else {
                (al, ar)
            };

            let (pl, pr) = self.mode_proc.process_stereo(ml, mr);
            let (xl, xr) = self.mixer_proc.process_stereo(pl, pr);

            let fl = (xl * master_vol) as f32;
            let fr = (xr * master_vol) as f32;

            sq_sum += (fl as f64) * (fl as f64) + (fr as f64) * (fr as f64);
            frame_count += 1;

            if channels == 1 {
                frame[0] = 0.5 * (fl + fr);
            } else {
                frame[0] = fl;
                frame[1] = fr;
                for extra in frame.iter_mut().skip(2) {
                    *extra = 0.0;
                }
            }
        }

        self.in_underrun[active] = was_underrun;

        if consumed_a > 0 {
            self.atomics.deck_frames_consumed[active].fetch_add(consumed_a, Ordering::Relaxed);
            // Wait-free first-callback timestamp: zero alloc, zero lock, zero logging.
            if self.atomics.deck_first_callback_ns[active].load(Ordering::Relaxed) == 0 {
                let _ = self.atomics.deck_first_callback_ns[active].compare_exchange(
                    0,
                    crate::perf::monotonic_now_ns(),
                    Ordering::Release,
                    Ordering::Relaxed,
                );
            }
        }
        if consumed_b > 0 {
            self.atomics.deck_frames_consumed[incoming].fetch_add(consumed_b, Ordering::Relaxed);
        }
        if underruns > 0 {
            self.atomics
                .underrun_count
                .fetch_add(underruns, Ordering::Relaxed);
        }

        // 3. Notify controller if a deck drained after reaching decoder EOF
        for idx in 0..2 {
            if self.atomics.deck_playing[idx].load(Ordering::Relaxed)
                && self.atomics.deck_eof_reached[idx].load(Ordering::Acquire)
                && self.consumers[idx].occupied_len() < 2
            {
                self.atomics.deck_finished[idx].store(true, Ordering::Release);
            }
        }

        // 4. Exponentially smoothed RMS telemetry for UI / External Vinyl Display
        if frame_count > 0 {
            let block_rms = ((sq_sum / (frame_count as f64 * 2.0)).sqrt() as f32).clamp(0.0, 1.0);
            self.smoothed_rms = self.smoothed_rms * 0.65 + block_rms * 0.35;
            self.atomics
                .telemetry_rms_bits
                .store(self.smoothed_rms.to_bits(), Ordering::Relaxed);
        }
    }

    #[inline(always)]
    fn pop_stereo_frame(cons: &mut HeapCons<f32>, frames_counter: &mut u64) -> Option<(f64, f64)> {
        let mut pair = [0.0f32; 2];
        let popped = cons.pop_slice(&mut pair);
        if popped == 2 {
            *frames_counter += 1;
            Some((pair[0] as f64, pair[1] as f64))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ringbuf::traits::{Producer, Split};
    use ringbuf::HeapRb;

    #[test]
    fn audio_callback_is_lock_free_and_mixes_two_decks_with_bass_swap() {
        let sr = 48_000.0;
        let rb_a = HeapRb::<f32>::new(4096 * 2);
        let rb_b = HeapRb::<f32>::new(4096 * 2);
        let (mut prod_a, cons_a) = rb_a.split();
        let (mut prod_b, cons_b) = rb_b.split();

        let atomics = SharedAtomics::new(sr as u32);
        atomics.active_deck.store(0, Ordering::Relaxed);
        atomics.deck_playing[0].store(true, Ordering::Relaxed);
        atomics.deck_playing[1].store(true, Ordering::Relaxed);
        atomics.automix_active.store(true, Ordering::Relaxed);
        atomics
            .automix_progress_bits
            .store(0.8_f32.to_bits(), Ordering::Relaxed);

        // Push 60 Hz kick on Deck A (should be high-passed out at progress=0.8) and silence on Deck B
        for i in 0..2048 {
            let s = (2.0 * std::f32::consts::PI * 60.0 * i as f32 / sr as f32).sin();
            prod_a.try_push(s).unwrap();
            prod_a.try_push(s).unwrap();
            prod_b.try_push(0.0).unwrap();
            prod_b.try_push(0.0).unwrap();
        }

        let mut proc = AudioCallbackProcessor::new([cons_a, cons_b], atomics.clone(), sr);
        let mut out = vec![0.0f32; 2048 * 2];
        proc.process_block(&mut out, 2);

        let tail_sq: f32 = out[2048..].iter().map(|s| s * s).sum::<f32>() / 2048.0;
        assert!(
            tail_sq.sqrt() < 0.05,
            "expected Deck A low-end attenuated post-swap, got rms {}",
            tail_sq.sqrt()
        );
        assert!(atomics.deck_frames_consumed[0].load(Ordering::Relaxed) == 2048);
        assert!(atomics.rms_amplitude() >= 0.0);
    }

    #[test]
    fn all_six_studio_presets_process_cleanly_without_nan_or_clipping() {
        let sr = 48_000.0;
        let presets = crate::cache::db::default_studio_presets();
        assert_eq!(presets.len(), 6);

        for preset in presets {
            let rb_a = HeapRb::<f32>::new(4096 * 2);
            let rb_b = HeapRb::<f32>::new(4096 * 2);
            let (mut prod_a, cons_a) = rb_a.split();
            let (_prod_b, cons_b) = rb_b.split();

            let atomics = SharedAtomics::new(sr as u32);
            atomics.deck_playing[0].store(true, Ordering::Relaxed);
            atomics.write_mixer_config(&preset.to_mixer_config());
            atomics.write_engineer_params(&preset.to_engineer_params());

            // Multi-tone hot test signal (0.95 peak) to stress EQ + saturation + compressor + limiter
            for i in 0..2048 {
                let t = i as f32 / sr as f32;
                let l = 0.95
                    * (0.45 * (2.0 * std::f32::consts::PI * 65.0 * t).sin()
                        + 0.35 * (2.0 * std::f32::consts::PI * 2200.0 * t).sin()
                        + 0.20 * (2.0 * std::f32::consts::PI * 11_000.0 * t).sin());
                let r = 0.95
                    * (0.45 * (2.0 * std::f32::consts::PI * 65.0 * t).sin()
                        + 0.35 * (2.0 * std::f32::consts::PI * 2200.0 * t + 0.5).sin()
                        + 0.20 * (2.0 * std::f32::consts::PI * 11_000.0 * t - 0.5).sin());
                prod_a.try_push(l).unwrap();
                prod_a.try_push(r).unwrap();
            }

            let mut proc = AudioCallbackProcessor::new([cons_a, cons_b], atomics, sr);
            let mut out = vec![0.0f32; 2048 * 2];
            proc.process_block(&mut out, 2);

            for s in &out {
                assert!(
                    s.is_finite(),
                    "preset {} produced non-finite sample {s}",
                    preset.name
                );
                assert!(
                    s.abs() <= 1.0,
                    "preset {} clipped past 1.0: {s}",
                    preset.name
                );
            }
        }
    }

    #[test]
    fn manual_dj_controls_blend_decks_with_configurable_bass_swap() {
        let sr = 48_000.0;
        let rb_a = HeapRb::<f32>::new(4096 * 2);
        let rb_b = HeapRb::<f32>::new(4096 * 2);
        let (mut prod_a, cons_a) = rb_a.split();
        let (mut prod_b, cons_b) = rb_b.split();

        let atomics = SharedAtomics::new(sr as u32);
        atomics.active_deck.store(0, Ordering::Relaxed);
        atomics.deck_playing[0].store(true, Ordering::Relaxed);
        atomics.deck_playing[1].store(true, Ordering::Relaxed);
        atomics.write_dj_controls(&DjDeckControls {
            manual_active: true,
            deck_a_gain: 1.0,
            deck_b_gain: 1.0,
            crossfade: 0.85,
            bass_swap_hz: 150.0,
            bass_swap_enabled: true,
            tempo_nudge: 0.5, // should clamp to +0.08
        });

        let (_, read_dj) = atomics.try_read_dj_controls().unwrap();
        assert!((read_dj.tempo_nudge - 0.08).abs() < 1e-6);

        // Push 60 Hz kick on Deck A and silence on Deck B
        for i in 0..2048 {
            let s = (2.0 * std::f32::consts::PI * 60.0 * i as f32 / sr as f32).sin();
            prod_a.try_push(s).unwrap();
            prod_a.try_push(s).unwrap();
            prod_b.try_push(0.0).unwrap();
            prod_b.try_push(0.0).unwrap();
        }

        let mut proc = AudioCallbackProcessor::new([cons_a, cons_b], atomics, sr);
        let mut out = vec![0.0f32; 2048 * 2];
        proc.process_block(&mut out, 2);

        let tail_sq: f32 = out[2048..].iter().map(|s| s * s).sum::<f32>() / 2048.0;
        assert!(
            tail_sq.sqrt() < 0.03,
            "manual DJ bass swap should suppress Deck A 60Hz kick, got rms {}",
            tail_sq.sqrt()
        );
    }

    #[test]
    fn underrun_count_waits_for_first_frame_and_counts_rising_edges() {
        let sr = 48_000.0;
        let rb_a = HeapRb::<f32>::new(1024 * 2);
        let rb_b = HeapRb::<f32>::new(1024 * 2);
        let (mut prod_a, cons_a) = rb_a.split();
        let (_prod_b, cons_b) = rb_b.split();

        let atomics = SharedAtomics::new(sr as u32);
        atomics.active_deck.store(0, Ordering::Relaxed);
        atomics.deck_playing[0].store(true, Ordering::Relaxed);

        let mut proc = AudioCallbackProcessor::new([cons_a, cons_b], atomics.clone(), sr);
        let mut out = vec![0.0f32; 256 * 2];

        // Before first decoded frame arrives, starvation must NOT increment underrun_count.
        proc.process_block(&mut out, 2);
        assert_eq!(atomics.underrun_count.load(Ordering::Relaxed), 0);

        // First decoded frames arrive (10 stereo frames), then buffer runs dry for the rest of the block.
        atomics.deck_has_first_frame[0].store(true, Ordering::Release);
        for _ in 0..10 {
            prod_a.try_push(0.25).unwrap();
            prod_a.try_push(0.25).unwrap();
        }
        proc.process_block(&mut out, 2);
        assert_eq!(
            atomics.underrun_count.load(Ordering::Relaxed),
            1,
            "starving across 246 consecutive frames should count as 1 underrun event"
        );

        // Remaining starved across the next block must still count as the same event.
        proc.process_block(&mut out, 2);
        assert_eq!(atomics.underrun_count.load(Ordering::Relaxed), 1);

        // Recovery followed by a second starvation triggers a second rising-edge event.
        for _ in 0..4 {
            prod_a.try_push(0.1).unwrap();
            prod_a.try_push(0.1).unwrap();
        }
        proc.process_block(&mut out, 2);
        assert_eq!(atomics.underrun_count.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn silence_bypass_decays_rms_and_zeros_output_when_idle() {
        let sr = 48_000.0;
        let rb_a = HeapRb::<f32>::new(256 * 2);
        let rb_b = HeapRb::<f32>::new(256 * 2);
        let (_prod_a, cons_a) = rb_a.split();
        let (_prod_b, cons_b) = rb_b.split();

        let atomics = SharedAtomics::new(sr as u32);
        let mut proc = AudioCallbackProcessor::new([cons_a, cons_b], atomics.clone(), sr);
        proc.smoothed_rms = 1.0;

        let mut out = vec![0.5f32; 128 * 2];
        proc.process_block(&mut out, 2);

        assert!(out.iter().all(|&s| s == 0.0));
        assert!((atomics.rms_amplitude() - 0.65).abs() < 1e-5);
    }
}
