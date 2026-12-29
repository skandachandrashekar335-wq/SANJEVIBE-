use crate::error::{CoreError, Result};
use crate::models::{TrackAnalysis, TransitionPlan};
use realfft::RealFftPlanner;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

const SILENCE_RMS: f32 = 0.00316; // -50 dBFS
const MAX_ANALYSIS_DURATION_SECS: f64 = 15.0 * 60.0;
pub const MAX_ANALYSIS_MONO_SECS: usize = 6 * 60; // Legacy compat constant
pub const MAX_ANALYSIS_ENV_SECS: usize = 3 * 60; // Streaming onset envelope cap (~120 KiB at ~172 Hz)
const MIN_CONFIDENCE: f64 = 0.2;
const MAX_TEMPO_CHANGE: f64 = 0.08;
const CROSSFADE_FALLBACK_SECS: f64 = 12.0;

/// Streaming rolling-window audio analyzer (~120 KiB peak heap vs ~15.8 MB full mono buffer).
/// Computes 50 ms RMS silence edges, loudness, and spectral-flux onset envelope inline while
/// Symphonia decodes packets; stops early if `cancel` fires.
pub fn analyze_file(path: &Path) -> Result<TrackAnalysis> {
    analyze_file_with_cancel(path, None)
}

pub fn analyze_file_with_cancel(
    path: &Path,
    cancel: Option<&crate::perf::CancelToken>,
) -> Result<TrackAnalysis> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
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
        .map_err(|e| CoreError::Decode(e.to_string()))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| CoreError::Decode("no default audio track".into()))?;
    let track_id = track.id;
    let sr = track
        .codec_params
        .sample_rate
        .ok_or_else(|| CoreError::Decode("unknown sample rate".into()))? as f64;
    let total_frames = track.codec_params.n_frames;

    if let Some(n_frames) = total_frames {
        let est_duration = n_frames as f64 / sr;
        if est_duration > MAX_ANALYSIS_DURATION_SECS {
            return Ok(TrackAnalysis {
                duration: est_duration,
                bpm: 120.0,
                beat_offset: 0.0,
                confidence: 0.0,
                leading_silence: 0.0,
                audio_end: est_duration,
                loudness_dbfs: None,
            });
        }
    }

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| CoreError::Decode(e.to_string()))?;

    let factor = ((sr / 11_025.0).floor() as usize).max(1);
    let ds_sr = sr / factor as f64;
    let hop_exp = (ds_sr / 172.0).log2().round().max(4.0) as u32;
    let hop = (1usize << hop_exp).max(16);
    let frame_size = hop * 4;
    let max_env_frames = ((ds_sr / hop as f64).ceil() as usize) * MAX_ANALYSIS_ENV_SECS;

    // Rolling FFT onset detector state (tiny fixed buffers: ~2 KB + ~120 KB onset envelope)
    let mut planner = RealFftPlanner::<f32>::new();
    let r2c = planner.plan_fft_forward(frame_size);
    let mut fft_in = r2c.make_input_vec();
    let mut spectrum = r2c.make_output_vec();
    let mut scratch = r2c.make_scratch_vec();
    let window: Vec<f32> = (0..frame_size)
        .map(|n| {
            let phase = 2.0 * std::f32::consts::PI * n as f32 / frame_size as f32;
            0.5 * (1.0 - phase.cos())
        })
        .collect();
    let mut prev_mag = vec![0.0f32; spectrum.len()];
    let mut rolling = vec![0.0f32; frame_size];
    let mut rolling_filled = 0usize;
    let mut since_hop = 0usize;
    let mut env: Vec<f32> = Vec::with_capacity(max_env_frames.min(11_025));

    // Rolling 50 ms RMS silence-edge & loudness accumulator (zero full-track PCM allocation!)
    let rms_win = ((ds_sr * 0.05) as usize).max(1);
    let mut rms_acc = 0.0f64;
    let mut rms_count = 0usize;
    let mut rms_idx = 0usize;
    let mut first_loud_win: Option<usize> = None;
    let mut last_loud_win: Option<usize> = None;
    let mut loud_sq_sum = 0.0f64;
    let mut loud_samples = 0u64;

    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut acc = 0.0f32;
    let mut count = 0usize;
    let mut total_ds_samples = 0u64;
    let mut total_source_frames = 0usize;
    let max_source_frames = (MAX_ANALYSIS_DURATION_SECS * sr) as usize;

    loop {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            return Err(CoreError::InvalidState("analysis cancelled".into()));
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(CoreError::Decode(e.to_string())),
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let channels = spec.channels.count().max(1);
                let cap = decoded.capacity() as u64;
                let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(cap, spec));
                if buf.capacity() < decoded.frames() * channels {
                    *buf = SampleBuffer::<f32>::new(cap, spec);
                }
                buf.copy_interleaved_ref(decoded);
                let samples = buf.samples();
                let frames = samples.len() / channels;
                total_source_frames += frames;

                for f in 0..frames {
                    let mut sum = 0.0f32;
                    for c in 0..channels {
                        sum += samples[f * channels + c];
                    }
                    acc += sum / channels as f32;
                    count += 1;
                    if count == factor {
                        let s = acc / factor as f32;
                        acc = 0.0;
                        count = 0;
                        total_ds_samples += 1;

                        // 50 ms RMS window update
                        rms_acc += (s as f64) * (s as f64);
                        rms_count += 1;
                        if rms_count == rms_win {
                            let win_rms = (rms_acc / rms_win as f64).sqrt() as f32;
                            if win_rms > SILENCE_RMS {
                                if first_loud_win.is_none() {
                                    first_loud_win = Some(rms_idx);
                                }
                                last_loud_win = Some(rms_idx);
                                loud_sq_sum += rms_acc;
                                loud_samples += rms_win as u64;
                            }
                            rms_acc = 0.0;
                            rms_count = 0;
                            rms_idx += 1;
                        }

                        // Rolling spectral-flux onset update (capped to MAX_ANALYSIS_ENV_SECS)
                        if env.len() < max_env_frames {
                            if rolling_filled < frame_size {
                                rolling[rolling_filled] = s;
                                rolling_filled += 1;
                                if rolling_filled == frame_size {
                                    push_onset_frame(
                                        &rolling,
                                        &window,
                                        &r2c,
                                        &mut fft_in,
                                        &mut spectrum,
                                        &mut scratch,
                                        &mut prev_mag,
                                        &mut env,
                                    );
                                    since_hop = 0;
                                }
                            } else {
                                rolling.copy_within(1.., 0);
                                rolling[frame_size - 1] = s;
                                since_hop += 1;
                                if since_hop == hop {
                                    push_onset_frame(
                                        &rolling,
                                        &window,
                                        &r2c,
                                        &mut fft_in,
                                        &mut spectrum,
                                        &mut scratch,
                                        &mut prev_mag,
                                        &mut env,
                                    );
                                    since_hop = 0;
                                }
                            }
                        }
                    }
                }

                if total_source_frames > max_source_frames {
                    let duration = total_frames
                        .map(|n| n as f64 / sr)
                        .unwrap_or(total_source_frames as f64 / sr);
                    return Ok(TrackAnalysis {
                        duration,
                        bpm: 120.0,
                        beat_offset: 0.0,
                        confidence: 0.0,
                        leading_silence: 0.0,
                        audio_end: duration,
                        loudness_dbfs: None,
                    });
                }
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(CoreError::Decode(e.to_string())),
        }
    }

    drop(sample_buf);
    drop(decoder);
    drop(format);

    let duration = total_ds_samples as f64 / ds_sr.max(1.0);
    let (lead, end) = match (first_loud_win, last_loud_win) {
        (Some(f), Some(l)) => ((f * rms_win) as f64 / ds_sr, ((l + 1) * rms_win) as f64 / ds_sr),
        _ => (0.0, duration),
    };
    let loudness_dbfs = if loud_samples > ds_sr as u64 {
        let rms = (loud_sq_sum / loud_samples as f64).sqrt().max(1e-6);
        Some(20.0 * rms.log10())
    } else {
        None
    };

    if !env.is_empty() {
        let mean = env.iter().sum::<f32>() / env.len() as f32;
        for v in &mut env {
            *v = (*v - mean).max(0.0);
        }
    }

    Ok(analyze_from_envelope(
        &env,
        ds_sr,
        hop,
        frame_size,
        duration,
        lead,
        end,
        loudness_dbfs,
    ))
}

#[allow(clippy::too_many_arguments)]
fn push_onset_frame(
    frame: &[f32],
    window: &[f32],
    r2c: &std::sync::Arc<dyn realfft::RealToComplex<f32>>,
    fft_in: &mut [f32],
    spectrum: &mut [realfft::num_complex::Complex32],
    scratch: &mut [realfft::num_complex::Complex32],
    prev_mag: &mut [f32],
    env: &mut Vec<f32>,
) {
    for (dst, (&src, &w)) in fft_in.iter_mut().zip(frame.iter().zip(window.iter())) {
        *dst = src * w;
    }
    let _ = r2c.process_with_scratch(fft_in, spectrum, scratch);
    let mut flux = 0.0f32;
    for (k, bin) in spectrum.iter().enumerate() {
        let mag = (bin.re * bin.re + bin.im * bin.im).sqrt();
        let log_mag = (1.0 + mag).ln();
        let diff = log_mag - prev_mag[k];
        if diff > 0.0 {
            flux += diff;
        }
        prev_mag[k] = log_mag;
    }
    env.push(flux);
}

/// Core beat, BPM, beat-phase, silent edge, and loudness detector on a mono signal.
pub fn analyze_mono(x: &[f32], sr: f64) -> TrackAnalysis {
    let duration = x.len() as f64 / sr.max(1.0);
    let (lead, end) = silent_edges(x, sr);

    let hop_exp = (sr / 172.0).log2().round().max(4.0) as u32;
    let hop = (1usize << hop_exp).max(16);
    let frame_size = hop * 4;
    let env = onset_envelope(x, frame_size, hop);
    let loudness_dbfs = compute_loudness(x, sr, lead, end);
    analyze_from_envelope(&env, sr, hop, frame_size, duration, lead, end, loudness_dbfs)
}

#[allow(clippy::too_many_arguments)]
fn analyze_from_envelope(
    env: &[f32],
    sr: f64,
    hop: usize,
    frame_size: usize,
    duration: f64,
    lead: f64,
    end: f64,
    loudness_dbfs: Option<f64>,
) -> TrackAnalysis {
    let fr = sr / hop as f64;
    if env.len() <= (fr * 4.0) as usize {
        return TrackAnalysis {
            duration,
            bpm: 120.0,
            beat_offset: 0.0,
            confidence: 0.0,
            leading_silence: lead,
            audio_end: end,
            loudness_dbfs,
        };
    }

    let min_lag = (60.0 * fr / 180.0).floor() as usize;
    let max_lag = (60.0 * fr / 70.0).ceil() as usize;
    let r: Vec<f64> = (0..=max_lag + 1).map(|lag| autocorr(env, lag)).collect();

    let mut best = min_lag;
    let mut best_val = f64::NEG_INFINITY;
    for (lag, &val) in r.iter().enumerate().take(max_lag + 1).skip(min_lag) {
        if val > best_val {
            best_val = val;
            best = lag;
        }
    }

    let half = best / 2;
    if half >= min_lag && r[half] >= 0.7 * r[best] {
        best = half;
    }

    let mut lag = best as f64;
    if best > 0 && best + 1 < r.len() {
        let (a, b, c) = (r[best - 1], r[best], r[best + 1]);
        let denom = a - 2.0 * b + c;
        if denom.abs() > 1e-12 {
            lag += 0.5 * (a - c) / denom;
        }
    }
    let bpm = (60.0 * fr / lag).clamp(40.0, 240.0);

    let mut range: Vec<f64> = r[min_lag..=max_lag].to_vec();
    range.sort_by(|a, b| a.total_cmp(b));
    let median = range[range.len() / 2];
    let confidence = ((r[best] - median) / (r[0] - median).max(1e-9)).clamp(0.0, 1.0);

    let phase_limit = (lag as usize).max(1);
    let mut best_phase = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for phase in 0..phase_limit {
        let mut s = 0.0f64;
        let mut t = phase as f64;
        while (t.round() as usize) < env.len() {
            s += env[t.round() as usize] as f64;
            t += lag;
        }
        if s > best_score {
            best_score = s;
            best_phase = phase;
        }
    }

    let beat_period = 60.0 / bpm;
    let raw_offset = (best_phase * hop + frame_size / 2) as f64 / sr;
    let beat_offset = raw_offset % beat_period;

    TrackAnalysis {
        duration,
        bpm,
        beat_offset,
        confidence,
        leading_silence: lead,
        audio_end: end,
        loudness_dbfs,
    }
}

fn onset_envelope(x: &[f32], frame_size: usize, hop: usize) -> Vec<f32> {
    if x.len() < frame_size {
        return Vec::new();
    }
    let mut planner = RealFftPlanner::<f32>::new();
    let r2c = planner.plan_fft_forward(frame_size);
    let mut input = r2c.make_input_vec();
    let mut spectrum = r2c.make_output_vec();
    let mut scratch = r2c.make_scratch_vec();

    // Hann window
    let window: Vec<f32> = (0..frame_size)
        .map(|n| {
            let phase = 2.0 * std::f32::consts::PI * n as f32 / frame_size as f32;
            0.5 * (1.0 - phase.cos())
        })
        .collect();

    let half = spectrum.len();
    let mut prev = vec![0.0f32; half];
    let mut env = Vec::with_capacity(x.len() / hop);

    let mut i = 0usize;
    while i + frame_size <= x.len() {
        for (dst, (&src, &w)) in input
            .iter_mut()
            .zip(x[i..i + frame_size].iter().zip(window.iter()))
        {
            *dst = src * w;
        }
        let _ = r2c.process_with_scratch(&mut input, &mut spectrum, &mut scratch);

        let mut flux = 0.0f32;
        for (k, bin) in spectrum.iter().enumerate() {
            let mag = (bin.re * bin.re + bin.im * bin.im).sqrt();
            let log_mag = (1.0 + mag).ln();
            let diff = log_mag - prev[k];
            if diff > 0.0 {
                flux += diff;
            }
            prev[k] = log_mag;
        }
        env.push(flux);
        i += hop;
    }

    if env.is_empty() {
        return env;
    }
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    env.into_iter().map(|v| (v - mean).max(0.0)).collect()
}

fn autocorr(e: &[f32], lag: usize) -> f64 {
    if lag >= e.len() {
        return 0.0;
    }
    let n = e.len() - lag;
    let dot: f64 = e[..n]
        .iter()
        .zip(e[lag..].iter())
        .map(|(&a, &b)| (a as f64) * (b as f64))
        .sum();
    dot / n as f64
}

fn compute_loudness(x: &[f32], sr: f64, from: f64, to: f64) -> Option<f64> {
    let a = ((from * sr) as usize).min(x.len());
    let b = ((to * sr) as usize).min(x.len());
    if b.saturating_sub(a) <= sr as usize {
        return None;
    }
    let slice = &x[a..b];
    let mean_sq = slice.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / slice.len() as f64;
    let rms = mean_sq.sqrt().max(1e-6);
    Some(20.0 * rms.log10())
}

fn silent_edges(x: &[f32], sr: f64) -> (f64, f64) {
    let w = ((sr * 0.05) as usize).max(1);
    let windows = x.len() / w;
    if windows == 0 {
        return (0.0, x.len() as f64 / sr.max(1.0));
    }
    let is_loud = |j: usize| -> bool {
        let slice = &x[j * w..(j + 1) * w];
        let sum_sq: f32 = slice.iter().map(|&s| s * s).sum();
        (sum_sq / w as f32).sqrt() > SILENCE_RMS
    };

    let first = (0..windows).find(|&j| is_loud(j));
    let last = (0..windows).rfind(|&j| is_loud(j));
    match (first, last) {
        (Some(f), Some(l)) => ((f * w) as f64 / sr, ((l + 1) * w) as f64 / sr),
        _ => (0.0, x.len() as f64 / sr),
    }
}

/// Pure AutoMix transition planner: aligns outgoing beat to incoming post-silence beat,
/// matches tempo within ±8% (with half/double folding), and falls back to 12s crossfade.
pub fn plan_transition(a: &TrackAnalysis, b: &TrackAnalysis, position: f64) -> TransitionPlan {
    let a_beats = a.confidence >= MIN_CONFIDENCE && a.bpm > 0.0;
    let b_beats = b.confidence >= MIN_CONFIDENCE && b.bpm > 0.0;
    let ratio = if a_beats && b_beats {
        folded_ratio(a.bpm, b.bpm)
    } else {
        None
    };
    let period_a = if a.bpm > 0.0 { 60.0 / a.bpm } else { 0.5 };

    let mut start_b = b.leading_silence;
    if b_beats {
        let period_b = 60.0 / b.bpm;
        let k = (((b.leading_silence - b.beat_offset) / period_b) - 1e-9)
            .ceil()
            .max(0.0);
        start_b = b.beat_offset + k * period_b;
    }

    let mut overlap = if ratio.is_some() {
        (32.0 * period_a).clamp(6.0, 16.0)
    } else {
        CROSSFADE_FALLBACK_SECS
    };
    if a.duration < 30.0 {
        overlap = overlap.min(a.duration / 3.0);
    }
    overlap = overlap.min((b.duration - start_b).max(0.0) / 3.0);

    let mut start = (a.audio_end - overlap).max(0.0);
    if a.duration <= 1.0 || a.audio_end <= 1.0 {
        return gapless_plan(a);
    }
    if a_beats {
        start = beat_at_or_before(start, a);
    }

    if position > start {
        let next = if a_beats {
            beat_at_or_before(position, a) + period_a
        } else {
            position
        };
        let remaining = a.audio_end - next;
        if remaining < 2.0 {
            return gapless_plan(a);
        }
        start = next;
        overlap = overlap.min(remaining);
    }

    TransitionPlan {
        mix_start_a: start,
        overlap,
        start_b,
        rate_b: ratio.unwrap_or(1.0),
        beat_matched: ratio.is_some(),
    }
}

pub fn plan_transition_with_crossfade(
    a: &TrackAnalysis,
    b: &TrackAnalysis,
    position: f64,
    crossfade_sec: f64,
) -> TransitionPlan {
    let mut plan = plan_transition(a, b, position);
    if plan.overlap > 0.0 && crossfade_sec.is_finite() {
        let target = crossfade_sec.clamp(1.0, 30.0);
        let max_len = ((b.duration - plan.start_b).max(0.0) / 3.0)
            .min(a.audio_end - position.max(0.0))
            .max(1.0);
        let next_overlap = target.min(max_len);
        plan.overlap = next_overlap;
        let mut start = (a.audio_end - next_overlap).max(0.0);
        if a.confidence >= MIN_CONFIDENCE && a.bpm > 0.0 {
            start = beat_at_or_before(start, a);
        }
        if start > position {
            plan.mix_start_a = start;
        }
    }
    plan
}

pub fn gapless_plan(a: &TrackAnalysis) -> TransitionPlan {
    let mix_start_a = if a.duration > 1.0 {
        a.duration
    } else {
        f64::INFINITY
    };
    TransitionPlan {
        mix_start_a,
        overlap: 0.0,
        start_b: 0.0,
        rate_b: 1.0,
        beat_matched: false,
    }
}

/// Returns playback rate for B that matches A's tempo (allowing 0.5x/2x folding) if within ±8%.
pub fn folded_ratio(bpm_a: f64, bpm_b: f64) -> Option<f64> {
    if bpm_a <= 0.0 || bpm_b <= 0.0 {
        return None;
    }
    let best = [bpm_b, bpm_b * 2.0, bpm_b / 2.0]
        .into_iter()
        .map(|cand| bpm_a / cand)
        .min_by(|r1, r2| (r1 - 1.0).abs().total_cmp(&(r2 - 1.0).abs()))?;
    if (best - 1.0).abs() <= MAX_TEMPO_CHANGE {
        Some(best)
    } else {
        None
    }
}

fn beat_at_or_before(t: f64, a: &TrackAnalysis) -> f64 {
    let period = 60.0 / a.bpm.max(1.0);
    (a.beat_offset + ((t - a.beat_offset) / period).floor() * period).max(0.0)
}

/// Computes a smooth `0.0..=1.0` transient beat pulse for visualizers / Vinyl Disc Mode.
pub fn compute_beat_pulse(position_sec: f64, analysis: Option<&TrackAnalysis>) -> f32 {
    let (bpm, offset) = match analysis {
        Some(a) if a.bpm > 0.0 && a.confidence >= MIN_CONFIDENCE => (a.bpm, a.beat_offset),
        Some(a) if a.bpm > 0.0 => (a.bpm, 0.0),
        _ => (120.0, 0.0),
    };
    let period = 60.0 / bpm;
    let rel = (position_sec - offset).rem_euclid(period);
    (-rel * 7.5).exp() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click_track(bpm: f64, seconds: f64, offset: f64, lead: f64, tail: f64, sr: f64) -> Vec<f32> {
        let total = ((lead + seconds + tail) * sr) as usize;
        let mut out = vec![0.0f32; total];
        let period = 60.0 / bpm;
        let mut t = lead + offset;
        let click_samples = (0.01 * sr) as usize;
        while t < lead + seconds {
            let start = (t * sr) as usize;
            for i in 0..click_samples {
                if start + i < total {
                    out[start + i] =
                        0.8 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sr as f32).sin();
                }
            }
            t += period;
        }
        out
    }

    #[test]
    fn detects_tempo_for_90_120_174_bpm() {
        let sr = 44_100.0;
        for bpm in [90.0, 120.0, 174.0] {
            let sig = click_track(bpm, 30.0, 0.0, 0.0, 0.0, sr);
            let a = analyze_mono(&sig, sr);
            assert!(
                (a.bpm - bpm).abs() <= 1.2,
                "expected ~{bpm} BPM, got {}",
                a.bpm
            );
            assert!(a.confidence >= 0.45, "low confidence {}", a.confidence);
        }
    }

    #[test]
    fn detects_beat_phase_and_silence_edges() {
        let sr = 44_100.0;
        let clicks = click_track(120.0, 30.0, 0.25, 0.0, 0.0, sr);
        let a = analyze_mono(&clicks, sr);
        let phase = a.beat_offset % 0.5;
        assert!((phase - 0.25).abs() <= 0.04, "got phase {phase}");

        let tone: Vec<f32> = (0..(10.0 * sr) as usize)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sig = vec![0.0f32; (2.0 * sr) as usize];
        sig.extend_from_slice(&tone);
        sig.extend(vec![0.0f32; (3.0 * sr) as usize]);
        let s = analyze_mono(&sig, sr);
        assert!((s.leading_silence - 2.0).abs() <= 0.06);
        assert!((s.audio_end - 12.0).abs() <= 0.1);
    }

    #[test]
    fn plans_beat_matched_and_crossfade_transitions() {
        let a = TrackAnalysis {
            duration: 200.0,
            bpm: 120.0,
            beat_offset: 0.1,
            confidence: 0.9,
            leading_silence: 0.5,
            audio_end: 199.0,
            loudness_dbfs: Some(-9.0),
        };
        let b = TrackAnalysis {
            duration: 200.0,
            bpm: 124.0,
            beat_offset: 0.2,
            confidence: 0.9,
            leading_silence: 1.3,
            audio_end: 199.0,
            loudness_dbfs: Some(-9.0),
        };
        let plan = plan_transition(&a, &b, 0.0);
        assert!(plan.beat_matched);
        assert!((plan.rate_b - 120.0 / 124.0).abs() < 1e-4);
        assert!((plan.overlap - 16.0).abs() < 1e-4);

        let incompatible = TrackAnalysis {
            bpm: 95.0,
            ..b
        };
        let mut fallback = plan_transition(&a, &incompatible, 0.0);
        assert!(!fallback.beat_matched);
        assert!((fallback.overlap - 12.0).abs() < 1e-4);
        let custom = plan_transition_with_crossfade(&a, &incompatible, 0.0, 8.0);
        assert!((custom.overlap - 8.0).abs() < 1e-4);
        fallback.overlap = 8.0;
        assert!((fallback.overlap - custom.overlap).abs() < 1e-6);

        // Zero/unknown duration tracks must NEVER trigger an immediate swap at position 0.0
        let unknown = TrackAnalysis {
            duration: 0.0,
            audio_end: 0.0,
            confidence: 0.0,
            ..a
        };
        let safe_plan = plan_transition_with_crossfade(&unknown, &b, 0.0, 8.0);
        assert!(!safe_plan.mix_start_a.is_finite());
        assert_eq!(safe_plan.overlap, 0.0);
    }
}
