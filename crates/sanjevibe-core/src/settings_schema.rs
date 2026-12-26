// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Canonical DSP/mixer parameter clamping, validation, and factory-default helpers.
//!
//! Ensures every slider value crossing IPC or restored from backups stays finite and
//! strictly inside safe real-time audio callback bounds (preventing NaN or gain explosions).

use crate::models::{DjDeckControls, EngineerParams, MixerConfig};

pub const EQ_GAIN_MIN_DB: f64 = -12.0;
pub const EQ_GAIN_MAX_DB: f64 = 12.0;
pub const EQ_Q_MIN: f64 = 0.2;
pub const EQ_Q_MAX: f64 = 8.0;
pub const PREAMP_MIN_DB: f64 = -12.0;
pub const PREAMP_MAX_DB: f64 = 12.0;
pub const STEREO_WIDTH_MIN: f64 = 0.0;
pub const STEREO_WIDTH_MAX: f64 = 2.0;
pub const CROSSFADE_MIN_SEC: f64 = 0.0;
pub const CROSSFADE_MAX_SEC: f64 = 20.0;
pub const BASS_SWAP_MIN_HZ: f64 = 100.0;
pub const BASS_SWAP_MAX_HZ: f64 = 350.0;

fn finite_clamp(v: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

/// Sanitizes every field in `MixerConfig` against NaN, Infinity, and out-of-range values.
pub fn sanitize_mixer_config(cfg: &MixerConfig) -> MixerConfig {
    let mut out = cfg.clone();
    out.preamp_db = finite_clamp(out.preamp_db, PREAMP_MIN_DB, PREAMP_MAX_DB, 0.0);
    out.gain_db = finite_clamp(out.gain_db, PREAMP_MIN_DB, PREAMP_MAX_DB, 0.0);
    out.stereo_width = finite_clamp(out.stereo_width, STEREO_WIDTH_MIN, STEREO_WIDTH_MAX, 1.0);
    out.balance = finite_clamp(out.balance, -1.0, 1.0, 0.0);
    for band in &mut out.bands {
        band.gain_db = finite_clamp(band.gain_db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB, 0.0);
        band.q = finite_clamp(band.q, EQ_Q_MIN, EQ_Q_MAX, 1.0);
        band.freq_hz = finite_clamp(band.freq_hz, 20.0, 20_000.0, 1000.0);
    }
    out
}

/// Sanitizes every mastering parameter in `EngineerParams` for safe SeqLock transfer.
pub fn sanitize_engineer_params(params: &EngineerParams) -> EngineerParams {
    let mut out = params.clone();
    for g in &mut out.eq_bands {
        *g = finite_clamp(*g, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB, 0.0);
    }
    for q in &mut out.eq_q {
        *q = finite_clamp(*q, EQ_Q_MIN, EQ_Q_MAX, 1.0);
    }
    out.preamp_db = finite_clamp(out.preamp_db, PREAMP_MIN_DB, PREAMP_MAX_DB, 0.0);
    out.gain_db = finite_clamp(out.gain_db, PREAMP_MIN_DB, PREAMP_MAX_DB, 0.0);
    out.stereo_width = finite_clamp(out.stereo_width, STEREO_WIDTH_MIN, STEREO_WIDTH_MAX, 1.0);
    out.balance = finite_clamp(out.balance, -1.0, 1.0, 0.0);
    out.bass_shelf_db = finite_clamp(out.bass_shelf_db, -12.0, 12.0, 0.0);
    out.vocal_presence_db = finite_clamp(out.vocal_presence_db, -12.0, 12.0, 0.0);
    out.vocal_hpf_hz = finite_clamp(out.vocal_hpf_hz, 0.0, 300.0, 0.0);
    out.spatial_air_db = finite_clamp(out.spatial_air_db, -12.0, 12.0, 0.0);
    out.tape_drive = finite_clamp(out.tape_drive, 0.0, 1.0, 0.0);
    out.comp_threshold_db = finite_clamp(out.comp_threshold_db, -48.0, 0.0, -18.0);
    out.comp_ratio = finite_clamp(out.comp_ratio, 1.0, 20.0, 1.0);
    out.comp_attack_ms = finite_clamp(out.comp_attack_ms, 0.5, 200.0, 10.0);
    out.comp_release_ms = finite_clamp(out.comp_release_ms, 10.0, 1000.0, 120.0);
    out.limiter_ceiling_db = finite_clamp(out.limiter_ceiling_db, -6.0, 0.0, -0.2);
    out.crossfade_sec = finite_clamp(out.crossfade_sec, CROSSFADE_MIN_SEC, CROSSFADE_MAX_SEC, 8.0);
    out.bass_swap_hz = finite_clamp(out.bass_swap_hz, BASS_SWAP_MIN_HZ, BASS_SWAP_MAX_HZ, 200.0);
    out
}

/// Sanitizes dual-deck DJ tuner controls for lock-free playback callback safety.
pub fn sanitize_dj_controls(dj: &DjDeckControls) -> DjDeckControls {
    DjDeckControls {
        manual_active: dj.manual_active,
        deck_a_gain: finite_clamp(dj.deck_a_gain, 0.0, 2.0, 1.0),
        deck_b_gain: finite_clamp(dj.deck_b_gain, 0.0, 2.0, 1.0),
        crossfade: finite_clamp(dj.crossfade, 0.0, 1.0, 0.0),
        bass_swap_hz: finite_clamp(dj.bass_swap_hz, BASS_SWAP_MIN_HZ, BASS_SWAP_MAX_HZ, 200.0),
        bass_swap_enabled: dj.bass_swap_enabled,
        tempo_nudge: finite_clamp(dj.tempo_nudge, -0.08, 0.08, 0.0),
    }
}

/// Validates an optional Google Brand Account `onBehalfOfUser` page ID (digits only, 10–30 chars).
pub fn normalize_brand_page_id(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if (10..=30).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizers_clamp_out_of_range_and_replace_nan() {
        let mut cfg = MixerConfig {
            preamp_db: f64::NAN,
            gain_db: 99.0,
            stereo_width: -2.0,
            balance: 5.0,
            ..Default::default()
        };
        cfg.bands[0].gain_db = 42.0;
        cfg.bands[0].q = f64::INFINITY;
        let clean = sanitize_mixer_config(&cfg);
        assert_eq!(clean.preamp_db, 0.0);
        assert_eq!(clean.gain_db, 12.0);
        assert_eq!(clean.stereo_width, 0.0);
        assert_eq!(clean.balance, 1.0);
        assert_eq!(clean.bands[0].gain_db, 12.0);
        assert_eq!(clean.bands[0].q, 1.0);

        let eng = sanitize_engineer_params(&EngineerParams {
            comp_ratio: 0.1,
            crossfade_sec: 120.0,
            bass_swap_hz: 12.0,
            limiter_ceiling_db: 3.0,
            ..Default::default()
        });
        assert_eq!(eng.comp_ratio, 1.0);
        assert_eq!(eng.crossfade_sec, 20.0);
        assert_eq!(eng.bass_swap_hz, 100.0);
        assert_eq!(eng.limiter_ceiling_db, 0.0);

        let dj = sanitize_dj_controls(&DjDeckControls {
            deck_a_gain: f64::NAN,
            tempo_nudge: 0.5,
            crossfade: -1.0,
            ..Default::default()
        });
        assert_eq!(dj.deck_a_gain, 1.0);
        assert_eq!(dj.tempo_nudge, 0.08);
        assert_eq!(dj.crossfade, 0.0);
    }

    #[test]
    fn brand_page_id_accepts_only_numeric_ids() {
        assert_eq!(
            normalize_brand_page_id(Some("  112233445566778899001  ")),
            Some("112233445566778899001".into())
        );
        assert_eq!(normalize_brand_page_id(Some("abc123")), None);
        assert_eq!(normalize_brand_page_id(Some("12345")), None);
        assert_eq!(normalize_brand_page_id(None), None);
    }
}
