pub mod db;
pub mod downloader;
pub mod lru;

pub use db::LibraryDb;
pub use downloader::{download_hls_audio, download_range_parallel, download_with_headers};
pub use lru::{CacheLru, DEFAULT_CACHE_LIMIT_BYTES};

use crate::error::{CoreError, Result};
use crate::innertube::InnerTubeClient;
use crate::models::{Song, TrackAnalysis};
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
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(45))
            .build()?;
        Ok(Self {
            db,
            lru,
            http,
            inflight: Mutex::new(std::collections::HashMap::new()),
        })
    }

    pub async fn prepare_track(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        pinned_ids: &HashSet<String>,
    ) -> Result<PreparedAudio> {
        self.db.upsert_song(song)?;

        // Check offline download or existing cache entry
        let local_existing = self
            .db
            .get_track(&song.id)?
            .and_then(|t| t.local_path)
            .map(PathBuf::from)
            .filter(|p| p.exists());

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
                        .download_with_client_fallback(&song.id, innertube, &m4a_dest, &aac_dest)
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

    /// Saves a track permanently to `downloads/` for offline playback outside LRU eviction.
    pub async fn download_offline(
        &self,
        song: &Song,
        innertube: &InnerTubeClient,
        data_dir: &Path,
    ) -> Result<PathBuf> {
        let downloads_dir = data_dir.join("downloads");
        std::fs::create_dir_all(&downloads_dir)?;
        let m4a_dest = downloads_dir.join(format!("{}.m4a", song.id));
        let aac_dest = downloads_dir.join(format!("{}.aac", song.id));
        let dest = if m4a_dest.exists() {
            m4a_dest
        } else if aac_dest.exists() {
            aac_dest
        } else if let Some(cached) = self.lru.existing_audio_path(&song.id) {
            let target = if cached.extension().and_then(|e| e.to_str()) == Some("aac") {
                aac_dest
            } else {
                m4a_dest
            };
            tokio::fs::copy(&cached, &target).await?;
            target
        } else {
            self.download_with_client_fallback(&song.id, innertube, &m4a_dest, &aac_dest)
                .await?
        };
        self.db.set_downloaded(song, dest.to_str())?;
        Ok(dest)
    }

    /// Resolves and downloads audio with automatic client rotation on HTTP 403,
    /// followed by a pure-Rust VISIONOS HLS ADTS AAC (`itag 234`/`233`) manifest fallback
    /// when direct `googlevideo.com` adaptive streams return 403 or are unavailable.
    async fn download_with_client_fallback(
        &self,
        song_id: &str,
        innertube: &InnerTubeClient,
        m4a_dest: &Path,
        aac_dest: &Path,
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
                None,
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
        download_hls_audio(&self.http, &hls_url, hls_ua, None, aac_dest, None).await?;
        Ok(aac_dest.to_path_buf())
    }
}
