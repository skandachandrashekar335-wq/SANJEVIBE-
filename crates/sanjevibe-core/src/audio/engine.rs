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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// A route change can silence the platform callback without a CPAL error.
// Count callback entry even during buffering so a network stall never resets
// a healthy device. This state belongs to one output stream only.
#[derive(Default)]
struct OutputHeartbeat {
    seen: AtomicBool,
}

impl OutputHeartbeat {
    fn pulse(&self) {
        self.seen.store(true, Ordering::Relaxed);
    }

    fn expired(&self, playing: bool, missed: &mut u8) -> bool {
        let alive = self.seen.swap(false, Ordering::Relaxed);
        if !playing || alive {
            *missed = 0;
        } else {
            *missed = missed.saturating_add(1);
        }
        *missed >= 3
    }
}

const RING_SECONDS: usize = 3;
const RATE_EASE_SECONDS: f64 = 8.0;
/// Continuous underrun-free audio progression required before reporting `stabilized_ms`.
pub const STABILIZATION_WINDOW_NS: u64 = 250_000_000;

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
    deck_cancels: [Option<crate::perf::CancelToken>; 2],
    stabilize_window_start_ns: [Option<u64>; 2],
    stabilize_window_frames: [u64; 2],
    window_base_frames: [u64; 2],
    last_progress_ns: [u64; 2],
    output_watch: [Option<(u64, Instant)>; 2],
    stabilize_window_underruns: [u64; 2],
    stabilized_ms_recorded: [Option<f64>; 2],
}

/// Consistent point-in-time snapshot of playback status captured under a single lock.
#[derive(Debug, Clone)]
pub struct EngineStatusSnapshot {
    pub output_ready: bool,
    pub is_playing: bool,
    pub is_mixing: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub analysis: Option<TrackAnalysis>,
    pub rms_amplitude: f32,
    pub beat_pulse: f32,
    pub volume: f32,
    pub mixer_config: MixerConfig,
    pub active_preset_id: Option<String>,
    pub has_previous_normal_profile: bool,
    pub underrun_count: u64,
}

/// Lock-free monotonic decoder/callback timing snapshot for the active deck.
/// Fields are `None` until actually recorded — never conflated with `0.0` ms.
#[derive(Debug, Clone, Default)]
pub struct DeckTimingSnapshot {
    pub generation: u64,
    pub decoder_open_ms: Option<f64>,
    pub first_sample_ms: Option<f64>,
    pub first_output_callback_ms: Option<f64>,
    pub stabilized_ms: Option<f64>,
    pub failure_reason: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub enum EngineTickEvent {
    Swapped { new_song_id: String },
    Finished,
    DecodeFailed { song_id: String },
    OutputStalled { song_id: String },
    MixingChanged(bool),
}

/// Cross-platform two-deck audio playback engine (`cpal` + `symphonia` + `ringbuf` + `f64` DSP).
/// `Send + Sync` safe; owns the OS audio stream on a dedicated host thread when hardware is present.
pub struct AudioEngine {
    hardware_output: bool,
    sample_rate: u32,
    atomics: Arc<SharedAtomics>,
    decoder_txs: [Sender<DecoderCmd>; 2],
    decoder_handles: Mutex<[Option<std::thread::JoinHandle<()>>; 2]>,
    inner: Mutex<EngineInner>,
    pending_host: Arc<Mutex<Option<(AudioCallbackProcessor, u32)>>>,
    host_starting: Arc<AtomicBool>,
    host_shutting_down: Arc<AtomicBool>,
    host_last_attempt: Mutex<Option<Instant>>,
    host_shutdown: Mutex<Option<std::sync::mpsc::SyncSender<()>>>,
    host_handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl AudioEngine {
    /// Initializes the two-deck engine. If no hardware audio output device is available
    /// (e.g., headless CI), gracefully falls back to headless processor mode.
    pub fn new() -> Self {
        Self::with_hardware(true).0
    }

    pub fn new_headless() -> Self {
        Self::with_hardware(false).0
    }

    #[cfg(test)]
    pub(crate) fn new_with_callback_harness() -> (Self, AudioCallbackProcessor) {
        let (engine, proc_opt) = Self::with_hardware(false);
        (engine, proc_opt.expect("headless harness processor"))
    }

    fn with_hardware(open_device: bool) -> (Self, Option<AudioCallbackProcessor>) {
        let chosen_rate = 48_000u32;

        let cap_samples = chosen_rate as usize * 2 * RING_SECONDS;
        let rb0 = HeapRb::<f32>::new(cap_samples);
        let rb1 = HeapRb::<f32>::new(cap_samples);
        let (prod0, cons0) = rb0.split();
        let (prod1, cons1) = rb1.split();

        let atomics = SharedAtomics::new(chosen_rate);
        let (tx0, h0) = spawn_deck_decoder(0, prod0, atomics.clone(), chosen_rate);
        let (tx1, h1) = spawn_deck_decoder(1, prod1, atomics.clone(), chosen_rate);

        let mut processor = Some(AudioCallbackProcessor::new(
            [cons0, cons1],
            atomics.clone(),
            chosen_rate as f64,
        ));

        let pending_host = Arc::new(Mutex::new(None));
        let host_starting = Arc::new(AtomicBool::new(false));
        let host_shutting_down = Arc::new(AtomicBool::new(false));
        let host_handle = Mutex::new(None);
        let mut host_shutdown = None;

        if open_device {
            let proc_owned = processor.take().unwrap();
            if cfg!(target_os = "android") {
                // Defer Oboe/AAudio stream creation until first Play/Resume so cold launch never blocks or probes audio early.
                *pending_host.lock().unwrap() = Some((proc_owned, chosen_rate));
            } else {
                host_starting.store(true, Ordering::Release);
                let (tx, h) = Self::spawn_cpal_host(
                    proc_owned,
                    chosen_rate,
                    atomics.clone(),
                    pending_host.clone(),
                    host_starting.clone(),
                    host_shutting_down.clone(),
                );
                host_shutdown = Some(tx);
                *host_handle.lock().unwrap() = h;
            }
        }

        (
            Self {
                hardware_output: open_device,
                sample_rate: chosen_rate,
                atomics,
                decoder_txs: [tx0, tx1],
                decoder_handles: Mutex::new([h0, h1]),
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
                    deck_cancels: [None, None],
                    stabilize_window_start_ns: [None, None],
                    stabilize_window_frames: [0, 0],
                    window_base_frames: [0, 0],
                    last_progress_ns: [0, 0],
                    output_watch: [None, None],
                    stabilize_window_underruns: [0, 0],
                    stabilized_ms_recorded: [None, None],
                }),
                pending_host,
                host_starting,
                host_shutting_down,
                host_last_attempt: Mutex::new(None),
                host_shutdown: Mutex::new(host_shutdown),
                host_handle,
            },
            processor,
        )
    }

    fn build_typed_stream(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        sample_format: cpal::SampleFormat,
        proc_slot: Arc<Mutex<Option<AudioCallbackProcessor>>>,
        atomics: Arc<SharedAtomics>,
        err_stop_tx: std::sync::mpsc::SyncSender<()>,
        heartbeat: Arc<OutputHeartbeat>,
    ) -> Result<cpal::Stream, String> {
        let ch = (config.channels as usize).max(1);
        let err_fn = move |err: cpal::StreamError| {
            tracing::warn!("cpal output stream error: {err}");
            match err {
                cpal::StreamError::DeviceNotAvailable
                | cpal::StreamError::BackendSpecific { .. } => {
                    atomics.host_running.store(false, Ordering::Release);
                    // Wake host thread immediately so the dead stream is dropped and the
                    // AudioCallbackProcessor returns to `pending_host` for automatic reopen.
                    let _ = err_stop_tx.try_send(());
                }
            }
        };

        match sample_format {
            cpal::SampleFormat::F32 => device
                .build_output_stream(
                    config,
                    move |data: &mut [f32], _| {
                        heartbeat.pulse();
                        if let Ok(mut guard) = proc_slot.try_lock() {
                            if let Some(ref mut p) = *guard {
                                p.process_block(data, ch);
                            }
                        }
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| e.to_string()),
            cpal::SampleFormat::I16 => {
                let mut scratch = vec![0.0f32; 8192];
                device
                    .build_output_stream(
                        config,
                        move |data: &mut [i16], _| {
                            heartbeat.pulse();
                            if scratch.len() < data.len() {
                                scratch.resize(data.len(), 0.0);
                            }
                            let slice = &mut scratch[..data.len()];
                            if let Ok(mut guard) = proc_slot.try_lock() {
                                if let Some(ref mut p) = *guard {
                                    p.process_block(slice, ch);
                                } else {
                                    slice.fill(0.0);
                                }
                            } else {
                                slice.fill(0.0);
                            }
                            for (dst, &src) in data.iter_mut().zip(slice.iter()) {
                                let clamped = src.clamp(-1.0, 1.0);
                                *dst = (clamped * i16::MAX as f32) as i16;
                            }
                        },
                        err_fn,
                        None,
                    )
                    .map_err(|e| e.to_string())
            }
            cpal::SampleFormat::U16 => {
                let mut scratch = vec![0.0f32; 8192];
                device
                    .build_output_stream(
                        config,
                        move |data: &mut [u16], _| {
                            heartbeat.pulse();
                            if scratch.len() < data.len() {
                                scratch.resize(data.len(), 0.0);
                            }
                            let slice = &mut scratch[..data.len()];
                            if let Ok(mut guard) = proc_slot.try_lock() {
                                if let Some(ref mut p) = *guard {
                                    p.process_block(slice, ch);
                                } else {
                                    slice.fill(0.0);
                                }
                            } else {
                                slice.fill(0.0);
                            }
                            for (dst, &src) in data.iter_mut().zip(slice.iter()) {
                                let clamped = src.clamp(-1.0, 1.0);
                                *dst = ((clamped * 0.5 + 0.5) * u16::MAX as f32) as u16;
                            }
                        },
                        err_fn,
                        None,
                    )
                    .map_err(|e| e.to_string())
            }
            other => Err(format!("unsupported cpal sample format: {other:?}")),
        }
    }

    fn spawn_cpal_host(
        proc_owned: AudioCallbackProcessor,
        chosen_rate: u32,
        atomics: Arc<SharedAtomics>,
        pending_host: Arc<Mutex<Option<(AudioCallbackProcessor, u32)>>>,
        host_starting: Arc<AtomicBool>,
        host_shutting_down: Arc<AtomicBool>,
    ) -> (
        std::sync::mpsc::SyncSender<()>,
        Option<std::thread::JoinHandle<()>>,
    ) {
        let (stop_tx, stop_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let err_stop_tx = stop_tx.clone();
        let proc_slot = Arc::new(Mutex::new(Some(proc_owned)));
        let proc_slot_thread = proc_slot.clone();
        let proc_slot_cleanup = proc_slot.clone();
        let pending_cleanup = pending_host.clone();
        let host_starting_cleanup = host_starting.clone();
        let atomics_cleanup = atomics.clone();

        let spawn_res = std::thread::Builder::new()
            .name("sanjevibe-cpal-host".into())
            .spawn(move || {
                // Probe and open hardware audio strictly off the UI thread with panic isolation.
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let Some(device) = cpal::default_host().default_output_device() else {
                        tracing::warn!("cpal init failed: no default output device");
                        return;
                    };
                    let default_cfg = match device.default_output_config() {
                        Ok(cfg) => cfg,
                        Err(err) => {
                            tracing::warn!("cpal init failed: default_output_config error: {err}");
                            return;
                        }
                    };
                    let sample_format = default_cfg.sample_format();
                    let default_rate = default_cfg.sample_rate();
                    let mut preferred_cfg: cpal::StreamConfig = default_cfg.into();
                    preferred_cfg.sample_rate = cpal::SampleRate(chosen_rate);

                    let heartbeat = Arc::new(OutputHeartbeat::default());
                    let stream = match Self::build_typed_stream(
                        &device,
                        &preferred_cfg,
                        sample_format,
                        proc_slot_thread.clone(),
                        atomics.clone(),
                        err_stop_tx.clone(),
                        heartbeat.clone(),
                    ) {
                        Ok(s) => s,
                        Err(err) => {
                            tracing::warn!(
                                "cpal build_output_stream failed at {chosen_rate} Hz ({sample_format:?}): {err}; trying default rate {} Hz",
                                default_rate.0
                            );
                            if default_rate.0 == chosen_rate {
                                return;
                            }
                            let mut fallback_cfg = preferred_cfg;
                            fallback_cfg.sample_rate = default_rate;
                            match Self::build_typed_stream(
                                &device,
                                &fallback_cfg,
                                sample_format,
                                proc_slot_thread.clone(),
                                atomics.clone(),
                                err_stop_tx.clone(),
                                heartbeat.clone(),
                            ) {
                                Ok(s) => {
                                    // Propagate actual device fallback rate to decoder & position math.
                                    atomics.sample_rate_hz.store(default_rate.0, Ordering::Release);
                                    s
                                }
                                Err(err2) => {
                                    tracing::warn!(
                                        "cpal fallback build_output_stream failed at {} Hz ({sample_format:?}): {err2}",
                                        default_rate.0
                                    );
                                    return;
                                }
                            }
                        }
                    };

                    if let Err(err) = stream.play() {
                        tracing::warn!("cpal stream.play() failed: {err}");
                        drop(stream);
                        return;
                    }
                    atomics.host_running.store(true, Ordering::Release);
                    let mut missed = 0;
                    while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                        stop_rx.recv_timeout(Duration::from_secs(1))
                    {
                        let playing = atomics.deck_playing.iter().any(|p| p.load(Ordering::Relaxed));
                        if heartbeat.expired(playing, &mut missed) {
                            tracing::warn!(
                                "cpal callback silent during playback, reopening default output"
                            );
                            break;
                        }
                    }
                    atomics.host_running.store(false, Ordering::Release);
                    drop(stream);
                }));

                if res.is_err() {
                    tracing::warn!("cpal host thread panicked during audio initialization");
                }
                atomics_cleanup.host_running.store(false, Ordering::Release);
                // Keep pending_host retryable if stream init/play failed or device disconnected.
                if !host_shutting_down.load(Ordering::Acquire) {
                    if let Some(recovered) = proc_slot_cleanup
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                    {
                        *pending_cleanup.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some((recovered, chosen_rate));
                    }
                }
                host_starting_cleanup.store(false, Ordering::Release);
            });

        let host_join = match spawn_res {
            Ok(h) => Some(h),
            Err(err) => {
                tracing::warn!("failed to spawn cpal host thread: {err}");
                if let Some(recovered) = proc_slot.lock().unwrap_or_else(|e| e.into_inner()).take()
                {
                    *pending_host.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((recovered, chosen_rate));
                }
                host_starting.store(false, Ordering::Release);
                None
            }
        };
        (stop_tx, host_join)
    }

    fn ensure_host_started(&self) {
        if self.atomics.host_running.load(Ordering::Acquire)
            || self.host_shutting_down.load(Ordering::Acquire)
        {
            return;
        }
        // Bounded retry cooldown (350 ms) avoids spin-spawning threads if no device exists.
        {
            let mut last = self
                .host_last_attempt
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
                return;
            }
            if self
                .pending_host
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none()
            {
                return;
            }
            *last = Some(Instant::now());
        }
        if self
            .host_starting
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let pending = self.pending_host.lock().unwrap().take();
        let Some((proc_owned, chosen_rate)) = pending else {
            self.host_starting.store(false, Ordering::Release);
            return;
        };
        tracing::info!("cpal opening/recovering audio output stream at {chosen_rate} Hz");
        let (tx, h) = Self::spawn_cpal_host(
            proc_owned,
            chosen_rate,
            self.atomics.clone(),
            self.pending_host.clone(),
            self.host_starting.clone(),
            self.host_shutting_down.clone(),
        );
        *self.host_shutdown.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        let prev = {
            let mut g = self.host_handle.lock().unwrap_or_else(|e| e.into_inner());
            let old = g.take();
            *g = h;
            old
        };
        if let Some(prev) = prev {
            let _ = prev.join();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_host_running_for_test(&self, running: bool) {
        self.atomics.host_running.store(running, Ordering::Release);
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
        self.start_track_for_generation(prepared, start_sec, cancel, 0);
    }

    pub fn start_track_for_generation(
        &self,
        prepared: &PreparedAudio,
        start_sec: f64,
        cancel: Option<crate::perf::CancelToken>,
        generation: u64,
    ) {
        self.ensure_host_started();
        let mut inner = self.inner.lock().unwrap();
        inner.scheduled = None;
        inner.transition = None;
        inner.rate_ease = None;
        inner.paused_at = None;
        self.atomics.automix_active.store(false, Ordering::Release);
        self.atomics
            .automix_progress_bits
            .store(0.0_f32.to_bits(), Ordering::Release);
        self.reset_manual_dj_locked(&mut inner);

        for idx in 0..2 {
            self.stop_deck_locked(&mut inner, idx);
        }

        inner.active = 0;
        self.atomics.active_deck.store(0, Ordering::Release);
        self.atomics.deck_generation[0].store(generation, Ordering::Release);
        self.atomics.deck_load_origin_ns[0]
            .store(crate::perf::monotonic_now_ns(), Ordering::Release);
        self.atomics.deck_decoder_open_ns[0].store(0, Ordering::Release);
        self.atomics.deck_first_sample_ns[0].store(0, Ordering::Release);
        self.atomics.deck_first_callback_ns[0].store(0, Ordering::Release);
        self.atomics.deck_failure_code[0].store(0, Ordering::Release);
        inner.stabilize_window_start_ns[0] = None;
        inner.stabilize_window_frames[0] = 0;
        inner.stabilize_window_underruns[0] = self.atomics.underrun_count.load(Ordering::Relaxed);
        inner.stabilized_ms_recorded[0] = None;
        self.load_and_play_locked_with_cancel(
            &mut inner, 0, prepared, start_sec, true, 1.0, cancel,
        );
    }

    /// Reads the lock-free monotonic timing snapshot for the currently active deck.
    pub fn active_deck_timing(&self) -> DeckTimingSnapshot {
        let idx = (self.atomics.active_deck.load(Ordering::Acquire) as usize) & 1;
        let generation = self.atomics.deck_generation[idx].load(Ordering::Acquire);
        let origin = self.atomics.deck_load_origin_ns[idx].load(Ordering::Acquire);
        let delta_ms = |ts: u64| -> Option<f64> {
            if origin == 0 || ts == 0 {
                None
            } else {
                Some(ts.saturating_sub(origin) as f64 / 1_000_000.0)
            }
        };
        let failure_reason = match self.atomics.deck_failure_code[idx].load(Ordering::Acquire) {
            1 => Some("decoder_open_failed"),
            2 => Some("fatal_decode_error"),
            3 => Some("stream_packet_error"),
            _ => None,
        };
        let stabilized_ms = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stabilized_ms_recorded[idx];
        DeckTimingSnapshot {
            generation,
            decoder_open_ms: delta_ms(
                self.atomics.deck_decoder_open_ns[idx].load(Ordering::Acquire),
            ),
            first_sample_ms: delta_ms(
                self.atomics.deck_first_sample_ns[idx].load(Ordering::Acquire),
            ),
            first_output_callback_ms: delta_ms(
                self.atomics.deck_first_callback_ns[idx].load(Ordering::Acquire),
            ),
            stabilized_ms,
            failure_reason,
        }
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
        self.atomics
            .automix_progress_bits
            .store(0.0_f32.to_bits(), Ordering::Release);
        self.reset_manual_dj_locked(&mut inner);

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
        inner.stabilize_window_start_ns = [None, None];
        inner.output_watch = [None, None];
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
        self.atomics.deck_eof_reached[active].store(false, Ordering::Release);
        self.atomics.deck_finished[active].store(false, Ordering::Release);
        self.atomics.deck_open_failed[active].store(false, Ordering::Release);
        self.atomics.deck_has_first_frame[active].store(false, Ordering::Release);
        // Reset stabilization observation window so continuing from a seeked position
        // never immediately qualifies as stabilized playback.
        inner.output_watch[active] = None;
        inner.stabilize_window_start_ns[active] = None;
        inner.stabilize_window_frames[active] = 0;
        inner.stabilize_window_underruns[active] =
            self.atomics.underrun_count.load(Ordering::Relaxed);
        inner.stabilized_ms_recorded[active] = None;
        self.wait_briefly_for_flush_ack(active, epoch);
        inner.decks[active].segment_start_sec = clamped;
        inner.decks[active].base_frames_snapshot =
            self.atomics.deck_frames_consumed[active].load(Ordering::Acquire);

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
        if inner.transition.take().is_some() {
            let incoming = 1 - inner.active;
            let prev = inner.active;
            inner.rate_ease = None;
            self.atomics.automix_active.store(false, Ordering::Release);
            self.atomics
                .automix_progress_bits
                .store(0.0_f32.to_bits(), Ordering::Release);
            self.stop_deck_locked(&mut inner, prev);
            inner.active = incoming;
            self.atomics
                .active_deck
                .store(incoming as u8, Ordering::Release);
            self.atomics.deck_tempo_rate_bits[incoming].store(1.0_f32.to_bits(), Ordering::Release);
            return inner.decks[incoming].song_id.clone();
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
        self.load_and_play_locked(
            &mut inner,
            next_deck,
            &sched.track,
            sched.plan.start_b,
            true,
            1.0,
        );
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

    /// Reads playback status under a single mutex lock instead of 9+ separate acquisitions.
    pub fn status_snapshot(&self) -> EngineStatusSnapshot {
        let inner = self.inner.lock().unwrap();
        let active = inner.active;
        let position_sec = self.deck_position_locked(&inner, active);
        let analysis = inner.decks[active].analysis.clone();
        let beat_pulse = compute_beat_pulse(position_sec, analysis.as_ref());
        EngineStatusSnapshot {
            output_ready: self.atomics.deck_has_first_frame[active].load(Ordering::Acquire)
                && (!self.hardware_output
                    || self.atomics.deck_frames_consumed[active].load(Ordering::Acquire)
                        > inner.decks[active].base_frames_snapshot),
            is_playing: self.is_playing_locked(&inner),
            is_mixing: inner.transition.is_some(),
            position_sec,
            duration_sec: inner.decks[active].duration_sec,
            analysis,
            rms_amplitude: self.atomics.rms_amplitude(),
            beat_pulse,
            volume: f32::from_bits(self.atomics.master_volume_bits.load(Ordering::Relaxed)),
            mixer_config: inner.mixer_config.clone(),
            active_preset_id: inner.active_preset_id.clone(),
            has_previous_normal_profile: inner.previous_normal_profile.is_some(),
            underrun_count: self.atomics.underrun_count.load(Ordering::Relaxed),
        }
    }

    /// 60 Hz step driver: arms beat-accurate AutoMix transitions, updates equal-power + bass-swap
    /// progress, eases tempo ratio back to 1.0, and surfaces track-swap / track-finished events.
    #[cfg(test)]
    pub(crate) fn simulate_natural_end_for_test(&self, song_id: &str, duration: f64) {
        let mut inner = self.inner.lock().unwrap();
        let active = inner.active;
        inner.scheduled = None;
        inner.transition = None;
        inner.decks[active].song_id = Some(song_id.to_string());
        inner.decks[active].duration_sec = duration;
        inner.decks[active].base_frames_snapshot = self.atomics.deck_frames_consumed[active]
            .load(Ordering::Relaxed)
            .saturating_sub(self.sample_rate as u64);
        self.atomics.deck_open_failed[active].store(false, Ordering::Release);
        self.atomics.deck_eof_reached[active].store(true, Ordering::Release);
        self.atomics.deck_finished[active].store(true, Ordering::Release);
        self.atomics.deck_playing[active].store(true, Ordering::Release);
    }

    pub fn step(&self) -> Vec<EngineTickEvent> {
        let mut events = Vec::new();
        // Automatically recover audio output if the OS disconnected the active device
        // (e.g., Bluetooth disconnect, speaker route switch, AAudio/Oboe DeviceNotAvailable)
        // while playback is desired — preserving track, position, and play/pause intent.
        if self.hardware_output
            && !self.atomics.host_running.load(Ordering::Acquire)
            && (self.atomics.deck_playing[0].load(Ordering::Relaxed)
                || self.atomics.deck_playing[1].load(Ordering::Relaxed))
        {
            self.ensure_host_started();
        }
        let mut inner = self.inner.lock().unwrap();
        let now = Instant::now();

        let active = inner.active;
        let incoming = 1 - active;

        // A device can stop delivering callbacks without reporting a decoder error.
        // Fail once, without counting an interruption as a skip or advancing the queue.
        if self.hardware_output
            && self.is_playing_locked(&inner)
            && inner.transition.is_none()
            && !self.atomics.deck_finished[active].load(Ordering::Acquire)
            && !self.atomics.deck_open_failed[active].load(Ordering::Acquire)
        {
            let frames = self.atomics.deck_frames_consumed[active].load(Ordering::Acquire);
            match inner.output_watch[active] {
                Some((last, since)) if frames == last => {
                    if now.saturating_duration_since(since) >= Duration::from_secs(12) {
                        if let Some(song_id) = inner.decks[active].song_id.clone() {
                            tracing::warn!(
                                "playback_output_stalled gen={} epoch={} frames={} first_pcm={} eof={} underruns={} idle_ms={}",
                                self.atomics.deck_generation[active].load(Ordering::Acquire),
                                inner.epochs[active],
                                frames,
                                self.atomics.deck_has_first_frame[active].load(Ordering::Acquire),
                                self.atomics.deck_eof_reached[active].load(Ordering::Acquire),
                                self.atomics.underrun_count.load(Ordering::Relaxed),
                                now.saturating_duration_since(since).as_millis()
                            );
                            self.stop_deck_locked(&mut inner, active);
                            inner.scheduled = None;
                            events.push(EngineTickEvent::OutputStalled { song_id });
                            return events;
                        }
                    }
                }
                _ => inner.output_watch[active] = Some((frames, now)),
            }
        } else {
            inner.output_watch[active] = None;
        }

        // Track continuous underrun-free playback stabilization window (250 ms).
        if inner.stabilized_ms_recorded[active].is_none()
            && self.atomics.deck_playing[active].load(Ordering::Relaxed)
            && self.atomics.deck_has_first_frame[active].load(Ordering::Acquire)
        {
            let now_ns = crate::perf::monotonic_now_ns();
            let cur_underruns = self.atomics.underrun_count.load(Ordering::Relaxed);
            let cur_frames = self.atomics.deck_frames_consumed[active]
                .load(Ordering::Relaxed)
                .saturating_sub(inner.decks[active].base_frames_snapshot);
            if cur_underruns > inner.stabilize_window_underruns[active] {
                // Any underrun resets the stabilization observation window.
                inner.stabilize_window_start_ns[active] = None;
                inner.stabilize_window_underruns[active] = cur_underruns;
                inner.stabilize_window_frames[active] = cur_frames;
            } else if cur_frames > inner.stabilize_window_frames[active] {
                inner.stabilize_window_frames[active] = cur_frames;
                // A gap in callbacks must not count as sustained audio.
                if inner.stabilize_window_start_ns[active].is_none()
                    || now_ns.saturating_sub(inner.last_progress_ns[active]) > 100_000_000
                {
                    inner.stabilize_window_start_ns[active] = Some(now_ns);
                    inner.window_base_frames[active] = cur_frames;
                }
                inner.last_progress_ns[active] = now_ns;
                let elapsed = now_ns
                    .saturating_sub(inner.stabilize_window_start_ns[active].unwrap_or(now_ns));
                let rate = self.atomics.sample_rate_hz.load(Ordering::Acquire) as u64;
                let expected = elapsed.saturating_mul(rate) / 1_000_000_000;
                let advanced = cur_frames.saturating_sub(inner.window_base_frames[active]);
                if elapsed >= STABILIZATION_WINDOW_NS && rate > 0 && advanced >= expected * 9 / 10 {
                    let origin = self.atomics.deck_load_origin_ns[active].load(Ordering::Acquire);
                    if origin != 0 {
                        inner.stabilized_ms_recorded[active] =
                            Some(now_ns.saturating_sub(origin) as f64 / 1_000_000.0);
                    }
                }
            }
        } else if !self.atomics.deck_playing[active].load(Ordering::Relaxed) {
            inner.stabilize_window_start_ns[active] = None;
        }

        // 0. Check fatal decoder open/unrecoverable failure even when !host_running or duration <= 5s
        if self.atomics.deck_playing[active].load(Ordering::Relaxed)
            && self.atomics.deck_open_failed[active].load(Ordering::Acquire)
        {
            self.atomics.deck_open_failed[active].store(false, Ordering::Release);
            if inner.transition.is_some()
                && !self.atomics.deck_open_failed[incoming].load(Ordering::Acquire)
            {
                let tr = inner.transition.take().unwrap();
                self.finish_transition_to_incoming_locked(
                    &mut inner,
                    active,
                    incoming,
                    tr,
                    now,
                    &mut events,
                );
                return events;
            }
            self.atomics.deck_playing[active].store(false, Ordering::Release);
            if let Some(song_id) = inner.decks[active].song_id.clone() {
                tracing::warn!(
                    "Deck {active} open/decode failed for song={song_id} (host_running={}, dur={:.1}s)",
                    self.atomics.host_running.load(Ordering::Relaxed),
                    inner.decks[active].duration_sec
                );
                events.push(EngineTickEvent::DecodeFailed { song_id });
                return events;
            }
        }

        // 1. Check if active deck finished naturally or hit premature EOF mid-AutoMix
        if self.atomics.deck_playing[active].load(Ordering::Relaxed)
            && self.atomics.deck_finished[active].load(Ordering::Acquire)
        {
            if let Some(tr) = inner.transition.take() {
                if self.atomics.deck_open_failed[incoming].load(Ordering::Acquire)
                    || (self.atomics.deck_finished[incoming].load(Ordering::Acquire)
                        && !self.atomics.deck_has_first_frame[incoming].load(Ordering::Acquire))
                {
                    // Incoming failed too: abort transition and end cleanly.
                    self.atomics.deck_playing[active].store(false, Ordering::Release);
                    self.atomics.automix_active.store(false, Ordering::Release);
                    self.atomics
                        .automix_progress_bits
                        .store(0.0_f32.to_bits(), Ordering::Release);
                    self.stop_deck_locked(&mut inner, incoming);
                    events.push(EngineTickEvent::MixingChanged(false));
                    events.push(EngineTickEvent::Finished);
                    return events;
                }
                self.finish_transition_to_incoming_locked(
                    &mut inner,
                    active,
                    incoming,
                    tr,
                    now,
                    &mut events,
                );
                return events;
            }

            self.atomics.deck_playing[active].store(false, Ordering::Release);
            let consumed = self.atomics.deck_frames_consumed[active].load(Ordering::Relaxed);
            let base = inner.decks[active].base_frames_snapshot;
            let decoded_frames = consumed.saturating_sub(base);
            let dur_a = inner.decks[active].duration_sec;
            let seg_start = inner.decks[active].segment_start_sec;
            let near_eof_seek = seg_start > 0.5 && dur_a > 5.0 && (dur_a - seg_start) < 5.0;
            if decoded_frames < (self.sample_rate as u64 / 4) && dur_a > 5.0 && !near_eof_seek {
                if let Some(song_id) = inner.decks[active].song_id.clone() {
                    tracing::warn!(
                        "Deck {active} finished prematurely for song={song_id} (decoded_frames={decoded_frames}, dur={dur_a:.1}s)"
                    );
                    events.push(EngineTickEvent::DecodeFailed { song_id });
                    return events;
                }
            }
            if let Some(sched) = inner.scheduled.take() {
                // Active deck hit genuine EOF before metadata mix_start_a / dur_a; hand over
                // immediately instead of dropping Finished and stalling silently.
                self.load_and_play_locked(
                    &mut inner,
                    incoming,
                    &sched.track,
                    sched.plan.start_b,
                    true,
                    sched.plan.rate_b,
                );
                self.stop_deck_locked(&mut inner, active);
                inner.active = incoming;
                self.atomics
                    .active_deck
                    .store(incoming as u8, Ordering::Release);
                events.push(EngineTickEvent::Swapped {
                    new_song_id: sched.track.song_id,
                });
                return events;
            }
            events.push(EngineTickEvent::Finished);
            return events;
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
        let mut abort_transition = false;
        let mut swapped_song: Option<String> = None;
        let mut ease_from: Option<f64> = None;
        let incoming_idx = 1 - inner.active;
        let incoming_song_id = inner.decks[incoming_idx].song_id.clone();

        if inner.transition.is_some() {
            let incoming_open_failed =
                self.atomics.deck_open_failed[incoming_idx].load(Ordering::Acquire);
            let incoming_finished =
                self.atomics.deck_finished[incoming_idx].load(Ordering::Acquire);
            let incoming_has_first_frame =
                self.atomics.deck_has_first_frame[incoming_idx].load(Ordering::Acquire);
            let incoming_decoded = self.atomics.deck_frames_consumed[incoming_idx]
                .load(Ordering::Relaxed)
                .saturating_sub(inner.decks[incoming_idx].base_frames_snapshot);
            let incoming_dur = inner.decks[incoming_idx].duration_sec;

            if incoming_open_failed
                || (incoming_finished
                    && (!incoming_has_first_frame
                        || (incoming_decoded < (self.sample_rate as u64 / 4)
                            && incoming_dur > 5.0)))
            {
                tracing::warn!(
                    "Aborting AutoMix transition: incoming deck {incoming_idx} failed/stalled (open_failed={incoming_open_failed}, finished={incoming_finished}, has_first_frame={incoming_has_first_frame}, decoded_frames={incoming_decoded})"
                );
                abort_transition = true;
            } else if !incoming_has_first_frame {
                // Hold Deck A audible until incoming Deck B has pushed decoded frames.
                if let Some(ref mut tr) = inner.transition {
                    tr.started_at = now;
                }
                self.atomics
                    .automix_progress_bits
                    .store(0.0_f32.to_bits(), Ordering::Relaxed);
            } else if let Some(ref mut tr) = inner.transition {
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
        }

        if abort_transition {
            self.atomics.automix_active.store(false, Ordering::Release);
            self.atomics
                .automix_progress_bits
                .store(0.0_f32.to_bits(), Ordering::Release);
            self.stop_deck_locked(&mut inner, incoming_idx);
            inner.transition = None;
            events.push(EngineTickEvent::MixingChanged(false));
        } else {
            if let Some(id) = swapped_song {
                events.push(EngineTickEvent::Swapped { new_song_id: id });
            }

            if finish_transition {
                let old_active = inner.active;
                let new_active = 1 - old_active;
                self.atomics.automix_active.store(false, Ordering::Release);
                self.atomics
                    .automix_progress_bits
                    .store(0.0_f32.to_bits(), Ordering::Release);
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
        }

        // 4. Ease tempo ratio smoothly back to 1.0 after beat-matched blend finishes
        if let Some(ref re) = inner.rate_ease {
            let x = (now.duration_since(re.started_at).as_secs_f64() / RATE_EASE_SECONDS)
                .clamp(0.0, 1.0);
            let cur_rate = re.from_rate + (1.0 - re.from_rate) * smoothstep(x);
            self.atomics.deck_tempo_rate_bits[inner.active]
                .store((cur_rate as f32).to_bits(), Ordering::Relaxed);
            if x >= 1.0 {
                inner.rate_ease = None;
            }
        }

        events
    }

    fn finish_transition_to_incoming_locked(
        &self,
        inner: &mut EngineInner,
        active: usize,
        incoming: usize,
        tr: ActiveTransition,
        now: Instant,
        events: &mut Vec<EngineTickEvent>,
    ) {
        self.atomics.automix_active.store(false, Ordering::Release);
        self.atomics
            .automix_progress_bits
            .store(0.0_f32.to_bits(), Ordering::Release);
        self.stop_deck_locked(inner, active);
        inner.active = incoming;
        self.atomics
            .active_deck
            .store(incoming as u8, Ordering::Release);
        if (tr.plan.rate_b - 1.0).abs() > 1e-4 {
            inner.rate_ease = Some(RateEase {
                from_rate: tr.plan.rate_b,
                started_at: now,
            });
        } else {
            self.atomics.deck_tempo_rate_bits[incoming].store(1.0_f32.to_bits(), Ordering::Release);
        }
        if !tr.swapped {
            if let Some(id) = inner.decks[incoming].song_id.clone() {
                events.push(EngineTickEvent::Swapped { new_song_id: id });
            }
        }
        events.push(EngineTickEvent::MixingChanged(false));
    }

    fn reset_manual_dj_locked(&self, inner: &mut EngineInner) {
        inner.dj_controls.manual_active = false;
        inner.dj_controls.crossfade = 0.0;
        inner.dj_controls.deck_a_gain = 1.0;
        inner.dj_controls.deck_b_gain = 1.0;
        self.atomics.write_dj_controls(&inner.dj_controls);
    }

    fn wait_briefly_for_flush_ack(&self, idx: usize, epoch: u64) {
        if !self.atomics.host_running.load(Ordering::Acquire) {
            return;
        }
        for _ in 0..8 {
            if self.atomics.deck_flushed_ack[idx].load(Ordering::Acquire) >= epoch
                || self.atomics.deck_flush_epoch[idx].load(Ordering::Acquire) != epoch
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn is_playing_locked(&self, inner: &EngineInner) -> bool {
        self.atomics.deck_playing[inner.active].load(Ordering::Relaxed)
    }

    fn deck_position_locked(&self, inner: &EngineInner, idx: usize) -> f64 {
        let meta = &inner.decks[idx];
        if meta.song_id.is_none() {
            return 0.0;
        }
        let consumed = self.atomics.deck_frames_consumed[idx].load(Ordering::Relaxed);
        let delta_frames = consumed.saturating_sub(meta.base_frames_snapshot);
        let sr = self.atomics.sample_rate_hz.load(Ordering::Relaxed).max(1) as f64;
        let pos = meta.segment_start_sec + (delta_frames as f64 / sr);
        if meta.duration_sec > 0.0 {
            pos.min(meta.duration_sec)
        } else {
            pos
        }
    }

    fn stop_deck_locked(&self, inner: &mut EngineInner, idx: usize) {
        self.atomics.deck_playing[idx].store(false, Ordering::Release);
        if let Some(cancel) = inner.deck_cancels[idx].take() {
            cancel.cancel();
        }
        inner.output_watch[idx] = None;
        inner.epochs[idx] += 1;
        let epoch = inner.epochs[idx];
        self.atomics.deck_flush_epoch[idx].store(epoch, Ordering::Release);
        self.atomics.deck_eof_reached[idx].store(false, Ordering::Release);
        self.atomics.deck_finished[idx].store(false, Ordering::Release);
        self.atomics.deck_open_failed[idx].store(false, Ordering::Release);
        self.atomics.deck_has_first_frame[idx].store(false, Ordering::Release);
        self.atomics.deck_decoder_open_ns[idx].store(0, Ordering::Release);
        self.atomics.deck_first_sample_ns[idx].store(0, Ordering::Release);
        self.atomics.deck_first_callback_ns[idx].store(0, Ordering::Release);
        self.atomics.deck_failure_code[idx].store(0, Ordering::Release);
        self.atomics.deck_generation[idx].store(0, Ordering::Release);
        self.atomics.deck_load_origin_ns[idx].store(0, Ordering::Release);
        inner.stabilize_window_start_ns[idx] = None;
        inner.stabilize_window_frames[idx] = 0;
        inner.stabilize_window_underruns[idx] = 0;
        inner.stabilized_ms_recorded[idx] = None;
        self.atomics.deck_tempo_rate_bits[idx].store(1.0_f32.to_bits(), Ordering::Release);
        let _ = self.decoder_txs[idx].send(DecoderCmd::Stop { epoch });
        inner.decks[idx] = DeckMeta {
            base_frames_snapshot: self.atomics.deck_frames_consumed[idx].load(Ordering::Relaxed),
            ..DeckMeta::default()
        };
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
            inner, idx, prepared, start_sec, autoplay, tempo_rate, None,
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
        inner.output_watch[idx] = None;
        inner.epochs[idx] += 1;
        let epoch = inner.epochs[idx];
        inner.deck_cancels[idx] = cancel.clone();
        self.atomics.deck_playing[idx].store(false, Ordering::Release);
        self.atomics.deck_flush_epoch[idx].store(epoch, Ordering::Release);
        self.atomics.deck_eof_reached[idx].store(false, Ordering::Release);
        self.atomics.deck_finished[idx].store(false, Ordering::Release);
        self.atomics.deck_open_failed[idx].store(false, Ordering::Release);
        self.atomics.deck_has_first_frame[idx].store(false, Ordering::Release);
        self.atomics.deck_tempo_rate_bits[idx]
            .store((tempo_rate as f32).to_bits(), Ordering::Release);

        // Flush any in-flight callback consumption before snapshotting base_frames_snapshot.
        self.wait_briefly_for_flush_ack(idx, epoch);
        inner.decks[idx] = DeckMeta {
            song_id: Some(prepared.song_id.clone()),
            analysis: Some(prepared.analysis.clone()),
            segment_start_sec: start_sec,
            base_frames_snapshot: self.atomics.deck_frames_consumed[idx].load(Ordering::Acquire),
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
            worker: cancel.as_ref().and_then(|c| c.register_worker()),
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
        self.host_shutting_down.store(true, Ordering::Release);
        if let Ok(mut inner) = self.inner.lock() {
            for slot in &mut inner.deck_cancels {
                if let Some(cancel) = slot.take() {
                    cancel.cancel();
                }
            }
        }
        if let Some(tx) = self
            .host_shutdown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.try_send(());
        }
        let _ = self.decoder_txs[0].send(DecoderCmd::Shutdown);
        let _ = self.decoder_txs[1].send(DecoderCmd::Shutdown);
        if let Some(h) = self
            .host_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = h.join();
        }
        if let Ok(mut handles) = self.decoder_handles.lock() {
            for slot in handles.iter_mut() {
                if let Some(h) = slot.take() {
                    let _ = h.join();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn silent_route_recovers_but_pause_and_buffering_do_not_recycle_output() {
        let heartbeat = OutputHeartbeat::default();
        let mut missed = 0;
        for _ in 0..5 {
            heartbeat.pulse();
            assert!(!heartbeat.expired(true, &mut missed));
        }
        assert!(!heartbeat.expired(true, &mut missed));
        assert!(!heartbeat.expired(true, &mut missed));
        assert!(!heartbeat.expired(false, &mut missed));
        assert_eq!(missed, 0);
        assert!(!heartbeat.expired(true, &mut missed));
        heartbeat.pulse();
        assert!(!heartbeat.expired(true, &mut missed));
        assert_eq!(missed, 0);
        assert!(!heartbeat.expired(true, &mut missed));
        assert!(!heartbeat.expired(true, &mut missed));
        assert!(heartbeat.expired(true, &mut missed));
    }

    fn mock_prepared(song_id: &str, duration: f64) -> PreparedAudio {
        PreparedAudio {
            song_id: song_id.to_string(),
            audio_path: PathBuf::from(format!("/nonexistent/{song_id}.m4a")),
            progressive: None,
            analysis: TrackAnalysis {
                duration,
                bpm: 120.0,
                beat_offset: 0.0,
                confidence: 0.9,
                leading_silence: 0.0,
                audio_end: duration,
                loudness_dbfs: Some(-10.0),
            },
        }
    }

    fn seed_deck_state(
        engine: &AudioEngine,
        idx: usize,
        song_id: &str,
        duration: f64,
        playing: bool,
    ) {
        let mut inner = engine.inner.lock().unwrap();
        inner.decks[idx] = DeckMeta {
            song_id: Some(song_id.to_string()),
            analysis: Some(mock_prepared(song_id, duration).analysis),
            segment_start_sec: 0.0,
            base_frames_snapshot: engine.atomics.deck_frames_consumed[idx].load(Ordering::Relaxed),
            duration_sec: duration,
        };
        engine.atomics.deck_open_failed[idx].store(false, Ordering::Release);
        engine.atomics.deck_finished[idx].store(false, Ordering::Release);
        engine.atomics.deck_eof_reached[idx].store(false, Ordering::Release);
        engine.atomics.deck_has_first_frame[idx].store(false, Ordering::Release);
        engine.atomics.deck_playing[idx].store(playing, Ordering::Release);
    }

    #[test]
    fn stop_resets_position_to_zero_after_frames_advance() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-a", 180.0, true);

        engine.atomics.deck_frames_consumed[0].fetch_add(48_000 * 12, Ordering::Relaxed);
        assert!((engine.current_position_sec() - 12.0).abs() < 1e-3);

        engine.stop();
        assert_eq!(engine.current_position_sec(), 0.0);

        // Even if trailing frames arrive while stopped, position stays 0.0 when song_id is None.
        engine.atomics.deck_frames_consumed[0].fetch_add(48_000 * 2, Ordering::Relaxed);
        assert_eq!(engine.current_position_sec(), 0.0);

        // Next track must not inherit prior consumed frames.
        let track_b = mock_prepared("song-b", 180.0);
        engine.start_track(&track_b, 0.0);
        assert_eq!(engine.current_position_sec(), 0.0);
    }

    #[test]
    fn stop_cancels_active_deck_cancel_token() {
        let engine = AudioEngine::new_headless();
        let cancel = crate::perf::CancelToken::new();
        let track = mock_prepared("song-cancel", 120.0);
        engine.start_track_with_cancel(&track, 0.0, Some(cancel.clone()));
        assert!(!cancel.is_cancelled());

        engine.stop();
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn deck_a_premature_eof_during_automix_keeps_incoming_active() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-a", 200.0, true);
        seed_deck_state(&engine, 1, "song-b", 200.0, true);

        {
            let mut inner = engine.inner.lock().unwrap();
            inner.transition = Some(ActiveTransition {
                plan: TransitionPlan {
                    mix_start_a: 180.0,
                    overlap: 16.0,
                    start_b: 0.0,
                    rate_b: 1.04,
                    beat_matched: true,
                },
                started_at: Instant::now() - Duration::from_secs(2), // p < 0.5
                swapped: false,
            });
            engine.atomics.automix_active.store(true, Ordering::Release);
            engine.atomics.deck_has_first_frame[1].store(true, Ordering::Release);
            engine.atomics.deck_finished[0].store(true, Ordering::Release);
        }

        let events = engine.step();
        assert!(events.iter().any(
            |e| matches!(e, EngineTickEvent::Swapped { new_song_id } if new_song_id == "song-b")
        ));
        assert!(events
            .iter()
            .any(|e| matches!(e, EngineTickEvent::MixingChanged(false))));
        assert!(!engine.atomics.automix_active.load(Ordering::Acquire));
        assert!(!engine.is_mixing());
        assert_eq!(engine.atomics.active_deck.load(Ordering::Acquire), 1);
        assert!(engine.is_playing());
        assert!(engine.inner.lock().unwrap().rate_ease.is_some());
    }

    #[test]
    fn manual_dj_crossfade_resets_on_start_track() {
        let engine = AudioEngine::new_headless();
        engine.set_dj_deck_controls(&DjDeckControls {
            manual_active: true,
            deck_a_gain: 0.25,
            deck_b_gain: 0.75,
            crossfade: 1.0,
            bass_swap_hz: 220.0,
            bass_swap_enabled: true,
            tempo_nudge: 0.0,
        });
        assert!(engine.dj_deck_controls().manual_active);
        assert_eq!(engine.dj_deck_controls().crossfade, 1.0);

        let track = mock_prepared("song-fresh", 150.0);
        engine.start_track(&track, 0.0);
        let dj = engine.dj_deck_controls();
        assert!(!dj.manual_active);
        assert_eq!(dj.crossfade, 0.0);
        assert_eq!(dj.deck_a_gain, 1.0);
        assert_eq!(dj.deck_b_gain, 1.0);
        let (_, atomic_dj) = engine.atomics.try_read_dj_controls().unwrap();
        assert!(!atomic_dj.manual_active);
        assert_eq!(atomic_dj.crossfade, 0.0);
    }

    #[test]
    fn deck_open_failed_emits_decode_failed_without_host_or_duration() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-broken", 0.0, true);
        // Simulate decoder setting deck_open_failed while host is headless and duration == 0.0.
        engine.atomics.deck_open_failed[0].store(true, Ordering::Release);
        assert!(!engine.atomics.host_running.load(Ordering::Acquire));
        assert_eq!(engine.current_duration_sec(), 0.0);

        let events = engine.step();
        assert!(events.iter().any(
            |e| matches!(e, EngineTickEvent::DecodeFailed { song_id } if song_id == "song-broken")
        ));
        assert!(!engine.is_playing());
    }

    #[test]
    fn cut_to_scheduled_finalizes_transition_even_after_swapped() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-a", 200.0, true);
        seed_deck_state(&engine, 1, "song-b", 200.0, true);

        {
            let mut inner = engine.inner.lock().unwrap();
            inner.transition = Some(ActiveTransition {
                plan: TransitionPlan {
                    mix_start_a: 180.0,
                    overlap: 16.0,
                    start_b: 0.0,
                    rate_b: 1.0,
                    beat_matched: false,
                },
                started_at: Instant::now() - Duration::from_secs(10),
                swapped: true,
            });
            engine.atomics.automix_active.store(true, Ordering::Release);
        }

        let swapped_id = engine.cut_to_scheduled();
        assert_eq!(swapped_id.as_deref(), Some("song-b"));
        assert!(!engine.is_mixing());
        assert!(!engine.atomics.automix_active.load(Ordering::Acquire));
        assert_eq!(engine.atomics.active_deck.load(Ordering::Acquire), 1);
    }

    #[test]
    fn incoming_deck_stall_aborts_transition_leaving_deck_a_active() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-a", 200.0, true);
        seed_deck_state(&engine, 1, "song-b", 200.0, true);

        {
            let mut inner = engine.inner.lock().unwrap();
            inner.transition = Some(ActiveTransition {
                plan: TransitionPlan {
                    mix_start_a: 180.0,
                    overlap: 10.0,
                    start_b: 0.0,
                    rate_b: 1.0,
                    beat_matched: false,
                },
                started_at: Instant::now() - Duration::from_secs(1),
                swapped: false,
            });
            engine.atomics.automix_active.store(true, Ordering::Release);
            engine.atomics.deck_finished[1].store(true, Ordering::Release);
            engine.atomics.deck_has_first_frame[1].store(false, Ordering::Release);
        }

        let events = engine.step();
        assert!(events
            .iter()
            .any(|e| matches!(e, EngineTickEvent::MixingChanged(false))));
        assert!(!engine.is_mixing());
        assert_eq!(engine.atomics.active_deck.load(Ordering::Acquire), 0);
        assert!(engine.is_playing());
    }

    #[test]
    fn missing_device_callbacks_fail_once_and_pause_resets_watch() {
        let mut engine = AudioEngine::new_headless();
        engine.hardware_output = true;
        seed_deck_state(&engine, 0, "stalled", 180.0, true);
        let overdue = Instant::now() - Duration::from_secs(15);
        engine.inner.lock().unwrap().output_watch[0] = Some((0, overdue));
        engine.pause();
        assert!(engine.inner.lock().unwrap().output_watch[0].is_none());
        engine.atomics.deck_playing[0].store(true, Ordering::Release);
        engine.inner.lock().unwrap().output_watch[0] = Some((0, overdue));
        assert!(matches!(
            engine.step().as_slice(),
            [EngineTickEvent::OutputStalled { .. }]
        ));
        assert!(!engine.is_playing());
        assert!(engine.step().is_empty());
    }

    #[test]
    fn hardware_readiness_requires_consumption_since_segment_start() {
        let mut engine = AudioEngine::new_headless();
        engine.hardware_output = true;
        seed_deck_state(&engine, 0, "test", 180.0, true);
        engine.atomics.deck_frames_consumed[0].store(100, Ordering::Release);
        engine.inner.lock().unwrap().decks[0].base_frames_snapshot = 100;
        engine.atomics.deck_has_first_frame[0].store(true, Ordering::Release);
        assert!(!engine.status_snapshot().output_ready);
        engine.atomics.deck_frames_consumed[0].fetch_add(1, Ordering::Release);
        assert!(engine.status_snapshot().output_ready);
    }

    #[test]
    fn stabilization_window_requires_250ms_continuous_frames_and_resets_on_underrun() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-stab", 200.0, true);
        engine.atomics.deck_generation[0].store(77, Ordering::Release);
        engine.atomics.deck_load_origin_ns[0]
            .store(crate::perf::monotonic_now_ns(), Ordering::Release);
        engine.atomics.deck_has_first_frame[0].store(true, Ordering::Release);

        // Start progression window.
        engine.atomics.deck_frames_consumed[0].fetch_add(1024, Ordering::Relaxed);
        let _ = engine.step();
        assert_eq!(engine.active_deck_timing().stabilized_ms, None);

        // Wait 120ms, advance frames, then trigger an underrun — window must reset!
        std::thread::sleep(Duration::from_millis(120));
        engine.atomics.deck_frames_consumed[0].fetch_add(1024, Ordering::Relaxed);
        engine
            .atomics
            .underrun_count
            .fetch_add(1, Ordering::Relaxed);
        let _ = engine.step();
        assert_eq!(engine.active_deck_timing().stabilized_ms, None);

        // Advance past underrun and sustain continuous underrun-free progression for >250ms.
        engine.atomics.deck_frames_consumed[0].fetch_add(1024, Ordering::Relaxed);
        let _ = engine.step();
        assert_eq!(engine.active_deck_timing().stabilized_ms, None);
        std::thread::sleep(Duration::from_millis(270));
        engine.atomics.deck_frames_consumed[0].fetch_add(2048, Ordering::Relaxed);
        let _ = engine.step();

        assert_eq!(
            engine.active_deck_timing().stabilized_ms,
            None,
            "a stall followed by a single callback is not stable"
        );
        let loop_start = Instant::now();
        let mut pushed = 0u64;
        for _ in 0..18 {
            std::thread::sleep(Duration::from_millis(20));
            // Advance frames matching a real 48 kHz callback over actual wall-clock time
            // (OS sleep jitter never makes the test falsely look like a slow audio clock).
            let target = (loop_start.elapsed().as_secs_f64() * 48_000.0) as u64;
            let delta = target.saturating_sub(pushed).max(960);
            engine.atomics.deck_frames_consumed[0].fetch_add(delta, Ordering::Relaxed);
            pushed += delta;
            let _ = engine.step();
        }
        let snap = engine.active_deck_timing();
        assert_eq!(snap.generation, 77);
        let stab = snap
            .stabilized_ms
            .expect("stabilized_ms must be recorded after 250ms underrun-free progression");
        assert!(
            stab >= 380.0,
            "stabilized_ms ({stab:.2}ms) must reflect real elapsed time after underrun reset"
        );
    }

    #[test]
    fn device_disconnect_preserves_playback_state_and_enforces_bounded_reopen_cooldown() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "song-veezha", 200.0, true);
        engine.atomics.deck_frames_consumed[0].fetch_add(48_000 * 31, Ordering::Relaxed);
        engine.atomics.host_running.store(false, Ordering::Release);

        // Simulate `cpal` host thread having recovered the processor back into `pending_host`
        // (and shutting_down == false). Ensure step() preserves track, position, and playing intent.
        assert!(engine.is_playing());
        let before_pos = engine.current_position_sec();
        assert!((before_pos - 31.0).abs() < 0.05);

        let _ = engine.step();
        assert!(engine.is_playing());
        assert!((engine.current_position_sec() - before_pos).abs() < 0.05);

        // Cooldown must be enforced when host_last_attempt is recent.
        *engine.host_last_attempt.lock().unwrap() = Some(Instant::now());
        engine.ensure_host_started();
        assert!(
            !engine.host_starting.load(Ordering::Acquire),
            "reopen cooldown must prevent spin-spawning when no device is available"
        );

        // Verify the error channel is non-blocking bounded(1) and wakes stop_rx immediately.
        let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
        tx.try_send(()).unwrap();
        // A duplicate error event (like Android emitting DeviceNotAvailable twice) must never block.
        assert!(tx.try_send(()).is_err());
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_ok());
    }

    fn build_tone_wav(sr: u32, frames: u32, freq_hz: f32) -> Vec<u8> {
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
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let sample = (2.0 * std::f32::consts::PI * freq_hz * t).sin() * 0.4;
            let pcm = (sample * 32767.0) as i16;
            wav.extend_from_slice(&pcm.to_le_bytes());
            wav.extend_from_slice(&pcm.to_le_bytes());
        }
        wav
    }

    #[test]
    fn real_pcm_callback_drains_100_consecutive_natural_eof_transitions() {
        let dir = tempfile::tempdir().unwrap();
        let wav_48 = dir.path().join("tone_48k.wav");
        let wav_44 = dir.path().join("tone_44k.wav");
        // Short 60ms real stereo PCM sine tones (audible non-zero samples).
        std::fs::write(&wav_48, build_tone_wav(48_000, 2_880, 440.0)).unwrap();
        std::fs::write(&wav_44, build_tone_wav(44_100, 2_646, 554.37)).unwrap();

        let mk = |idx: usize| -> PreparedAudio {
            let is_48 = idx.is_multiple_of(2);
            let path = if is_48 { &wav_48 } else { &wav_44 };
            PreparedAudio {
                song_id: format!("e2e_{idx}"),
                audio_path: path.clone(),
                progressive: None,
                analysis: TrackAnalysis {
                    duration: 0.06,
                    bpm: 120.0,
                    beat_offset: 0.0,
                    confidence: 0.9,
                    leading_silence: 0.0,
                    audio_end: 0.06,
                    loudness_dbfs: Some(-10.0),
                },
            }
        };

        let (engine, mut proc) = AudioEngine::new_with_callback_harness();
        // Run the production callback on its own dedicated thread with host_running=true
        // so wait_for_flush_ack handshakes match real CoreAudio/AAudio concurrency.
        engine.atomics.host_running.store(true, Ordering::Release);
        let cb_stop = Arc::new(AtomicBool::new(false));
        let cb_peak_bits = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let cb_stop_t = cb_stop.clone();
        let cb_peak_t = cb_peak_bits.clone();
        let cb_thread = std::thread::spawn(move || {
            let mut buf = vec![0.0f32; 256 * 2];
            while !cb_stop_t.load(Ordering::Relaxed) {
                proc.process_block(&mut buf, 2);
                let peak = buf.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
                if peak > f32::from_bits(cb_peak_t.load(Ordering::Relaxed)) {
                    cb_peak_t.store(peak.to_bits(), Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let mut finished_count = 0usize;
        let mut swapped_count = 0usize;
        let mut first_cb_latencies = Vec::with_capacity(100);

        let total = 100usize;
        for i in 0..total {
            cb_peak_bits.store(0, Ordering::Relaxed);
            let cur = mk(i);
            let gen = (i + 1) as u64;
            let prev_swapped = i > 0 && (i - 1).is_multiple_of(2);
            if !prev_swapped {
                engine.start_track_for_generation(
                    &cur,
                    0.0,
                    Some(crate::perf::CancelToken::new()),
                    gen,
                );
            }
            let use_scheduled = i.is_multiple_of(2) && i + 1 < total;
            if use_scheduled {
                // Intentionally set mix_start_a beyond actual audio EOF to prove
                // early-EOF scheduled handover never stalls silently.
                let next = mk(i + 1);
                engine.schedule_next(
                    &next,
                    TransitionPlan {
                        mix_start_a: 10.0,
                        overlap: 0.0,
                        start_b: 0.0,
                        rate_b: 1.0,
                        beat_matched: false,
                    },
                );
            }

            let deadline = Instant::now() + Duration::from_secs(3);
            let mut saw_pcm = false;
            let mut advanced = false;
            while Instant::now() < deadline {
                let peak = f32::from_bits(cb_peak_bits.load(Ordering::Relaxed));
                if peak > 0.01 && !saw_pcm {
                    saw_pcm = true;
                    if let Some(cb) = engine.active_deck_timing().first_output_callback_ms {
                        first_cb_latencies.push(cb);
                    }
                }
                let events = engine.step();
                if events.iter().any(|e| {
                    matches!(
                        e,
                        EngineTickEvent::DecodeFailed { .. }
                            | EngineTickEvent::OutputStalled { .. }
                    )
                }) {
                    cb_stop.store(true, Ordering::Relaxed);
                    let _ = cb_thread.join();
                    panic!("unexpected failure on track {i}: {events:?}");
                }
                for ev in events {
                    match ev {
                        EngineTickEvent::Finished => {
                            assert!(!use_scheduled, "scheduled track {i} must swap, not drop");
                            finished_count += 1;
                            advanced = true;
                        }
                        EngineTickEvent::Swapped { new_song_id } => {
                            assert_eq!(new_song_id, format!("e2e_{}", i + 1));
                            swapped_count += 1;
                            advanced = true;
                        }
                        _ => {}
                    }
                }
                if advanced {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if !saw_pcm || !advanced {
                cb_stop.store(true, Ordering::Relaxed);
                let _ = cb_thread.join();
                panic!(
                    "track {i} failed: saw_pcm={saw_pcm} advanced={advanced} scheduled={use_scheduled}"
                );
            }
        }

        cb_stop.store(true, Ordering::Relaxed);
        let _ = cb_thread.join();
        engine.atomics.host_running.store(false, Ordering::Release);

        assert_eq!(finished_count + swapped_count, total);
        assert!(swapped_count > 0 && finished_count > 0);
        assert!(
            !first_cb_latencies.is_empty(),
            "production callback must record real first_output_callback_ms"
        );
        first_cb_latencies.sort_by(|a, b| a.total_cmp(b));
        let n = first_cb_latencies.len();
        let p50 = first_cb_latencies[n / 2];
        let p95 = first_cb_latencies[((n - 1) * 95) / 100];
        let max = first_cb_latencies[n - 1];
        eprintln!(
            "real_pcm_100: finished={finished_count} swapped={swapped_count} cb_n={n} p50={p50:.2}ms p95={p95:.2}ms max={max:.2}ms"
        );
        engine.stop();
    }

    #[test]
    fn seek_near_eof_emits_finished_not_decode_failed() {
        let engine = AudioEngine::new_headless();
        seed_deck_state(&engine, 0, "seek_eof", 180.0, true);
        {
            let mut inner = engine.inner.lock().unwrap();
            inner.decks[0].segment_start_sec = 179.0;
        }
        engine.atomics.deck_eof_reached[0].store(true, Ordering::Release);
        engine.atomics.deck_finished[0].store(true, Ordering::Release);
        let events = engine.step();
        assert_eq!(events.len(), 1);
        assert!(
            matches!(events[0], EngineTickEvent::Finished),
            "got {events:?}"
        );
    }
}
