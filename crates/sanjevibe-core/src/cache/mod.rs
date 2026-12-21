pub mod db;
pub mod downloader;
pub mod lru;

pub use db::LibraryDb;
pub use downloader::{download_range_parallel, download_with_headers};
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
            let cached = self.lru.audio_path(&song.id);
            if !cached.exists() {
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
                } else {
                    let res = self.download_with_client_fallback(&song.id, innertube, &cached).await;

                    if let Some(n) = self.inflight.lock().await.remove(&song.id) {
                        n.notify_waiters();
                    }
                    res?;
                }
            }
            self.lru.touch(&song.id);
            let _ = self.lru.enforce_limit(pinned_ids);
            cached
        };

        let analysis_path = self.lru.analysis_path(&song.id);
        let analysis = if let Ok(bytes) = std::fs::read(&analysis_path) {
            if let Ok(parsed) = serde_json::from_slice::<TrackAnalysis>(&bytes) {
                parsed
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
            Err(_) => TrackAnalysis {
                duration: hint_duration as f64,
                bpm: 120.0,
                beat_offset: 0.0,
                confidence: 0.0,
                leading_silence: 0.0,
                audio_end: hint_duration as f64,
                loudness_dbfs: None,
            },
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
        let dest = downloads_dir.join(format!("{}.m4a", song.id));
        if !dest.exists() {
            let cached = self.lru.audio_path(&song.id);
            if cached.exists() {
                tokio::fs::copy(&cached, &dest).await?;
            } else {
                self.download_with_client_fallback(&song.id, innertube, &dest)
                    .await?;
            }
        }
        self.db
            .set_downloaded(song, dest.to_str())?;
        Ok(dest)
    }

    /// Resolves and downloads audio with automatic client rotation whenever `googlevideo.com` returns 403.
    async fn download_with_client_fallback(
        &self,
        song_id: &str,
        innertube: &InnerTubeClient,
        dest: &Path,
    ) -> Result<()> {
        let mut excluded: Vec<&'static str> = Vec::new();
        let mut last_err: Option<CoreError> = None;

        for _attempt in 0..4 {
            let resolved = innertube
                .resolve_stream_excluding(song_id, &excluded)
                .await?;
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
                dest,
                None,
            )
            .await
            {
                Ok(()) => return Ok(()),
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

        Err(last_err.unwrap_or_else(|| {
            CoreError::Http {
                status: 403,
                message: format!("all InnerTube clients returned 403 for song '{song_id}'"),
            }
        }))
    }
}
