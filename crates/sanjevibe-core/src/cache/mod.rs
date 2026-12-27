pub mod db;
pub mod downloader;
pub mod lru;

pub use db::LibraryDb;
pub use downloader::{download_hls_audio, download_range_parallel, download_with_headers};
pub use lru::{CacheLru, DEFAULT_CACHE_LIMIT_BYTES};

use crate::error::{CoreError, Result};
use crate::innertube::InnerTubeClient;
use crate::models::{DownloadProgressEvent, DownloadRecord, DownloadStatus, Song, TrackAnalysis};
use chrono::Utc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct PreparedAudio {
    pub song_id: String,
    pub audio_path: PathBuf,
    pub analysis: TrackAnalysis,
}

/// Coordinates local compressed cache, offline downloads, parallel range fetching,
/// SQLite library persistence, and one-time beat/silence analysis caching.
pub struct CacheManager {
    pub data_dir: std::path::PathBuf,
    pub db: Arc<LibraryDb>,
    pub lru: CacheLru,
    http: reqwest::Client,
    inflight: Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>,
}

impl CacheManager {
    pub fn new(data_dir: impl AsRef<Path>, cache_limit_bytes: u64) -> Result<Self> {
        let root = data_dir.as_ref();
        std::fs::create_dir_all(root)?;
        let db = Arc::new(LibraryDb::open(root.join("sanjevibe.sqlite"))?);
        let lru = CacheLru::new(root.join("cache"), cache_limit_bytes)?;
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(4))
            .timeout(std::time::Duration::from_secs(20))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .tcp_nodelay(true)
            .build()?;
        Ok(Self {
            data_dir: root.to_path_buf(),
            db,
            lru,
            http,
            inflight: Mutex::new(std::collections::HashMap::new()),
        })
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
                let notify = {
                    let mut map = self.inflight.lock().await;
                    if let Some(existing) = map.get(&song.id) {
                        Some(existing.clone())
                    } else {
                        map.insert(song.id.clone(), Arc::new(tokio::sync::Notify::new()));
                        None
                    }
                };
                if let Some(waiter) = notify {
                    waiter.notified().await;
                    self.lru
                        .existing_audio_path(&song.id)
                        .ok_or_else(|| CoreError::NotFound(format!("Audio download did not complete for {}", song.id)))?
                } else {
                    let m4a_dest = self.lru.audio_path(&song.id);
                    let aac_dest = self.lru.aac_audio_path(&song.id);
                    let res = self
                        .download_with_client_fallback_progress(
                            &song.id,
                            innertube,
                            &m4a_dest,
                            &aac_dest,
                            None,
                        )
                        .await;
                    if let Some(n) = self.inflight.lock().await.remove(&song.id) {
                        n.notify_waiters();
                    }
                    res?
                }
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
                let notify = {
                    let mut map = self.inflight.lock().await;
                    if let Some(existing) = map.get(&song.id) {
                        Some(existing.clone())
                    } else {
                        map.insert(song.id.clone(), Arc::new(tokio::sync::Notify::new()));
                        None
                    }
                };
                if let Some(waiter) = notify {
                    waiter.notified().await;
                    self.lru
                        .existing_audio_path(&song.id)
                        .unwrap_or_else(|| self.lru.audio_path(&song.id))
                } else {
                    let m4a_dest = self.lru.audio_path(&song.id);
                    let aac_dest = self.lru.aac_audio_path(&song.id);
                    let res = self
                        .download_with_client_fallback_progress(
                            &song.id,
                            innertube,
                            &m4a_dest,
                            &aac_dest,
                            None,
                        )
                        .await;

                    if let Some(n) = self.inflight.lock().await.remove(&song.id) {
                        n.notify_waiters();
                    }
                    res?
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
                    &song.id,
                    innertube,
                    &m4a_dest,
                    &aac_dest,
                    prog_cb,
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
                Err(CoreError::Http { status: 403, message }) => {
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
