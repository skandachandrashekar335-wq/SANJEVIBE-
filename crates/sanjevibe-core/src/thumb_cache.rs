// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Bounded `25 MB` LRU disk thumbnail cache for the `svthumb://` custom protocol.
//!
//! Security & RAM guarantees:
//! - Strict HTTPS host allowlist (`googleusercontent.com`, `ggpht.com`, `ytimg.com` and subdomains);
//!   rejects `http://`, `file://`, IP literals, `localhost`, userinfo, non-443 ports, and off-allowlist redirects.
//! - Hard `2 MB` raw download cap per image read incrementally via `chunk()`.
//! - Automatic JPEG / PNG / WebP header dimension inspection rejecting YouTube's gray
//!   `120×90` missing-`maxresdefault` placeholder for `Md` / `Hero` tiers.
//! - Only compact index metadata (`key -> (size, access_seq)`) lives in RAM — zero full image
//!   buffers cached persistently in Rust memory.
//! - Atomic writes (`sync_all()` + rename with Windows overwrite fallback) and startup/post-write
//!   LRU pruning strictly enforcing `<= 25 MB` on disk.

use crate::artwork::{artwork_fallback_chain, is_yt_placeholder_dimensions, ArtworkTier};
use crate::error::{CoreError, Result};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use url::Url;

pub const MAX_THUMB_CACHE_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_RAW_IMAGE_BYTES: usize = 2 * 1024 * 1024;

const ALLOWED_HOST_SUFFIXES: &[&str] = &["googleusercontent.com", "ggpht.com", "ytimg.com"];

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct CachedThumb {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

#[derive(Debug, Clone, Copy)]
struct IndexEntry {
    byte_len: u64,
    last_seq: u64,
}

#[derive(Debug, Default)]
struct ThumbIndex {
    entries: HashMap<String, IndexEntry>,
    total_bytes: u64,
    seq: u64,
}

/// Strictly validates that a candidate artwork URL is safe to fetch server-side (SSRF guard).
pub fn is_allowed_artwork_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return false;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if let Some(port) = parsed.port() {
        if port != 443 {
            return false;
        }
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_l = host.trim_end_matches('.').to_ascii_lowercase();
    if host_l.is_empty()
        || host_l == "localhost"
        || host_l.ends_with(".local")
        || host_l.parse::<std::net::IpAddr>().is_ok()
    {
        return false;
    }
    ALLOWED_HOST_SUFFIXES
        .iter()
        .any(|suffix| host_l == *suffix || host_l.ends_with(&format!(".{suffix}")))
}

/// Builds the platform-appropriate `svthumb` protocol URL for Tauri v2 webviews:
/// - macOS / Linux / iOS: `svthumb://localhost/img?...`
/// - Windows WebView2 / Android WebView: `http://svthumb.localhost/img?...`
pub fn build_svthumb_url(
    raw_url: Option<&str>,
    video_id: Option<&str>,
    tier: ArtworkTier,
) -> Option<String> {
    let clean_url = raw_url.map(str::trim).filter(|s| !s.is_empty());
    let clean_vid = video_id.map(str::trim).filter(|s| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    });
    if let Some(u) = clean_url {
        if !is_allowed_artwork_url(u) && clean_vid.is_none() {
            return None;
        }
    } else if clean_vid.is_none() {
        return None;
    }

    let tier_str = match tier {
        ArtworkTier::Bg => "bg",
        ArtworkTier::Sm => "sm",
        ArtworkTier::Md => "md",
        ArtworkTier::Hero => "hero",
    };
    let origin = if cfg!(any(target_os = "windows", target_os = "android")) {
        "http://svthumb.localhost"
    } else {
        "svthumb://localhost"
    };
    let mut url = Url::parse(&format!("{origin}/img")).ok()?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("t", tier_str);
        if let Some(u) = clean_url.filter(|u| is_allowed_artwork_url(u)) {
            q.append_pair("u", u);
        }
        if let Some(v) = clean_vid {
            q.append_pair("v", v);
        }
    }
    Some(url.into())
}

/// Parses `t=<tier>&u=<url>&v=<video_id>` query parameters from a `svthumb://` request.
pub fn parse_svthumb_query(query: &str) -> (ArtworkTier, Option<String>, Option<String>) {
    let mut tier = ArtworkTier::Md;
    let mut raw_url: Option<String> = None;
    let mut video_id: Option<String> = None;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "t" => {
                tier = match v.as_ref() {
                    "bg" => ArtworkTier::Bg,
                    "sm" => ArtworkTier::Sm,
                    "hero" => ArtworkTier::Hero,
                    _ => ArtworkTier::Md,
                };
            }
            "u" if !v.is_empty() => raw_url = Some(v.into_owned()),
            "v" if !v.is_empty()
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
            {
                video_id = Some(v.into_owned());
            }
            _ => {}
        }
    }
    (tier, raw_url, video_id)
}

/// Sniffs image MIME type from magic bytes (never trusts remote `Content-Type` blindly).
pub fn sniff_image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// Lightweight JPEG / PNG / WebP header dimension reader (zero external image crates).
pub fn parse_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    if bytes.len() >= 30 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let chunk = &bytes[12..16];
        if chunk == b"VP8X" {
            let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
            let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
            return Some((w, h));
        }
        if chunk == b"VP8 " && bytes[23..26] == [0x9d, 0x01, 0x2a] {
            let w = u16::from_le_bytes([bytes[26], bytes[27]]) as u32 & 0x3FFF;
            let h = u16::from_le_bytes([bytes[28], bytes[29]]) as u32 & 0x3FFF;
            return Some((w, h));
        }
        if chunk == b"VP8L" && bytes[20] == 0x2f {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            return Some((w, h));
        }
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i + 4 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if matches!(marker, 0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            if matches!(
                marker,
                0xC0 | 0xC1
                    | 0xC2
                    | 0xC3
                    | 0xC5
                    | 0xC6
                    | 0xC7
                    | 0xC9
                    | 0xCA
                    | 0xCB
                    | 0xCD
                    | 0xCE
                    | 0xCF
            ) && seg_len >= 7
            {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return Some((w, h));
            }
            i += seg_len;
        }
    }
    None
}

fn cache_key_hex(tier: ArtworkTier, raw_url: Option<&str>, video_id: Option<&str>) -> String {
    let mut hasher = Sha1::new();
    hasher.update(
        format!(
            "{}:{}:{}",
            tier.target_px(),
            raw_url.unwrap_or(""),
            video_id.unwrap_or("")
        )
        .as_bytes(),
    );
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn atomic_write_file(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| CoreError::InvalidState("thumbnail path missing parent".into()))?;
    fs::create_dir_all(parent)?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        "{}.tmp.{}.{}",
        dest.file_name().and_then(|s| s.to_str()).unwrap_or("thumb"),
        std::process::id(),
        seq
    ));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp, dest) {
        #[cfg(windows)]
        {
            if dest.exists() {
                let _ = fs::remove_file(dest);
            }
            let mut last_err = err;
            for _ in 0..3 {
                match fs::rename(&tmp, dest) {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        last_err = e;
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            }
            let _ = fs::remove_file(&tmp);
            return Err(CoreError::Io(last_err));
        }
        #[cfg(not(windows))]
        {
            let _ = fs::remove_file(&tmp);
            return Err(CoreError::Io(err));
        }
    }
    Ok(())
}

/// Thread-safe bounded `25 MB` LRU disk cache for YouTube/Google artwork thumbnails.
pub struct ThumbCache {
    dir: PathBuf,
    limit_bytes: u64,
    http: reqwest::Client,
    index: Mutex<ThumbIndex>,
    inflight: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
}

struct ThumbInflightGuard {
    map: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
    key: String,
    notify: Arc<Notify>,
    done: bool,
}

impl ThumbInflightGuard {
    async fn finish(mut self) {
        self.done = true;
        self.map.lock().await.remove(&self.key);
        self.notify.notify_waiters();
    }
}

impl Drop for ThumbInflightGuard {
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

impl ThumbCache {
    pub fn new(dir: PathBuf, limit_bytes: u64) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 {
                return attempt.stop();
            }
            if is_allowed_artwork_url(attempt.url().as_str()) {
                attempt.follow()
            } else {
                attempt.error("redirect target blocked by artwork allowlist")
            }
        });
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(6))
            .pool_idle_timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(6)
            .tcp_nodelay(true)
            .redirect(redirect_policy)
            .build()?;

        let mut index = ThumbIndex::default();
        if let Ok(read_dir) = fs::read_dir(&dir) {
            for ent in read_dir.flatten() {
                let path = ent.path();
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if name.contains(".tmp.") {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if !name.ends_with(".img") {
                    continue;
                }
                let Ok(meta) = ent.metadata() else { continue };
                if !meta.is_file() {
                    continue;
                }
                let key = name.trim_end_matches(".img").to_string();
                let len = meta.len();
                index.seq += 1;
                let seq = index.seq;
                index.total_bytes = index.total_bytes.saturating_add(len);
                index.entries.insert(
                    key,
                    IndexEntry {
                        byte_len: len,
                        last_seq: seq,
                    },
                );
            }
        }
        Self::evict_index(&dir, &mut index, limit_bytes);

        Ok(Self {
            dir,
            limit_bytes,
            http,
            index: Mutex::new(index),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.img"))
    }

    fn evict_index(dir: &Path, index: &mut ThumbIndex, limit_bytes: u64) {
        while index.total_bytes > limit_bytes && !index.entries.is_empty() {
            let victim = index
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_seq)
                .map(|(k, e)| (k.clone(), e.byte_len));
            let Some((key, len)) = victim else { break };
            index.entries.remove(&key);
            index.total_bytes = index.total_bytes.saturating_sub(len);
            let _ = fs::remove_file(dir.join(format!("{key}.img")));
        }
    }

    async fn read_cached(&self, key: &str) -> Option<CachedThumb> {
        let path = self.file_path(key);
        let bytes = tokio::fs::read(&path).await.ok()?;
        let content_type = sniff_image_content_type(&bytes)?;
        let mut idx = self.index.lock().await;
        idx.seq += 1;
        let seq = idx.seq;
        if let Some(entry) = idx.entries.get_mut(key) {
            entry.last_seq = seq;
        } else {
            idx.total_bytes = idx.total_bytes.saturating_add(bytes.len() as u64);
            idx.entries.insert(
                key.to_string(),
                IndexEntry {
                    byte_len: bytes.len() as u64,
                    last_seq: seq,
                },
            );
        }
        Some(CachedThumb {
            bytes,
            content_type,
        })
    }

    /// Stores validated bytes atomically on disk and enforces the LRU byte ceiling.
    pub async fn put_bytes(&self, key: &str, bytes: Vec<u8>) -> Result<()> {
        let (_, res) = self.put_bytes_inner(key, bytes).await;
        res
    }

    async fn put_bytes_inner(&self, key: &str, bytes: Vec<u8>) -> (Vec<u8>, Result<()>) {
        let path = self.file_path(key);
        let len = bytes.len() as u64;
        let (owned, write_res) = match tokio::task::spawn_blocking(move || {
            let r = atomic_write_file(&path, &bytes);
            (bytes, r)
        })
        .await
        {
            Ok(pair) => pair,
            Err(e) => return (Vec::new(), Err(CoreError::InvalidState(e.to_string()))),
        };
        if let Err(err) = write_res {
            return (owned, Err(err));
        }
        let mut idx = self.index.lock().await;
        if let Some(prev) = idx.entries.remove(key) {
            idx.total_bytes = idx.total_bytes.saturating_sub(prev.byte_len);
        }
        idx.seq += 1;
        let seq = idx.seq;
        idx.total_bytes = idx.total_bytes.saturating_add(len);
        idx.entries.insert(
            key.to_string(),
            IndexEntry {
                byte_len: len,
                last_seq: seq,
            },
        );
        Self::evict_index(&self.dir, &mut idx, self.limit_bytes);
        (owned, Ok(()))
    }

    pub async fn stats(&self) -> (usize, u64) {
        let idx = self.index.lock().await;
        (idx.entries.len(), idx.total_bytes)
    }

    /// Resolves a thumbnail from disk LRU cache or fetches safely across the fallback chain
    /// with concurrent request deduplication and `120×90` YouTube placeholder rejection.
    pub async fn get_or_fetch(
        &self,
        raw_url: Option<&str>,
        video_id: Option<&str>,
        tier: ArtworkTier,
    ) -> Result<CachedThumb> {
        if let Some(u) = raw_url.map(str::trim).filter(|s| !s.is_empty()) {
            if !is_allowed_artwork_url(u) && video_id.is_none() {
                return Err(CoreError::NotFound(
                    "artwork URL rejected by allowlist".into(),
                ));
            }
        }
        let key = cache_key_hex(
            tier,
            raw_url.filter(|u| is_allowed_artwork_url(u)),
            video_id,
        );
        if let Some(hit) = self.read_cached(&key).await {
            return Ok(hit);
        }

        // Deduplicate concurrent fetches for the exact same tier+url+videoId.
        let lead_notify = {
            let mut map = self.inflight.lock().await;
            if let Some(existing) = map.get(&key) {
                let notified = existing.clone().notified_owned();
                drop(map);
                notified.await;
                return self
                    .read_cached(&key)
                    .await
                    .ok_or_else(|| CoreError::NotFound("thumbnail fetch failed".into()));
            }
            let notify = Arc::new(Notify::new());
            map.insert(key.clone(), notify.clone());
            notify
        };
        let guard = ThumbInflightGuard {
            map: self.inflight.clone(),
            key: key.clone(),
            notify: lead_notify,
            done: false,
        };
        let res = self
            .fetch_fallback_chain(&key, raw_url, video_id, tier)
            .await;
        guard.finish().await;
        res
    }

    async fn fetch_fallback_chain(
        &self,
        key: &str,
        raw_url: Option<&str>,
        video_id: Option<&str>,
        tier: ArtworkTier,
    ) -> Result<CachedThumb> {
        let safe_raw = raw_url.filter(|u| is_allowed_artwork_url(u));
        let chain = artwork_fallback_chain(safe_raw, video_id, tier.target_px());
        let reject_placeholder = matches!(tier, ArtworkTier::Md | ArtworkTier::Hero);

        for candidate in chain {
            if !candidate.starts_with("https://") || !is_allowed_artwork_url(&candidate) {
                continue;
            }
            let Ok(mut resp) = self.http.get(&candidate).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            if let Some(cl) = resp.content_length() {
                if cl as usize > MAX_RAW_IMAGE_BYTES {
                    tracing::warn!("Skipping oversized thumbnail ({cl} B) host blocked");
                    continue;
                }
            }
            let mut buf = Vec::with_capacity(32 * 1024);
            let mut ok = true;
            while let Ok(Some(chunk)) = resp.chunk().await {
                if buf.len().saturating_add(chunk.len()) > MAX_RAW_IMAGE_BYTES {
                    ok = false;
                    break;
                }
                buf.extend_from_slice(&chunk);
            }
            if !ok || buf.len() < 12 {
                continue;
            }
            let Some(content_type) = sniff_image_content_type(&buf) else {
                continue;
            };
            if let Some((w, h)) = parse_image_dimensions(&buf) {
                // Reject zero-sized or decompression-bomb dimensions before returning to WebView.
                if w == 0 || h == 0 || w > 4096 || h > 4096 {
                    continue;
                }
                if reject_placeholder && is_yt_placeholder_dimensions(w, h) {
                    continue;
                }
            }
            let (buf, _) = self.put_bytes_inner(key, buf).await;
            return Ok(CachedThumb {
                bytes: buf,
                content_type,
            });
        }
        Err(CoreError::NotFound(
            "no valid artwork candidate available".into(),
        ))
    }
}

/// Runs a headless cross-platform `ThumbCache` smoke check (used by `--self-check`).
pub fn run_thumb_cache_self_check(base_dir: &Path) -> Result<()> {
    assert!(!is_allowed_artwork_url(
        "http://i.ytimg.com/vi/abc/hqdefault.jpg"
    ));
    assert!(!is_allowed_artwork_url("file:///etc/passwd"));
    assert!(!is_allowed_artwork_url("https://127.0.0.1/x.jpg"));
    assert!(!is_allowed_artwork_url(
        "https://evil.example/lh3.googleusercontent.com/x.jpg"
    ));
    assert!(is_allowed_artwork_url(
        "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"
    ));
    assert!(is_allowed_artwork_url(
        "https://i.ytimg.com/vi/abc/sddefault.jpg"
    ));

    let dir = base_dir.join("thumb_self_check");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    let mut idx = ThumbIndex::default();
    let payload = [0xFFu8, 0xD8, 0xFF, 0xE0, 0, 16, 0, 0, 0, 0, 0, 0];
    let p1 = dir.join("a.img");
    let p2 = dir.join("b.img");
    atomic_write_file(&p1, &payload)?;
    atomic_write_file(&p1, &payload)?; // Verify overwrite safety (critical on Windows NTFS)
    atomic_write_file(&p2, &payload)?;
    idx.entries.insert(
        "a".into(),
        IndexEntry {
            byte_len: payload.len() as u64,
            last_seq: 1,
        },
    );
    idx.entries.insert(
        "b".into(),
        IndexEntry {
            byte_len: payload.len() as u64,
            last_seq: 2,
        },
    );
    idx.total_bytes = (payload.len() * 2) as u64;
    ThumbCache::evict_index(&dir, &mut idx, payload.len() as u64);
    if p1.exists() || !p2.exists() {
        let _ = fs::remove_dir_all(&dir);
        return Err(CoreError::InvalidState(
            "thumb_cache LRU eviction check failed".into(),
        ));
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_blocks_ssrf_and_permits_verified_yt_google_hosts() {
        assert!(is_allowed_artwork_url(
            "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj"
        ));
        assert!(is_allowed_artwork_url("https://yt3.ggpht.com/xyz=s544"));
        assert!(is_allowed_artwork_url(
            "https://i.ytimg.com/vi/LT9kzvUfvsk/maxresdefault.jpg"
        ));

        assert!(!is_allowed_artwork_url(
            "http://lh3.googleusercontent.com/abc"
        ));
        assert!(!is_allowed_artwork_url("file:///etc/passwd"));
        assert!(!is_allowed_artwork_url("https://127.0.0.1/img.jpg"));
        assert!(!is_allowed_artwork_url(
            "https://169.254.169.254/latest/meta-data"
        ));
        assert!(!is_allowed_artwork_url("https://localhost/img.jpg"));
        assert!(!is_allowed_artwork_url(
            "https://user:pass@i.ytimg.com/vi/a/b.jpg"
        ));
        assert!(!is_allowed_artwork_url(
            "https://i.ytimg.com:8443/vi/a/b.jpg"
        ));
        assert!(!is_allowed_artwork_url(
            "https://evil.com/i.ytimg.com/a.jpg"
        ));
        assert!(!is_allowed_artwork_url(
            "https://notgoogleusercontent.com/a.jpg"
        ));
    }

    #[test]
    fn parses_png_and_jpeg_dimensions_and_detects_yt_placeholder() {
        // Minimal PNG header (120x90)
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&120u32.to_be_bytes());
        png.extend_from_slice(&90u32.to_be_bytes());
        assert_eq!(sniff_image_content_type(&png), Some("image/png"));
        assert_eq!(parse_image_dimensions(&png), Some((120, 90)));
        assert!(is_yt_placeholder_dimensions(120, 90));

        // Minimal JPEG SOF0 header (640x480)
        let jpg = [
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0xE0, 0x02, 0x80, 0x03, 0x01, 0x11,
            0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01,
        ];
        assert_eq!(sniff_image_content_type(&jpg), Some("image/jpeg"));
        assert_eq!(parse_image_dimensions(&jpg), Some((640, 480)));
    }

    #[test]
    fn builds_platform_svthumb_url_and_rejects_unsafe_input() {
        let u = build_svthumb_url(
            Some("https://lh3.googleusercontent.com/abc=w120-h120-l90-rj"),
            Some("LT9kzvUfvsk"),
            ArtworkTier::Md,
        )
        .expect("valid url");
        assert!(u.contains("/img?"));
        assert!(u.contains("t=md"));
        assert!(u.contains("v=LT9kzvUfvsk"));
        assert!(build_svthumb_url(Some("file:///etc/passwd"), None, ArtworkTier::Sm).is_none());
    }

    #[tokio::test]
    async fn lru_cache_evicts_oldest_and_atomic_overwrite_succeeds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = ThumbCache::new(dir.path().to_path_buf(), 40).expect("cache");
        let mut a = b"\xFF\xD8\xFF\xE0".to_vec();
        a.resize(16, 1);
        let mut b = b"\xFF\xD8\xFF\xE0".to_vec();
        b.resize(16, 2);
        let mut c = b"\xFF\xD8\xFF\xE0".to_vec();
        c.resize(16, 3);

        cache.put_bytes("k_a", a.clone()).await.unwrap();
        cache.put_bytes("k_a", a).await.unwrap(); // Atomic overwrite
        cache.put_bytes("k_b", b).await.unwrap();
        // Touch k_a so k_b becomes the LRU victim when k_c arrives.
        assert!(cache.read_cached("k_a").await.is_some());
        cache.put_bytes("k_c", c).await.unwrap();

        let (count, total) = cache.stats().await;
        assert!(total <= 40);
        assert_eq!(count, 2);
        assert!(cache.read_cached("k_a").await.is_some());
        assert!(cache.read_cached("k_c").await.is_some());
        assert!(cache.read_cached("k_b").await.is_none());
    }

    #[tokio::test]
    async fn concurrent_requests_reject_disallowed_urls_gracefully() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache =
            Arc::new(ThumbCache::new(dir.path().to_path_buf(), MAX_THUMB_CACHE_BYTES).unwrap());
        let res = cache
            .get_or_fetch(Some("https://127.0.0.1/bad.jpg"), None, ArtworkTier::Md)
            .await;
        assert!(res.is_err());
        assert!(run_thumb_cache_self_check(dir.path()).is_ok());
    }
}
