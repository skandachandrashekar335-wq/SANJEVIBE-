use crate::error::{CoreError, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_CACHE_LIMIT_BYTES: u64 = 500 * 1024 * 1024; // 500 MiB

/// Sanitizes a track `video_id` for safe local filesystem filenames, preventing path traversal
/// (`../`, `/`, `\`, null bytes, or arbitrary names). Allows strictly `[A-Za-z0-9_-]`.
pub fn sanitize_video_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(CoreError::InvalidState(format!(
            "Invalid track ID for local file path: {trimmed:?}"
        )));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntryMeta {
    pub song_id: String,
    pub path: PathBuf,
    pub modified_secs: u64,
    pub size_bytes: u64,
}

/// Pure LRU eviction planner: selects oldest-accessed cache entries until total size <= `limit_bytes`,
/// skipping pinned songs currently loaded on audio decks.
pub fn select_lru_evictions(
    entries: &[CacheEntryMeta],
    pinned_ids: &HashSet<String>,
    limit_bytes: u64,
) -> Vec<PathBuf> {
    let mut total: u64 = entries.iter().map(|e| e.size_bytes).sum();
    if total <= limit_bytes {
        return Vec::new();
    }
    let mut sorted: Vec<&CacheEntryMeta> = entries
        .iter()
        .filter(|e| !pinned_ids.contains(&e.song_id))
        .collect();
    sorted.sort_by_key(|e| e.modified_secs);

    let mut evict = Vec::new();
    for entry in sorted {
        if total <= limit_bytes {
            break;
        }
        evict.push(entry.path.clone());
        total = total.saturating_sub(entry.size_bytes);
    }
    evict
}

/// Manages bounded compressed local audio files and their companion `.analysis.json` files.
#[derive(Clone)]
pub struct CacheLru {
    dir: PathBuf,
    limit_bytes: u64,
}

fn safe_component(song_id: &str) -> String {
    if let Ok(ok) = sanitize_video_id(song_id) {
        return ok;
    }
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(song_id.as_bytes());
    let d = h.finalize();
    let mut out = String::from("bad_");
    for b in &d[..8] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

const STALE_PART_MAX_AGE_SECS: u64 = 10 * 60;

impl CacheLru {
    pub fn new(cache_root: impl AsRef<Path>, limit_bytes: u64) -> Result<Self> {
        let dir = cache_root.as_ref().join("audio");
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir, limit_bytes })
    }

    pub fn limit_bytes(&self) -> u64 {
        self.limit_bytes
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn audio_path(&self, song_id: &str) -> PathBuf {
        let safe = safe_component(song_id);
        self.dir.join(format!("{safe}.m4a"))
    }

    pub fn audio_path_for_ext(&self, song_id: &str, ext: &str) -> PathBuf {
        let safe = safe_component(song_id);
        let safe_ext = match ext {
            "webm" | "ogg" | "aac" | "m4a" => ext,
            _ => "m4a",
        };
        self.dir.join(format!("{safe}.{safe_ext}"))
    }

    pub fn aac_audio_path(&self, song_id: &str) -> PathBuf {
        let safe = safe_component(song_id);
        self.dir.join(format!("{safe}.aac"))
    }

    pub fn existing_audio_path(&self, song_id: &str) -> Option<PathBuf> {
        if sanitize_video_id(song_id).is_err() {
            return None;
        }
        for ext in ["m4a", "webm", "ogg", "aac"] {
            let p = self.audio_path_for_ext(song_id, ext);
            if std::fs::metadata(&p)
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false)
            {
                return Some(p);
            }
        }
        None
    }

    pub fn analysis_path(&self, song_id: &str) -> PathBuf {
        let safe = safe_component(song_id);
        self.dir.join(format!("{safe}.analysis.json"))
    }

    /// Touches an existing cached audio file's mtime so LRU recognizes it as recently accessed.
    pub fn touch(&self, song_id: &str) {
        if let Some(p) = self.existing_audio_path(song_id) {
            if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&p) {
                let _ = file.set_modified(SystemTime::now());
            }
        }
    }

    /// Scans the audio cache directory, sweeps stale unpinned `.part` files older than 10 minutes,
    /// and removes least-recently-used entries above `limit_bytes`.
    pub fn enforce_limit(&self, pinned_ids: &HashSet<String>) -> Result<usize> {
        let mut entries = Vec::new();
        let now = SystemTime::now();
        for dir_entry in std::fs::read_dir(&self.dir)? {
            let Ok(dir_entry) = dir_entry else { continue };
            let path = dir_entry.path();
            let ext = path.extension().and_then(|e| e.to_str());
            if ext == Some("part") {
                let song_prefix = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|n| n.split('.').next())
                    .unwrap_or("");
                if !pinned_ids.contains(song_prefix) {
                    if let Ok(meta) = dir_entry.metadata() {
                        let age_secs = meta
                            .modified()
                            .ok()
                            .and_then(|t| now.duration_since(t).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        if age_secs > STALE_PART_MAX_AGE_SECS {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
                continue;
            }
            if !matches!(ext, Some("m4a" | "aac" | "webm" | "ogg")) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.ends_with(".part") {
                continue;
            }
            let Ok(meta) = dir_entry.metadata() else {
                continue;
            };
            let modified_secs = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            entries.push(CacheEntryMeta {
                song_id: stem.to_string(),
                path,
                modified_secs,
                size_bytes: meta.len(),
            });
        }

        let to_remove = select_lru_evictions(&entries, pinned_ids, self.limit_bytes);
        let removed = to_remove.len();
        for path in to_remove {
            let _ = std::fs::remove_file(&path);
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let _ = std::fs::remove_file(self.analysis_path(stem));
            }
        }
        Ok(removed)
    }

    pub fn current_bytes(&self) -> Result<u64> {
        let mut sum = 0u64;
        for e in std::fs::read_dir(&self.dir)?.flatten() {
            if let Ok(m) = e.metadata() {
                if m.is_file() {
                    sum += m.len();
                }
            }
        }
        Ok(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_oldest_unpinned_entries_until_under_limit() {
        let entries = vec![
            CacheEntryMeta {
                song_id: "old_pinned".into(),
                path: PathBuf::from("/tmp/old_pinned.m4a"),
                modified_secs: 10,
                size_bytes: 200,
            },
            CacheEntryMeta {
                song_id: "oldest".into(),
                path: PathBuf::from("/tmp/oldest.m4a"),
                modified_secs: 20,
                size_bytes: 300,
            },
            CacheEntryMeta {
                song_id: "mid".into(),
                path: PathBuf::from("/tmp/mid.m4a"),
                modified_secs: 30,
                size_bytes: 250,
            },
            CacheEntryMeta {
                song_id: "newest".into(),
                path: PathBuf::from("/tmp/newest.m4a"),
                modified_secs: 40,
                size_bytes: 200,
            },
        ];
        let pinned = HashSet::from(["old_pinned".to_string()]);
        let evict = select_lru_evictions(&entries, &pinned, 500);
        // Total = 950 -> need to drop > 450 -> oldest (300) + mid (250) leaves 400 <= 500
        assert_eq!(
            evict,
            vec![
                PathBuf::from("/tmp/oldest.m4a"),
                PathBuf::from("/tmp/mid.m4a")
            ]
        );
    }

    #[test]
    fn sanitize_video_id_blocks_path_traversal() {
        assert_eq!(sanitize_video_id("jR3rWCBeO6M").unwrap(), "jR3rWCBeO6M");
        assert_eq!(sanitize_video_id("track_1-abc").unwrap(), "track_1-abc");
        assert!(sanitize_video_id("").is_err());
        assert!(sanitize_video_id("..").is_err());
        assert!(sanitize_video_id("../../etc/passwd").is_err());
        assert!(sanitize_video_id("foo/bar").is_err());
        assert!(sanitize_video_id("foo\\bar").is_err());
    }
}
