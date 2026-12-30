// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Centralized, generation-stamped `PlaybackCoordinator` enforcing latest-request-wins
//! cancellation, explicit `PlaybackPhase` state transitions, zero-await critical-section
//! locking, and event-driven tick wakeup.

use crate::models::PlaybackPhase;
use crate::perf::{CancelToken, PlaybackMetrics};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

static EPOCH_INSTANCE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy)]
struct CoordinatorState {
    generation: u64,
    phase: PlaybackPhase,
}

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
/// Lock ordering: `state` -> `slots` -> `active_token` -> `desired_track_id`.
pub struct PlaybackCoordinator {
    state: StdMutex<CoordinatorState>,
    seq: AtomicU64,
    core_epoch: String,
    desired_playing: AtomicBool,
    active_token: StdMutex<CancelToken>,
    desired_track_id: StdMutex<Option<String>>,
    slots: StdMutex<TaskSlots>,
    pending_cancel: StdMutex<Option<(u64, std::time::Instant)>>,
    tick_notify: Arc<Notify>,
    pub metrics: Arc<PlaybackMetrics>,
}

impl PlaybackCoordinator {
    pub fn new(metrics: Arc<PlaybackMetrics>) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let inst = EPOCH_INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let core_epoch = format!("{pid}-{nanos:x}-{inst}");
        Self {
            state: StdMutex::new(CoordinatorState {
                generation: 0,
                phase: PlaybackPhase::Idle,
            }),
            seq: AtomicU64::new(0),
            core_epoch,
            desired_playing: AtomicBool::new(false),
            active_token: StdMutex::new(CancelToken::new()),
            desired_track_id: StdMutex::new(None),
            slots: StdMutex::new(TaskSlots::default()),
            pending_cancel: StdMutex::new(None),
            tick_notify: Arc::new(Notify::new()),
            metrics,
        }
    }

    #[inline]
    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    #[inline]
    pub fn core_epoch(&self) -> &str {
        &self.core_epoch
    }

    #[inline]
    pub fn desired_playing(&self) -> bool {
        self.desired_playing.load(Ordering::Acquire)
    }

    pub fn set_desired_playing(&self, playing: bool) {
        self.desired_playing.store(playing, Ordering::Release);
        self.tick_notify.notify_one();
    }

    /// Atomically starts a new track-selection generation:
    /// - Increments `generation`
    /// - Moves phase to `Resolving` (or `Idle` when `track_id` is `None`)
    /// - Resets `desired_playing` to `track_id.is_some()`
    /// - Cancels the prior `CancelToken` (immediately waking blocking readers & HTTP selects)
    /// - Aborts obsolete `load`, `prefetch`, `analysis`, and `mix` tasks
    /// - Wakes the tick loop immediately
    pub fn begin_selection(&self, track_id: Option<String>) -> (u64, CancelToken) {
        let next_token = CancelToken::new();
        let has_track = track_id.is_some();
        let next_phase = if has_track {
            PlaybackPhase::Resolving
        } else {
            PlaybackPhase::Idle
        };

        let (gen, cancelled_handles, prev_token) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.generation = st.generation.wrapping_add(1);
            let gen = st.generation;
            st.phase = next_phase;

            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            let handles = [
                slots.load.take(),
                slots.prefetch.take(),
                slots.analysis.take(),
                slots.mix.take(),
            ];
            drop(slots);

            let mut tok_guard = self.active_token.lock().unwrap_or_else(|e| e.into_inner());
            let prev = std::mem::replace(&mut *tok_guard, next_token.clone());
            drop(tok_guard);

            *self
                .desired_track_id
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = track_id;
            self.desired_playing.store(has_track, Ordering::Release);
            (gen, handles, prev)
        };

        let cancel_t0 = std::time::Instant::now();
        prev_token.cancel();
        let mut cancelled_tasks = 0u64;
        for handle in cancelled_handles.into_iter().flatten() {
            handle.abort();
            cancelled_tasks += 1;
        }
        if cancelled_tasks > 0 {
            self.metrics
                .cancelled_requests
                .fetch_add(cancelled_tasks, Ordering::Relaxed);
        }
        if gen > 1 {
            let dispatched_ms = cancel_t0.elapsed().as_secs_f64() * 1000.0;
            let prev_gen = gen.saturating_sub(1);
            self.metrics
                .record_cancel_dispatched(prev_gen, dispatched_ms);
            *self
                .pending_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((prev_gen, cancel_t0));
        }

        self.tick_notify.notify_one();
        (gen, next_token)
    }

    /// Completes the cancellation timing measurement once a cancelled worker acknowledges exit.
    /// Non-blocking; safe to call from tick loops or task exit guards.
    pub fn record_cancel_ack(&self, ack_time: std::time::Instant) {
        let pending = self
            .pending_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some((prev_gen, t0)) = pending {
            let elapsed_ms = ack_time.saturating_duration_since(t0).as_secs_f64() * 1000.0;
            self.metrics.record_cancel_complete_ms(prev_gen, elapsed_ms);
        }
    }

    /// Cancels all active playback, prefetch, analysis, and mix work and transitions to `Idle`.
    pub fn cancel_all(&self) -> u64 {
        let (gen, _) = self.begin_selection(None);
        gen
    }

    /// Cancels only the active prefetch job without touching the active track.
    pub fn cancel_prefetch(&self) {
        let handle = {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            slots.prefetch.take()
        };
        if let Some(h) = handle {
            h.abort();
            self.metrics
                .cancelled_requests
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn current_gen(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
    }

    #[inline]
    pub fn is_current(&self, gen: u64) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
            == gen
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
        self.state.lock().unwrap_or_else(|e| e.into_inner()).phase
    }

    pub fn set_phase(&self, phase: PlaybackPhase) {
        {
            self.state.lock().unwrap_or_else(|e| e.into_inner()).phase = phase;
        }
        self.tick_notify.notify_one();
    }

    /// Atomically checks `generation == gen` and updates `phase` under the same lock.
    pub fn set_phase_if_current(&self, gen: u64, phase: PlaybackPhase) -> bool {
        let updated = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.generation == gen {
                st.phase = phase;
                true
            } else {
                false
            }
        };
        if updated {
            self.tick_notify.notify_one();
        }
        updated
    }

    fn replace_slot<F>(&self, gen: u64, handle: AbortHandle, count_cancel: bool, pick: F) -> bool
    where
        F: FnOnce(&mut TaskSlots) -> &mut Option<AbortHandle>,
    {
        let result = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            if st.generation != gen {
                Err(handle)
            } else {
                let slot = pick(&mut slots);
                Ok(slot.replace(handle))
            }
        };
        let prev = match result {
            Err(rejected) => {
                rejected.abort();
                return false;
            }
            Ok(prev) => prev,
        };
        if let Some(prev) = prev {
            prev.abort();
            if count_cancel {
                self.metrics
                    .cancelled_requests
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
        true
    }

    pub fn replace_load_abort(&self, gen: u64, handle: AbortHandle) -> bool {
        self.replace_slot(gen, handle, true, |s| &mut s.load)
    }

    pub fn replace_prefetch_abort(&self, gen: u64, handle: AbortHandle) -> bool {
        self.replace_slot(gen, handle, true, |s| &mut s.prefetch)
    }

    pub fn replace_analysis_abort(&self, gen: u64, handle: AbortHandle) -> bool {
        self.replace_slot(gen, handle, false, |s| &mut s.analysis)
    }

    pub fn replace_mix_abort(&self, gen: u64, handle: AbortHandle) -> bool {
        self.replace_slot(gen, handle, false, |s| &mut s.mix)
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
    use std::time::Duration;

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
        assert!(coord.desired_playing());
        assert!(!coord.core_epoch().is_empty());
        assert!(coord.next_seq() < coord.next_seq());

        let _ = coord.cancel_all();
        assert!(!coord.desired_playing());
        assert_eq!(coord.phase(), PlaybackPhase::Idle);
    }

    #[tokio::test]
    async fn replace_abort_rejects_stale_generation() {
        let coord = PlaybackCoordinator::new(Arc::new(PlaybackMetrics::new()));
        let (gen1, _) = coord.begin_selection(Some("a".into()));
        let (gen2, _) = coord.begin_selection(Some("b".into()));

        let active_task = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        assert!(coord.replace_load_abort(gen2, active_task.abort_handle()));

        let stale_task = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        assert!(!coord.replace_load_abort(gen1, stale_task.abort_handle()));

        // Also verify prefetch/analysis/mix reject stale generations
        let stale_pf = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        assert!(!coord.replace_prefetch_abort(gen1, stale_pf.abort_handle()));
        let stale_an = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        assert!(!coord.replace_analysis_abort(gen1, stale_an.abort_handle()));
        let stale_mx = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        assert!(!coord.replace_mix_abort(gen1, stale_mx.abort_handle()));

        tokio::task::yield_now().await;
        assert!(
            stale_task.is_finished(),
            "stale load task must be aborted immediately"
        );
        assert!(
            stale_pf.is_finished(),
            "stale prefetch task must be aborted immediately"
        );
        assert!(
            stale_an.is_finished(),
            "stale analysis task must be aborted immediately"
        );
        assert!(
            stale_mx.is_finished(),
            "stale mix task must be aborted immediately"
        );
        assert!(
            !active_task.is_finished(),
            "active gen2 task must remain untouched"
        );

        let _ = coord.cancel_all();
        tokio::task::yield_now().await;
        assert!(
            active_task.is_finished(),
            "active task must be aborted on cancel_all"
        );
    }

    #[tokio::test]
    async fn set_phase_if_current_is_atomic() {
        let coord = Arc::new(PlaybackCoordinator::new(Arc::new(PlaybackMetrics::new())));
        let (gen1, _) = coord.begin_selection(Some("a".into()));
        assert!(coord.set_phase_if_current(gen1, PlaybackPhase::Playing));
        assert_eq!(coord.phase(), PlaybackPhase::Playing);

        let (gen2, _) = coord.begin_selection(Some("b".into()));
        assert!(!coord.set_phase_if_current(gen1, PlaybackPhase::Failed));
        assert_eq!(coord.phase(), PlaybackPhase::Resolving);
        assert!(coord.set_phase_if_current(gen2, PlaybackPhase::Connecting));
        assert_eq!(coord.phase(), PlaybackPhase::Connecting);

        // Concurrent stale writers must never clobber the active generation's phase.
        let coord_bg = coord.clone();
        let writer = tokio::spawn(async move {
            for _ in 0..500 {
                let _ = coord_bg.set_phase_if_current(gen1, PlaybackPhase::Failed);
            }
        });
        writer.await.unwrap();
        assert_eq!(coord.phase(), PlaybackPhase::Connecting);
    }
}
