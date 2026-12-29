// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Centralized, generation-stamped `PlaybackCoordinator` enforcing latest-request-wins
//! cancellation, explicit `PlaybackPhase` state transitions, zero-await critical-section
//! locking, and event-driven tick wakeup.

use crate::models::PlaybackPhase;
use crate::perf::{CancelToken, PlaybackMetrics};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

#[derive(Default)]
struct TaskSlots {
    load: Option<AbortHandle>,
    prefetch: Option<AbortHandle>,
    analysis: Option<AbortHandle>,
    mix: Option<AbortHandle>,
}

/// Owns playback generation identity, cooperative cancellation, explicit lifecycle phase,
/// background task abort handles, and tick wakeup signaling.
///
/// All internal mutexes are synchronous, leaf-only, and never held across `.await` points.
pub struct PlaybackCoordinator {
    generation: AtomicU64,
    phase: AtomicU8,
    active_token: StdMutex<CancelToken>,
    desired_track_id: StdMutex<Option<String>>,
    slots: StdMutex<TaskSlots>,
    tick_notify: Arc<Notify>,
    pub metrics: Arc<PlaybackMetrics>,
}

impl PlaybackCoordinator {
    pub fn new(metrics: Arc<PlaybackMetrics>) -> Self {
        Self {
            generation: AtomicU64::new(0),
            phase: AtomicU8::new(PlaybackPhase::Idle as u8),
            active_token: StdMutex::new(CancelToken::new()),
            desired_track_id: StdMutex::new(None),
            slots: StdMutex::new(TaskSlots::default()),
            tick_notify: Arc::new(Notify::new()),
            metrics,
        }
    }

    /// Atomically starts a new track-selection generation:
    /// - Increments `generation`
    /// - Cancels the prior `CancelToken` (immediately waking blocking readers & HTTP selects)
    /// - Aborts obsolete `load`, `prefetch`, `analysis`, and `mix` tasks
    /// - Moves phase to `Resolving` (or `Idle` when `track_id` is `None`)
    /// - Wakes the tick loop immediately
    pub fn begin_selection(&self, track_id: Option<String>) -> (u64, CancelToken) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let next_token = CancelToken::new();
        let prev_token = {
            let mut guard = self.active_token.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *guard, next_token.clone())
        };
        prev_token.cancel();

        let cancelled_tasks = {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            let mut count = 0u64;
            for handle in [
                slots.load.take(),
                slots.prefetch.take(),
                slots.analysis.take(),
                slots.mix.take(),
            ]
            .into_iter()
            .flatten()
            {
                handle.abort();
                count += 1;
            }
            count
        };
        if cancelled_tasks > 0 {
            self.metrics
                .cancelled_requests
                .fetch_add(cancelled_tasks, Ordering::Relaxed);
        }

        let next_phase = if track_id.is_some() {
            PlaybackPhase::Resolving
        } else {
            PlaybackPhase::Idle
        };
        *self.desired_track_id.lock().unwrap_or_else(|e| e.into_inner()) = track_id;
        self.phase.store(next_phase as u8, Ordering::Release);
        self.tick_notify.notify_one();
        (gen, next_token)
    }

    /// Cancels all active playback, prefetch, analysis, and mix work and transitions to `Idle`.
    pub fn cancel_all(&self) -> u64 {
        let (gen, _) = self.begin_selection(None);
        gen
    }

    /// Cancels only the active AutoPlay mix and prefetch jobs without touching the active track.
    pub fn cancel_prefetch(&self) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = slots.prefetch.take() {
            h.abort();
            self.metrics
                .cancelled_requests
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn current_gen(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    #[inline]
    pub fn is_current(&self, gen: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == gen
    }

    pub fn active_token(&self) -> CancelToken {
        self.active_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn desired_track_id(&self) -> Option<String> {
        self.desired_track_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    #[inline]
    pub fn phase(&self) -> PlaybackPhase {
        PlaybackPhase::from_u8(self.phase.load(Ordering::Acquire))
    }

    pub fn set_phase(&self, phase: PlaybackPhase) {
        self.phase.store(phase as u8, Ordering::Release);
        self.tick_notify.notify_one();
    }

    pub fn set_phase_if_current(&self, gen: u64, phase: PlaybackPhase) -> bool {
        if self.is_current(gen) {
            self.phase.store(phase as u8, Ordering::Release);
            self.tick_notify.notify_one();
            true
        } else {
            false
        }
    }

    pub fn replace_load_abort(&self, handle: AbortHandle) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slots.load.replace(handle) {
            prev.abort();
            self.metrics
                .cancelled_requests
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn replace_prefetch_abort(&self, handle: AbortHandle) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slots.prefetch.replace(handle) {
            prev.abort();
            self.metrics
                .cancelled_requests
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn replace_analysis_abort(&self, handle: AbortHandle) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slots.analysis.replace(handle) {
            prev.abort();
        }
    }

    pub fn replace_mix_abort(&self, handle: AbortHandle) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slots.mix.replace(handle) {
            prev.abort();
        }
    }

    pub fn tick_notify(&self) -> Arc<Notify> {
        self.tick_notify.clone()
    }

    pub fn notify_tick(&self) {
        self.tick_notify.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn burst_selections_cancel_prior_tokens_and_keep_final_generation() {
        let coord = PlaybackCoordinator::new(Arc::new(PlaybackMetrics::new()));
        let mut tokens = Vec::new();
        let mut last_gen = 0;

        for i in 0..30 {
            let (gen, tok) = coord.begin_selection(Some(format!("song_{i}")));
            assert!(gen > last_gen);
            last_gen = gen;
            tokens.push((gen, tok));
        }

        for (idx, (gen, tok)) in tokens.iter().enumerate() {
            if idx + 1 < tokens.len() {
                assert!(tok.is_cancelled(), "obsolete token {idx} must be cancelled");
                assert!(!coord.is_current(*gen));
            } else {
                assert!(!tok.is_cancelled(), "final token must stay active");
                assert!(coord.is_current(*gen));
            }
        }
        assert_eq!(coord.desired_track_id().as_deref(), Some("song_29"));
        assert_eq!(coord.phase(), PlaybackPhase::Resolving);
    }
}
