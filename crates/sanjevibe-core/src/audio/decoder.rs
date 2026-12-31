use crate::audio::callback::SharedAtomics;
use crate::cache::progressive::ProgressiveBuffer;
use crate::perf::CancelToken;
use ringbuf::traits::{Observer, Producer};
use ringbuf::HeapProd;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

pub enum DecoderCmd {
    Load {
        path: PathBuf,
        progressive: Option<Arc<ProgressiveBuffer>>,
        cancel: Option<CancelToken>,
        worker: Option<crate::perf::PlaybackWorker>,
        start_sec: f64,
        epoch: u64,
    },
    Seek {
        start_sec: f64,
        epoch: u64,
    },
    Stop {
        epoch: u64,
    },
    Shutdown,
}

/// Spawns a dedicated streaming Symphonia decoder + pre-allocated resampler/WSOLA thread for one deck.
/// Streams bounded packets into the SPSC ring buffer; never loads full uncompressed tracks into RAM.
pub fn spawn_deck_decoder(
    deck_index: usize,
    mut prod: HeapProd<f32>,
    atomics: Arc<SharedAtomics>,
    target_sample_rate: u32,
) -> (Sender<DecoderCmd>, Option<std::thread::JoinHandle<()>>) {
    let (tx, rx) = mpsc::channel::<DecoderCmd>();
    let handle = std::thread::Builder::new()
        .name(format!("sanjevibe-decoder-{deck_index}"))
        .spawn(move || {
            decoder_loop(deck_index, &mut prod, &atomics, target_sample_rate, rx);
        })
        .ok();
    (tx, handle)
}

struct ActiveStream {
    path: PathBuf,
    progressive: Option<Arc<ProgressiveBuffer>>,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    src_rate: f64,
    seekable: bool,
    sample_buf: Option<SampleBuffer<f32>>,
    _worker: Option<crate::perf::PlaybackWorker>,
}

/// Pre-allocated WSOLA / linear resampler state (reused across tracks, zero hot-loop allocs).
struct ResamplerAndTimeStretch {
    out_rate: f64,
    resample_phase: f64,
    resample_last_l: f32,
    resample_last_r: f32,
    resample_has_prev: bool,
    src_frames_l: Vec<f32>,
    src_frames_r: Vec<f32>,
    resampled_l: Vec<f32>,
    resampled_r: Vec<f32>,
    out_interleaved: Vec<f32>,
    // WSOLA circular overlap-add buffer
    wsola_in_l: Vec<f32>,
    wsola_in_r: Vec<f32>,
    wsola_in_len: usize,
    wsola_in_pos: f64,
    wsola_prev_l: Vec<f32>,
    wsola_prev_r: Vec<f32>,
}

const WSOLA_WIN: usize = 1024;
const WSOLA_HALF: usize = 512;
const WSOLA_SEARCH: usize = 192;

impl ResamplerAndTimeStretch {
    fn new(out_rate: f64) -> Self {
        Self {
            out_rate,
            resample_phase: 0.0,
            resample_last_l: 0.0,
            resample_last_r: 0.0,
            resample_has_prev: false,
            src_frames_l: Vec::with_capacity(8192),
            src_frames_r: Vec::with_capacity(8192),
            resampled_l: Vec::with_capacity(16384),
            resampled_r: Vec::with_capacity(16384),
            out_interleaved: Vec::with_capacity(32768),
            wsola_in_l: vec![0.0; 16384],
            wsola_in_r: vec![0.0; 16384],
            wsola_in_len: 0,
            wsola_in_pos: 0.0,
            wsola_prev_l: vec![0.0; WSOLA_HALF],
            wsola_prev_r: vec![0.0; WSOLA_HALF],
        }
    }

    fn set_out_rate(&mut self, out_rate: f64) {
        if out_rate.is_finite() && out_rate >= 8000.0 {
            self.out_rate = out_rate;
        }
    }

    fn reset(&mut self) {
        self.resample_phase = 0.0;
        self.resample_last_l = 0.0;
        self.resample_last_r = 0.0;
        self.resample_has_prev = false;
        self.wsola_in_len = 0;
        self.wsola_in_pos = 0.0;
        self.wsola_prev_l.fill(0.0);
        self.wsola_prev_r.fill(0.0);
    }

    /// Resamples interleaved decoded frames to `out_rate`, optionally stretches at `tempo_rate`,
    /// and writes interleaved stereo `f32` into `self.out_interleaved`.
    fn process(&mut self, interleaved: &[f32], channels: usize, src_rate: f64, tempo_rate: f64) {
        let frames = interleaved.len() / channels.max(1);
        if frames == 0 {
            self.out_interleaved.clear();
            return;
        }

        self.src_frames_l.clear();
        self.src_frames_r.clear();
        let same_rate = (src_rate - self.out_rate).abs() < 1.0;
        if !same_rate && self.resample_has_prev {
            self.src_frames_l.push(self.resample_last_l);
            self.src_frames_r.push(self.resample_last_r);
        }
        for f in 0..frames {
            let l = interleaved[f * channels];
            let r = if channels > 1 {
                interleaved[f * channels + 1]
            } else {
                l
            };
            self.src_frames_l.push(l);
            self.src_frames_r.push(r);
        }

        self.resampled_l.clear();
        self.resampled_r.clear();
        if same_rate {
            self.resample_phase = 0.0;
            self.resample_has_prev = false;
            self.resampled_l.extend_from_slice(&self.src_frames_l);
            self.resampled_r.extend_from_slice(&self.src_frames_r);
        } else {
            let total = self.src_frames_l.len();
            let last_idx = total - 1;
            let step = src_rate / self.out_rate;
            if last_idx == 0 {
                // Single-frame packet before any carry: emit once if phase < 1.0, preserve last.
                if self.resample_phase < 1.0 {
                    self.resampled_l.push(self.src_frames_l[0]);
                    self.resampled_r.push(self.src_frames_r[0]);
                    self.resample_phase += step;
                }
            } else {
                let mut pos = self.resample_phase;
                while pos < last_idx as f64 {
                    let idx = pos as usize;
                    let next = idx + 1;
                    let frac = (pos - idx as f64) as f32;
                    let l = self.src_frames_l[idx]
                        + (self.src_frames_l[next] - self.src_frames_l[idx]) * frac;
                    let r = self.src_frames_r[idx]
                        + (self.src_frames_r[next] - self.src_frames_r[idx]) * frac;
                    self.resampled_l.push(l);
                    self.resampled_r.push(r);
                    pos += step;
                }
                self.resample_phase = pos - last_idx as f64;
            }
            self.resample_last_l = self.src_frames_l[last_idx];
            self.resample_last_r = self.src_frames_r[last_idx];
            self.resample_has_prev = true;
        }

        self.out_interleaved.clear();
        if (tempo_rate - 1.0).abs() < 0.002 {
            // Bit-exact direct pass when tempo rate == 1.0
            self.wsola_in_len = 0;
            self.wsola_in_pos = 0.0;
            for (&l, &r) in self.resampled_l.iter().zip(self.resampled_r.iter()) {
                self.out_interleaved.push(l);
                self.out_interleaved.push(r);
            }
            return;
        }

        // Pre-allocated WSOLA pitch-preserving time stretch
        let incoming_len = self.resampled_l.len();
        if self.wsola_in_len + incoming_len > self.wsola_in_l.len() {
            // Grow scratch only if an unexpectedly huge packet arrives (rare; outside audio callback)
            let new_cap = self.wsola_in_len + incoming_len + 4096;
            self.wsola_in_l.resize(new_cap, 0.0);
            self.wsola_in_r.resize(new_cap, 0.0);
        }
        self.wsola_in_l[self.wsola_in_len..self.wsola_in_len + incoming_len]
            .copy_from_slice(&self.resampled_l);
        self.wsola_in_r[self.wsola_in_len..self.wsola_in_len + incoming_len]
            .copy_from_slice(&self.resampled_r);
        self.wsola_in_len += incoming_len;

        let analysis_hop = WSOLA_HALF as f64 * tempo_rate.clamp(0.75, 1.35);
        while (self.wsola_in_pos as usize) + WSOLA_WIN + WSOLA_SEARCH < self.wsola_in_len {
            let nominal = self.wsola_in_pos as usize;
            let search_start = nominal.saturating_sub(WSOLA_SEARCH / 2);
            let search_end = (nominal + WSOLA_SEARCH / 2).min(self.wsola_in_len - WSOLA_WIN);

            // Find offset maximizing cross-correlation against previous overlap tail
            let mut best_offset = nominal;
            let mut best_corr = f32::NEG_INFINITY;
            for cand in (search_start..=search_end).step_by(4) {
                let mut corr = 0.0f32;
                for k in (0..WSOLA_HALF).step_by(4) {
                    corr += self.wsola_prev_l[k] * self.wsola_in_l[cand + k];
                }
                if corr > best_corr {
                    best_corr = corr;
                    best_offset = cand;
                }
            }

            // Linear crossfade over WSOLA_HALF overlap, save second half as next tail
            for k in 0..WSOLA_HALF {
                let fade = k as f32 / WSOLA_HALF as f32;
                let ol =
                    self.wsola_prev_l[k] * (1.0 - fade) + self.wsola_in_l[best_offset + k] * fade;
                let or =
                    self.wsola_prev_r[k] * (1.0 - fade) + self.wsola_in_r[best_offset + k] * fade;
                self.out_interleaved.push(ol);
                self.out_interleaved.push(or);
            }
            self.wsola_prev_l.copy_from_slice(
                &self.wsola_in_l[best_offset + WSOLA_HALF..best_offset + WSOLA_WIN],
            );
            self.wsola_prev_r.copy_from_slice(
                &self.wsola_in_r[best_offset + WSOLA_HALF..best_offset + WSOLA_WIN],
            );
            self.wsola_in_pos += analysis_hop;
        }

        // Shift consumed prefix
        let consumed = (self.wsola_in_pos as usize).saturating_sub(WSOLA_SEARCH / 2);
        if consumed > 0 && consumed < self.wsola_in_len {
            let rem = self.wsola_in_len - consumed;
            self.wsola_in_l.copy_within(consumed..self.wsola_in_len, 0);
            self.wsola_in_r.copy_within(consumed..self.wsola_in_len, 0);
            self.wsola_in_len = rem;
            self.wsola_in_pos -= consumed as f64;
        }
    }
}

fn decoder_loop(
    deck_idx: usize,
    prod: &mut HeapProd<f32>,
    atomics: &SharedAtomics,
    target_sample_rate: u32,
    rx: Receiver<DecoderCmd>,
) {
    let mut active: Option<ActiveStream> = None;
    let mut active_cancel: Option<CancelToken> = None;
    // A seek may supersede Load during open, or arrive after decoder EOF
    // while the device is still draining buffered audio.
    let mut source = None;
    let mut pending_cmd: Option<DecoderCmd> = None;
    let mut processor = ResamplerAndTimeStretch::new(target_sample_rate as f64);
    let mut current_epoch: u64 = 0;

    loop {
        // Drain pending commands non-blockingly when actively decoding, or block when idle
        let cmd_opt = if let Some(c) = pending_cmd.take() {
            Some(c)
        } else if active.is_some() {
            rx.try_recv().ok()
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };

        if let Some(cmd) = cmd_opt {
            match cmd {
                DecoderCmd::Shutdown => return,
                DecoderCmd::Stop { epoch } => {
                    current_epoch = epoch;
                    active = None;
                    active_cancel = None;
                    source = None;
                    processor.reset();
                    atomics.deck_eof_reached[deck_idx].store(false, Ordering::Release);
                    atomics.deck_open_failed[deck_idx].store(false, Ordering::Release);
                    atomics.deck_has_first_frame[deck_idx].store(false, Ordering::Release);
                    atomics.deck_decoder_open_ns[deck_idx].store(0, Ordering::Release);
                    atomics.deck_first_sample_ns[deck_idx].store(0, Ordering::Release);
                    atomics.deck_first_callback_ns[deck_idx].store(0, Ordering::Release);
                    atomics.deck_failure_code[deck_idx].store(0, Ordering::Release);
                    continue;
                }
                DecoderCmd::Load {
                    path,
                    progressive,
                    cancel,
                    worker,
                    start_sec,
                    epoch,
                } => {
                    current_epoch = epoch;
                    source = Some((path.clone(), progressive.clone(), cancel.clone()));
                    active_cancel = cancel.clone();
                    processor.reset();
                    atomics.deck_eof_reached[deck_idx].store(false, Ordering::Release);
                    atomics.deck_finished[deck_idx].store(false, Ordering::Release);
                    atomics.deck_open_failed[deck_idx].store(false, Ordering::Release);
                    atomics.deck_has_first_frame[deck_idx].store(false, Ordering::Release);
                    atomics.deck_decoder_open_ns[deck_idx].store(0, Ordering::Release);
                    atomics.deck_first_sample_ns[deck_idx].store(0, Ordering::Release);
                    atomics.deck_first_callback_ns[deck_idx].store(0, Ordering::Release);
                    atomics.deck_failure_code[deck_idx].store(0, Ordering::Release);
                    wait_for_flush_ack(atomics, deck_idx, epoch);
                    if cancel.as_ref().is_some_and(|c| c.is_cancelled())
                        || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire) != epoch
                    {
                        active = None;
                        continue;
                    }
                    match open_stream(&path, progressive, start_sec) {
                        Ok(mut stream) => {
                            stream._worker = worker;
                            if cancel.as_ref().is_some_and(|c| c.is_cancelled())
                                || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire)
                                    != epoch
                            {
                                active = None;
                                continue;
                            }
                            atomics.deck_decoder_open_ns[deck_idx]
                                .store(crate::perf::monotonic_now_ns(), Ordering::Release);
                            active = Some(stream);
                        }
                        Err(err) => {
                            if cancel.as_ref().is_some_and(|c| c.is_cancelled())
                                || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire)
                                    != epoch
                            {
                                active = None;
                                continue;
                            }
                            tracing::error!(
                                "Deck {deck_idx} failed to open audio {}: {err}",
                                path.display()
                            );
                            active = None;
                            atomics.deck_failure_code[deck_idx].store(1, Ordering::Release);
                            atomics.deck_open_failed[deck_idx].store(true, Ordering::Release);
                            atomics.deck_eof_reached[deck_idx].store(true, Ordering::Release);
                            atomics.deck_finished[deck_idx].store(true, Ordering::Release);
                        }
                    }
                    continue;
                }
                DecoderCmd::Seek { start_sec, epoch } => {
                    if atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire) != epoch {
                        continue;
                    }
                    if active.is_none() {
                        if let Some((path, progressive, cancel)) = source.clone() {
                            let worker = cancel.as_ref().and_then(CancelToken::register_worker);
                            pending_cmd = Some(DecoderCmd::Load {
                                path,
                                progressive,
                                cancel,
                                worker,
                                start_sec,
                                epoch,
                            });
                        }
                        continue;
                    }
                    current_epoch = epoch;
                    processor.reset();
                    atomics.deck_eof_reached[deck_idx].store(false, Ordering::Release);
                    atomics.deck_finished[deck_idx].store(false, Ordering::Release);
                    atomics.deck_open_failed[deck_idx].store(false, Ordering::Release);
                    atomics.deck_has_first_frame[deck_idx].store(false, Ordering::Release);
                    wait_for_flush_ack(atomics, deck_idx, epoch);
                    if let Some(ref mut stream) = active {
                        let secs = start_sec.max(0.0);
                        // Reopen seekably if this stream started in fast non-seekable progressive mode
                        // so Symphonia's `isomp4` can seek accurately without stalling initial startup.
                        if !stream.seekable {
                            let path = stream.path.clone();
                            let prog = stream.progressive.clone();
                            match open_stream_with_seekable(&path, prog, secs, true) {
                                Ok(mut reopened) => {
                                    reopened._worker = stream._worker.take();
                                    *stream = reopened;
                                    continue;
                                }
                                Err(err) => {
                                    tracing::warn!(
                                        "Deck {deck_idx} seekable reopen to {secs:.2}s failed: {err}"
                                    );
                                }
                            }
                        }
                        let whole = secs.trunc() as u64;
                        let frac = secs.fract();
                        if let Err(err) = stream.format.seek(
                            SeekMode::Accurate,
                            SeekTo::Time {
                                time: Time::new(whole, frac),
                                track_id: Some(stream.track_id),
                            },
                        ) {
                            tracing::warn!("Deck {deck_idx} seek to {secs:.2}s failed: {err}");
                        }
                        stream.decoder.reset();
                    }
                    continue;
                }
            }
        }

        if active_cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            active = None;
            active_cancel = None;
            continue;
        }

        // Wait if ring buffer already holds >75% of capacity so RAM & latency stay bounded.
        // Sleep longer when paused to avoid 250 Hz idle battery drain while waking immediately on commands.
        if prod.vacant_len() < 4096 {
            let wait_dur = if !atomics.deck_playing[deck_idx].load(Ordering::Relaxed) {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(4)
            };
            match rx.recv_timeout(wait_dur) {
                Ok(cmd) => pending_cmd = Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }

        let Some(ref mut stream) = active else {
            continue;
        };

        match stream.format.next_packet() {
            Ok(packet) => {
                if packet.track_id() != stream.track_id {
                    continue;
                }
                match stream.decoder.decode(&packet) {
                    Ok(decoded) => {
                        let spec = *decoded.spec();
                        let channels = spec.channels.count().max(1);
                        let cap = decoded.capacity() as u64;
                        let buf = stream
                            .sample_buf
                            .get_or_insert_with(|| SampleBuffer::<f32>::new(cap, spec));
                        if buf.capacity() < decoded.frames() * channels {
                            *buf = SampleBuffer::<f32>::new(cap, spec);
                        }
                        buf.copy_interleaved_ref(decoded);
                        let rate = f32::from_bits(
                            atomics.deck_tempo_rate_bits[deck_idx].load(Ordering::Relaxed),
                        ) as f64;
                        let live_out_rate = atomics.sample_rate_hz.load(Ordering::Relaxed) as f64;
                        processor.set_out_rate(live_out_rate);
                        processor.process(buf.samples(), channels, stream.src_rate, rate);

                        // Push into SPSC ring buffer in chunks, aborting promptly if epoch bumped
                        let mut offset = 0usize;
                        let slice = &processor.out_interleaved;
                        while offset < slice.len() {
                            if atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire)
                                != current_epoch
                                || active_cancel.as_ref().is_some_and(|c| c.is_cancelled())
                            {
                                break;
                            }
                            let pushed = prod.push_slice(&slice[offset..]);
                            if pushed > 0 {
                                if atomics.deck_first_sample_ns[deck_idx].load(Ordering::Relaxed)
                                    == 0
                                {
                                    let _ = atomics.deck_first_sample_ns[deck_idx]
                                        .compare_exchange(
                                            0,
                                            crate::perf::monotonic_now_ns(),
                                            Ordering::Release,
                                            Ordering::Relaxed,
                                        );
                                }
                                atomics.deck_has_first_frame[deck_idx]
                                    .store(true, Ordering::Release);
                            }
                            offset += pushed;
                            if offset < slice.len() {
                                std::thread::sleep(Duration::from_millis(3));
                            }
                        }
                    }
                    Err(SymphoniaError::DecodeError(e)) => {
                        tracing::debug!("Deck {deck_idx} transient decode error: {e}");
                        continue;
                    }
                    Err(e) => {
                        if active_cancel.as_ref().is_some_and(|c| c.is_cancelled())
                            || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire)
                                != current_epoch
                        {
                            active = None;
                            active_cancel = None;
                            continue;
                        }
                        tracing::warn!("Deck {deck_idx} fatal decode error: {e}");
                        atomics.deck_failure_code[deck_idx].store(2, Ordering::Release);
                        atomics.deck_open_failed[deck_idx].store(true, Ordering::Release);
                        atomics.deck_eof_reached[deck_idx].store(true, Ordering::Release);
                        atomics.deck_finished[deck_idx].store(true, Ordering::Release);
                        active = None;
                    }
                }
            }
            Err(SymphoniaError::ResetRequired) => {
                stream.decoder.reset();
            }
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                if active_cancel.as_ref().is_some_and(|c| c.is_cancelled())
                    || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire) != current_epoch
                {
                    active = None;
                    active_cancel = None;
                    continue;
                }
                atomics.deck_eof_reached[deck_idx].store(true, Ordering::Release);
                active = None;
            }
            Err(e) => {
                if active_cancel.as_ref().is_some_and(|c| c.is_cancelled())
                    || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire) != current_epoch
                {
                    active = None;
                    active_cancel = None;
                    continue;
                }
                tracing::warn!("Deck {deck_idx} stream packet error: {e}");
                atomics.deck_failure_code[deck_idx].store(3, Ordering::Release);
                atomics.deck_open_failed[deck_idx].store(true, Ordering::Release);
                atomics.deck_eof_reached[deck_idx].store(true, Ordering::Release);
                atomics.deck_finished[deck_idx].store(true, Ordering::Release);
                active = None;
            }
        }
    }
}

fn wait_for_flush_ack(atomics: &SharedAtomics, deck_idx: usize, epoch: u64) {
    // Skip waiting immediately when no live audio host callback is running (0ms headless/pre-open).
    if !atomics.host_running.load(Ordering::Acquire) {
        return;
    }
    // Otherwise wait up to 24ms for the audio callback to drain stale ring samples.
    for _ in 0..24 {
        if atomics.deck_flushed_ack[deck_idx].load(Ordering::Acquire) >= epoch
            || atomics.deck_flush_epoch[deck_idx].load(Ordering::Acquire) != epoch
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn open_stream(
    path: &PathBuf,
    progressive: Option<Arc<ProgressiveBuffer>>,
    start_sec: f64,
) -> std::result::Result<ActiveStream, String> {
    open_stream_with_seekable(path, progressive, start_sec, start_sec > 0.01)
}

fn open_stream_with_seekable(
    path: &PathBuf,
    progressive: Option<Arc<ProgressiveBuffer>>,
    start_sec: f64,
    force_seekable: bool,
) -> std::result::Result<ActiveStream, String> {
    let seekable;
    let mss = if let Some(ref pb) = progressive {
        let reader = if force_seekable || pb.is_complete() {
            seekable = true;
            pb.open_seekable_reader().map_err(|e| e.to_string())?
        } else {
            seekable = false;
            pb.open_reader().map_err(|e| e.to_string())?
        };
        MediaSourceStream::new(Box::new(reader), Default::default())
    } else {
        seekable = true;
        let file = File::open(path).map_err(|e| e.to_string())?;
        MediaSourceStream::new(Box::new(file), Default::default())
    };
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| e.to_string())?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "no audio track".to_string())?;
    let track_id = track.id;
    let src_rate = track.codec_params.sample_rate.unwrap_or(44_100).max(8000) as f64;
    let decoder = crate::audio::sanjevibe_codec_registry()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| e.to_string())?;

    if start_sec > 0.01 {
        let whole = start_sec.trunc() as u64;
        let frac = start_sec.fract();
        if let Err(err) = format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: Time::new(whole, frac),
                track_id: Some(track_id),
            },
        ) {
            tracing::warn!("Deck initial seek to {start_sec:.2}s failed: {err}");
        }
    }

    Ok(ActiveStream {
        path: path.clone(),
        progressive,
        format,
        decoder,
        track_id,
        src_rate,
        seekable,
        sample_buf: None,
        _worker: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ringbuf::traits::Split;

    #[test]
    fn seek_superseding_load_reopens_source_and_produces_pcm() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("seek.wav");
        // Mono PCM16, 44100 Hz, one second of silence.
        let mut wav = b"RIFF".to_vec();
        wav.extend(88236u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(44100u32.to_le_bytes());
        wav.extend(88200u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(88200u32.to_le_bytes());
        wav.resize(88244, 0);
        std::fs::write(&path, wav).unwrap();

        let state = SharedAtomics::new(44100);
        state.deck_flush_epoch[0].store(2, Ordering::Release);
        let (prod, cons) = ringbuf::HeapRb::<f32>::new(65536).split();
        let (tx, _handle) = spawn_deck_decoder(0, prod, state.clone(), 44100);
        tx.send(DecoderCmd::Load {
            path,
            progressive: None,
            cancel: None,
            worker: None,
            start_sec: 0.0,
            epoch: 1,
        })
        .unwrap();
        tx.send(DecoderCmd::Seek {
            start_sec: 0.5,
            epoch: 2,
        })
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while cons.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        tx.send(DecoderCmd::Shutdown).unwrap();
        assert!(!cons.is_empty(), "seek left the decoder idle");
        assert!(!state.deck_open_failed[0].load(Ordering::Acquire));
    }

    #[test]
    fn resampler_preserves_continuous_phase_across_packet_boundaries() {
        // 44.1 kHz -> 48 kHz sine wave split into small 137-frame chunks must match
        // a single contiguous resample (zero packet-boundary phase reset or click).
        let total_frames = 2048usize;
        let mut full = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let v = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin() * 0.6;
            full.push(v);
            full.push(-v);
        }

        let mut single = ResamplerAndTimeStretch::new(48_000.0);
        single.process(&full, 2, 44_100.0, 1.0);
        let single_out = single.out_interleaved.clone();

        let mut chunked = ResamplerAndTimeStretch::new(48_000.0);
        let mut chunked_out = Vec::new();
        for chunk in full.chunks(137 * 2) {
            chunked.process(chunk, 2, 44_100.0, 1.0);
            chunked_out.extend_from_slice(&chunked.out_interleaved);
        }

        let cmp_len = single_out.len().min(chunked_out.len());
        assert!(
            cmp_len > 4000,
            "unexpected short resampled output: {cmp_len}"
        );
        let max_err = single_out[..cmp_len]
            .iter()
            .zip(chunked_out[..cmp_len].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_err < 1e-5,
            "chunked resampling diverged from contiguous resampling: max_err={max_err}"
        );
    }
}
