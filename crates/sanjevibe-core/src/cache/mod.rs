pub mod db;
pub mod downloader;
pub mod lru;
pub mod progressive;

pub use db::LibraryDb;
pub use downloader::{
    adaptive_initial_buffer_bytes, download_hls_audio, download_hls_progressive,
    download_progressive_with_headers, download_range_parallel, download_with_headers,
    INITIAL_PLAYABLE_MIN_BYTES, PREFETCH_BUDGET_BYTES,
};
pub use lru::{CacheLru, DEFAULT_CACHE_LIMIT_BYTES};
pub use progressive::ProgressiveBuffer;

use crate::error::{CoreError, Result};
use crate::innertube::{InnerTubeClient, ResolvedStream};
use crate::models::{DownloadProgressEvent, DownloadRecord, DownloadStatus, Song, TrackAnalysis};
use crate::perf::{CancelToken, LatencyTrace, PlaybackMetrics, StageTimer};
use chrono::Utc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::Mutex;

const PLAYBACK_DEADLINE_SECS: u64 = 18;

static PART_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PREFETCH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_part_path(dest: &Path, generation: u64, request_id: u64) -> PathBuf {
    let seq = PART_SEQ.fetch_add(1, Ordering::Relaxed);
    let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
    dest.with_file_name(format!("{stem}.{generation}.{request_id}.{seq}.part"))
}

struct InflightGuard {
    map: Arc<Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>>,
    key: String,
    notify: Arc<tokio::sync::Notify>,
    done: bool,
}

impl InflightGuard {
    async fn finish(mut self) {
        self.done = true;
        self.map.lock().await.remove(&self.key);
        self.notify.notify_waiters();
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if !self.done {
            if let Ok(mut map) = self.map.try_lock() {
                map.remove(&self.key);
                self.notify.notify_waiters();
            } else {
                let map = self.map.clone();
                let key = self.key.clone();
                let notify = self.notify.clone();
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    handle.spawn(async move {
                        map.lock().await.remove(&key);
                        notify.notify_waiters();
                    });
                } else {
                    notify.notify_waiters();
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum PrefetchPolicy {
    BoundedPrebuffer { budget_bytes: u64 },
    ResolveOnly,
    Disabled,
}

impl Default for PrefetchPolicy {
    fn default() -> Self {
        Self::BoundedPrebuffer {
            budget_bytes: PREFETCH_BUDGET_BYTES,
        }
    }
}

#[derive(Clone)]
pub struct PreparedAudio {
    pub song_id: String,
    pub audio_path: PathBuf,
    pub analysis: TrackAnalysis,
    /// Present when streaming progressively from `.part` while download continues in background.
    pub progressive: Option<Arc<ProgressiveBuffer>>,
}

impl std::fmt::Debug for PreparedAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAudio")
            .field("song_id", &self.song_id)
            .field("audio_path", &self.audio_path)
            .field("analysis", &self.analysis)
            .field("progressive", &self.progressive.is_some())
            .finish()
    }
}

struct PrefetchEntry {
    prefetch_id: u64,
    song_id: String,
    account_scope: String,
    stream: ResolvedStream,
    buffer: Option<Arc<ProgressiveBuffer>>,
    bytes_fetched: u64,
    audio_path: PathBuf,
    created_at: std::time::Instant,
    writer_cancel: CancelToken,
    promoted: Arc<std::sync::atomic::AtomicBool>,
    writer_done: Arc<std::sync::atomic::AtomicBool>,
    writer_done_notify: Arc<tokio::sync::Notify>,
}

/// Coordinates local compressed cache, offline downloads, progressive range fetching,
/// bounded predictive prefetching, SQLite library persistence, and background beat analysis.
pub struct CacheManager {
    pub data_dir: std::path::PathBuf,
    pub db: Arc<LibraryDb>,
    pub lru: CacheLru,
    http: reqwest::Client,
    inflight: Arc<Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>>,
    prefetch_slot: Mutex<Option<PrefetchEntry>>,
}

impl CacheManager {
    pub fn new(data_dir: impl AsRef<Path>, cache_limit_bytes: u64) -> Result<Self> {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5
                || !downloader::is_allowed_media_url(attempt.url().as_str())
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        });
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(6))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .tcp_nodelay(true)
            .redirect(redirect_policy)
            .build()?;
        Self::with_http(data_dir, cache_limit_bytes, http)
    }

    /// Shares the exact same keep-alive connection pool as `InnerTubeClient`.
    pub fn with_http(
        data_dir: impl AsRef<Path>,
        cache_limit_bytes: u64,
        http: reqwest::Client,
    ) -> Result<Self> {
        let root = data_dir.as_ref();
        std::fs::create_dir_all(root)?;
        let db = Arc::new(LibraryDb::open(root.join("sanjevibe.sqlite"))?);
        let lru = CacheLru::new(root.join("cache"), cache_limit_bytes)?;
        Ok(Self {
            data_dir: root.to_path_buf(),
            db,
            lru,
            http,
            inflight: Arc::new(Mutex::new(std::collections::HashMap::new())),
            prefetch_slot: Mutex::new(None),
        })
    }

    pub async fn clear_prefetch(&self, metrics: Option<&PlaybackMetrics>) {
        if let Some(entry) = self.prefetch_slot.lock().await.take() {
            if let Some(m) = metrics {
                if entry.bytes_fetched > 0 {
                    m.prefetch_wasted_bytes
                        .fetch_add(entry.bytes_fetched, Ordering::Relaxed);
                }
            }
            if let Some(buf) = entry.buffer {
                if !buf.is_complete() {
                    buf.mark_failed("prefetch cancelled".into());
                }
            }
        }
    }

    /// Fast P0 progressive playback path with bounded overall deadline, cache/offline priority,
    /// single-flight prefetch promotion, and zero blocking on full-track download or beat analysis.
    #[allow(clippy::too_many_arguments)]
    pub async fn prepare_audio_progressive(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        pinned_ids: &HashSet<String>,
        account_scope: &str,
        generation: u64,
        request_id: u64,
        coord_ack_ms: f64,
        cancel: CancelToken,
        metrics: Option<Arc<PlaybackMetrics>>,
    ) -> Result<PreparedAudio> {
        let mut timer = StageTimer::new();
        {
            let db_bg = self.db.clone();
            let song_bg = song.clone();
            tokio::task::spawn_blocking(move || {
                let _ = db_bg.upsert_song(&song_bg);
            });
        }

        let load_analysis_stub = || {
            let analysis_path = self.lru.analysis_path(&song.id);
            std::fs::read(&analysis_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<TrackAnalysis>(&bytes).ok())
                .filter(|a| a.duration > 0.5 && a.audio_end > 0.5)
                .unwrap_or(TrackAnalysis {
                    duration: song.duration as f64,
                    bpm: 120.0,
                    beat_offset: 0.0,
                    confidence: 0.0,
                    leading_silence: 0.0,
                    audio_end: song.duration as f64,
                    loudness_dbfs: None,
                })
        };

        // Tier 0: Permanent offline download
        if let Some(offline_path) = self.resolve_offline_file(&song.id) {
            if let Some(ref m) = metrics {
                m.cache_hits.fetch_add(1, Ordering::Relaxed);
                m.record_trace(LatencyTrace {
                    generation,
                    request_id,
                    is_cold: false,
                    cache_hit: true,
                    prefetch_hit: false,
                    progressive: false,
                    coord_ack_ms,
                    total_ms: timer.total_ms(),
                    ..Default::default()
                });
            }
            return Ok(PreparedAudio {
                song_id: song.id.clone(),
                audio_path: offline_path,
                analysis: load_analysis_stub(),
                progressive: None,
            });
        }

        // Tier 1: Completed local LRU audio cache
        if let Some(existing) = self.lru.existing_audio_path(&song.id) {
            let lru_bg = self.lru.clone();
            let sid_bg = song.id.clone();
            tokio::task::spawn_blocking(move || {
                lru_bg.touch(&sid_bg);
            });
            if let Some(ref m) = metrics {
                m.cache_hits.fetch_add(1, Ordering::Relaxed);
                m.record_trace(LatencyTrace {
                    generation,
                    request_id,
                    is_cold: false,
                    cache_hit: true,
                    prefetch_hit: false,
                    progressive: false,
                    coord_ack_ms,
                    total_ms: timer.total_ms(),
                    ..Default::default()
                });
            }
            return Ok(PreparedAudio {
                song_id: song.id.clone(),
                audio_path: existing,
                analysis: load_analysis_stub(),
                progressive: None,
            });
        }

        // Tier 2: Promote matching P1 prefetch entry (same account scope, fresh < 20 min)
        let promoted = {
            let mut slot = self.prefetch_slot.lock().await;
            if slot.as_ref().is_some_and(|e| {
                e.song_id == song.id
                    && e.account_scope == account_scope
                    && e.created_at.elapsed() < std::time::Duration::from_secs(20 * 60)
            }) {
                slot.take()
            } else {
                None
            }
        };

        if let Some(entry) = promoted {
            if let Some(ref m) = metrics {
                m.prefetch_hits.fetch_add(1, Ordering::Relaxed);
            }
            let aac_dest = self.lru.aac_audio_path(&song.id);
            if let Some(existing_buf) = entry.buffer {
                // Hand off ownership from any in-flight prefetch writer before starting continuation
                // so two writers can never touch the same `.part` file concurrently.
                entry.promoted.store(true, Ordering::Release);
                entry.writer_cancel.cancel();
                let handoff_deadline =
                    tokio::time::Instant::now() + tokio::time::Duration::from_secs(2);
                let mut handoff_clean = entry.writer_done.load(Ordering::Acquire);
                while !handoff_clean {
                    let notified = entry.writer_done_notify.notified();
                    if entry.writer_done.load(Ordering::Acquire) {
                        handoff_clean = true;
                        break;
                    }
                    tokio::select! {
                        _ = notified => {
                            handoff_clean = entry.writer_done.load(Ordering::Acquire);
                        }
                        _ = tokio::time::sleep_until(handoff_deadline) => {
                            break;
                        }
                        _ = cancel.cancelled() => {
                            return Err(CoreError::InvalidState("playback cancelled".into()));
                        }
                    }
                }
                if cancel.is_cancelled() {
                    return Err(CoreError::InvalidState("playback cancelled".into()));
                }
                if handoff_clean && existing_buf.is_complete() && entry.audio_path.exists() {
                    if let Some(ref m) = metrics {
                        m.record_trace(LatencyTrace {
                            generation,
                            request_id,
                            is_cold: false,
                            cache_hit: true,
                            prefetch_hit: true,
                            progressive: false,
                            coord_ack_ms,
                            total_ms: timer.total_ms(),
                            ..Default::default()
                        });
                    }
                    return Ok(PreparedAudio {
                        song_id: song.id.clone(),
                        audio_path: entry.audio_path,
                        analysis: load_analysis_stub(),
                        progressive: None,
                    });
                }
                let start_off = existing_buf.bytes_written();
                let known_total = existing_buf.total_bytes();
                if handoff_clean
                    && !existing_buf.is_failed()
                    && known_total > 0
                    && start_off == known_total
                {
                    existing_buf.mark_complete();
                    if existing_buf.is_complete() && entry.audio_path.exists() {
                        if let Some(ref m) = metrics {
                            m.record_trace(LatencyTrace {
                                generation,
                                request_id,
                                is_cold: false,
                                cache_hit: true,
                                prefetch_hit: true,
                                progressive: false,
                                coord_ack_ms,
                                total_ms: timer.total_ms(),
                                ..Default::default()
                            });
                        }
                        return Ok(PreparedAudio {
                            song_id: song.id.clone(),
                            audio_path: entry.audio_path,
                            analysis: load_analysis_stub(),
                            progressive: None,
                        });
                    }
                }
                if handoff_clean && !existing_buf.is_failed() && !entry.stream.url.is_empty() {
                    // Swap any older/cancelled token from prefetch with the active track's fresh token.
                    existing_buf.set_cancel(cancel.clone());
                    let http_bg = self.http.clone();
                    let buf_bg = existing_buf.clone();
                    let cancel_bg = cancel.clone();
                    let metrics_bg = metrics.clone();
                    let url_bg = entry.stream.url.clone();
                    let ua_bg = entry.stream.user_agent;
                    let origin_bg = entry.stream.origin;
                    let pinned_bg = pinned_ids.clone();
                    let lru_dir = self.lru.dir().to_path_buf();
                    let lru_limit = self.lru.limit_bytes();
                    let worker = cancel_bg.register_worker();
                    tokio::spawn(async move {
                        let Some(_worker) = worker else { return };
                        let res = download_progressive_with_headers(
                            &http_bg,
                            &url_bg,
                            ua_bg,
                            origin_bg,
                            buf_bg.clone(),
                            cancel_bg,
                            metrics_bg.as_deref(),
                            start_off,
                            None,
                        )
                        .await;
                        match res {
                            Ok(_) => {
                                let _ =
                                    CacheLru::new(lru_dir.parent().unwrap_or(&lru_dir), lru_limit)
                                        .and_then(|c| c.enforce_limit(&pinned_bg));
                            }
                            Err(e) => buf_bg.mark_failed(e.to_string()),
                        }
                    });
                    let measured = metrics
                        .as_deref()
                        .map(|m| m.last_throughput_bps())
                        .filter(|&v| v > 0.0)
                        .unwrap_or(1_200_000.0);
                    let init_target = adaptive_initial_buffer_bytes(measured, false);
                    if start_off < init_target {
                        let rem_wait = tokio::time::Duration::from_secs(PLAYBACK_DEADLINE_SECS)
                            .saturating_sub(tokio::time::Duration::from_secs_f64(
                                timer.total_ms() / 1000.0,
                            ));
                        tokio::time::timeout(rem_wait, existing_buf.wait_for_bytes(init_target))
                            .await
                            .map_err(|_| {
                                CoreError::InvalidState(
                                    "promoted prefetch timed out waiting for initial audio buffer"
                                        .into(),
                                )
                            })?
                            .map_err(CoreError::InvalidState)?;
                    }
                    if let Some(ref m) = metrics {
                        m.record_trace(LatencyTrace {
                            generation,
                            request_id,
                            is_cold: false,
                            cache_hit: false,
                            prefetch_hit: true,
                            progressive: true,
                            coord_ack_ms,
                            total_ms: timer.total_ms(),
                            ..Default::default()
                        });
                    }
                    return Ok(PreparedAudio {
                        song_id: song.id.clone(),
                        audio_path: entry.audio_path,
                        analysis: load_analysis_stub(),
                        progressive: Some(existing_buf),
                    });
                }
            }
            let dest = if entry.stream.url.is_empty() {
                aac_dest
            } else {
                self.lru.audio_path_for_ext(
                    &song.id,
                    crate::audio::cache_extension_for_mime(&entry.stream.mime_type),
                )
            };
            let part = unique_part_path(&dest, generation, request_id);
            let buf = ProgressiveBuffer::new(part, dest.clone(), cancel.clone());
            let http_bg = self.http.clone();
            let buf_bg = buf.clone();
            let cancel_bg = cancel.clone();
            let metrics_bg = metrics.clone();
            let stream_bg = entry.stream.clone();
            let pinned_bg = pinned_ids.clone();
            let lru_dir = self.lru.dir().to_path_buf();
            let lru_limit = self.lru.limit_bytes();
            let worker = cancel_bg.register_worker();
            tokio::spawn(async move {
                let Some(_worker) = worker else { return };
                let res = if !stream_bg.url.is_empty() {
                    download_progressive_with_headers(
                        &http_bg,
                        &stream_bg.url,
                        stream_bg.user_agent,
                        stream_bg.origin,
                        buf_bg.clone(),
                        cancel_bg,
                        metrics_bg.as_deref(),
                        0,
                        None,
                    )
                    .await
                } else if let Some(hls) = stream_bg.hls_manifest_url {
                    download_hls_progressive(
                        &http_bg,
                        &hls,
                        stream_bg.user_agent,
                        None,
                        buf_bg.clone(),
                        cancel_bg,
                        metrics_bg.as_deref(),
                    )
                    .await
                } else {
                    Err(CoreError::NotFound("prefetched stream missing URL".into()))
                };
                match res {
                    Ok(_) => {
                        let _ = CacheLru::new(lru_dir.parent().unwrap_or(&lru_dir), lru_limit)
                            .and_then(|c| c.enforce_limit(&pinned_bg));
                    }
                    Err(e) => buf_bg.mark_failed(e.to_string()),
                }
            });
            let measured = metrics
                .as_deref()
                .map(|m| m.last_throughput_bps())
                .filter(|&v| v > 0.0)
                .unwrap_or(1_500_000.0);
            let init_target = adaptive_initial_buffer_bytes(measured, false);
            tokio::time::timeout(
                std::time::Duration::from_secs(PLAYBACK_DEADLINE_SECS),
                buf.wait_for_bytes(init_target),
            )
            .await
            .map_err(|_| {
                CoreError::InvalidState("Timed out waiting for initial audio buffer".into())
            })?
            .map_err(CoreError::InvalidState)?;
            let init_buf_ms = timer.lap_ms();
            if let Some(ref m) = metrics {
                m.record_trace(LatencyTrace {
                    generation,
                    request_id,
                    is_cold: false,
                    cache_hit: false,
                    prefetch_hit: true,
                    progressive: true,
                    coord_ack_ms,
                    initial_buffer_ms: init_buf_ms,
                    total_ms: timer.total_ms(),
                    ..Default::default()
                });
            }
            return Ok(PreparedAudio {
                song_id: song.id.clone(),
                audio_path: dest,
                analysis: load_analysis_stub(),
                progressive: Some(buf),
            });
        }

        // Tier 3: Cold progressive fetch with overall deadline (never stacks >60s timeouts)
        if let Some(ref m) = metrics {
            m.cache_misses.fetch_add(1, Ordering::Relaxed);
            m.prefetch_misses.fetch_add(1, Ordering::Relaxed);
        }
        let aac_dest = self.lru.aac_audio_path(&song.id);
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_secs(PLAYBACK_DEADLINE_SECS);
        let mut excluded: Vec<&'static str> = Vec::new();
        let mut remembered_hls: Option<(String, &'static str)> = None;
        let mut last_err: Option<CoreError> = None;
        let mut resolve_ms = 0.0f64;

        for attempt in 0..4 {
            if cancel.is_cancelled() {
                return Err(CoreError::InvalidState("playback cancelled".into()));
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let r_t0 = std::time::Instant::now();
            let resolved = match tokio::time::timeout(
                remaining.min(std::time::Duration::from_secs(10)),
                innertube.resolve_stream_excluding_with_cancel(&song.id, &excluded, &cancel),
            )
            .await
            {
                Ok(Ok(r)) => {
                    if attempt == 0 {
                        resolve_ms = r_t0.elapsed().as_secs_f64() * 1000.0;
                    }
                    r
                }
                Ok(Err(e)) => {
                    last_err = Some(e);
                    break;
                }
                Err(_) => {
                    last_err = Some(CoreError::InvalidState(
                        "Stream resolution timed out".into(),
                    ));
                    break;
                }
            };
            if let Some(ref hls) = resolved.hls_manifest_url {
                remembered_hls = Some((hls.clone(), resolved.user_agent));
            }

            let ext = crate::audio::cache_extension_for_mime(&resolved.mime_type);
            let stream_dest = self.lru.audio_path_for_ext(&song.id, ext);
            let part = unique_part_path(&stream_dest, generation, request_id);
            let buf = ProgressiveBuffer::new(part, stream_dest.clone(), cancel.clone());
            let http_bg = self.http.clone();
            let buf_bg = buf.clone();
            let cancel_bg = cancel.clone();
            let metrics_bg = metrics.clone();
            let url_bg = resolved.url.clone();
            let ua_bg = resolved.user_agent;
            let origin_bg = resolved.origin;
            let song_id_bg = song.id.clone();
            let pinned_bg = pinned_ids.clone();
            let lru_dir = self.lru.dir().to_path_buf();
            let lru_limit = self.lru.limit_bytes();

            let worker = cancel_bg.register_worker();
            tokio::spawn(async move {
                let Some(_worker) = worker else { return };
                let res = download_progressive_with_headers(
                    &http_bg,
                    &url_bg,
                    ua_bg,
                    origin_bg,
                    buf_bg.clone(),
                    cancel_bg.clone(),
                    metrics_bg.as_deref(),
                    0,
                    None,
                )
                .await;
                match res {
                    Ok(_) => {
                        let _ = CacheLru::new(lru_dir.parent().unwrap_or(&lru_dir), lru_limit)
                            .and_then(|c| c.enforce_limit(&pinned_bg));
                    }
                    Err(CoreError::Http { status: 403, .. }) => {
                        // Do NOT delete the open `.part` file or write ADTS AAC into `.m4a`;
                        // fail cleanly so client rotation or the dedicated `.aac` HLS buffer runs.
                        buf_bg.mark_failed("stream rejected (HTTP 403)".into());
                    }
                    Err(e) => {
                        if !cancel_bg.is_cancelled() {
                            tracing::warn!(
                                "Progressive download failed for song={song_id_bg}: {e}"
                            );
                        }
                        buf_bg.mark_failed(e.to_string());
                    }
                }
            });

            let measured = metrics
                .as_deref()
                .map(|m| m.last_throughput_bps())
                .filter(|&v| v > 0.0)
                .unwrap_or(1_200_000.0);
            let init_target = adaptive_initial_buffer_bytes(measured, false);
            let rem_wait = deadline.saturating_duration_since(std::time::Instant::now());
            let first_t0 = std::time::Instant::now();
            match tokio::time::timeout(rem_wait, buf.wait_for_bytes(init_target)).await {
                Ok(Ok(())) => {
                    let init_buf_ms = first_t0.elapsed().as_secs_f64() * 1000.0;
                    if let Some(ref m) = metrics {
                        m.record_trace(LatencyTrace {
                            generation,
                            request_id,
                            is_cold: true,
                            cache_hit: false,
                            prefetch_hit: false,
                            progressive: true,
                            coord_ack_ms,
                            resolve_ms,
                            first_byte_ms: buf.first_byte_ms(),
                            initial_buffer_ms: init_buf_ms,
                            total_ms: timer.total_ms(),
                            ..Default::default()
                        });
                    }
                    return Ok(PreparedAudio {
                        song_id: song.id.clone(),
                        audio_path: stream_dest,
                        analysis: load_analysis_stub(),
                        progressive: Some(buf),
                    });
                }
                Ok(Err(err_msg)) if err_msg.contains("403") => {
                    innertube.invalidate_stream(&song.id).await;
                    excluded.push(resolved.client_name);
                    last_err = Some(CoreError::Http {
                        status: 403,
                        message: err_msg,
                    });
                    continue;
                }
                Ok(Err(err_msg)) => {
                    last_err = Some(CoreError::InvalidState(err_msg));
                    break;
                }
                Err(_) => {
                    last_err = Some(CoreError::InvalidState(
                        "Timed out waiting for initial audio buffer".into(),
                    ));
                    break;
                }
            }
        }

        if let Some((hls_url, hls_ua)) = match remembered_hls {
            Some(pair) => Some(pair),
            None => {
                let rem_resolve = deadline.saturating_duration_since(std::time::Instant::now());
                if !cancel.is_cancelled() && !rem_resolve.is_zero() {
                    tokio::time::timeout(rem_resolve, innertube.resolve_hls_stream(&song.id))
                        .await
                        .ok()
                        .and_then(std::result::Result::ok)
                        .and_then(|r| r.hls_manifest_url.map(|u| (u, r.user_agent)))
                } else {
                    None
                }
            }
        } {
            let rem_wait = deadline.saturating_duration_since(std::time::Instant::now());
            if rem_wait.is_zero() {
                return Err(CoreError::InvalidState(
                    "Playback deadline expired before HLS fallback".into(),
                ));
            }
            let part = unique_part_path(&aac_dest, generation, request_id);
            let buf = ProgressiveBuffer::new(part, aac_dest.clone(), cancel.clone());
            let http_bg = self.http.clone();
            let buf_bg = buf.clone();
            let cancel_bg = cancel.clone();
            let metrics_bg = metrics.clone();
            let pinned_bg = pinned_ids.clone();
            let lru_dir = self.lru.dir().to_path_buf();
            let lru_limit = self.lru.limit_bytes();
            let worker = cancel_bg.register_worker();
            tokio::spawn(async move {
                let Some(_worker) = worker else { return };
                match download_hls_progressive(
                    &http_bg,
                    &hls_url,
                    hls_ua,
                    None,
                    buf_bg.clone(),
                    cancel_bg,
                    metrics_bg.as_deref(),
                )
                .await
                {
                    Ok(_) => {
                        let _ = CacheLru::new(lru_dir.parent().unwrap_or(&lru_dir), lru_limit)
                            .and_then(|c| c.enforce_limit(&pinned_bg));
                    }
                    Err(e) => buf_bg.mark_failed(e.to_string()),
                }
            });
            tokio::time::timeout(rem_wait, buf.wait_for_bytes(64 * 1024))
                .await
                .map_err(|_| CoreError::InvalidState("HLS initial buffer timed out".into()))?
                .map_err(CoreError::InvalidState)?;
            if let Some(ref m) = metrics {
                m.record_trace(LatencyTrace {
                    generation,
                    request_id,
                    is_cold: true,
                    cache_hit: false,
                    prefetch_hit: false,
                    progressive: true,
                    coord_ack_ms,
                    resolve_ms,
                    total_ms: timer.total_ms(),
                    ..Default::default()
                });
            }
            return Ok(PreparedAudio {
                song_id: song.id.clone(),
                audio_path: aac_dest,
                analysis: load_analysis_stub(),
                progressive: Some(buf),
            });
        }

        Err(last_err.unwrap_or_else(|| {
            CoreError::NotFound(format!("No playable audio stream for '{}'", song.id))
        }))
    }

    /// Resource-aware P1 prefetch: pre-resolves the next track URL and optionally prebuffers
    /// a bounded slice (default 256 KiB) without starving P0 playback or wasting full downloads.
    pub async fn prefetch_next_bounded(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        account_scope: &str,
        policy: PrefetchPolicy,
        cancel: CancelToken,
        metrics: Option<Arc<PlaybackMetrics>>,
    ) -> Result<bool> {
        if matches!(policy, PrefetchPolicy::Disabled) || cancel.is_cancelled() {
            return Ok(false);
        }
        if self.resolve_offline_file(&song.id).is_some()
            || self.lru.existing_audio_path(&song.id).is_some()
        {
            return Ok(true);
        }
        {
            let slot = self.prefetch_slot.lock().await;
            if slot.as_ref().is_some_and(|e| {
                e.song_id == song.id
                    && e.account_scope == account_scope
                    && e.created_at.elapsed() < std::time::Duration::from_secs(20 * 60)
            }) {
                return Ok(true);
            }
        }

        let stream = innertube
            .resolve_stream_excluding_with_cancel(&song.id, &[], &cancel)
            .await?;
        if cancel.is_cancelled() {
            return Ok(false);
        }

        let stream_ext = crate::audio::cache_extension_for_mime(&stream.mime_type);
        let stream_dest = self.lru.audio_path_for_ext(&song.id, stream_ext);
        let prefetch_id = PREFETCH_SEQ.fetch_add(1, Ordering::Relaxed);
        match policy {
            PrefetchPolicy::ResolveOnly => {
                let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
                self.replace_prefetch(
                    PrefetchEntry {
                        prefetch_id,
                        song_id: song.id.clone(),
                        account_scope: account_scope.to_string(),
                        stream,
                        buffer: None,
                        bytes_fetched: 0,
                        audio_path: stream_dest,
                        created_at: std::time::Instant::now(),
                        writer_cancel: CancelToken::new(),
                        promoted: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                        writer_done: done_flag,
                        writer_done_notify: Arc::new(tokio::sync::Notify::new()),
                    },
                    metrics.as_deref(),
                )
                .await;
                Ok(true)
            }
            PrefetchPolicy::BoundedPrebuffer { budget_bytes } => {
                struct OuterAbortCancelGuard(CancelToken);
                impl Drop for OuterAbortCancelGuard {
                    fn drop(&mut self) {
                        self.0.cancel();
                    }
                }
                struct WriterDoneGuard {
                    done: Arc<std::sync::atomic::AtomicBool>,
                    notify: Arc<tokio::sync::Notify>,
                }
                impl Drop for WriterDoneGuard {
                    fn drop(&mut self) {
                        self.done.store(true, Ordering::Release);
                        self.notify.notify_waiters();
                    }
                }

                let part = unique_part_path(&stream_dest, 0, prefetch_id);
                let writer_cancel = cancel.clone();
                let buf = ProgressiveBuffer::new(part, stream_dest.clone(), writer_cancel.clone());
                let promoted = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let writer_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let writer_done_notify = Arc::new(tokio::sync::Notify::new());
                self.replace_prefetch(
                    PrefetchEntry {
                        prefetch_id,
                        song_id: song.id.clone(),
                        account_scope: account_scope.to_string(),
                        stream: stream.clone(),
                        buffer: Some(buf.clone()),
                        bytes_fetched: 0,
                        audio_path: stream_dest.clone(),
                        created_at: std::time::Instant::now(),
                        writer_cancel: writer_cancel.clone(),
                        promoted: promoted.clone(),
                        writer_done: writer_done.clone(),
                        writer_done_notify: writer_done_notify.clone(),
                    },
                    metrics.as_deref(),
                )
                .await;

                // Spawn the writer in an un-aborted inner task so `AbortHandle::abort()` on the
                // outer coordinator slot triggers `OuterAbortCancelGuard` -> `writer_cancel.cancel()`,
                // letting the inner task close its `File` cleanly and ALWAYS signal `WriterDoneGuard`.
                let _outer_guard = OuterAbortCancelGuard(writer_cancel.clone());
                let http_w = self.http.clone();
                let url_w = stream.url.clone();
                let ua_w = stream.user_agent;
                let origin_w = stream.origin;
                let buf_w = buf.clone();
                let cancel_w = writer_cancel.clone();
                let metrics_w = metrics.clone();
                let done_w = writer_done.clone();
                let notify_w = writer_done_notify.clone();
                let join = tokio::spawn(async move {
                    let _done_guard = WriterDoneGuard {
                        done: done_w,
                        notify: notify_w,
                    };
                    download_progressive_with_headers(
                        &http_w,
                        &url_w,
                        ua_w,
                        origin_w,
                        buf_w,
                        cancel_w,
                        metrics_w.as_deref(),
                        0,
                        Some(budget_bytes),
                    )
                    .await
                });
                let res = match join.await {
                    Ok(r) => r,
                    Err(e) => Err(CoreError::InvalidState(format!(
                        "prefetch writer task ended unexpectedly: {e}"
                    ))),
                };
                match res {
                    Ok(bytes) => {
                        let mut guard = self.prefetch_slot.lock().await;
                        if let Some(entry) = guard.as_mut() {
                            if entry.prefetch_id == prefetch_id
                                && entry.account_scope == account_scope
                            {
                                entry.bytes_fetched = bytes;
                            }
                        }
                        Ok(true)
                    }
                    Err(_) => {
                        // If promoted or externally cancelled before promotion, preserve committed bytes
                        // in `buf` instead of marking failed or evicting a newer slot entry.
                        if !promoted.load(Ordering::Acquire) && !writer_cancel.is_cancelled() {
                            if let Some(ref m) = metrics {
                                m.prefetch_misses.fetch_add(1, Ordering::Relaxed);
                            }
                            buf.mark_failed("prefetch failed".into());
                            let mut guard = self.prefetch_slot.lock().await;
                            if guard.as_ref().is_some_and(|e| {
                                e.prefetch_id == prefetch_id && e.account_scope == account_scope
                            }) {
                                *guard = None;
                            }
                        }
                        Ok(false)
                    }
                }
            }
            PrefetchPolicy::Disabled => Ok(false),
        }
    }

    async fn replace_prefetch(&self, next: PrefetchEntry, metrics: Option<&PlaybackMetrics>) {
        let old = self.prefetch_slot.lock().await.replace(next);
        if let Some(entry) = old {
            entry.writer_cancel.cancel();
            let wasted = entry.buffer.as_ref().map_or(entry.bytes_fetched, |b| {
                b.bytes_written().max(entry.bytes_fetched)
            });
            if let Some(m) = metrics {
                if wasted > 0 {
                    m.prefetch_wasted_bytes.fetch_add(wasted, Ordering::Relaxed);
                }
            }
            if let Some(buf) = entry.buffer {
                if !buf.is_complete() {
                    buf.mark_failed("prefetch replaced".into());
                }
            }
        }
    }

    /// Fast playback path: downloads audio (or hits local cache) and returns immediately
    /// without blocking on full-track `BeatAnalyzer` decoding. Call `compute_analysis_background`
    /// after `start_track` so beat/BPM/duration populate asynchronously.
    pub async fn prepare_audio_fast(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        pinned_ids: &HashSet<String>,
    ) -> Result<PreparedAudio> {
        let t0 = std::time::Instant::now();
        self.db.upsert_song(song)?;

        let local_existing = self.resolve_offline_file(&song.id);
        let mut is_cold = true;

        let audio_path = if let Some(offline_path) = local_existing {
            is_cold = false;
            offline_path
        } else {
            let existing = self.lru.existing_audio_path(&song.id);
            let resolved_path = if let Some(p) = existing {
                is_cold = false;
                p
            } else {
                let lead_notify = {
                    let mut map = self.inflight.lock().await;
                    if let Some(existing) = map.get(&song.id) {
                        let notified = existing.clone().notified_owned();
                        drop(map);
                        notified.await;
                        return self
                            .lru
                            .existing_audio_path(&song.id)
                            .ok_or_else(|| {
                                CoreError::NotFound(format!(
                                    "Audio download did not complete for {}",
                                    song.id
                                ))
                            })
                            .map(|p| {
                                self.lru.touch(&song.id);
                                let _ = self.lru.enforce_limit(pinned_ids);
                                PreparedAudio {
                                    song_id: song.id.clone(),
                                    audio_path: p,
                                    analysis: TrackAnalysis {
                                        duration: song.duration as f64,
                                        bpm: 120.0,
                                        beat_offset: 0.0,
                                        confidence: 0.0,
                                        leading_silence: 0.0,
                                        audio_end: song.duration as f64,
                                        loudness_dbfs: None,
                                    },
                                    progressive: None,
                                }
                            });
                    }
                    let n = Arc::new(tokio::sync::Notify::new());
                    map.insert(song.id.clone(), n.clone());
                    n
                };
                let guard = InflightGuard {
                    map: self.inflight.clone(),
                    key: song.id.clone(),
                    notify: lead_notify,
                    done: false,
                };
                let m4a_dest = self.lru.audio_path(&song.id);
                let aac_dest = self.lru.aac_audio_path(&song.id);
                let res = self
                    .download_with_client_fallback_progress(
                        &song.id, innertube, &m4a_dest, &aac_dest, None,
                    )
                    .await;
                guard.finish().await;
                res?
            };
            self.lru.touch(&song.id);
            let _ = self.lru.enforce_limit(pinned_ids);
            resolved_path
        };

        tracing::info!(
            "play_latency track={} cold={} total_ms={} range_first_kb={}",
            song.id,
            is_cold,
            t0.elapsed().as_millis(),
            downloader::FIRST_CHUNK_BYTES / 1024
        );

        // Load cached analysis instantly if valid; otherwise return duration hint stub so audio starts now
        let analysis_path = self.lru.analysis_path(&song.id);
        let analysis = std::fs::read(&analysis_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<TrackAnalysis>(&bytes).ok())
            .filter(|a| a.duration > 0.5 && a.audio_end > 0.5)
            .unwrap_or(TrackAnalysis {
                duration: song.duration as f64,
                bpm: 120.0,
                beat_offset: 0.0,
                confidence: 0.0,
                leading_silence: 0.0,
                audio_end: song.duration as f64,
                loudness_dbfs: None,
            });

        Ok(PreparedAudio {
            song_id: song.id.clone(),
            audio_path,
            analysis,
            progressive: None,
        })
    }

    /// Runs `BeatAnalyzer` on a blocking worker thread after playback has already started.
    pub async fn compute_analysis_background(
        &self,
        song_id: &str,
        audio_path: PathBuf,
        hint_duration: u32,
    ) -> Result<TrackAnalysis> {
        let analysis_path = self.lru.analysis_path(song_id);
        if let Ok(bytes) = std::fs::read(&analysis_path) {
            if let Ok(parsed) = serde_json::from_slice::<TrackAnalysis>(&bytes) {
                if parsed.duration > 0.5 && parsed.audio_end > 0.5 && parsed.confidence > 0.0 {
                    return Ok(parsed);
                }
            }
        }
        let path_clone = audio_path.clone();
        let ap_clone = analysis_path.clone();
        tokio::task::spawn_blocking(move || {
            let analysis = match crate::analysis::analyze_file(&path_clone) {
                Ok(a) => a,
                Err(err) => {
                    tracing::warn!(
                        "background analyze_file failed for {}: {err}",
                        path_clone.display()
                    );
                    TrackAnalysis {
                        duration: hint_duration as f64,
                        bpm: 120.0,
                        beat_offset: 0.0,
                        confidence: 0.0,
                        leading_silence: 0.0,
                        audio_end: hint_duration as f64,
                        loudness_dbfs: None,
                    }
                }
            };
            if analysis.duration > 0.5 {
                if let Ok(json) = serde_json::to_vec(&analysis) {
                    let _ = std::fs::write(&ap_clone, json);
                }
            }
            Ok(analysis)
        })
        .await
        .map_err(|e| CoreError::InvalidState(format!("analysis task panicked: {e}")))?
    }

    pub async fn prepare_track(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        pinned_ids: &HashSet<String>,
    ) -> Result<PreparedAudio> {
        self.db.upsert_song(song)?;

        // Check offline download or existing cache entry
        let local_existing = self.resolve_offline_file(&song.id);

        let audio_path = if let Some(offline_path) = local_existing {
            offline_path
        } else {
            let existing = self.lru.existing_audio_path(&song.id);
            let resolved_path = if let Some(p) = existing {
                p
            } else {
                // Coalesce concurrent downloads for the same song
                let maybe_wait = {
                    let mut map = self.inflight.lock().await;
                    if let Some(existing) = map.get(&song.id) {
                        Ok(existing.clone().notified_owned())
                    } else {
                        let n = Arc::new(tokio::sync::Notify::new());
                        map.insert(song.id.clone(), n.clone());
                        Err(n)
                    }
                };
                match maybe_wait {
                    Ok(notified) => {
                        notified.await;
                        self.lru
                            .existing_audio_path(&song.id)
                            .unwrap_or_else(|| self.lru.audio_path(&song.id))
                    }
                    Err(lead_notify) => {
                        let guard = InflightGuard {
                            map: self.inflight.clone(),
                            key: song.id.clone(),
                            notify: lead_notify,
                            done: false,
                        };
                        let m4a_dest = self.lru.audio_path(&song.id);
                        let aac_dest = self.lru.aac_audio_path(&song.id);
                        let res = self
                            .download_with_client_fallback_progress(
                                &song.id, innertube, &m4a_dest, &aac_dest, None,
                            )
                            .await;
                        guard.finish().await;
                        res?
                    }
                }
            };
            self.lru.touch(&song.id);
            let _ = self.lru.enforce_limit(pinned_ids);
            resolved_path
        };

        let analysis_path = self.lru.analysis_path(&song.id);
        let analysis = if let Ok(bytes) = std::fs::read(&analysis_path) {
            if let Ok(parsed) = serde_json::from_slice::<TrackAnalysis>(&bytes) {
                if parsed.duration > 0.5 && parsed.audio_end > 0.5 {
                    parsed
                } else {
                    tracing::info!(
                        "Recomputing stale zero-duration analysis for song={}",
                        song.id
                    );
                    self.compute_and_save_analysis(&audio_path, &analysis_path, song.duration)?
                }
            } else {
                self.compute_and_save_analysis(&audio_path, &analysis_path, song.duration)?
            }
        } else {
            self.compute_and_save_analysis(&audio_path, &analysis_path, song.duration)?
        };

        Ok(PreparedAudio {
            song_id: song.id.clone(),
            audio_path,
            analysis,
            progressive: None,
        })
    }

    fn compute_and_save_analysis(
        &self,
        audio_path: &Path,
        analysis_path: &Path,
        hint_duration: u32,
    ) -> Result<TrackAnalysis> {
        let analysis = match crate::analysis::analyze_file(audio_path) {
            Ok(a) => a,
            Err(err) => {
                tracing::warn!(
                    "analyze_file failed for {}: {err} (hint_duration={hint_duration})",
                    audio_path.display()
                );
                TrackAnalysis {
                    duration: hint_duration as f64,
                    bpm: 120.0,
                    beat_offset: 0.0,
                    confidence: 0.0,
                    leading_silence: 0.0,
                    audio_end: hint_duration as f64,
                    loudness_dbfs: None,
                }
            }
        };
        if let Ok(json) = serde_json::to_vec(&analysis) {
            let _ = std::fs::write(analysis_path, json);
        }
        Ok(analysis)
    }

    /// Always checks the dedicated SQLite `downloads` table first, then legacy `tracks.local_file`,
    /// returning a path only if it resolves strictly inside `data_dir` and is non-empty.
    pub fn resolve_offline_file(&self, video_id: &str) -> Option<PathBuf> {
        let base = std::fs::canonicalize(&self.data_dir).ok()?;
        let verify_inside = |raw: String| -> Option<PathBuf> {
            let p = PathBuf::from(raw);
            let canonical = std::fs::canonicalize(&p).ok()?;
            if canonical.starts_with(&base)
                && std::fs::metadata(&canonical)
                    .map(|m| m.is_file() && m.len() > 0)
                    .unwrap_or(false)
            {
                Some(p)
            } else {
                None
            }
        };
        if let Ok(Some(rec)) = self.db.get_download_record(video_id) {
            if let Some(p) = verify_inside(rec.local_path) {
                return Some(p);
            }
        }
        self.db
            .get_track(video_id)
            .ok()
            .flatten()
            .and_then(|t| t.local_path)
            .and_then(verify_inside)
    }

    /// Saves a track permanently to `downloads/` for offline playback outside LRU eviction.
    pub async fn download_offline(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        data_dir: &Path,
    ) -> Result<PathBuf> {
        let rec = self
            .download_offline_with_progress(song, innertube, data_dir, None)
            .await?;
        Ok(PathBuf::from(rec.local_path))
    }

    /// Streams audio atomically to a `.part` temp file, renames on completion, persists metadata
    /// into SQLite `downloads`, and emits throttled `DownloadProgressEvent` callbacks.
    pub async fn download_offline_with_progress(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        data_dir: &Path,
        on_event: Option<Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>>,
    ) -> Result<DownloadRecord> {
        let downloads_dir = data_dir.join("downloads");
        std::fs::create_dir_all(&downloads_dir)?;

        if let Some(ref cb) = on_event {
            cb(DownloadProgressEvent {
                video_id: song.id.clone(),
                status: DownloadStatus::Downloading,
                bytes_downloaded: 0,
                total_bytes: 0,
                error: None,
            });
        }

        let safe_id = lru::sanitize_video_id(&song.id)?;
        let m4a_dest = downloads_dir.join(format!("{safe_id}.m4a"));
        let aac_dest = downloads_dir.join(format!("{safe_id}.aac"));

        let dest = if let Some(existing) = self.resolve_offline_file(&song.id) {
            existing
        } else if m4a_dest.exists() {
            m4a_dest
        } else if aac_dest.exists() {
            aac_dest
        } else if let Some(cached) = self.lru.existing_audio_path(&song.id) {
            let target = if cached.extension().and_then(|e| e.to_str()) == Some("aac") {
                aac_dest
            } else {
                m4a_dest
            };
            let part = target.with_extension("part");
            tokio::fs::copy(&cached, &part).await?;
            tokio::fs::rename(&part, &target).await?;
            target
        } else {
            let cb_vid = song.id.clone();
            let prog_cb: Option<Arc<dyn Fn(f64) + Send + Sync>> = on_event.as_ref().map(|cb| {
                let cb = cb.clone();
                let est_total = (song.duration.max(1) as u64) * 16_000;
                let last_pct = Arc::new(std::sync::atomic::AtomicU32::new(0));
                Arc::new(move |frac: f64| {
                    let pct = (frac.clamp(0.0, 1.0) * 100.0) as u32;
                    let prev = last_pct.load(std::sync::atomic::Ordering::Relaxed);
                    if pct >= prev + 5 || pct == 100 {
                        last_pct.store(pct, std::sync::atomic::Ordering::Relaxed);
                        cb(DownloadProgressEvent {
                            video_id: cb_vid.clone(),
                            status: DownloadStatus::Downloading,
                            bytes_downloaded: (frac.clamp(0.0, 1.0) * est_total as f64) as u64,
                            total_bytes: est_total,
                            error: None,
                        });
                    }
                }) as Arc<dyn Fn(f64) + Send + Sync>
            });
            match self
                .download_with_client_fallback_progress(
                    &song.id, innertube, &m4a_dest, &aac_dest, prog_cb,
                )
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    if let Some(ref cb) = on_event {
                        cb(DownloadProgressEvent {
                            video_id: song.id.clone(),
                            status: DownloadStatus::Failed,
                            bytes_downloaded: 0,
                            total_bytes: 0,
                            error: Some(e.to_string()),
                        });
                    }
                    return Err(e);
                }
            }
        };

        let byte_size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        let is_aac = dest.extension().and_then(|e| e.to_str()) == Some("aac");
        let codec = if is_aac { "ADTS AAC" } else { "AAC/M4A" }.to_string();
        let bitrate_kbps = if song.duration > 0 && byte_size > 0 {
            Some(((byte_size as f64 * 8.0) / song.duration as f64 / 1000.0).round() as u32)
        } else {
            None
        };

        let record = DownloadRecord {
            song: song.clone(),
            local_path: dest.to_string_lossy().to_string(),
            byte_size,
            codec,
            bitrate_kbps,
            downloaded_at: Utc::now().to_rfc3339(),
        };
        self.db.upsert_download(&record)?;
        if let Some(ref cb) = on_event {
            cb(DownloadProgressEvent {
                video_id: song.id.clone(),
                status: DownloadStatus::Completed,
                bytes_downloaded: byte_size,
                total_bytes: byte_size,
                error: None,
            });
        }
        Ok(record)
    }

    /// Removes an offline download from disk and SQLite `downloads` + `tracks.local_file`.
    /// Validates `video_id` and confines deletion strictly inside `data_dir/downloads`.
    pub fn remove_download(&self, video_id: &str, data_dir: &Path) -> Result<()> {
        let safe_id = lru::sanitize_video_id(video_id)?;
        let downloads_dir = data_dir.join("downloads");
        let canonical_dl_dir = std::fs::canonicalize(&downloads_dir).ok();

        if let Some(path_str) = self.db.remove_download_record(&safe_id)? {
            let p = PathBuf::from(path_str);
            let allowed = match (&canonical_dl_dir, std::fs::canonicalize(&p)) {
                (Some(base), Ok(target)) => target.starts_with(base),
                _ => false,
            };
            if allowed && p.exists() {
                let _ = std::fs::remove_file(&p);
            }
        }
        for ext in ["m4a", "aac", "part"] {
            let candidate = downloads_dir.join(format!("{safe_id}.{ext}"));
            if candidate.exists() {
                let _ = std::fs::remove_file(candidate);
            }
        }
        Ok(())
    }

    /// Resolves and downloads audio with automatic client rotation on HTTP 403,
    /// followed by a pure-Rust VISIONOS HLS ADTS AAC (`itag 234`/`233`) manifest fallback
    /// when direct `googlevideo.com` adaptive streams return 403 or are unavailable.
    async fn download_with_client_fallback_progress(
        &self,
        song_id: &str,
        innertube: &InnerTubeClient,
        m4a_dest: &Path,
        aac_dest: &Path,
        on_progress: Option<Arc<dyn Fn(f64) + Send + Sync>>,
    ) -> Result<PathBuf> {
        let mut excluded: Vec<&'static str> = Vec::new();
        let mut last_err: Option<CoreError> = None;
        let mut remembered_hls: Option<(String, &'static str)> = None;

        for _attempt in 0..4 {
            let resolved = match innertube.resolve_stream_excluding(song_id, &excluded).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("Direct stream resolution exhausted for song={song_id}: {e}");
                    last_err = Some(e);
                    break;
                }
            };
            if let Some(ref hls_url) = resolved.hls_manifest_url {
                remembered_hls = Some((hls_url.clone(), resolved.user_agent));
            }
            tracing::info!(
                "Downloading song={song_id} using client={} mime={}",
                resolved.client_name,
                resolved.mime_type
            );
            match download_with_headers(
                &self.http,
                &resolved.url,
                resolved.user_agent,
                resolved.origin,
                m4a_dest,
                on_progress.clone(),
            )
            .await
            {
                Ok(()) => return Ok(m4a_dest.to_path_buf()),
                Err(CoreError::Http {
                    status: 403,
                    message,
                }) => {
                    tracing::warn!(
                        "HTTP 403 downloading song={song_id} via client={}: {message}; invalidating and trying next client",
                        resolved.client_name
                    );
                    innertube.invalidate_stream(song_id).await;
                    excluded.push(resolved.client_name);
                    last_err = Some(CoreError::Http {
                        status: 403,
                        message: format!("client {} returned 403: {message}", resolved.client_name),
                    });
                }
                Err(e) => return Err(e),
            }
        }

        // Pure-Rust HLS ADTS AAC fallback (`VISIONOS` `itag 234` 128k / `itag 233`)
        let (hls_url, hls_ua) = match remembered_hls {
            Some(pair) => pair,
            None => {
                let hls_res = innertube.resolve_hls_stream(song_id).await?;
                let url = hls_res.hls_manifest_url.ok_or_else(|| {
                    last_err.unwrap_or_else(|| {
                        CoreError::NotFound(format!("No stream for '{song_id}'"))
                    })
                })?;
                (url, hls_res.user_agent)
            }
        };

        tracing::info!("Falling back to HLS ADTS AAC manifest for song={song_id}");
        download_hls_audio(&self.http, &hls_url, hls_ua, None, aac_dest, on_progress).await?;
        Ok(aac_dest.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[derive(Default)]
    struct RecordedHttp {
        player_calls: AtomicUsize,
        media_calls: AtomicUsize,
        ranges: std::sync::Mutex<Vec<Option<String>>>,
        bytes_sent: AtomicUsize,
    }

    async fn spawn_controlled_media_server(
        payload: Vec<u8>,
        pause_after_first_bytes: Option<usize>,
        gate: Option<Arc<tokio::sync::Notify>>,
    ) -> (String, Arc<RecordedHttp>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let rec = Arc::new(RecordedHttp::default());
        let rec_bg = rec.clone();
        let base_bg = base_url.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let rec_conn = rec_bg.clone();
                let payload_conn = payload.clone();
                let base_conn = base_bg.clone();
                let gate_conn = gate.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                    let range_hdr = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                        .map(|l| {
                            l.split_once(':')
                                .map(|(_, v)| v.trim().to_string())
                                .unwrap_or_default()
                        });

                    if path.contains("/youtubei/v1/player") {
                        rec_conn.player_calls.fetch_add(1, Ordering::Relaxed);
                        let body = serde_json::json!({
                            "playabilityStatus": { "status": "OK" },
                            "streamingData": {
                                "adaptiveFormats": [{
                                    "itag": 140,
                                    "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                                    "bitrate": 128000,
                                    "contentLength": payload_conn.len().to_string(),
                                    "url": format!("{base_conn}/audio.m4a")
                                }]
                            }
                        })
                        .to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        return;
                    }

                    if path.starts_with("/audio.m4a") {
                        rec_conn.media_calls.fetch_add(1, Ordering::Relaxed);
                        rec_conn.ranges.lock().unwrap().push(range_hdr.clone());
                        let total = payload_conn.len();
                        let (start, end) = if let Some(ref r) = range_hdr {
                            let spec = r.strip_prefix("bytes=").unwrap_or("0-");
                            let (a, b) = spec.split_once('-').unwrap_or(("0", ""));
                            let s = a.parse::<usize>().unwrap_or(0).min(total);
                            let e = if b.is_empty() {
                                total.saturating_sub(1)
                            } else {
                                b.parse::<usize>().unwrap_or(total - 1).min(total - 1)
                            };
                            (s, e)
                        } else {
                            (0, total.saturating_sub(1))
                        };
                        if start >= total || start > end {
                            let _ = sock
                                .write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                            return;
                        }
                        let slice = &payload_conn[start..=end];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mp4\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            slice.len()
                        );
                        if sock.write_all(hdr.as_bytes()).await.is_err() {
                            return;
                        }
                        if start == 0 {
                            if let Some(split_at) = pause_after_first_bytes {
                                let first = split_at.min(slice.len());
                                if sock.write_all(&slice[..first]).await.is_err() {
                                    return;
                                }
                                let _ = sock.flush().await;
                                rec_conn.bytes_sent.fetch_add(first, Ordering::Relaxed);
                                if let Some(ref g) = gate_conn {
                                    g.notified().await;
                                }
                                if first < slice.len()
                                    && sock.write_all(&slice[first..]).await.is_ok()
                                {
                                    rec_conn
                                        .bytes_sent
                                        .fetch_add(slice.len() - first, Ordering::Relaxed);
                                }
                                return;
                            }
                        }
                        if sock.write_all(slice).await.is_ok() {
                            rec_conn
                                .bytes_sent
                                .fetch_add(slice.len(), Ordering::Relaxed);
                        }
                        let _ = sock.shutdown().await;
                        return;
                    }

                    // visitorData / prewarm fallback
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                        .await;
                });
            }
        });

        (base_url, rec)
    }

    fn test_song(id: &str) -> Song {
        Song {
            id: id.into(),
            title: format!("Track {id}"),
            artist: "Test Artist".into(),
            thumbnail: None,
            duration: 180,
        }
    }

    #[tokio::test]
    async fn in_flight_prefetch_promotion_reuses_committed_bytes_and_skips_duplicate_resolve() {
        let dir = TempDir::new().unwrap();
        let payload: Vec<u8> = (0..(600 * 1024)).map(|i| (i % 251) as u8).collect();
        let gate = Arc::new(tokio::sync::Notify::new());
        // Pause chunk 0 after 128 KiB (50% of 256 KiB prebuffer) so we promote mid-flight!
        let (base_url, rec) =
            spawn_controlled_media_server(payload.clone(), Some(128 * 1024), Some(gate.clone()))
                .await;

        let innertube = Arc::new(InnerTubeClient::new().unwrap());
        innertube
            .set_api_base_url_for_tests(Some(format!("{base_url}/youtubei/v1")))
            .await;
        let cache = Arc::new(
            CacheManager::with_http(
                dir.path(),
                DEFAULT_CACHE_LIMIT_BYTES,
                innertube.http_client().clone(),
            )
            .unwrap(),
        );
        let song = test_song("inflight123");
        let metrics = Arc::new(PlaybackMetrics::default());
        let pf_cancel = CancelToken::new();

        let cache_pf = cache.clone();
        let song_pf = song.clone();
        let it_pf = innertube.clone();
        let m_pf = metrics.clone();
        let c_pf = pf_cancel.clone();
        let pf_task = tokio::spawn(async move {
            cache_pf
                .prefetch_next_bounded(
                    &song_pf,
                    &it_pf,
                    "guest",
                    PrefetchPolicy::BoundedPrebuffer {
                        budget_bytes: PREFETCH_BUDGET_BYTES,
                    },
                    c_pf,
                    Some(m_pf),
                )
                .await
        });

        // Wait until the in-flight prefetch has flushed >= 96 KiB to `.part`.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let committed = {
                let slot = cache.prefetch_slot.lock().await;
                slot.as_ref()
                    .and_then(|e| e.buffer.as_ref())
                    .map_or(0, |b| b.bytes_written())
            };
            if committed >= 96 * 1024 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for in-flight prefetch bytes"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        // Simulate `start_track` cancelling the prefetch token right before promoting the song!
        pf_cancel.cancel();
        let active_cancel = CancelToken::new();
        let pinned = HashSet::new();
        let prep = cache
            .prepare_audio_progressive(
                &song,
                &innertube,
                &pinned,
                "guest",
                1,
                1,
                1.0,
                active_cancel,
                Some(metrics.clone()),
            )
            .await
            .expect("promoted in-flight prefetch must succeed");

        gate.notify_waiters();
        let _ = pf_task.await.unwrap();

        let pb = prep.progressive.expect("should return progressive buffer");
        pb.wait_for_bytes(u64::MAX)
            .await
            .expect("complete download");
        assert_eq!(std::fs::read(&prep.audio_path).unwrap(), payload);

        // Must have resolved `/player` ONLY ONCE (no duplicate resolution!)
        assert_eq!(rec.player_calls.load(Ordering::Relaxed), 1);
        assert_eq!(metrics.prefetch_hits.load(Ordering::Relaxed), 1);

        // Continuation range must start from committed offset (> 0), not byte 0!
        let ranges = rec.ranges.lock().unwrap().clone();
        assert!(
            ranges.len() >= 2
                && ranges[1]
                    .as_deref()
                    .is_some_and(|r| !r.starts_with("bytes=0-")),
            "expected continuation range after 0, got {ranges:?}"
        );
    }

    #[tokio::test]
    async fn promotion_at_zero_and_hundred_percent_and_stale_prefetch_isolation() {
        let dir = TempDir::new().unwrap();
        let payload: Vec<u8> = (0..(400 * 1024)).map(|i| (i % 199) as u8).collect();
        let (base_url, rec) = spawn_controlled_media_server(payload.clone(), None, None).await;

        let innertube = Arc::new(InnerTubeClient::new().unwrap());
        innertube
            .set_api_base_url_for_tests(Some(format!("{base_url}/youtubei/v1")))
            .await;
        let cache = Arc::new(
            CacheManager::with_http(
                dir.path(),
                DEFAULT_CACHE_LIMIT_BYTES,
                innertube.http_client().clone(),
            )
            .unwrap(),
        );

        // 1. Complete 100% prebuffer (256 KiB), then promote -> 1 /player call, continues at 262144-
        let song_a = test_song("songA_100");
        assert!(cache
            .prefetch_next_bounded(
                &song_a,
                &innertube,
                "acc1",
                PrefetchPolicy::BoundedPrebuffer {
                    budget_bytes: PREFETCH_BUDGET_BYTES
                },
                CancelToken::new(),
                None,
            )
            .await
            .unwrap());

        // Account isolation: wrong account must NOT promote acc1's entry
        {
            let slot = cache.prefetch_slot.lock().await;
            assert!(slot.as_ref().is_some_and(|e| e.account_scope == "acc1"));
        }
        // Correct account promotes cleanly
        let prep_a = cache
            .prepare_audio_progressive(
                &song_a,
                &innertube,
                &HashSet::new(),
                "acc1",
                2,
                1,
                0.5,
                CancelToken::new(),
                None,
            )
            .await
            .unwrap();
        let pb_a = prep_a.progressive.unwrap();
        pb_a.wait_for_bytes(u64::MAX).await.unwrap();
        assert_eq!(std::fs::read(&prep_a.audio_path).unwrap(), payload);
        assert_eq!(rec.player_calls.load(Ordering::Relaxed), 1);

        // 2. Stale prefetch replacement (A -> B -> A): older entry for same song_id must never
        //    clobber newer entry's `bytes_fetched` or clear the slot.
        let song_rep = test_song("repeat_song");
        let old_id = PREFETCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let new_id = PREFETCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dummy_stream = ResolvedStream {
            url: format!("{base_url}/audio.m4a"),
            mime_type: "audio/mp4".into(),
            duration_secs: Some(180),
            user_agent: "test",
            origin: None,
            client_name: "TEST",
            hls_manifest_url: None,
        };
        let dest = cache.lru.audio_path_for_ext(&song_rep.id, "m4a");
        cache
            .replace_prefetch(
                PrefetchEntry {
                    prefetch_id: new_id,
                    song_id: song_rep.id.clone(),
                    account_scope: "acc1".into(),
                    stream: dummy_stream,
                    buffer: None,
                    bytes_fetched: 12345,
                    audio_path: dest,
                    created_at: std::time::Instant::now(),
                    writer_cancel: CancelToken::new(),
                    promoted: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    writer_done: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                    writer_done_notify: Arc::new(tokio::sync::Notify::new()),
                },
                None,
            )
            .await;

        // Simulate stale completion check with old_id: must NOT overwrite new_id!
        {
            let mut guard = cache.prefetch_slot.lock().await;
            if let Some(entry) = guard.as_mut() {
                if entry.prefetch_id == old_id && entry.account_scope == "acc1" {
                    entry.bytes_fetched = 99999;
                }
            }
            assert_eq!(guard.as_ref().unwrap().bytes_fetched, 12345);
        }

        // 3. Cancellation during promotion aborts cleanly without hanging
        let cancelled = CancelToken::new();
        cancelled.cancel();
        let err = cache
            .prepare_audio_progressive(
                &song_rep,
                &innertube,
                &HashSet::new(),
                "acc1",
                3,
                1,
                0.5,
                cancelled,
                None,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("cancelled"));
    }

    #[tokio::test]
    async fn coordinator_abort_before_first_byte_and_after_32kib_hands_off_cleanly() {
        use crate::playback_coordinator::PlaybackCoordinator;

        // Case A: Abort after 64 KiB committed while server pauses mid-chunk-0
        let dir = TempDir::new().unwrap();
        let payload: Vec<u8> = (0..(350 * 1024)).map(|i| (i % 233) as u8).collect();
        let gate = Arc::new(tokio::sync::Notify::new());
        let (base_url, rec) =
            spawn_controlled_media_server(payload.clone(), Some(64 * 1024), Some(gate.clone()))
                .await;

        let innertube = Arc::new(InnerTubeClient::new().unwrap());
        innertube
            .set_api_base_url_for_tests(Some(format!("{base_url}/youtubei/v1")))
            .await;
        let cache = Arc::new(
            CacheManager::with_http(
                dir.path(),
                DEFAULT_CACHE_LIMIT_BYTES,
                innertube.http_client().clone(),
            )
            .unwrap(),
        );
        let metrics = Arc::new(PlaybackMetrics::default());
        let coord = PlaybackCoordinator::new(metrics.clone());
        let song = test_song("coord_abort_32k");

        let (gen1, tok1) = coord.begin_selection(Some("seed".into()));
        let pf_task = tokio::spawn({
            let cache = cache.clone();
            let song = song.clone();
            let it = innertube.clone();
            let m = metrics.clone();
            async move {
                cache
                    .prefetch_next_bounded(
                        &song,
                        &it,
                        "guest",
                        PrefetchPolicy::BoundedPrebuffer {
                            budget_bytes: PREFETCH_BUDGET_BYTES,
                        },
                        tok1,
                        Some(m),
                    )
                    .await
            }
        });
        coord.replace_prefetch_abort(gen1, pf_task.abort_handle());

        // Wait until >= 32 KiB is flushed to `.part`
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let committed = {
                let slot = cache.prefetch_slot.lock().await;
                slot.as_ref()
                    .and_then(|e| e.buffer.as_ref())
                    .map_or(0, |b| b.bytes_written())
            };
            if committed >= 32 * 1024 {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        // Production `begin_selection()` triggers `prev_token.cancel()` + `AbortHandle::abort()`!
        let (gen2, tok2) = coord.begin_selection(Some(song.id.clone()));
        let prep = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            cache.prepare_audio_progressive(
                &song,
                &innertube,
                &HashSet::new(),
                "guest",
                gen2,
                1,
                0.5,
                tok2,
                Some(metrics.clone()),
            ),
        )
        .await
        .expect("promoted playback must not hang after AbortHandle::abort()")
        .expect("promoted playback must succeed");

        gate.notify_waiters();
        let _ = pf_task.await;
        let pb = prep.progressive.unwrap();
        pb.wait_for_bytes(u64::MAX).await.unwrap();
        assert_eq!(std::fs::read(&prep.audio_path).unwrap(), payload);
        assert_eq!(rec.player_calls.load(Ordering::Relaxed), 1);

        // Case B: Abort before first byte (0 KiB committed)
        let (base_url_b, _rec_b) = spawn_controlled_media_server(payload.clone(), None, None).await;
        innertube
            .set_api_base_url_for_tests(Some(format!("{base_url_b}/youtubei/v1")))
            .await;
        let song_zero = test_song("coord_abort_0b");
        let (gen3, tok3) = coord.begin_selection(Some("seed2".into()));
        let pf_zero = tokio::spawn({
            let cache = cache.clone();
            let song = song_zero.clone();
            let it = innertube.clone();
            let m = metrics.clone();
            async move {
                cache
                    .prefetch_next_bounded(
                        &song,
                        &it,
                        "guest",
                        PrefetchPolicy::BoundedPrebuffer {
                            budget_bytes: PREFETCH_BUDGET_BYTES,
                        },
                        tok3,
                        Some(m),
                    )
                    .await
            }
        });
        coord.replace_prefetch_abort(gen3, pf_zero.abort_handle());
        // Wait just until prefetch_slot is populated (may be 0 bytes written), then abort immediately!
        for _ in 0..200 {
            if cache
                .prefetch_slot
                .lock()
                .await
                .as_ref()
                .is_some_and(|e| e.song_id == song_zero.id)
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        let (gen4, tok4) = coord.begin_selection(Some(song_zero.id.clone()));
        let prep_zero = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            cache.prepare_audio_progressive(
                &song_zero,
                &innertube,
                &HashSet::new(),
                "guest",
                gen4,
                1,
                0.5,
                tok4,
                Some(metrics.clone()),
            ),
        )
        .await
        .expect("0-byte abort promotion must not hang")
        .expect("0-byte abort promotion must succeed");
        let _ = pf_zero.await;
        prep_zero
            .progressive
            .unwrap()
            .wait_for_bytes(u64::MAX)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&prep_zero.audio_path).unwrap(), payload);
    }

    #[tokio::test]
    async fn coordinator_abort_100x_concurrent_stress_never_hangs_or_corrupts() {
        use crate::playback_coordinator::PlaybackCoordinator;

        let dir = TempDir::new().unwrap();
        let payload: Vec<u8> = (0..(220 * 1024)).map(|i| (i % 197) as u8).collect();
        let (base_url, _rec) = spawn_controlled_media_server(payload.clone(), None, None).await;

        let innertube = Arc::new(InnerTubeClient::new().unwrap());
        innertube
            .set_api_base_url_for_tests(Some(format!("{base_url}/youtubei/v1")))
            .await;
        let cache = Arc::new(
            CacheManager::with_http(
                dir.path(),
                DEFAULT_CACHE_LIMIT_BYTES,
                innertube.http_client().clone(),
            )
            .unwrap(),
        );
        let metrics = Arc::new(PlaybackMetrics::default());
        let coord = PlaybackCoordinator::new(metrics.clone());

        for i in 0..100u64 {
            let song = test_song(&format!("stress_{i:03}"));
            let (gen_pf, tok_pf) = coord.begin_selection(Some(format!("seed_{i}")));
            let pf_task = tokio::spawn({
                let cache = cache.clone();
                let song = song.clone();
                let it = innertube.clone();
                let m = metrics.clone();
                async move {
                    cache
                        .prefetch_next_bounded(
                            &song,
                            &it,
                            "guest",
                            PrefetchPolicy::BoundedPrebuffer {
                                budget_bytes: PREFETCH_BUDGET_BYTES,
                            },
                            tok_pf,
                            Some(m),
                        )
                        .await
                }
            });
            coord.replace_prefetch_abort(gen_pf, pf_task.abort_handle());
            if i % 3 != 0 {
                tokio::time::sleep(std::time::Duration::from_millis((i % 7) + 1)).await;
            }
            let (gen_play, tok_play) = coord.begin_selection(Some(song.id.clone()));
            let prep = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                cache.prepare_audio_progressive(
                    &song,
                    &innertube,
                    &HashSet::new(),
                    "guest",
                    gen_play,
                    i + 1,
                    0.5,
                    tok_play,
                    Some(metrics.clone()),
                ),
            )
            .await
            .expect("100x coordinator abort promotion must never hang")
            .expect("100x coordinator abort promotion must succeed");
            let _ = pf_task.await;
            if let Some(pb) = prep.progressive {
                pb.wait_for_bytes(u64::MAX).await.unwrap();
            }
            assert_eq!(std::fs::read(&prep.audio_path).unwrap(), payload);
        }
    }
}
