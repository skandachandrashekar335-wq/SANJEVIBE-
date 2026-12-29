// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Canonical analytic biquad EQ magnitude curve evaluator and SVG path builder.
//!
//! Reuses `crate::dsp::biquad::{Biquad, BiquadCoeffs}` directly so the visual EQ plot
//! matches the real-time `f64` Direct Form II Transposed audio pipeline with zero
//! duplicated filter math in TypeScript.

use crate::dsp::biquad::{Biquad, BiquadCoeffs};
use crate::models::{EqBandConfig, EqBandFilterType, ISO_EQ_FREQUENCIES};
use serde::{Deserialize, Serialize};
use std::f64::consts::FRAC_1_SQRT_2;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqCurvePoint {
    pub freq_hz: f64,
    pub db: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqCurveExtras {
    #[serde(default)]
    pub vocal_hpf_hz: f64,
    #[serde(default)]
    pub bass_shelf_db: f64,
    #[serde(default)]
    pub vocal_presence_db: f64,
    #[serde(default)]
    pub spatial_air_db: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqCurveSvg {
    pub line_path: String,
    pub fill_path: String,
    pub width: f64,
    pub height: f64,
    pub points: Vec<EqCurvePoint>,
}

/// Evaluates the exact summed magnitude response (dB) across 20 Hz .. 20 kHz
/// using the same biquad coefficient formulas executed in the audio callback.
pub fn compute_eq_curve(
    bands: &[EqBandConfig],
    sample_rate: f64,
    num_points: usize,
    preamp_db: f64,
    extras: Option<EqCurveExtras>,
) -> Vec<EqCurvePoint> {
    let sr = if sample_rate.is_finite() && sample_rate >= 8_000.0 {
        sample_rate
    } else {
        48_000.0
    };
    let n = num_points.clamp(2, 512);
    let mut filters: Vec<Biquad> = Vec::with_capacity(bands.len() + 4);

    for band in bands {
        if !band.enabled || band.gain_db.abs() < 1e-4 {
            continue;
        }
        let coeffs = match band.filter_type {
            EqBandFilterType::LowShelf => {
                BiquadCoeffs::low_shelf(sr, band.freq_hz, band.q, band.gain_db)
            }
            EqBandFilterType::HighShelf => {
                BiquadCoeffs::high_shelf(sr, band.freq_hz, band.q, band.gain_db)
            }
            EqBandFilterType::Peaking => {
                BiquadCoeffs::peaking(sr, band.freq_hz, band.q, band.gain_db)
            }
        };
        let mut bq = Biquad::bypass();
        bq.set_coeffs(coeffs);
        filters.push(bq);
    }

    if let Some(ex) = extras {
        let mut push_coeffs = |coeffs: BiquadCoeffs| {
            let mut bq = Biquad::bypass();
            bq.set_coeffs(coeffs);
            filters.push(bq);
        };
        if ex.vocal_hpf_hz >= 20.0 {
            push_coeffs(BiquadCoeffs::high_pass(sr, ex.vocal_hpf_hz, FRAC_1_SQRT_2));
        }
        if ex.bass_shelf_db.abs() > 0.05 {
            push_coeffs(BiquadCoeffs::low_shelf(
                sr,
                95.0,
                FRAC_1_SQRT_2,
                ex.bass_shelf_db,
            ));
        }
        if ex.vocal_presence_db.abs() > 0.05 {
            push_coeffs(BiquadCoeffs::peaking(
                sr,
                2_200.0,
                0.7,
                ex.vocal_presence_db,
            ));
        }
        if ex.spatial_air_db.abs() > 0.05 {
            push_coeffs(BiquadCoeffs::high_shelf(
                sr,
                10_000.0,
                FRAC_1_SQRT_2,
                ex.spatial_air_db,
            ));
        }
    }

    let log_min = 20.0_f64.log10();
    let log_max = 20_000.0_f64.log10();
    let mut points = Vec::with_capacity(n);

    for p in 0..n {
        let frac = (p as f64) / ((n - 1) as f64);
        let freq_hz = 10.0_f64.powf(log_min + (log_max - log_min) * frac);
        let mut total_db = preamp_db;
        for bq in &filters {
            total_db += bq.magnitude_db(freq_hz, sr);
        }
        points.push(EqCurvePoint {
            freq_hz,
            db: total_db.clamp(-18.0, 18.0),
        });
    }
    points
}

/// Builds SVG line & fill paths for a log-scaled 20 Hz .. 20 kHz EQ display.
#[allow(clippy::too_many_arguments)]
pub fn compute_eq_curve_svg(
    bands: &[EqBandConfig],
    sample_rate: f64,
    num_points: usize,
    preamp_db: f64,
    extras: Option<EqCurveExtras>,
    width: f64,
    height: f64,
    range_db: f64,
) -> EqCurveSvg {
    let points = compute_eq_curve(bands, sample_rate, num_points, preamp_db, extras);
    let log_min = 20.0_f64.log10();
    let log_max = 20_000.0_f64.log10();
    let mid_y = height * 0.5;
    let scale_y = height * 0.44 / range_db.max(1.0);

    let mut line_path = String::with_capacity(points.len() * 14);
    for (i, pt) in points.iter().enumerate() {
        let x = ((pt.freq_hz.log10() - log_min) / (log_max - log_min)) * width;
        let y = mid_y - pt.db * scale_y;
        if i == 0 {
            line_path.push_str(&format!("M{x:.1},{y:.1}"));
        } else {
            line_path.push_str(&format!(" L{x:.1},{y:.1}"));
        }
    }
    let fill_path = format!("{line_path} L{width:.1},{mid_y:.1} L0,{mid_y:.1} Z");
    EqCurveSvg {
        line_path,
        fill_path,
        width,
        height,
        points,
    }
}

/// Builds the 10-band ISO `EqBandConfig` slice from raw gain & Q arrays.
pub fn build_eq_bands_from_arrays(gains: &[f64; 10], qs: Option<&[f64; 10]>) -> [EqBandConfig; 10] {
    let mut bands = [EqBandConfig {
        freq_hz: 1000.0,
        q: 1.0,
        gain_db: 0.0,
        filter_type: EqBandFilterType::Peaking,
        enabled: true,
    }; 10];
    for (idx, freq) in ISO_EQ_FREQUENCIES.iter().enumerate() {
        bands[idx] = EqBandConfig {
            freq_hz: *freq,
            q: qs.map_or(1.0, |q| q[idx]),
            gain_db: gains[idx],
            filter_type: if idx == 0 {
                EqBandFilterType::LowShelf
            } else if idx == 9 {
                EqBandFilterType::HighShelf
            } else {
                EqBandFilterType::Peaking
            },
            enabled: true,
        };
    }
    bands
}

/// Formats an audio frequency cleanly (`31`, `1k`, `2.5k`, `16k`).
pub fn format_freq(hz: f64) -> String {
    if hz >= 1000.0 {
        let khz = hz / 1000.0;
        if (hz % 1000.0).abs() < 1e-6 {
            format!("{khz:.0}k")
        } else {
            format!("{khz:.1}k")
        }
    } else {
        format!("{hz:.0}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_eq_curve_equals_preamp_across_spectrum() {
        let bands = build_eq_bands_from_arrays(&[0.0; 10], None);
        let pts = compute_eq_curve(&bands, 48_000.0, 64, -2.5, None);
        assert_eq!(pts.len(), 64);
        assert!(pts.iter().all(|p| (p.db - (-2.5)).abs() < 1e-6));
    }

    #[test]
    fn peaking_boost_and_extras_reflect_in_analytic_response() {
        let mut gains = [0.0; 10];
        gains[5] = 6.0; // 1 kHz
        let bands = build_eq_bands_from_arrays(&gains, None);
        let pts = compute_eq_curve(&bands, 48_000.0, 128, 0.0, None);
        let near_1k = pts
            .iter()
            .min_by(|a, b| {
                (a.freq_hz - 1000.0)
                    .abs()
                    .total_cmp(&(b.freq_hz - 1000.0).abs())
            })
            .unwrap();
        assert!(near_1k.db > 5.0 && near_1k.db < 6.5, "got {}", near_1k.db);

        let hpf_pts = compute_eq_curve(
            &build_eq_bands_from_arrays(&[0.0; 10], None),
            48_000.0,
            64,
            0.0,
            Some(EqCurveExtras {
                vocal_hpf_hz: 120.0,
                ..Default::default()
            }),
        );
        assert!(
            hpf_pts[0].db < -10.0,
            "20 Hz must be attenuated by 120 Hz HPF"
        );
        assert!(hpf_pts.last().unwrap().db.abs() < 0.2);
    }

    #[test]
    fn svg_and_freq_formatting_produce_valid_output() {
        let bands =
            build_eq_bands_from_arrays(&[3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0], None);
        let svg = compute_eq_curve_svg(&bands, 48_000.0, 32, 0.0, None, 680.0, 150.0, 14.0);
        assert!(svg.line_path.starts_with('M'));
        assert!(svg.fill_path.ends_with(" Z"));
        assert_eq!(format_freq(62.0), "62");
        assert_eq!(format_freq(1000.0), "1k");
        assert_eq!(format_freq(2500.0), "2.5k");
    }
}
