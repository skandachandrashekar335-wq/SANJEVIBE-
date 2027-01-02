// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Zero-dependency cooperative cancellation, monotonic playback latency tracing,
//! and bounded in-memory performance metrics. Never stores cookies, tokens, URLs,
//! emails, or track titles.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;
use tokio::sync::Notify;

const MAX_TRACE_HISTORY: usize = 64;

/// Process-wide monotonic nanosecond clock anchored at first use.
/// Always returns `>= 1` so `0` strictly represents "measurement not recorded".
#[inline]
pub fn monotonic_now_ns() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    let origin = ORIGIN.get_or_init(Instant::now);
    let ns = origin.elapsed().as_nanos();
    ns.clamp(1, u64::MAX as u128) as u64
}

#[derive(Default)]
struct CancelInner {
    cancelled: AtomicBool,
    workers: Mutex<Workers>,
    async_notify: Notify,
    cv_lock: Mutex<()>,
    cv: Condvar,
}

/// A ticket belongs to the token of exactly one selection. No shared "last"
/// slot, and no completion until all registered workers have exited.
#[derive(Default)]
struct Workers {
    active: usize,
    dispatched: Option<(u64, Instant, std::sync::Weak<PlaybackMetrics>)>,
}

pub struct PlaybackWorker(CancelToken);

impl Drop for PlaybackWorker {
    fn drop(&mut self) {
        let finished = {
            let mut state = self
                .0
                .inner
                .workers
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.active -= 1;
            if state.active == 0 {
                state.dispatched.take()
            } else {
                None
            }
        };
        if let Some((generation, start, metrics)) = finished {
            if let Some(m) = metrics.upgrade() {
                m.record_cancel_complete_ms(generation, start.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
}

/// Cooperative cancellation token shared across async tasks and blocking decoder/IO threads.
/// Cancelling wakes both Tokio futures (`cancelled().await`) and blocking waits (`cv`) instantly.
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(CancelInner::default()),
        }
    }

    /// Acquire before spawning, so even a future aborted before first poll is counted.
    #[must_use]
    pub fn register_worker(&self) -> Option<PlaybackWorker> {
        let mut state = self.inner.workers.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_cancelled() {
            return None;
        }
        state.active += 1;
        Some(PlaybackWorker(self.clone()))
    }

    pub(crate) fn finish_dispatch(
        &self,
        generation: u64,
        start: Instant,
        metrics: &Arc<PlaybackMetrics>,
    ) {
        let mut state = self.inner.workers.lock().unwrap_or_else(|e| e.into_inner());
        if state.active == 0 {
            drop(state);
            metrics.record_cancel_complete_ms(generation, start.elapsed().as_secs_f64() * 1000.0);
        } else {
            state.dispatched = Some((generation, start, Arc::downgrade(metrics)));
        }
    }

    pub fn cancel(&self) {
        if !self.inner.cancelled.swap(true, Ordering::SeqCst) {
            self.inner.async_notify.notify_waiters();
            let _guard = self.inner.cv_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.inner.cv.notify_all();
        }
    }

    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }

    /// Resolves immediately if already cancelled, or as soon as `cancel()` is invoked.
    pub async fn cancelled(&self) {
        loop {
            let notified = self.inner.async_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
            if self.is_cancelled() {
                return;
            }
        }
    }

    /// Exposes the internal condition variable pair for synchronous blocking readers.
    pub fn wake_handle(&self) -> (Arc<CancelInnerTag>,) {
        (Arc::new(CancelInnerTag(self.inner.clone())),)
    }

    pub fn condvar_wait_timeout(&self, timeout: std::time::Duration) {
        if self.is_cancelled() {
            return;
        }
        let guard = self.inner.cv_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.is_cancelled() {
            let _ = self.inner.cv.wait_timeout(guard, timeout);
        }
    }
}

pub struct CancelInnerTag(Arc<CancelInner>);

impl CancelInnerTag {
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }
}

/// Per-request monotonic timing record (strictly secret-free).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatencyTrace {
    pub generation: u64,
    pub request_id: u64,
    pub is_cold: bool,
    pub cache_hit: bool,
    pub prefetch_hit: bool,
    pub progressive: bool,
    pub coord_ack_ms: f64,
    pub resolve_ms: f64,
    pub first_byte_ms: f64,
    pub initial_buffer_ms: f64,
    pub decoder_open_ms: f64,
    pub first_sample_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_output_callback_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilized_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_requested_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_dispatched_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_completed_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_complete_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    #[serde(default)]
    pub decoder_open_recorded: bool,
    #[serde(default)]
    pub first_sample_recorded: bool,
    pub total_ms: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatencyPercentiles {
    pub count: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

/// Secret-free snapshot of runtime playback, cache, network, and cancellation metrics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfSnapshot {
    pub network_requests: u64,
    pub cancelled_requests: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub prefetch_hits: u64,
    pub prefetch_misses: u64,
    pub prefetch_wasted_bytes: u64,
    pub underruns: u64,
    pub recovery_attempts: u64,
    pub failed_loads: u64,
    pub startup_to_first_sample: LatencyPercentiles,
    pub cold_switch: LatencyPercentiles,
    pub cached_switch: LatencyPercentiles,
    pub prefetched_switch: LatencyPercentiles,
    pub coord_ack: LatencyPercentiles,
    pub recent_traces: Vec<LatencyTrace>,
}

/// Thread-safe, bounded performance instrumentation hub shared across `SanjeVibeCore`.
pub struct PlaybackMetrics {
    next_req_id: AtomicU64,
    pub network_requests: AtomicU64,
    pub cancelled_requests: AtomicU64,
    pub cache_hits: AtomicU64,
    pub cache_misses: AtomicU64,
    pub prefetch_hits: AtomicU64,
    pub prefetch_misses: AtomicU64,
    pub prefetch_wasted_bytes: AtomicU64,
    pub underruns: AtomicU64,
    pub recovery_attempts: AtomicU64,
    pub failed_loads: AtomicU64,
    last_throughput_bps: AtomicU64,
    traces: Mutex<VecDeque<LatencyTrace>>,
    first_play_recorded: AtomicBool,
    first_play_ms: Mutex<Option<f64>>,
}

impl Default for PlaybackMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackMetrics {
    pub fn new() -> Self {
        Self {
            next_req_id: AtomicU64::new(1),
            network_requests: AtomicU64::new(0),
            cancelled_requests: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
            cache_misses: AtomicU64::new(0),
            prefetch_hits: AtomicU64::new(0),
            prefetch_misses: AtomicU64::new(0),
            prefetch_wasted_bytes: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            recovery_attempts: AtomicU64::new(0),
            failed_loads: AtomicU64::new(0),
            last_throughput_bps: AtomicU64::new(0),
            traces: Mutex::new(VecDeque::with_capacity(MAX_TRACE_HISTORY)),
            first_play_recorded: AtomicBool::new(false),
            first_play_ms: Mutex::new(None),
        }
    }

    pub fn next_request_id(&self) -> u64 {
        self.next_req_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn record_throughput_bps(&self, bps: f64) {
        if bps.is_finite() && bps > 0.0 {
            let clamped = bps.clamp(1.0, 1_000_000_000.0) as u64;
            let prev = self.last_throughput_bps.load(Ordering::Relaxed);
            // Smooth EWMA (60% new sample, 40% prior) so transient spikes don't swing buffering wildly.
            let next = if prev == 0 {
                clamped
            } else {
                ((prev as f64 * 0.4) + (clamped as f64 * 0.6)) as u64
            };
            self.last_throughput_bps.store(next, Ordering::Relaxed);
        }
    }

    pub fn last_throughput_bps(&self) -> f64 {
        self.last_throughput_bps.load(Ordering::Relaxed) as f64
    }

    pub fn record_trace(&self, trace: LatencyTrace) {
        if !self.first_play_recorded.swap(true, Ordering::Relaxed) && trace.total_ms > 0.0 {
            *self.first_play_ms.lock().unwrap_or_else(|e| e.into_inner()) = Some(trace.total_ms);
        }
        tracing::info!(
            "playback_trace gen={} req={} cold={} cache_hit={} prefetch_hit={} progressive={} ack_ms={:.2} resolve_ms={:.2} ttfb_ms={:.2} init_buf_ms={:.2} dec_open_ms={:.2} first_pcm_ms={:.2} total_ms={:.2}",
            trace.generation,
            trace.request_id,
            trace.is_cold,
            trace.cache_hit,
            trace.prefetch_hit,
            trace.progressive,
            trace.coord_ack_ms,
            trace.resolve_ms,
            trace.first_byte_ms,
            trace.initial_buffer_ms,
            trace.decoder_open_ms,
            trace.first_sample_ms,
            trace.total_ms
        );
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_TRACE_HISTORY {
            q.pop_front();
        }
        q.push_back(trace);
    }

    /// Updates the most recent trace matching `generation` with decoder-open timing.
    pub fn record_decoder_open_ms(&self, generation: u64, ms: f64) {
        if generation == 0 || !ms.is_finite() || ms < 0.0 {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if !t.decoder_open_recorded {
                t.decoder_open_ms = ms;
                t.decoder_open_recorded = true;
            }
        }
    }

    /// Updates the most recent trace matching `generation` with first-PCM-sample timing.
    pub fn record_first_sample_ms(&self, generation: u64, ms: f64) {
        if generation == 0 || !ms.is_finite() || ms < 0.0 {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if !t.first_sample_recorded {
                t.first_sample_ms = ms;
                t.first_sample_recorded = true;
            }
        }
    }

    /// Updates the most recent trace matching `generation` with the first real-time audio callback
    /// consuming decoded track PCM (distinct from physically audible speaker output).
    pub fn record_first_callback_ms(&self, generation: u64, ms: f64) {
        if generation == 0 || !ms.is_finite() || ms < 0.0 {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if t.first_output_callback_ms.is_none() {
                t.first_output_callback_ms = Some(ms);
                tracing::info!(
                    "playback_first_callback gen={} req={} dec_open_ms={:.2} first_pcm_ms={:.2} first_cb_ms={:.2} total_prep_ms={:.2}",
                    t.generation,
                    t.request_id,
                    t.decoder_open_ms,
                    t.first_sample_ms,
                    ms,
                    t.total_ms
                );
            }
        }
    }

    /// Records a bounded, secret-free failure reason on the trace matching `generation`.
    pub fn record_failure_reason(&self, generation: u64, reason: &str) {
        if generation == 0 || reason.is_empty() {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if t.failure_reason.is_none() {
                t.failure_reason = Some(reason.chars().take(64).collect());
            }
        }
    }

    /// Records when cancellation was requested and how long synchronous dispatch (`cancel` + `abort`) took.
    /// Does NOT claim `cancel_completed_ms` until cancellable work actually acknowledges termination.
    pub fn record_cancel_dispatched(&self, generation: u64, dispatched_ms: f64) {
        if generation == 0 || !dispatched_ms.is_finite() || dispatched_ms < 0.0 {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if t.cancel_requested_ms.is_none() {
                t.cancel_requested_ms = Some(0.0);
            }
            if t.cancel_dispatched_ms.is_none() {
                t.cancel_dispatched_ms = Some(dispatched_ms);
            }
        }
    }

    /// Records cancellation completion duration once cancellable work actually acknowledges termination.
    pub fn record_cancel_complete_ms(&self, generation: u64, ms: f64) {
        if generation == 0 || !ms.is_finite() || ms < 0.0 {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if t.cancel_completed_ms.is_none() {
                t.cancel_completed_ms = Some(ms);
                t.cancel_complete_ms = Some(ms);
            }
        }
    }

    /// Records playback stabilization latency once the active deck has produced decoded PCM and
    /// advanced past initial start buffering.
    pub fn record_stabilized_ms(&self, generation: u64, ms: f64) {
        if generation == 0 || !ms.is_finite() || ms < 0.0 {
            return;
        }
        let mut q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = q.iter_mut().rev().find(|t| t.generation == generation) {
            if t.stabilized_ms.is_none() {
                t.stabilized_ms = Some(ms);
                tracing::info!(
                    "playback_stabilized gen={} req={} dec_open_ms={:.2} first_pcm_ms={:.2} first_cb_ms={:.2} stabilized_ms={:.2}",
                    t.generation,
                    t.request_id,
                    t.decoder_open_ms,
                    t.first_sample_ms,
                    t.first_output_callback_ms.unwrap_or(-1.0),
                    ms
                );
            }
        }
    }

    pub fn snapshot(&self, external_underruns: u64) -> PerfSnapshot {
        let q = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        let traces: Vec<LatencyTrace> = q.iter().cloned().collect();
        drop(q);

        let cold_vals: Vec<f64> = traces
            .iter()
            .filter(|t| t.is_cold)
            .map(|t| t.total_ms)
            .collect();
        let cached_vals: Vec<f64> = traces
            .iter()
            .filter(|t| t.cache_hit && !t.prefetch_hit)
            .map(|t| t.total_ms)
            .collect();
        let prefetch_vals: Vec<f64> = traces
            .iter()
            .filter(|t| t.prefetch_hit)
            .map(|t| t.total_ms)
            .collect();
        let ack_vals: Vec<f64> = traces.iter().map(|t| t.coord_ack_ms).collect();
        let first_vals: Vec<f64> = self
            .first_play_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .into_iter()
            .collect();

        PerfSnapshot {
            network_requests: self.network_requests.load(Ordering::Relaxed),
            cancelled_requests: self.cancelled_requests.load(Ordering::Relaxed),
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            cache_misses: self.cache_misses.load(Ordering::Relaxed),
            prefetch_hits: self.prefetch_hits.load(Ordering::Relaxed),
            prefetch_misses: self.prefetch_misses.load(Ordering::Relaxed),
            prefetch_wasted_bytes: self.prefetch_wasted_bytes.load(Ordering::Relaxed),
            underruns: self
                .underruns
                .load(Ordering::Relaxed)
                .saturating_add(external_underruns),
            recovery_attempts: self.recovery_attempts.load(Ordering::Relaxed),
            failed_loads: self.failed_loads.load(Ordering::Relaxed),
            startup_to_first_sample: compute_percentiles(&first_vals),
            cold_switch: compute_percentiles(&cold_vals),
            cached_switch: compute_percentiles(&cached_vals),
            prefetched_switch: compute_percentiles(&prefetch_vals),
            coord_ack: compute_percentiles(&ack_vals),
            recent_traces: traces,
        }
    }
}

pub fn compute_percentiles(values: &[f64]) -> LatencyPercentiles {
    if values.is_empty() {
        return LatencyPercentiles::default();
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return LatencyPercentiles::default();
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let pick = |p: f64| -> f64 {
        let idx = ((n - 1) as f64 * p).round() as usize;
        sorted[idx.min(n - 1)]
    };
    LatencyPercentiles {
        count: n,
        p50_ms: pick(0.50),
        p95_ms: pick(0.95),
        p99_ms: pick(0.99),
        max_ms: sorted[n - 1],
    }
}

/// Monotonic stopwatch helper for concise stage timing inside async playback tasks.
pub struct StageTimer {
    start: Instant,
    mark: Instant,
}

impl Default for StageTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl StageTimer {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            mark: now,
        }
    }

    pub fn lap_ms(&mut self) -> f64 {
        let now = Instant::now();
        let ms = now.duration_since(self.mark).as_secs_f64() * 1000.0;
        self.mark = now;
        ms
    }

    pub fn total_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }
}

/// Deterministic fast jitter (`0.5..=1.5` factor) without adding a `rand` dependency.
pub fn jittered_backoff_ms(base_ms: u64, attempt: u32, max_ms: u64, seed: u64) -> u64 {
    let exp = base_ms.saturating_mul(1u64 << attempt.min(5)).min(max_ms);
    let mut x = seed
        .wrapping_add(attempt as u64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    let frac = (x % 1000) as f64 / 1000.0; // 0.0..1.0
    let factor = 0.7 + frac * 0.6; // 0.7..1.3
    ((exp as f64 * factor) as u64).min(max_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancel_token_wakes_async_waiters_and_sets_flag() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());
        let t2 = token.clone();
        let waiter = tokio::spawn(async move {
            t2.cancelled().await;
            true
        });
        tokio::task::yield_now().await;
        token.cancel();
        assert!(token.is_cancelled());
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), waiter)
                .await
                .unwrap()
                .unwrap()
        );
    }

    #[tokio::test]
    async fn cancel_token_has_no_lost_wakeup_under_tight_race() {
        for _ in 0..500 {
            let token = CancelToken::new();
            let t_wait = token.clone();
            let t_cancel = token.clone();
            let waiter = tokio::spawn(async move {
                t_wait.cancelled().await;
            });
            let canceller = tokio::spawn(async move {
                t_cancel.cancel();
            });
            tokio::time::timeout(std::time::Duration::from_secs(1), async {
                let _ = tokio::join!(waiter, canceller);
            })
            .await
            .expect("lost wakeup detected in CancelToken::cancelled()");
        }
    }

    #[test]
    fn percentiles_and_metrics_stay_bounded() {
        let m = PlaybackMetrics::new();
        for i in 0..100 {
            m.record_trace(LatencyTrace {
                generation: i,
                request_id: i,
                is_cold: i % 2 == 0,
                cache_hit: i % 2 == 1,
                total_ms: (i + 1) as f64,
                ..Default::default()
            });
        }
        let snap = m.snapshot(2);
        assert_eq!(snap.recent_traces.len(), MAX_TRACE_HISTORY);
        assert_eq!(snap.underruns, 2);
        assert!(snap.cold_switch.p95_ms >= snap.cold_switch.p50_ms);
        assert!(snap.cold_switch.max_ms <= 100.0);
    }

    #[test]
    fn missing_observability_hooks_stay_unrecorded_and_write_once() {
        let m = PlaybackMetrics::new();
        m.record_trace(LatencyTrace {
            generation: 7,
            request_id: 42,
            is_cold: true,
            total_ms: 120.0,
            ..Default::default()
        });

        // Initially nothing is falsely reported as measured.
        let before = m.snapshot(0);
        let t0 = &before.recent_traces[0];
        assert!(!t0.decoder_open_recorded);
        assert!(!t0.first_sample_recorded);
        assert_eq!(t0.first_output_callback_ms, None);
        assert_eq!(t0.failure_reason, None);

        // Generation 0 and negative/non-finite values are rejected.
        m.record_decoder_open_ms(0, 1.0);
        m.record_decoder_open_ms(7, -1.0);
        m.record_first_sample_ms(7, f64::NAN);
        assert!(!m.snapshot(0).recent_traces[0].decoder_open_recorded);
        assert!(!m.snapshot(0).recent_traces[0].first_sample_recorded);

        // First real measurement sticks (write-once per generation).
        m.record_decoder_open_ms(7, 14.5);
        m.record_decoder_open_ms(7, 99.0);
        m.record_first_sample_ms(7, 22.0);
        m.record_first_sample_ms(7, 88.0);
        m.record_first_callback_ms(7, 28.25);
        m.record_first_callback_ms(7, 77.0);
        m.record_failure_reason(7, "decoder_open_failed");
        m.record_failure_reason(7, "should_not_overwrite");

        let after = m.snapshot(0);
        let t1 = &after.recent_traces[0];
        assert!(t1.decoder_open_recorded);
        assert_eq!(t1.decoder_open_ms, 14.5);
        assert!(t1.first_sample_recorded);
        assert_eq!(t1.first_sample_ms, 22.0);
        assert_eq!(t1.first_output_callback_ms, Some(28.25));
        assert_eq!(t1.failure_reason.as_deref(), Some("decoder_open_failed"));
    }
}
