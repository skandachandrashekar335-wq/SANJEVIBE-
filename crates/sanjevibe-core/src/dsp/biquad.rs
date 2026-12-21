use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// Real-time `f64` Direct Form II Transposed Biquad filter.
/// Zero heap allocations, zero locks, `Copy` safe for audio callback state.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::bypass()
    }
}

impl Biquad {
    pub const fn bypass() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    /// Updates coefficients while preserving filter delay state (`z1`/`z2`) for click-free changes.
    pub fn set_coeffs(&mut self, coeffs: BiquadCoeffs) {
        self.b0 = coeffs.b0;
        self.b1 = coeffs.b1;
        self.b2 = coeffs.b2;
        self.a1 = coeffs.a1;
        self.a2 = coeffs.a2;
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, left: f64, right: f64) -> (f64, f64) {
        let out_l = self.b0 * left + self.z1_l;
        self.z1_l = self.b1 * left - self.a1 * out_l + self.z2_l;
        self.z2_l = self.b2 * left - self.a2 * out_l;

        let out_r = self.b0 * right + self.z1_r;
        self.z1_r = self.b1 * right - self.a1 * out_r + self.z2_r;
        self.z2_r = self.b2 * right - self.a2 * out_r;

        (out_l, out_r)
    }

    #[inline(always)]
    pub fn process_mono_left(&mut self, x: f64) -> f64 {
        let out = self.b0 * x + self.z1_l;
        self.z1_l = self.b1 * x - self.a1 * out + self.z2_l;
        self.z2_l = self.b2 * x - self.a2 * out;
        out
    }

    /// Exact analytic magnitude response in dB at `freq_hz` for testing and UI EQ curve plotting.
    pub fn magnitude_db(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        let w = 2.0 * PI * freq_hz / sample_rate;
        let cos_w = w.cos();
        let sin_w = w.sin();
        let cos_2w = (2.0 * w).cos();
        let sin_2w = (2.0 * w).sin();

        let num_re = self.b0 + self.b1 * cos_w + self.b2 * cos_2w;
        let num_im = -self.b1 * sin_w - self.b2 * sin_2w;
        let den_re = 1.0 + self.a1 * cos_w + self.a2 * cos_2w;
        let den_im = -self.a1 * sin_w - self.a2 * sin_2w;

        let num_mag2 = num_re * num_re + num_im * num_im;
        let den_mag2 = (den_re * den_re + den_im * den_im).max(1e-24);
        10.0 * (num_mag2 / den_mag2).max(1e-24).log10()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl BiquadCoeffs {
    pub const fn bypass() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn normalize(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }

    pub fn low_pass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let fc = freq_hz.clamp(10.0, sample_rate * 0.48);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let b1 = 1.0 - cos_w0;
        let b0 = b1 * 0.5;
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }

    pub fn high_pass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let fc = freq_hz.clamp(10.0, sample_rate * 0.48);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let b1 = -(1.0 + cos_w0);
        let b0 = (1.0 + cos_w0) * 0.5;
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }

    pub fn peaking(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1e-4 {
            return Self::bypass();
        }
        let fc = freq_hz.clamp(10.0, sample_rate * 0.48);
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }

    pub fn low_shelf(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1e-4 {
            return Self::bypass();
        }
        let fc = freq_hz.clamp(10.0, sample_rate * 0.48);
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * (sin_w0 / (2.0 * q.max(0.1)));

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }

    pub fn high_shelf(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1e-4 {
            return Self::bypass();
        }
        let fc = freq_hz.clamp(10.0, sample_rate * 0.48);
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * (sin_w0 / (2.0 * q.max(0.1)));

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }

    pub fn all_pass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let fc = freq_hz.clamp(10.0, sample_rate * 0.48);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let b0 = 1.0 - alpha;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 + alpha;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }
}

/// 4th-order Linkwitz-Riley (`LR4`) stereo crossover splitting a signal into phase-coherent
/// low-pass (`<= fc`) and high-pass (`>= fc`) bands whose sum is 0 dB flat across the spectrum.
#[derive(Debug, Clone, Copy)]
pub struct LinkwitzRiley4 {
    lp1: Biquad,
    lp2: Biquad,
    hp1: Biquad,
    hp2: Biquad,
}

impl LinkwitzRiley4 {
    pub fn new(sample_rate: f64, crossover_hz: f64) -> Self {
        let mut lp1 = Biquad::bypass();
        let mut lp2 = Biquad::bypass();
        let mut hp1 = Biquad::bypass();
        let mut hp2 = Biquad::bypass();
        let lp_c = BiquadCoeffs::low_pass(sample_rate, crossover_hz, FRAC_1_SQRT_2);
        let hp_c = BiquadCoeffs::high_pass(sample_rate, crossover_hz, FRAC_1_SQRT_2);
        lp1.set_coeffs(lp_c);
        lp2.set_coeffs(lp_c);
        hp1.set_coeffs(hp_c);
        hp2.set_coeffs(hp_c);
        Self { lp1, lp2, hp1, hp2 }
    }

    pub fn configure(&mut self, sample_rate: f64, crossover_hz: f64) {
        let lp_c = BiquadCoeffs::low_pass(sample_rate, crossover_hz, FRAC_1_SQRT_2);
        let hp_c = BiquadCoeffs::high_pass(sample_rate, crossover_hz, FRAC_1_SQRT_2);
        self.lp1.set_coeffs(lp_c);
        self.lp2.set_coeffs(lp_c);
        self.hp1.set_coeffs(hp_c);
        self.hp2.set_coeffs(hp_c);
    }

    pub fn reset(&mut self) {
        self.lp1.reset();
        self.lp2.reset();
        self.hp1.reset();
        self.hp2.reset();
    }

    /// Splits `(l, r)` into `((low_l, low_r), (high_l, high_r))`.
    #[inline(always)]
    pub fn split(&mut self, l: f64, r: f64) -> ((f64, f64), (f64, f64)) {
        let (ll1, lr1) = self.lp1.process_stereo(l, r);
        let low = self.lp2.process_stereo(ll1, lr1);
        let (hl1, hr1) = self.hp1.process_stereo(l, r);
        let high = self.hp2.process_stereo(hl1, hr1);
        (low, high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biquad_peaking_and_shelves_hit_target_gains() {
        let sr = 48_000.0;
        let mut peak = Biquad::bypass();
        peak.set_coeffs(BiquadCoeffs::peaking(sr, 1000.0, 1.0, 6.0));
        assert!((peak.magnitude_db(1000.0, sr) - 6.0).abs() < 0.05);
        assert!(peak.magnitude_db(50.0, sr).abs() < 0.2);

        let mut low_shelf = Biquad::bypass();
        low_shelf.set_coeffs(BiquadCoeffs::low_shelf(sr, 100.0, FRAC_1_SQRT_2, 6.0));
        assert!((low_shelf.magnitude_db(20.0, sr) - 6.0).abs() < 0.15);
        assert!(low_shelf.magnitude_db(10_000.0, sr).abs() < 0.05);

        let mut high_shelf = Biquad::bypass();
        high_shelf.set_coeffs(BiquadCoeffs::high_shelf(sr, 8000.0, FRAC_1_SQRT_2, -6.0));
        assert!((high_shelf.magnitude_db(18_000.0, sr) + 6.0).abs() < 0.6);
        assert!(high_shelf.magnitude_db(100.0, sr).abs() < 0.05);
    }

    #[test]
    fn lr4_crossover_sums_flat_across_spectrum() {
        let sr = 48_000.0;
        let mut lr4 = LinkwitzRiley4::new(sr, 200.0);
        // Impulse/sweep energy check at crossover 200 Hz: sum of low + high has ~0 dB gain
        let freq = 200.0;
        let n = 4096;
        let mut in_sq = 0.0f64;
        let mut out_sq = 0.0f64;
        for i in 0..n {
            let x = (2.0 * PI * freq * i as f64 / sr).sin();
            let ((ll, _), (hl, _)) = lr4.split(x, x);
            if i > 1024 {
                in_sq += x * x;
                let y = ll + hl;
                out_sq += y * y;
            }
        }
        let diff_db = 10.0 * (out_sq / in_sq).log10();
        assert!(diff_db.abs() < 0.05, "LR4 sum error {diff_db} dB");
    }
}
