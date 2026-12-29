// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Pure queue navigation, playback progress, and display view-model helpers.
//!
//! Centralizes playback state transitions and display formatting in Rust so desktop
//! and mobile shells stay thin, consistent renderers.

use crate::models::{PlaybackStateEvent, RepeatMode};
use crate::view_models::format_time_mmss;
use serde::{Deserialize, Serialize};

/// Returns the next repeat mode when cycling `Off -> All -> One -> Off`.
pub const fn next_repeat_mode(current: RepeatMode) -> RepeatMode {
    match current {
        RepeatMode::Off => RepeatMode::All,
        RepeatMode::All => RepeatMode::One,
        RepeatMode::One => RepeatMode::Off,
    }
}

/// Computes normalized playback progress in `[0.0, 100.0]`.
pub fn compute_progress_pct(position_sec: f64, duration_sec: f64) -> f64 {
    if !position_sec.is_finite() || !duration_sec.is_finite() || duration_sec <= 0.0 {
        return 0.0;
    }
    ((position_sec / duration_sec) * 100.0).clamp(0.0, 100.0)
}

/// Whether pressing Previous restarts the current track (`> 3s`) vs stepping back.
pub fn should_restart_current_on_previous(position_sec: f64) -> bool {
    position_sec.is_finite() && position_sec > 3.0
}

/// Safely bounds a drag-and-drop move target index inside `0..len`.
pub fn clamp_queue_index(index: usize, len: usize) -> Option<usize> {
    if len == 0 {
        None
    } else {
        Some(index.min(len - 1))
    }
}

/// Compact badge label for the two-tier queue button (`"2"` when manual queue has items).
pub fn format_queue_badge(manual_len: usize, up_next_len: usize) -> Option<String> {
    let count = if manual_len > 0 {
        manual_len
    } else {
        up_next_len
    };
    if count == 0 {
        None
    } else if count > 99 {
        Some("99+".to_string())
    } else {
        Some(count.to_string())
    }
}

/// Ready-to-render playback header summary shared by Desktop & Mobile players.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackViewSummary {
    pub title: String,
    pub artist: String,
    pub position_label: String,
    pub duration_label: String,
    pub remaining_label: String,
    pub progress_tenths_pct: u16,
    pub bpm_label: Option<String>,
    pub queue_badge: Option<String>,
    pub has_manual_queue: bool,
}

/// Builds a concise, NaN-safe display summary directly from `PlaybackStateEvent`.
pub fn build_playback_view_summary(state: &PlaybackStateEvent) -> PlaybackViewSummary {
    let title = state
        .track
        .as_ref()
        .map(|t| t.title.clone())
        .unwrap_or_else(|| "Nothing playing".to_string());
    let artist = state
        .track
        .as_ref()
        .map(|t| t.artist.clone())
        .unwrap_or_else(|| "Select a song to start listening".to_string());
    let dur = state.duration_sec.max(0.0);
    let pos = if dur > 0.0 {
        state.position_sec.clamp(0.0, dur)
    } else {
        state.position_sec.max(0.0)
    };
    let rem = (dur - pos).max(0.0);
    let progress_tenths_pct = (compute_progress_pct(pos, dur) * 10.0).round() as u16;
    let up_next_len = state
        .queue
        .len()
        .saturating_sub(state.queue_index.saturating_add(1));

    PlaybackViewSummary {
        title,
        artist,
        position_label: format_time_mmss(pos),
        duration_label: format_time_mmss(dur),
        remaining_label: format!("-{}", format_time_mmss(rem)),
        progress_tenths_pct,
        bpm_label: state.bpm.map(|b| format!("{} BPM", b.round() as u32)),
        queue_badge: format_queue_badge(state.manual_queue.len(), up_next_len),
        has_manual_queue: !state.manual_queue.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Song;

    #[test]
    fn repeat_cycle_progress_and_badges_behave_safely() {
        assert_eq!(next_repeat_mode(RepeatMode::Off), RepeatMode::All);
        assert_eq!(next_repeat_mode(RepeatMode::All), RepeatMode::One);
        assert_eq!(next_repeat_mode(RepeatMode::One), RepeatMode::Off);
        assert_eq!(compute_progress_pct(50.0, 200.0), 25.0);
        assert_eq!(compute_progress_pct(250.0, 200.0), 100.0);
        assert_eq!(compute_progress_pct(f64::NAN, 200.0), 0.0);
        assert!(should_restart_current_on_previous(4.5));
        assert!(!should_restart_current_on_previous(2.0));
        assert_eq!(clamp_queue_index(5, 0), None);
        assert_eq!(clamp_queue_index(5, 3), Some(2));
        assert_eq!(format_queue_badge(0, 0), None);
        assert_eq!(format_queue_badge(3, 10), Some("3".into()));
        assert_eq!(format_queue_badge(0, 120), Some("99+".into()));
    }

    #[test]
    fn playback_view_summary_formats_active_track_cleanly() {
        let state = PlaybackStateEvent {
            track: Some(Song {
                id: "v1".into(),
                title: "Radhimaa".into(),
                artist: "Sai Abhyankkar".into(),
                thumbnail: None,
                duration: 200,
            }),
            is_playing: true,
            position_sec: 65.0,
            duration_sec: 200.0,
            bpm: Some(122.4),
            ..Default::default()
        };
        let summary = build_playback_view_summary(&state);
        assert_eq!(summary.title, "Radhimaa");
        assert_eq!(summary.position_label, "1:05");
        assert_eq!(summary.duration_label, "3:20");
        assert_eq!(summary.remaining_label, "-2:15");
        assert_eq!(summary.progress_tenths_pct, 325);
        assert_eq!(summary.bpm_label.as_deref(), Some("122 BPM"));
        assert!(!summary.has_manual_queue);
    }
}
