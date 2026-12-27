use crate::error::{CoreError, Result};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONNECTION, CONTENT_RANGE, ORIGIN, RANGE, REFERER, USER_AGENT};
use std::io::SeekFrom;
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

pub const FIRST_CHUNK_BYTES: u64 = 256 * 1024; // 256 KiB fast initial burst for quick first PCM
pub const CHUNK_BYTES: u64 = 512 * 1024; // 512 KiB sequential chunks (well under 4 MB RAM cap)
pub const MAX_AUDIO_FILE_BYTES: u64 = 200 * 1024 * 1024; // 200 MiB hard download cap
const MAX_RANGE_MEM_BYTES: usize = 2 * 1024 * 1024; // 2 MiB hard in-memory range chunk cap
const MAX_HLS_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_HLS_SEGMENTS: usize = 1000;
const MAX_HLS_SEGMENT_BYTES: usize = 8 * 1024 * 1024;
const MAX_CONCURRENT_CHUNKS: usize = 1; // Sequential paced requests prevent CDN burst 403s
const CHUNK_PACE_MS: u64 = 15;

pub fn is_allowed_media_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()) else {
        return false;
    };
    if cfg!(test) && (host == "127.0.0.1" || host == "localhost") && parsed.scheme() == "http" {
        return true;
    }
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if let Some(port) = parsed.port() {
        if port != 443 {
            return false;
        }
    }
    const ALLOWED_MEDIA_SUFFIXES: &[&str] = &[
        "googlevideo.com",
        "youtube.com",
        "googleapis.com",
        "ytimg.com",
    ];
    ALLOWED_MEDIA_SUFFIXES
        .iter()
        .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

async fn read_response_capped(mut resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    if let Some(cl) = resp.content_length() {
        if cl as usize > max_bytes {
            return Err(CoreError::InvalidState(format!(
                "response exceeded size limit ({cl} > {max_bytes})"
            )));
        }
    }
    let mut out = Vec::with_capacity(max_bytes.min(64 * 1024));
    while let Some(chunk) = resp.chunk().await? {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(CoreError::InvalidState(format!(
                "response body exceeded size limit ({max_bytes})"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Downloads a remote audio stream using default headers (kept for compatibility).
pub async fn download_range_parallel(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
    on_progress: Option<Arc<dyn Fn(f64) + Send + Sync>>,
) -> Result<()> {
    download_with_headers(
        http,
        url,
        crate::innertube::client::ANDROID_VR.user_agent,
        None,
        dest,
        on_progress,
    )
    .await
}

/// Downloads a remote audio stream directly to disk with matching InnerTube client headers:
/// 1. Tries sequential, gently paced 1 MiB `Range` requests with `User-Agent`, `Accept: */*`,
///    and `Connection: keep-alive`.
/// 2. If `Range` header returns `403`, retries that chunk with `&range=start-end` query parameter.
/// 3. If ranged fetching still hits `403`, falls back to a streaming single-GET directly to disk.
/// 4. If single-GET also returns `403`, surfaces `CoreError::Http { status: 403, message }` with
///    diagnostic header context so `CacheManager` can rotate to the next InnerTube client.
pub async fn download_with_headers(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    dest: &Path,
    on_progress: Option<Arc<dyn Fn(f64) + Send + Sync>>,
) -> Result<()> {
    if !is_allowed_media_url(url) {
        return Err(CoreError::InvalidState(
            "audio stream URL rejected by media host allowlist".into(),
        ));
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part_path = dest.with_extension("part");
    let _ = tokio::fs::remove_file(&part_path).await;

    let first_res = fetch_chunk_with_fallback(
        http,
        url,
        user_agent,
        origin,
        0,
        FIRST_CHUNK_BYTES - 1,
    )
    .await;

    let (first_bytes, total_opt) = match first_res {
        Ok(res) => res,
        Err(CoreError::Http { status: 403, message }) => {
            tracing::warn!("Range 0 failed with 403 ({message}); trying streaming single-GET fallback");
            return download_streaming_get(http, url, user_agent, origin, &part_path, dest, on_progress).await;
        }
        Err(e) => return Err(e),
    };

    // If server ignored Range (200 whole body) or total fits inside chunk 0, write directly.
    let total = match total_opt {
        Some(t) if t > MAX_AUDIO_FILE_BYTES => {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CoreError::InvalidState(format!(
                "audio stream exceeds max size cap ({t} > {MAX_AUDIO_FILE_BYTES})"
            )));
        }
        Some(t) if t > first_bytes.len() as u64 => t,
        _ => {
            let mut file = tokio::fs::File::create(&part_path).await?;
            file.write_all(&first_bytes).await?;
            file.flush().await?;
            let _ = file.sync_all().await;
            tokio::fs::rename(&part_path, dest).await?;
            if let Some(cb) = on_progress {
                cb(1.0);
            }
            return Ok(());
        }
    };

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&part_path)
        .await?;
    file.set_len(total).await?;
    file.seek(SeekFrom::Start(0)).await?;
    file.write_all(&first_bytes).await?;

    let mut offset = first_bytes.len() as u64;
    let total_chunks = ((total.saturating_sub(1)) / CHUNK_BYTES + 1).max(1) as f64;
    let mut completed = 1usize;
    if let Some(ref cb) = on_progress {
        cb((completed as f64 / total_chunks).min(1.0));
    }

    // Sequential gently paced chunk loop (`MAX_CONCURRENT_CHUNKS == 1`)
    debug_assert_eq!(MAX_CONCURRENT_CHUNKS, 1);
    while offset < total {
        let end = (offset + CHUNK_BYTES).min(total) - 1;
        tokio::time::sleep(std::time::Duration::from_millis(CHUNK_PACE_MS)).await;

        match fetch_chunk_with_fallback(http, url, user_agent, origin, offset, end).await {
            Ok((bytes, _)) => {
                file.seek(SeekFrom::Start(offset)).await?;
                file.write_all(&bytes).await?;
                offset = offset.saturating_add(bytes.len() as u64);
                completed += 1;
                if let Some(ref cb) = on_progress {
                    cb((completed as f64 / total_chunks).min(1.0));
                }
            }
            Err(CoreError::Http { status: 403, message }) => {
                tracing::warn!(
                    "Range {offset}-{end} returned 403 ({message}); switching to streaming single-GET fallback"
                );
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return download_streaming_get(http, url, user_agent, origin, &part_path, dest, on_progress).await;
            }
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(e);
            }
        }
    }

    file.flush().await?;
    let _ = file.sync_all().await;
    drop(file);
    tokio::fs::rename(&part_path, dest).await?;
    Ok(())
}

async fn fetch_chunk_with_fallback(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    from: u64,
    to: u64,
) -> Result<(Vec<u8>, Option<u64>)> {
    match fetch_range_once(http, url, user_agent, origin, from, to, false).await {
        Ok(v) => Ok(v),
        Err(CoreError::Http { status: 403, message }) => {
            tracing::warn!(
                "HTTP Range header rejected (403) for bytes {from}-{to}: {message}; retrying with &range= query param"
            );
            // Retry with `range=start-end` query param (native googlevideo convention)
            let range_url = with_range_query_param(url, from, to);
            fetch_range_once(http, &range_url, user_agent, origin, from, to, true).await
        }
        Err(e) => Err(e),
    }
}

async fn fetch_range_once(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    from: u64,
    to: u64,
    use_query_param_only: bool,
) -> Result<(Vec<u8>, Option<u64>)> {
    let mut last_err: Option<CoreError> = None;
    for attempt in 0..2 {
        let mut req = http
            .get(url)
            .headers(build_media_headers(user_agent, origin));
        if !use_query_param_only {
            req = req.header(RANGE, format!("bytes={from}-{to}"));
        }

        match req.send().await {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if status == 206 || status == 200 {
                    let total = resp
                        .headers()
                        .get(CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(parse_content_range_total)
                        .or_else(|| {
                            if status == 200 && from == 0 {
                                resp.content_length()
                            } else {
                                None
                            }
                        });
                    let bytes = read_response_capped(resp, MAX_RANGE_MEM_BYTES).await?;
                    if bytes.is_empty() && from > 0 {
                        return Err(CoreError::InvalidState(format!(
                            "empty range response for {from}-{to}"
                        )));
                    }
                    return Ok((bytes, total));
                }

                let diag = format_response_diag(resp.headers());
                tracing::warn!(
                    "CDN range {from}-{to} failed with HTTP {status} (query_param={use_query_param_only}, {diag})"
                );
                let err = CoreError::Http {
                    status,
                    message: format!("range {from}-{to} failed ({diag})"),
                };
                // Do not waste retries on 403 inside the same mode; escalate immediately to fallback/next client
                if status == 403 {
                    return Err(err);
                }
                last_err = Some(err);
            }
            Err(e) => {
                last_err = Some(CoreError::Network(e));
            }
        }
        if attempt == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }
    Err(last_err.unwrap_or_else(|| CoreError::InvalidState("range request failed".into())))
}

/// Streams a single GET response directly to `.part` on disk (zero full-track RAM buffer).
async fn download_streaming_get(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    part_path: &Path,
    dest: &Path,
    on_progress: Option<Arc<dyn Fn(f64) + Send + Sync>>,
) -> Result<()> {
    let mut resp = http
        .get(url)
        .headers(build_media_headers(user_agent, origin))
        .send()
        .await?;

    let status = resp.status().as_u16();
    if status != 200 && status != 206 {
        let diag = format_response_diag(resp.headers());
        tracing::warn!("Streaming single-GET failed with HTTP {status} ({diag})");
        return Err(CoreError::Http {
            status,
            message: format!("single-GET fallback failed ({diag})"),
        });
    }

    let total = resp.content_length().unwrap_or(0);
    if total > MAX_AUDIO_FILE_BYTES {
        return Err(CoreError::InvalidState(format!(
            "streaming audio exceeds max size cap ({total} > {MAX_AUDIO_FILE_BYTES})"
        )));
    }
    let mut file = tokio::fs::File::create(part_path).await?;
    let mut written: u64 = 0;

    while let Some(chunk) = resp.chunk().await? {
        if written.saturating_add(chunk.len() as u64) > MAX_AUDIO_FILE_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(CoreError::InvalidState(
                "streaming audio exceeded max size cap".into(),
            ));
        }
        file.write_all(&chunk).await?;
        written += chunk.len() as u64;
        if total > 0 {
            if let Some(ref cb) = on_progress {
                cb((written as f64 / total as f64).min(1.0));
            }
        }
    }

    if written == 0 {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(CoreError::InvalidState("streaming GET returned 0 bytes".into()));
    }

    file.flush().await?;
    let _ = file.sync_all().await;
    drop(file);
    tokio::fs::rename(part_path, dest).await?;
    if let Some(cb) = on_progress {
        cb(1.0);
    }
    Ok(())
}

/// Builds consistent media headers matching the InnerTube client that resolved the stream URL.
pub fn build_media_headers(user_agent: &str, origin: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let ua = HeaderValue::from_str(user_agent)
        .unwrap_or_else(|_| HeaderValue::from_static(crate::innertube::client::ANDROID_VR.user_agent));
    headers.insert(USER_AGENT, ua);
    headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
    headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
    if let Some(orig) = origin {
        if let Ok(hv) = HeaderValue::from_str(orig) {
            headers.insert(ORIGIN, hv);
        }
        if let Ok(rhv) = HeaderValue::from_str(&format!("{orig}/")) {
            headers.insert(REFERER, rhv);
        }
    }
    headers
}

/// Appends or replaces the `range=start-end` query parameter on a `googlevideo.com` URL.
pub fn with_range_query_param(raw_url: &str, from: u64, to: u64) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw_url) {
        let retained: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| k != "range")
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        parsed.set_query(None);
        {
            let mut pairs = parsed.query_pairs_mut();
            for (k, v) in retained {
                pairs.append_pair(&k, &v);
            }
            pairs.append_pair("range", &format!("{from}-{to}"));
        }
        parsed.to_string()
    } else if raw_url.contains('?') {
        format!("{raw_url}&range={from}-{to}")
    } else {
        format!("{raw_url}?range={from}-{to}")
    }
}

fn format_response_diag(headers: &HeaderMap) -> String {
    let keys = ["server", "content-type", "content-length", "x-content-type-options", "x-restrict", "date"];
    let mut parts = Vec::new();
    for key in keys {
        if let Some(val) = headers.get(key).and_then(|v| v.to_str().ok()) {
            parts.push(format!("{key}={val}"));
        }
    }
    if parts.is_empty() {
        "no diagnostic headers".to_string()
    } else {
        parts.join(", ")
    }
}

/// Extracts total length from `Content-Range: bytes 0-1048575/6012345`.
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_str) = header_val.rsplit_once('/')?;
    total_str.trim().parse::<u64>().ok()
}

/// Strips one or more leading ID3v2 tags from an HLS ADTS AAC segment so concatenated
/// segments form a clean raw `.aac` stream for Symphonia's `AdtsReader`.
pub fn strip_leading_id3v2(mut data: &[u8]) -> &[u8] {
    while data.len() >= 10 && &data[0..3] == b"ID3" {
        let size = (((data[6] & 0x7f) as usize) << 21)
            | (((data[7] & 0x7f) as usize) << 14)
            | (((data[8] & 0x7f) as usize) << 7)
            | ((data[9] & 0x7f) as usize);
        let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
        let total = 10 + size + footer;
        if total >= data.len() {
            return &[];
        }
        data = &data[total..];
    }
    data
}

/// Selects the best audio-only media playlist URI from a YouTube HLS master manifest.
/// Prefers `GROUP-ID="234"` (128 kbps AAC-LC), then `"233"`, then first `TYPE=AUDIO` entry.
pub fn parse_hls_audio_playlist_url(master_m3u8: &str) -> Option<String> {
    let mut best_233: Option<String> = None;
    let mut first_audio: Option<String> = None;

    for line in master_m3u8.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("#EXT-X-MEDIA:") || !trimmed.contains("TYPE=AUDIO") {
            continue;
        }
        let Some(after_uri) = trimmed.split("URI=\"").nth(1) else {
            continue;
        };
        let Some((uri, _)) = after_uri.split_once('"') else {
            continue;
        };
        if !is_allowed_media_url(uri) || uri.contains("hls_timedtext") {
            continue;
        }
        if trimmed.contains("GROUP-ID=\"234\"") || uri.contains("/itag/234/") {
            return Some(uri.to_string());
        }
        if (trimmed.contains("GROUP-ID=\"233\"") || uri.contains("/itag/233/"))
            && best_233.is_none()
        {
            best_233 = Some(uri.to_string());
        }
        if first_audio.is_none() {
            first_audio = Some(uri.to_string());
        }
    }
    best_233.or(first_audio)
}

/// Extracts ordered segment URLs from an HLS audio media playlist (HTTPS-only outside unit tests).
pub fn parse_hls_segment_urls(media_m3u8: &str) -> Vec<String> {
    media_m3u8
        .lines()
        .map(str::trim)
        .filter(|l| is_allowed_media_url(l))
        .take(MAX_HLS_SEGMENTS)
        .map(|s| s.to_string())
        .collect()
}

/// Downloads a YouTube HLS audio stream (`itag 234`/`233` ADTS AAC segments), strips each
/// segment's leading ID3v2 timestamp header, and streams raw ADTS AAC frames directly to disk.
pub async fn download_hls_audio(
    http: &reqwest::Client,
    master_url: &str,
    user_agent: &str,
    origin: Option<&str>,
    dest: &Path,
    on_progress: Option<Arc<dyn Fn(f64) + Send + Sync>>,
) -> Result<()> {
    if !is_allowed_media_url(master_url) {
        return Err(CoreError::InvalidState(
            "HLS master manifest URL rejected by allowlist".into(),
        ));
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part_path = dest.with_extension("part");
    let _ = tokio::fs::remove_file(&part_path).await;

    let master_resp = http
        .get(master_url)
        .headers(build_media_headers(user_agent, origin))
        .send()
        .await?;
    let m_status = master_resp.status().as_u16();
    if m_status != 200 {
        let diag = format_response_diag(master_resp.headers());
        return Err(CoreError::Http {
            status: m_status,
            message: format!("HLS master manifest failed ({diag})"),
        });
    }
    let master_bytes = read_response_capped(master_resp, MAX_HLS_MANIFEST_BYTES).await?;
    let master_text = String::from_utf8_lossy(&master_bytes);
    let audio_pl_url = parse_hls_audio_playlist_url(&master_text).ok_or_else(|| {
        CoreError::NotFound("No audio-only playlist found in HLS master manifest".into())
    })?;

    let pl_resp = http
        .get(&audio_pl_url)
        .headers(build_media_headers(user_agent, origin))
        .send()
        .await?;
    let p_status = pl_resp.status().as_u16();
    if p_status != 200 {
        let diag = format_response_diag(pl_resp.headers());
        return Err(CoreError::Http {
            status: p_status,
            message: format!("HLS audio playlist failed ({diag})"),
        });
    }
    let pl_bytes = read_response_capped(pl_resp, MAX_HLS_MANIFEST_BYTES).await?;
    let pl_text = String::from_utf8_lossy(&pl_bytes);
    let segments = parse_hls_segment_urls(&pl_text);
    if segments.is_empty() {
        return Err(CoreError::NotFound("HLS audio playlist contained 0 segments".into()));
    }

    let mut file = tokio::fs::File::create(&part_path).await?;
    let total = segments.len() as f64;
    let mut written: u64 = 0;

    for (idx, seg_url) in segments.iter().enumerate() {
        let mut last_err: Option<CoreError> = None;
        let mut seg_bytes: Option<Vec<u8>> = None;
        for attempt in 0..2 {
            match http
                .get(seg_url)
                .headers(build_media_headers(user_agent, origin))
                .send()
                .await
            {
                Ok(resp) => {
                    let s = resp.status().as_u16();
                    if s == 200 || s == 206 {
                        seg_bytes = Some(read_response_capped(resp, MAX_HLS_SEGMENT_BYTES).await?);
                        break;
                    }
                    let diag = format_response_diag(resp.headers());
                    last_err = Some(CoreError::Http {
                        status: s,
                        message: format!("HLS segment {idx} failed ({diag})"),
                    });
                }
                Err(e) => {
                    last_err = Some(CoreError::Network(e));
                }
            }
            if attempt == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
        let Some(raw) = seg_bytes else {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(last_err.unwrap_or_else(|| CoreError::InvalidState("HLS segment failed".into())));
        };
        let stripped = strip_leading_id3v2(&raw);
        if written.saturating_add(stripped.len() as u64) > MAX_AUDIO_FILE_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CoreError::InvalidState(
                "HLS audio download exceeded max size cap".into(),
            ));
        }
        file.write_all(stripped).await?;
        written += stripped.len() as u64;
        if let Some(ref cb) = on_progress {
            cb(((idx + 1) as f64 / total).min(1.0));
        }
    }

    if written == 0 {
        drop(file);
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(CoreError::InvalidState("HLS audio stream produced 0 bytes".into()));
    }

    file.flush().await?;
    let _ = file.sync_all().await;
    drop(file);
    tokio::fs::rename(&part_path, dest).await?;
    tracing::info!("Downloaded HLS ADTS AAC ({} segments, {written} bytes)", segments.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_range_header() {
        assert_eq!(
            parse_content_range_total("bytes 0-1048575/6012345"),
            Some(6_012_345)
        );
        assert_eq!(parse_content_range_total("bytes 0-10/*"), None);
    }

    #[test]
    fn builds_matching_media_headers_and_range_query_param() {
        let ua = "com.google.android.apps.youtube.vr.oculus/1.65.10";
        let headers = build_media_headers(ua, Some("https://www.youtube.com"));
        assert_eq!(headers.get(USER_AGENT).unwrap().to_str().unwrap(), ua);
        assert_eq!(headers.get(ACCEPT).unwrap().to_str().unwrap(), "*/*");
        assert_eq!(headers.get(CONNECTION).unwrap().to_str().unwrap(), "keep-alive");
        assert_eq!(
            headers.get(ORIGIN).unwrap().to_str().unwrap(),
            "https://www.youtube.com"
        );

        let updated = with_range_query_param(
            "https://rr1---sn.googlevideo.com/videoplayback?itag=140&range=0-100&expire=999",
            3_145_728,
            4_194_303,
        );
        assert!(updated.contains("itag=140"));
        assert!(updated.contains("range=3145728-4194303"));
        assert!(!updated.contains("range=0-100"));
    }

    #[tokio::test]
    async fn downloader_retries_query_range_and_falls_back_to_single_get_on_403() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload = b"SANJEVIBE_STREAMING_AUDIO_PAYLOAD_OK".to_vec();
        let body_clone = payload.clone();
        let seen_ua = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let seen_ua_srv = seen_ua.clone();

        let srv = tokio::spawn(async move {
            // Expect 3 requests:
            // 1) Range header -> 403
            // 2) ?range= query param -> 403
            // 3) plain GET fallback -> 200 full body
            for req_idx in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                if let Some(line) = req.lines().find(|l| l.to_ascii_lowercase().starts_with("user-agent:")) {
                    seen_ua_srv.lock().await.push(line.to_string());
                }
                if req_idx < 2 {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nServer: gvs 1.0\r\nConnection: close\r\n\r\n";
                    sock.write_all(resp.as_bytes()).await.unwrap();
                } else {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: audio/mp4\r\nConnection: close\r\n\r\n",
                        body_clone.len()
                    );
                    sock.write_all(header.as_bytes()).await.unwrap();
                    sock.write_all(&body_clone).await.unwrap();
                }
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("track.m4a");
        let client = reqwest::Client::new();
        let test_ua = "com.google.android.apps.youtube.vr.oculus/1.65.10";
        download_with_headers(
            &client,
            &format!("http://{addr}/videoplayback?itag=140"),
            test_ua,
            None,
            &dest,
            None,
        )
        .await
        .expect("single-GET fallback should succeed after Range 403s");

        srv.await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
        let uas = seen_ua.lock().await;
        assert_eq!(uas.len(), 3);
        assert!(uas.iter().all(|h| h.contains(test_ua)));
    }

    #[tokio::test]
    async fn downloader_serves_sequential_range_chunks_cleanly() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload: Vec<u8> = (0..(CHUNK_BYTES as usize + 1234))
            .map(|i| (i % 251) as u8)
            .collect();
        let total = payload.len();
        let body_clone = payload.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let range_line = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    .unwrap_or("Range: bytes=0-0");
                let spec = range_line.split('=').nth(1).unwrap_or("0-0").trim();
                let (s_str, e_str) = spec.split_once('-').unwrap_or(("0", "0"));
                let start = s_str.parse::<usize>().unwrap();
                let end = e_str.parse::<usize>().unwrap().min(total - 1);
                let slice = &body_clone[start..=end];
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                sock.write_all(header.as_bytes()).await.unwrap();
                sock.write_all(slice).await.unwrap();
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("chunked.m4a");
        let client = reqwest::Client::new();
        download_with_headers(
            &client,
            &format!("http://{addr}/videoplayback?itag=140"),
            "com.google.ios.youtube/21.03.1",
            None,
            &dest,
            None,
        )
        .await
        .expect("sequential range download should succeed");

        srv.await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }

    #[test]
    fn parses_hls_audio_playlist_and_strips_id3v2() {
        let master = r#"#EXTM3U
#EXT-X-MEDIA:URI="https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/233",TYPE=AUDIO,GROUP-ID="233"
#EXT-X-MEDIA:URI="https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/234",TYPE=AUDIO,GROUP-ID="234"
#EXT-X-MEDIA:URI="https://manifest.googlevideo.com/api/manifest/hls_timedtext_playlist/foo",TYPE=SUBTITLES
"#;
        assert_eq!(
            parse_hls_audio_playlist_url(master).as_deref(),
            Some("https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/234")
        );

        let pl = "#EXTM3U\n#EXTINF:3.0,\nhttps://rr1.googlevideo.com/seg0\n#EXTINF:4.0,\nhttps://rr1.googlevideo.com/seg1\n";
        assert_eq!(parse_hls_segment_urls(pl).len(), 2);

        // Synthetic ID3v2 header of 4 bytes payload (size=4) followed by ADTS syncword 0xFF 0xF1
        let seg = [b'I', b'D', b'3', 3, 0, 0, 0, 0, 0, 4, 1, 2, 3, 4, 0xff, 0xf1, 0x50];
        assert_eq!(strip_leading_id3v2(&seg), &[0xff, 0xf1, 0x50]);
    }

    #[test]
    fn media_url_allowlist_blocks_untrusted_and_non_https_hosts() {
        assert!(is_allowed_media_url("https://rr1---sn.googlevideo.com/videoplayback?itag=140"));
        assert!(is_allowed_media_url("https://manifest.googlevideo.com/api/manifest/hls_playlist/x"));
        assert!(!is_allowed_media_url("https://evil.example/googlevideo.com/audio.m4a"));
        assert!(!is_allowed_media_url("https://user:pass@rr1.googlevideo.com/a"));
        assert!(!is_allowed_media_url("https://rr1.googlevideo.com:8443/a"));
        assert!(!is_allowed_media_url("http://rr1.googlevideo.com/a"));
        assert!(!is_allowed_media_url("file:///etc/passwd"));
    }
}
