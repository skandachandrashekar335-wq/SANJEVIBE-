use crate::dsp::biquad::{Biquad, BiquadCoeffs};
use crate::dsp::modes::soft_clip_limiter;
use crate::models::{EqBandFilterType, MixerConfig};

/// Zero-allocation real-time 10-band Parametric EQ + Preamp + Master Gain + Stereo Width + Balance processor.
#[derive(Debug, Clone, Copy)]
pub struct CustomMixerProcessor {
    sample_rate: f64,
    preamp_lin: f64,
    gain_lin: f64,
    stereo_width: f64,
    balance_l: f64,
    balance_r: f64,
    limiter_ceiling_lin: f64,
    bands: [Biquad; 10],
    band_enabled: [bool; 10],
}

impl CustomMixerProcessor {
    pub fn new(sample_rate: f64) -> Self {
        let mut proc = Self {
            sample_rate,
            preamp_lin: 1.0,
            gain_lin: 1.0,
            stereo_width: 1.0,
            balance_l: 1.0,
            balance_r: 1.0,
            limiter_ceiling_lin: 0.98,
            bands: [Biquad::bypass(); 10],
            band_enabled: [true; 10],
        };
        proc.apply_config(&MixerConfig::default());
        proc
    }

    pub fn set_limiter_ceiling_db(&mut self, ceiling_db: f64) {
        let clamped = if ceiling_db.is_finite() {
            ceiling_db.clamp(-18.0, -0.05)
        } else {
            -0.2
        };
        self.limiter_ceiling_lin = 10.0_f64.powf(clamped / 20.0).clamp(0.12, 0.99);
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64, cfg: &MixerConfig) {
        self.sample_rate = sample_rate.max(8000.0);
        self.apply_config(cfg);
    }

    pub fn reset(&mut self) {
        for b in &mut self.bands {
            b.reset();
        }
    }

    /// Recomputes all biquad coefficients in place with zero heap allocation.
    pub fn apply_config(&mut self, cfg: &MixerConfig) {
        self.preamp_lin = 10.0_f64.powf(cfg.preamp_db.clamp(-24.0, 24.0) / 20.0);
        self.gain_lin = 10.0_f64.powf(cfg.gain_db.clamp(-36.0, 24.0) / 20.0);
        self.stereo_width = cfg.stereo_width.clamp(0.0, 2.5);

        let bal = cfg.balance.clamp(-1.0, 1.0);
        // Smooth balance law: full level at center, attenuates opposite channel cleanly to 0 at hard pan
        self.balance_l = if bal <= 0.0 { 1.0 } else { 1.0 - bal };
        self.balance_r = if bal >= 0.0 { 1.0 } else { 1.0 + bal };

        for i in 0..10 {
            let b = &cfg.bands[i];
            self.band_enabled[i] = b.enabled;
            let coeffs = if !b.enabled {
                BiquadCoeffs::bypass()
            } else {
                match b.filter_type {
                    EqBandFilterType::Peaking => {
                        BiquadCoeffs::peaking(self.sample_rate, b.freq_hz, b.q, b.gain_db)
                    }
                    EqBandFilterType::LowShelf => {
                        BiquadCoeffs::low_shelf(self.sample_rate, b.freq_hz, b.q, b.gain_db)
                    }
                    EqBandFilterType::HighShelf => {
                        BiquadCoeffs::high_shelf(self.sample_rate, b.freq_hz, b.q, b.gain_db)
                    }
                }
            };
            self.bands[i].set_coeffs(coeffs);
        }
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f64, r: f64) -> (f64, f64) {
        let mut sl = l * self.preamp_lin;
        let mut sr = r * self.preamp_lin;

        for i in 0..10 {
            if self.band_enabled[i] {
                let (nl, nr) = self.bands[i].process_stereo(sl, sr);
                sl = nl;
                sr = nr;
            }
        }

        // Stereo width via Mid/Side
        if (self.stereo_width - 1.0).abs() > 1e-4 {
            let mid = 0.5 * (sl + sr);
            let side = 0.5 * (sl - sr) * self.stereo_width;
            sl = mid + side;
            sr = mid - side;
        }

        sl *= self.gain_lin * self.balance_l;
        sr *= self.gain_lin * self.balance_r;

        // Safety soft limiter prevents harsh digital overflow & honors Engineer ceiling
        (
            soft_clip_limiter(sl, self.limiter_ceiling_lin),
            soft_clip_limiter(sr, self.limiter_ceiling_lin),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn custom_mixer_10_band_eq_and_balance_and_width() {
        let sr = 48_000.0;
        let mut cfg = MixerConfig::default();
        cfg.bands[5].gain_db = 6.0; // 1000 Hz +6 dB
        let mut mixer = CustomMixerProcessor::new(sr);
        mixer.apply_config(&cfg);

        let mut in_sq = 0.0;
        let mut out_sq = 0.0;
        for i in 0..4096 {
            let x = 0.1 * (2.0 * PI * 1000.0 * i as f64 / sr).sin();
            let (ol, _) = mixer.process_stereo(x, x);
            if i > 1024 {
                in_sq += x * x;
                out_sq += ol * ol;
            }
        }
        let db = 10.0 * (out_sq / in_sq).log10();
        assert!((db - 6.0).abs() < 0.2, "expected +6 dB at 1 kHz, got {db}");

        // Balance hard-left silences right channel
        cfg.balance = -1.0;
        cfg.bands[5].gain_db = 0.0;
        mixer.apply_config(&cfg);
        mixer.reset();
        let (ol, or) = mixer.process_stereo(0.4, 0.4);
        assert!(ol.abs() > 0.3);
        assert!(or.abs() < 1e-9);

        // Width 0.0 collapses stereo difference to mono
        cfg.balance = 0.0;
        cfg.stereo_width = 0.0;
        mixer.apply_config(&cfg);
        let (ml, mr) = mixer.process_stereo(0.5, -0.3);
        assert!((ml - mr).abs() < 1e-9);
        assert!((ml - 0.1).abs() < 1e-9);
    }
}
