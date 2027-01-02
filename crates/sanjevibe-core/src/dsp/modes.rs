use crate::dsp::biquad::{Biquad, BiquadCoeffs};
use crate::models::{AudioMode, EngineerParams};
use std::f64::consts::FRAC_1_SQRT_2;

/// Zero-allocation real-time `f64` Audio Mode & Sound Engineer mastering chain DSP stage.
/// Implements VocalFocus, BassMode, NightMode, Spatial, and Engineer uniformly on the audio thread.
#[derive(Debug, Clone, Copy)]
pub struct AudioModeProcessor {
    sample_rate: f64,
    mode: AudioMode,
    // VocalFocus: 1 kHz - 4 kHz presence boost
    vocal_presence: Biquad,
    // BassMode: 60 Hz - 120 Hz low shelf + sub punch
    bass_low_shelf: Biquad,
    bass_sub_peak: Biquad,
    // Spatial: subtle side all-pass decorrelation + air shelf
    spatial_side_allpass: Biquad,
    spatial_side_air: Biquad,
    // NightMode: stereo-linked RMS/peak compressor state
    comp_env: f64,
    comp_attack_coeff: f64,
    comp_release_coeff: f64,
    // Engineer mastering chain filters & dynamics
    eng_rumble_hpf: Biquad,
    eng_bass_shelf: Biquad,
    eng_vocal_presence: Biquad,
    eng_air_shelf: Biquad,
    eng_side_allpass: Biquad,
    eng_hpf_enabled: bool,
    eng_bass_enabled: bool,
    eng_vocal_enabled: bool,
    eng_air_enabled: bool,
    eng_tape_drive: f64,
    eng_comp_threshold_db: f64,
    eng_comp_ratio: f64,
    eng_comp_attack_coeff: f64,
    eng_comp_release_coeff: f64,
    eng_comp_env: f64,
    eng_limiter_ceiling_lin: f64,
}

impl AudioModeProcessor {
    pub fn new(sample_rate: f64) -> Self {
        let mut p = Self {
            sample_rate,
            mode: AudioMode::Standard,
            vocal_presence: Biquad::bypass(),
            bass_low_shelf: Biquad::bypass(),
            bass_sub_peak: Biquad::bypass(),
            spatial_side_allpass: Biquad::bypass(),
            spatial_side_air: Biquad::bypass(),
            comp_env: 0.0,
            comp_attack_coeff: 0.0,
            comp_release_coeff: 0.0,
            eng_rumble_hpf: Biquad::bypass(),
            eng_bass_shelf: Biquad::bypass(),
            eng_vocal_presence: Biquad::bypass(),
            eng_air_shelf: Biquad::bypass(),
            eng_side_allpass: Biquad::bypass(),
            eng_hpf_enabled: false,
            eng_bass_enabled: false,
            eng_vocal_enabled: false,
            eng_air_enabled: false,
            eng_tape_drive: 0.0,
            eng_comp_threshold_db: -18.0,
            eng_comp_ratio: 1.0,
            eng_comp_attack_coeff: 0.0,
            eng_comp_release_coeff: 0.0,
            eng_comp_env: 0.0,
            eng_limiter_ceiling_lin: 0.98,
        };
        p.set_sample_rate(sample_rate);
        p
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate.max(8000.0);
        // VocalFocus: wide peaking shelf centered at 2.2 kHz covering 1–4 kHz
        self.vocal_presence
            .set_coeffs(BiquadCoeffs::peaking(self.sample_rate, 2200.0, 0.65, 4.5));

        // BassMode: 60-120 Hz warmth & sub punch
        self.bass_low_shelf.set_coeffs(BiquadCoeffs::low_shelf(
            self.sample_rate,
            110.0,
            FRAC_1_SQRT_2,
            6.0,
        ));
        self.bass_sub_peak
            .set_coeffs(BiquadCoeffs::peaking(self.sample_rate, 70.0, 1.2, 2.5));

        // Spatial: gentle side decorrelation & shimmer
        self.spatial_side_allpass
            .set_coeffs(BiquadCoeffs::all_pass(self.sample_rate, 520.0, 0.7));
        self.spatial_side_air.set_coeffs(BiquadCoeffs::high_shelf(
            self.sample_rate,
            7500.0,
            FRAC_1_SQRT_2,
            1.8,
        ));
        self.eng_side_allpass
            .set_coeffs(BiquadCoeffs::all_pass(self.sample_rate, 520.0, 0.7));

        // NightMode compressor envelope constants (5 ms attack, 120 ms release)
        self.comp_attack_coeff = (-1.0 / (0.005 * self.sample_rate)).exp();
        self.comp_release_coeff = (-1.0 / (0.120 * self.sample_rate)).exp();
        self.eng_comp_attack_coeff = (-1.0 / (0.010 * self.sample_rate)).exp();
        self.eng_comp_release_coeff = (-1.0 / (0.120 * self.sample_rate)).exp();
    }

    /// Updates Engineer mastering chain parameters in place with zero heap allocation.
    pub fn apply_engineer_params(&mut self, p: &EngineerParams) {
        let hpf_hz = sanitize_finite(p.vocal_hpf_hz, 0.0).clamp(0.0, 220.0);
        self.eng_hpf_enabled = hpf_hz >= 20.0;
        if self.eng_hpf_enabled {
            self.eng_rumble_hpf.set_coeffs(BiquadCoeffs::high_pass(
                self.sample_rate,
                hpf_hz,
                FRAC_1_SQRT_2,
            ));
        }

        let bass_db = sanitize_finite(p.bass_shelf_db, 0.0).clamp(-12.0, 12.0);
        self.eng_bass_enabled = bass_db.abs() > 0.05;
        if self.eng_bass_enabled {
            self.eng_bass_shelf.set_coeffs(BiquadCoeffs::low_shelf(
                self.sample_rate,
                95.0,
                FRAC_1_SQRT_2,
                bass_db,
            ));
        }

        let vocal_db = sanitize_finite(p.vocal_presence_db, 0.0).clamp(-12.0, 12.0);
        self.eng_vocal_enabled = vocal_db.abs() > 0.05;
        if self.eng_vocal_enabled {
            self.eng_vocal_presence.set_coeffs(BiquadCoeffs::peaking(
                self.sample_rate,
                2200.0,
                0.7,
                vocal_db,
            ));
        }

        let air_db = sanitize_finite(p.spatial_air_db, 0.0).clamp(-12.0, 12.0);
        self.eng_air_enabled = air_db.abs() > 0.05;
        if self.eng_air_enabled {
            self.eng_air_shelf.set_coeffs(BiquadCoeffs::high_shelf(
                self.sample_rate,
                10_000.0,
                FRAC_1_SQRT_2,
                air_db,
            ));
        }

        self.eng_tape_drive = sanitize_finite(p.tape_drive, 0.0).clamp(0.0, 1.5);
        self.eng_comp_threshold_db = sanitize_finite(p.comp_threshold_db, -18.0).clamp(-48.0, 0.0);
        self.eng_comp_ratio = sanitize_finite(p.comp_ratio, 1.0).clamp(1.0, 12.0);

        let attack_sec = sanitize_finite(p.comp_attack_ms, 10.0).clamp(1.0, 200.0) / 1000.0;
        let release_sec = sanitize_finite(p.comp_release_ms, 120.0).clamp(10.0, 1000.0) / 1000.0;
        self.eng_comp_attack_coeff = (-1.0 / (attack_sec * self.sample_rate)).exp();
        self.eng_comp_release_coeff = (-1.0 / (release_sec * self.sample_rate)).exp();

        let ceil_db = sanitize_finite(p.limiter_ceiling_db, -0.2).clamp(-18.0, -0.05);
        self.eng_limiter_ceiling_lin = 10.0_f64.powf(ceil_db / 20.0).clamp(0.12, 0.99);
    }

    pub fn set_mode(&mut self, mode: AudioMode) {
        if self.mode != mode {
            self.mode = mode;
            self.reset();
        }
    }

    pub fn mode(&self) -> AudioMode {
        self.mode
    }

    pub fn reset(&mut self) {
        self.vocal_presence.reset();
        self.bass_low_shelf.reset();
        self.bass_sub_peak.reset();
        self.spatial_side_allpass.reset();
        self.spatial_side_air.reset();
        self.eng_rumble_hpf.reset();
        self.eng_bass_shelf.reset();
        self.eng_vocal_presence.reset();
        self.eng_air_shelf.reset();
        self.eng_side_allpass.reset();
        self.comp_env = 0.0;
        self.eng_comp_env = 0.0;
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f64, r: f64) -> (f64, f64) {
        match self.mode {
            AudioMode::Standard => (l, r),
            AudioMode::VocalFocus => self.process_vocal_focus(l, r),
            AudioMode::BassMode => self.process_bass_mode(l, r),
            AudioMode::NightMode => self.process_night_mode(l, r),
            AudioMode::Spatial => self.process_spatial(l, r),
            AudioMode::Engineer => self.process_engineer(l, r),
        }
    }

    /// Mid/Side matrix attenuating stereo sides (`-9 dB`) + 1–4 kHz presence boost.
    #[inline(always)]
    fn process_vocal_focus(&mut self, l: f64, r: f64) -> (f64, f64) {
        let mid = 0.5 * (l + r);
        let side = 0.5 * (l - r) * 0.35;
        let (fl, fr) = self.vocal_presence.process_stereo(mid + side, mid - side);
        (fl, fr)
    }

    /// 60–120 Hz low-shelf boost + soft-clip limiter preventing distortion.
    #[inline(always)]
    fn process_bass_mode(&mut self, l: f64, r: f64) -> (f64, f64) {
        let (sl, sr) = self.bass_low_shelf.process_stereo(l, r);
        let (pl, pr) = self.bass_sub_peak.process_stereo(sl, sr);
        (soft_clip_limiter(pl, 0.85), soft_clip_limiter(pr, 0.85))
    }

    /// Smooth dynamic range compressor for low-volume late-night listening.
    #[inline(always)]
    fn process_night_mode(&mut self, l: f64, r: f64) -> (f64, f64) {
        let level = l.abs().max(r.abs());
        let coeff = if level > self.comp_env {
            self.comp_attack_coeff
        } else {
            self.comp_release_coeff
        };
        self.comp_env = coeff * self.comp_env + (1.0 - coeff) * level;

        let env_db = 20.0 * self.comp_env.max(1e-7).log10();
        let threshold_db = -24.0;
        let ratio = 4.0;
        let knee_db = 6.0;
        let half_knee = knee_db * 0.5;

        let over_db = env_db - threshold_db;
        let gain_reduction_db = if over_db <= -half_knee {
            0.0
        } else if over_db < half_knee {
            let x = over_db + half_knee;
            (1.0 / ratio - 1.0) * (x * x) / (2.0 * knee_db)
        } else {
            over_db * (1.0 / ratio - 1.0)
        };

        let makeup_db = 5.5;
        let gain = 10.0_f64.powf((gain_reduction_db + makeup_db) / 20.0);
        (
            soft_clip_limiter(l * gain, 0.94),
            soft_clip_limiter(r * gain, 0.94),
        )
    }

    /// Subtle stereo widening via Mid/Side width + side allpass phase decorrelation + air shelf.
    #[inline(always)]
    fn process_spatial(&mut self, l: f64, r: f64) -> (f64, f64) {
        let mid = 0.5 * (l + r);
        let side = 0.5 * (l - r) * 1.38;
        let decorr_side = self.spatial_side_allpass.process_mono_left(side);
        let (air_side, _) = self.spatial_side_air.process_stereo(decorr_side, 0.0);
        (mid + air_side, mid - air_side)
    }

    /// Full Sound Engineer mastering chain:
    /// rumble HPF -> bass shelf -> vocal presence -> side decorrelation & air shelf
    /// -> soft tape saturation -> stereo-linked dynamics compressor -> soft-clip ceiling limiter.
    #[inline(always)]
    fn process_engineer(&mut self, l: f64, r: f64) -> (f64, f64) {
        let (mut sl, mut sr) = (l, r);

        if self.eng_hpf_enabled {
            (sl, sr) = self.eng_rumble_hpf.process_stereo(sl, sr);
        }
        if self.eng_bass_enabled {
            (sl, sr) = self.eng_bass_shelf.process_stereo(sl, sr);
        }
        if self.eng_vocal_enabled {
            (sl, sr) = self.eng_vocal_presence.process_stereo(sl, sr);
        }
        if self.eng_air_enabled {
            let mid = 0.5 * (sl + sr);
            let side = 0.5 * (sl - sr);
            let decorr_side = self.eng_side_allpass.process_mono_left(side);
            let (wl, wr) = (mid + decorr_side, mid - decorr_side);
            (sl, sr) = self.eng_air_shelf.process_stereo(wl, wr);
        }
        if self.eng_tape_drive > 1e-3 {
            let k = 1.0 + self.eng_tape_drive * 1.5;
            let norm = k.tanh().max(1e-4);
            sl = (sl * k).tanh() / norm;
            sr = (sr * k).tanh() / norm;
        }
        if self.eng_comp_ratio > 1.01 {
            let level = sl.abs().max(sr.abs());
            let coeff = if level > self.eng_comp_env {
                self.eng_comp_attack_coeff
            } else {
                self.eng_comp_release_coeff
            };
            self.eng_comp_env = coeff * self.eng_comp_env + (1.0 - coeff) * level;

            let env_db = 20.0 * self.eng_comp_env.max(1e-7).log10();
            let knee_db = 6.0;
            let half_knee = knee_db * 0.5;
            let over_db = env_db - self.eng_comp_threshold_db;
            let gain_reduction_db = if over_db <= -half_knee {
                0.0
            } else if over_db < half_knee {
                let x = over_db + half_knee;
                (1.0 / self.eng_comp_ratio - 1.0) * (x * x) / (2.0 * knee_db)
            } else {
                over_db * (1.0 / self.eng_comp_ratio - 1.0)
            };
            let gain = 10.0_f64.powf(gain_reduction_db / 20.0);
            sl *= gain;
            sr *= gain;
        }

        (
            soft_clip_limiter(sl, self.eng_limiter_ceiling_lin),
            soft_clip_limiter(sr, self.eng_limiter_ceiling_lin),
        )
    }
}

#[inline(always)]
fn sanitize_finite(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Smooth soft-knee saturating limiter above `threshold` up to ceiling `1.0`.
/// Continuous C1 derivative across threshold; prevents harsh digital clipping.
#[inline(always)]
pub fn soft_clip_limiter(x: f64, threshold: f64) -> f64 {
    let abs_x = x.abs();
    if abs_x <= threshold {
        return x;
    }
    let headroom = (1.0 - threshold).max(1e-4);
    let excess = (abs_x - threshold) / headroom;
    let limited = threshold + headroom * excess.tanh();
    x.signum() * limited
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn vocal_focus_attenuates_stereo_sides_and_boosts_presence() {
        let sr = 48_000.0;
        let mut proc = AudioModeProcessor::new(sr);
        proc.set_mode(AudioMode::VocalFocus);

        // Pure stereo side signal (L = +x, R = -x) at 250 Hz should be heavily attenuated (~0.35x)
        let mut side_out_sq = 0.0;
        let mut side_in_sq = 0.0;
        for i in 0..4096 {
            let s = 0.5 * (2.0 * PI * 250.0 * i as f64 / sr).sin();
            let (ol, or) = proc.process_stereo(s, -s);
            if i > 1024 {
                side_in_sq += s * s;
                side_out_sq += 0.5 * (ol * ol + or * or);
            }
        }
        let side_ratio = (side_out_sq / side_in_sq).sqrt();
        assert!(
            (side_ratio - 0.35).abs() < 0.05,
            "expected ~0.35 side attenuation, got {side_ratio}"
        );

        // Center mono signal (L = R) at 2.2 kHz should receive presence boost (~+4.5 dB)
        proc.reset();
        let mut mid_in_sq = 0.0;
        let mut mid_out_sq = 0.0;
        for i in 0..4096 {
            let m = 0.25 * (2.0 * PI * 2200.0 * i as f64 / sr).sin();
            let (ol, _) = proc.process_stereo(m, m);
            if i > 1024 {
                mid_in_sq += m * m;
                mid_out_sq += ol * ol;
            }
        }
        let gain_db = 10.0 * (mid_out_sq / mid_in_sq).log10();
        assert!(
            gain_db > 3.5 && gain_db < 5.5,
            "expected +4.5dB vocal presence, got {gain_db} dB"
        );
    }

    #[test]
    fn bass_mode_boosts_sub_bass_and_soft_limits_peaks() {
        let sr = 48_000.0;
        let mut proc = AudioModeProcessor::new(sr);
        proc.set_mode(AudioMode::BassMode);

        // Moderate 80 Hz tone boosted cleanly
        let mut in_sq = 0.0;
        let mut out_sq = 0.0;
        for i in 0..4096 {
            let x = 0.1 * (2.0 * PI * 80.0 * i as f64 / sr).sin();
            let (ol, _) = proc.process_stereo(x, x);
            if i > 1024 {
                in_sq += x * x;
                out_sq += ol * ol;
            }
        }
        let gain_db = 10.0 * (out_sq / in_sq).log10();
        assert!(
            gain_db > 5.0,
            "expected strong 80Hz bass boost, got {gain_db} dB"
        );

        // Hot input at 0.9 amplitude must stay strictly bounded < 1.0 by soft-clip limiter
        proc.reset();
        for i in 0..2048 {
            let x = 0.9 * (2.0 * PI * 80.0 * i as f64 / sr).sin();
            let (ol, or) = proc.process_stereo(x, x);
            assert!(
                ol.abs() <= 1.0 && or.abs() <= 1.0,
                "clipped past 1.0: {ol}, {or}"
            );
        }
    }

    #[test]
    fn night_mode_compresses_dynamic_range() {
        let sr = 48_000.0;
        let mut proc = AudioModeProcessor::new(sr);
        proc.set_mode(AudioMode::NightMode);

        // Quiet 1 kHz tone (-30 dBFS => ~0.0316 amp) gets makeup boost (+5.5 dB)
        let mut quiet_out: f64 = 0.0;
        let quiet_amp = 0.0316;
        for i in 0..4096 {
            let x = quiet_amp * (2.0 * PI * 1000.0 * i as f64 / sr).sin();
            let (ol, _) = proc.process_stereo(x, x);
            if i > 3000 {
                quiet_out = quiet_out.max(ol.abs());
            }
        }
        let quiet_ratio = quiet_out / quiet_amp;

        // Loud 1 kHz tone (0.6 amp => -4.4 dBFS) gets compressed strongly relative to quiet
        proc.reset();
        let mut loud_out: f64 = 0.0;
        let loud_amp = 0.6;
        for i in 0..8192 {
            let x = loud_amp * (2.0 * PI * 1000.0 * i as f64 / sr).sin();
            let (ol, _) = proc.process_stereo(x, x);
            if i > 6000 {
                loud_out = loud_out.max(ol.abs());
            }
        }
        let loud_ratio = loud_out / loud_amp;
        assert!(
            quiet_ratio > loud_ratio * 2.0,
            "expected dynamic range compression (quiet_ratio={quiet_ratio}, loud_ratio={loud_ratio})"
        );
    }

    #[test]
    fn spatial_mode_widens_stereo_side_while_preserving_center() {
        let sr = 48_000.0;
        let mut proc = AudioModeProcessor::new(sr);
        proc.set_mode(AudioMode::Spatial);

        let mut side_in = 0.0;
        let mut side_out = 0.0;
        for i in 0..4096 {
            let s = 0.3 * (2.0 * PI * 1000.0 * i as f64 / sr).sin();
            let (ol, or) = proc.process_stereo(s, -s);
            if i > 1024 {
                side_in += s * s;
                let out_s = 0.5 * (ol - or);
                side_out += out_s * out_s;
            }
        }
        let ratio = (side_out / side_in).sqrt();
        assert!(
            ratio > 1.25,
            "expected stereo widening > 1.25x, got {ratio}"
        );
    }
}
