use crate::dsp::biquad::LinkwitzRiley4;
use std::f64::consts::FRAC_PI_2;

const DEFAULT_BASS_SWAP_CROSSOVER_HZ: f64 = 200.0;
pub const MIN_BASS_SWAP_HZ: f64 = 100.0;
pub const MAX_BASS_SWAP_HZ: f64 = 350.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendGains {
    pub a_low: f64,
    pub a_high: f64,
    pub b_low: f64,
    pub b_high: f64,
}

#[inline]
pub fn smoothstep(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Computes equal-power blend amplitudes + mid-blend bass swap curve for `progress in [0.0, 1.0]`.
/// - Before midpoint (`x < 0.40`): Deck A carries bass; Deck B's bass stays muted while highs enter.
/// - Midpoint (`0.40..0.60`): Smooth bass swap cuts Deck A's low-pass band (leaving Deck A high-passed)
///   while bringing in Deck B's low-pass band so two kick drums never clash.
/// - After midpoint (`x > 0.60`): Deck B owns the bass; Deck A finishes fading out high-passed.
pub fn compute_blend_gains(progress: f64) -> BlendGains {
    let x = progress.clamp(0.0, 1.0);
    let env_a = (x * FRAC_PI_2).cos();
    let env_b = (x * FRAC_PI_2).sin();
    let swap = smoothstep((x - 0.40) / 0.20);

    BlendGains {
        a_low: env_a * (1.0 - swap),
        a_high: env_a,
        b_low: env_b * swap,
        b_high: env_b,
    }
}

/// Real-time dual-deck AutoMix & manual DJ bass-swap crossover processor.
/// Zero allocations, zero locks.
#[derive(Debug, Clone, Copy)]
pub struct AutoMixProcessor {
    sample_rate: f64,
    crossover_hz: f64,
    deck_a_xover: LinkwitzRiley4,
    deck_b_xover: LinkwitzRiley4,
}

impl AutoMixProcessor {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            sample_rate: sr,
            crossover_hz: DEFAULT_BASS_SWAP_CROSSOVER_HZ,
            deck_a_xover: LinkwitzRiley4::new(sr, DEFAULT_BASS_SWAP_CROSSOVER_HZ),
            deck_b_xover: LinkwitzRiley4::new(sr, DEFAULT_BASS_SWAP_CROSSOVER_HZ),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate.max(8000.0);
        self.deck_a_xover
            .configure(self.sample_rate, self.crossover_hz);
        self.deck_b_xover
            .configure(self.sample_rate, self.crossover_hz);
    }

    /// Reconfigures the LR4 bass-swap crossover frequency (`100..=350 Hz`) with zero allocations.
    pub fn set_crossover_hz(&mut self, hz: f64) {
        let target = if hz.is_finite() {
            hz.clamp(MIN_BASS_SWAP_HZ, MAX_BASS_SWAP_HZ)
        } else {
            DEFAULT_BASS_SWAP_CROSSOVER_HZ
        };
        if (target - self.crossover_hz).abs() > 0.5 {
            self.crossover_hz = target;
            self.deck_a_xover.configure(self.sample_rate, target);
            self.deck_b_xover.configure(self.sample_rate, target);
        }
    }

    pub fn crossover_hz(&self) -> f64 {
        self.crossover_hz
    }

    pub fn reset(&mut self) {
        self.deck_a_xover.reset();
        self.deck_b_xover.reset();
    }

    /// Blends outgoing deck A `(al, ar)` and incoming deck B `(bl, br)` at `progress in [0.0, 1.0]`.
    #[inline(always)]
    pub fn mix_decks(&mut self, al: f64, ar: f64, bl: f64, br: f64, progress: f64) -> (f64, f64) {
        let g = compute_blend_gains(progress);
        let ((a_ll, a_lr), (a_hl, a_hr)) = self.deck_a_xover.split(al, ar);
        let ((b_ll, b_lr), (b_hl, b_hr)) = self.deck_b_xover.split(bl, br);

        let out_l = a_ll * g.a_low + a_hl * g.a_high + b_ll * g.b_low + b_hl * g.b_high;
        let out_r = a_lr * g.a_low + a_hr * g.a_high + b_lr * g.b_low + b_hr * g.b_high;
        (out_l, out_r)
    }

    /// Manual DJ dual-deck blend with independent deck gains, crossfader curve, and toggleable LR4 bass swap.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub fn mix_decks_manual(
        &mut self,
        al: f64,
        ar: f64,
        bl: f64,
        br: f64,
        deck_a_gain: f64,
        deck_b_gain: f64,
        crossfade: f64,
        bass_swap_enabled: bool,
    ) -> (f64, f64) {
        let ga = deck_a_gain.clamp(0.0, 1.5);
        let gb = deck_b_gain.clamp(0.0, 1.5);
        if bass_swap_enabled {
            self.mix_decks(al * ga, ar * ga, bl * gb, br * gb, crossfade)
        } else {
            let x = crossfade.clamp(0.0, 1.0);
            let env_a = (x * FRAC_PI_2).cos() * ga;
            let env_b = (x * FRAC_PI_2).sin() * gb;
            (al * env_a + bl * env_b, ar * env_a + br * env_b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn bass_swap_prevents_kick_drum_clash_across_midpoint() {
        let g_start = compute_blend_gains(0.0);
        assert!((g_start.a_low - 1.0).abs() < 1e-6);
        assert!(g_start.b_low.abs() < 1e-6);

        let g_pre = compute_blend_gains(0.25);
        assert!(g_pre.a_low > 0.9);
        assert!(g_pre.b_low < 1e-6);
        assert!(g_pre.b_high > 0.35);

        // At midpoint, total low-end energy stays controlled (sum of squares <= 0.65)
        let g_mid = compute_blend_gains(0.5);
        assert!((g_mid.a_low - g_mid.b_low).abs() < 1e-6);
        let low_power_mid = g_mid.a_low * g_mid.a_low + g_mid.b_low * g_mid.b_low;
        assert!(
            low_power_mid < 0.5,
            "kick power clashed at midpoint: {low_power_mid}"
        );

        let g_post = compute_blend_gains(0.75);
        assert!(g_post.a_low < 1e-6);
        assert!(g_post.b_low > 0.9);
    }

    #[test]
    fn automix_processor_high_passes_deck_a_and_low_passes_deck_b_after_swap() {
        let sr = 48_000.0;
        let mut proc = AutoMixProcessor::new(sr);

        // Feed a 60 Hz kick tone on Deck A, silence on Deck B at progress = 0.8 (after swap)
        let mut a_bass_out_energy = 0.0;
        for i in 0..4096 {
            let kick = (2.0 * PI * 60.0 * i as f64 / sr).sin();
            let (l, _) = proc.mix_decks(kick, kick, 0.0, 0.0, 0.8);
            if i > 2048 {
                a_bass_out_energy += l * l;
            }
        }
        let rms_a_bass = (a_bass_out_energy / 2048.0).sqrt();
        assert!(
            rms_a_bass < 0.03,
            "Deck A 60Hz kick should be high-passed out after swap, got {rms_a_bass}"
        );

        // Now feed 60 Hz kick on Deck B, silence on Deck A at progress = 0.8
        proc.reset();
        let mut b_bass_out_energy = 0.0;
        for i in 0..4096 {
            let kick = (2.0 * PI * 60.0 * i as f64 / sr).sin();
            let (l, _) = proc.mix_decks(0.0, 0.0, kick, kick, 0.8);
            if i > 2048 {
                b_bass_out_energy += l * l;
            }
        }
        let rms_b_bass = (b_bass_out_energy / 2048.0).sqrt();
        assert!(
            rms_b_bass > 0.60,
            "Deck B 60Hz kick should come through cleanly after swap, got {rms_b_bass}"
        );
    }
}
