use crate::cache::progressive::ProgressiveBuffer;
use crate::error::{CoreError, Result};
use crate::perf::{jittered_backoff_ms, CancelToken, PlaybackMetrics};
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT, CONNECTION, CONTENT_RANGE, CONTENT_TYPE, ORIGIN, RANGE,
    REFERER, USER_AGENT,
};
use std::io::SeekFrom;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

pub const FIRST_CHUNK_BYTES: u64 = 256 * 1024; // 256 KiB fast initial burst for quick first PCM
pub const INITIAL_PLAYABLE_MIN_BYTES: u64 = 128 * 1024; // Adaptive floor for immediate Symphonia start
pub const PREFETCH_BUDGET_BYTES: u64 = 256 * 1024; // Bounded P1 prebuffer (never wastes whole tracks)
pub const CHUNK_BYTES: u64 = 512 * 1024; // 512 KiB sequential chunks (well under 4 MB RAM cap)
pub const MAX_AUDIO_FILE_BYTES: u64 = 200 * 1024 * 1024; // 200 MiB hard download cap
const MAX_RANGE_MEM_BYTES: usize = 2 * 1024 * 1024; // 2 MiB hard in-memory range chunk cap
const MAX_HLS_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_HLS_SEGMENTS: usize = 1000;
const MAX_HLS_SEGMENT_BYTES: usize = 8 * 1024 * 1024;
const MAX_CONCURRENT_CHUNKS: usize = 1; // Sequential paced requests prevent CDN burst 403s
const CHUNK_PACE_MS: u64 = 6; // Reduced pacing after initial burst prevents 403s without stalling startup
const SINGLE_GET_FLUSH_INTERVAL: u64 = 32 * 1024;

/// Computes an adaptive initial buffer threshold (`128..=256 KiB`) from measured throughput
/// and connection stability without bloating RAM or delaying cold startup.
pub fn adaptive_initial_buffer_bytes(throughput_bps: f64, constrained: bool) -> u64 {
    if constrained || (throughput_bps > 0.0 && throughput_bps < 500_000.0) {
        FIRST_CHUNK_BYTES
    } else if throughput_bps >= 2_000_000.0 {
        INITIAL_PLAYABLE_MIN_BYTES
    } else {
        192 * 1024
    }
}

pub fn is_allowed_media_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    let Some(host) = parsed
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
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

async fn read_response_capped(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    read_timed(resp, max_bytes, None).await
}
async fn read_timed(
    mut resp: reqwest::Response,
    max_bytes: usize,
    timing: Option<(&ProgressiveBuffer, Instant)>,
) -> Result<Vec<u8>> {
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
        if out.is_empty() && !chunk.is_empty() {
            if let Some((buf, start)) = timing {
                buf.record_first_byte_ms(start.elapsed().as_secs_f64() * 1000.0);
            }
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

struct ProgressiveAbortGuard {
    buf: Arc<ProgressiveBuffer>,
    armed: bool,
}

impl ProgressiveAbortGuard {
    fn new(buf: Arc<ProgressiveBuffer>) -> Self {
        Self { buf, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }

    fn fail_and_disarm(&mut self, msg: &str) {
        self.armed = false;
        self.buf.mark_failed(msg.to_string());
    }
}

impl Drop for ProgressiveAbortGuard {
    fn drop(&mut self) {
        if self.armed {
            self.buf.mark_aborted_if_incomplete();
        }
    }
}

/// Progressively downloads a remote audio stream directly into `buf`'s `.part` file,
/// publishing bytes immediately after chunk 0 (or every 32 KiB on single-GET) so Symphonia
/// begins decoding before the full track finishes downloading.
///
/// Respects `cancel` cooperatively at every request, read, and pacing delay, and caps
/// total bytes via `max_bytes_override` when used for bounded P1 prefetching.
#[allow(clippy::too_many_arguments)]
pub async fn download_progressive_with_headers(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    buf: Arc<ProgressiveBuffer>,
    cancel: CancelToken,
    metrics: Option<&PlaybackMetrics>,
    start_offset: u64,
    byte_budget: Option<u64>,
) -> Result<u64> {
    let mut guard = ProgressiveAbortGuard::new(buf.clone());
    let res = download_progressive_inner(
        http,
        url,
        user_agent,
        origin,
        buf,
        cancel.clone(),
        metrics,
        start_offset,
        byte_budget,
    )
    .await;
    match &res {
        Ok(_) => guard.disarm(),
        Err(_) if byte_budget.is_some() && cancel.is_cancelled() => guard.disarm(),
        Err(e) => guard.fail_and_disarm(&e.to_string()),
    }
    res
}

#[allow(clippy::too_many_arguments)]
async fn download_progressive_inner(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    buf: Arc<ProgressiveBuffer>,
    cancel: CancelToken,
    metrics: Option<&PlaybackMetrics>,
    start_offset: u64,
    byte_budget: Option<u64>,
) -> Result<u64> {
    if !is_allowed_media_url(url) {
        return Err(CoreError::InvalidState(
            "audio stream URL rejected by media host allowlist".into(),
        ));
    }
    if cancel.is_cancelled() {
        return Err(CoreError::InvalidState("download cancelled".into()));
    }
    if let Some(parent) = buf.part_path().parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let mut offset = start_offset;
    let known_total = buf.total_bytes();
    if known_total > 0 && offset > known_total {
        return Err(CoreError::InvalidState("resume past end of audio".into()));
    }
    if known_total > 0 && offset == known_total {
        buf.mark_complete();
        return Ok(offset);
    }
    let first_end = if offset == 0 {
        let cap = byte_budget
            .or_else(|| {
                metrics.map(|m| adaptive_initial_buffer_bytes(m.last_throughput_bps(), false))
            })
            .unwrap_or(FIRST_CHUNK_BYTES)
            .min(FIRST_CHUNK_BYTES);
        cap.saturating_sub(1)
    } else {
        offset + CHUNK_BYTES - 1
    };
    let requested_first_len = first_end.saturating_sub(start_offset).saturating_add(1);

    if offset == 0 {
        let _ = tokio::fs::remove_file(buf.part_path()).await;
    }

    if let Some(m) = metrics {
        m.network_requests.fetch_add(1, Ordering::Relaxed);
    }
    let chunk_t0 = Instant::now();
    let first_res = fetch_chunk_with_fallback_cancel(
        http,
        url,
        user_agent,
        origin,
        offset,
        first_end,
        &cancel,
        metrics,
        Some((&buf, chunk_t0)),
    )
    .await;

    let (offset_after_first, total_opt, mut file) = match first_res {
        Ok(RangeReply::Partial(bytes, total)) => {
            if offset.saturating_add(bytes.len() as u64) > MAX_AUDIO_FILE_BYTES {
                return Err(CoreError::InvalidState(format!(
                    "audio stream exceeds max size cap ({MAX_AUDIO_FILE_BYTES})"
                )));
            }
            if let Some(t) = total {
                if t > MAX_AUDIO_FILE_BYTES {
                    return Err(CoreError::InvalidState(format!(
                        "audio stream exceeds max size cap ({t} > {MAX_AUDIO_FILE_BYTES})"
                    )));
                }
                buf.set_total(t);
            }
            let mut file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(start_offset == 0)
                .open(buf.part_path())
                .await?;
            file.seek(SeekFrom::Start(offset)).await?;
            file.write_all(&bytes).await?;
            file.flush().await?;
            let next_off = offset.saturating_add(bytes.len() as u64);
            buf.record_written(next_off);
            (next_off, total, file)
        }
        Ok(RangeReply::StreamedPartial(written, total, file)) => {
            if let Some(t) = total {
                if t > MAX_AUDIO_FILE_BYTES {
                    return Err(CoreError::InvalidState(format!(
                        "audio stream exceeds max size cap ({t} > {MAX_AUDIO_FILE_BYTES})"
                    )));
                }
                buf.set_total(t);
            }
            (offset.saturating_add(written), total, file)
        }
        Ok(RangeReply::Full(resp)) => {
            return stream_body(resp, chunk_t0, buf, cancel, byte_budget).await
        }
        Err(CoreError::Http {
            status: 403,
            message,
        }) => {
            if cancel.is_cancelled() {
                return Err(CoreError::InvalidState("download cancelled".into()));
            }
            tracing::warn!(
                "Range {offset} failed with 403 ({message}); trying progressive single-GET fallback"
            );
            return download_streaming_get_progressive(
                http,
                url,
                user_agent,
                origin,
                buf,
                cancel,
                metrics,
                byte_budget,
            )
            .await;
        }
        Err(CoreError::Http { status: 416, .. }) if start_offset > 0 && known_total == 0 => {
            buf.mark_complete();
            return Ok(offset);
        }
        Err(e) => return Err(e),
    };

    let first_len = offset_after_first.saturating_sub(offset);
    offset = offset_after_first;

    let elapsed_s = chunk_t0.elapsed().as_secs_f64().max(0.001);
    let measured_bps = first_len as f64 / elapsed_s;

    if let Some(m) = metrics {
        m.record_throughput_bps(measured_bps);
    }

    let total = match total_opt {
        Some(t) if t > offset => t,
        Some(_) => {
            file.sync_all().await?;
            drop(file);
            buf.mark_complete();
            return Ok(offset);
        }
        None => {
            // Only finalize chunk 0 when the server returned a genuinely short response;
            // never finalize a full 256 KiB slice just because Content-Range total was "*".
            if start_offset == 0 && first_len < requested_first_len {
                file.sync_all().await?;
                drop(file);
                buf.mark_complete();
                return Ok(offset);
            }
            buf.total_bytes()
        }
    };

    if let Some(budget) = byte_budget {
        if offset >= budget {
            drop(file);
            return Ok(offset);
        }
    }

    // Sequential gently paced chunk loop (`MAX_CONCURRENT_CHUNKS == 1`)
    debug_assert_eq!(MAX_CONCURRENT_CHUNKS, 1);
    let mut chunk_idx = 1usize;
    while total == 0 || offset < total {
        if cancel.is_cancelled() {
            drop(file);
            return Err(CoreError::InvalidState("download cancelled".into()));
        }
        if let Some(budget) = byte_budget {
            if offset >= budget {
                drop(file);
                return Ok(offset);
            }
        }
        let target_chunk = byte_budget
            .map(|b| b.saturating_sub(offset).min(CHUNK_BYTES))
            .unwrap_or(CHUNK_BYTES);
        if target_chunk == 0 {
            break;
        }
        let end = if total > 0 {
            (offset + target_chunk).min(total) - 1
        } else {
            offset + target_chunk - 1
        };

        // Keep initial ~1 MiB unthrottled for instant playback headroom; pace gently afterward.
        if chunk_idx >= 2 {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(CHUNK_PACE_MS)) => {}
                _ = cancel.cancelled() => {
                    drop(file);
                    return Err(CoreError::InvalidState("download cancelled".into()));
                }
            }
        }

        if let Some(m) = metrics {
            m.network_requests.fetch_add(1, Ordering::Relaxed);
        }
        match fetch_chunk_with_fallback_cancel(
            http, url, user_agent, origin, offset, end, &cancel, metrics, None,
        )
        .await
        {
            Ok(RangeReply::Full(_)) => {
                return Err(CoreError::InvalidState(
                    "unexpected full response on resume".into(),
                ))
            }
            Ok(RangeReply::Partial(bytes, maybe_total)) => {
                if let Some(t) = maybe_total {
                    if t > MAX_AUDIO_FILE_BYTES {
                        drop(file);
                        return Err(CoreError::InvalidState(format!(
                            "audio stream exceeds max size cap ({t} > {MAX_AUDIO_FILE_BYTES})"
                        )));
                    }
                    buf.set_total(t);
                }
                if bytes.is_empty() {
                    break;
                }
                if offset.saturating_add(bytes.len() as u64) > MAX_AUDIO_FILE_BYTES {
                    drop(file);
                    return Err(CoreError::InvalidState(format!(
                        "audio stream exceeded max size cap ({MAX_AUDIO_FILE_BYTES})"
                    )));
                }
                file.seek(SeekFrom::Start(offset)).await?;
                file.write_all(&bytes).await?;
                file.flush().await?;
                let got = bytes.len() as u64;
                offset = offset.saturating_add(got);
                buf.record_written(offset);
                chunk_idx += 1;
                if total == 0 && got < target_chunk {
                    break;
                }
            }
            Ok(RangeReply::StreamedPartial(..)) => {
                unreachable!("streamed partial is only returned for chunk 0")
            }
            Err(CoreError::Http { status: 416, .. }) if total == 0 && offset > 0 => {
                break;
            }
            Err(CoreError::Http {
                status: 403,
                message,
            }) => {
                drop(file);
                if byte_budget.is_some() || start_offset > 0 {
                    return Err(CoreError::Http {
                        status: 403,
                        message,
                    });
                }
                tracing::warn!(
                    "Range {offset}-{end} returned 403 ({message}); escalating for client recovery"
                );
                return Err(CoreError::Http {
                    status: 403,
                    message: format!("range {offset}-{end} failed: {message}"),
                });
            }
            Err(e) => {
                drop(file);
                return Err(e);
            }
        }
    }

    file.sync_all().await?;
    drop(file);
    buf.mark_complete();
    Ok(offset)
}

#[allow(clippy::too_many_arguments)]
async fn download_streaming_get_progressive(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    buf: Arc<ProgressiveBuffer>,
    cancel: CancelToken,
    metrics: Option<&PlaybackMetrics>,
    byte_budget: Option<u64>,
) -> Result<u64> {
    if let Some(m) = metrics {
        m.network_requests.fetch_add(1, Ordering::Relaxed);
    }
    // Use header timeout (NOT whole-body timeout) so streaming tracks longer than 12s succeed.
    let sent = Instant::now();
    let send_fut = tokio::time::timeout(
        Duration::from_secs(10),
        http.get(url)
            .headers(build_media_headers(user_agent, origin))
            .send(),
    );
    let resp = tokio::select! {
        r = send_fut => match r {
            Ok(inner) => inner?,
            Err(_) => return Err(CoreError::InvalidState("streaming GET header timeout".into())),
        },
        _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
    };

    stream_body(resp, sent, buf, cancel, byte_budget).await
}

async fn stream_body(
    mut resp: reqwest::Response,
    sent: Instant,
    buf: Arc<ProgressiveBuffer>,
    cancel: CancelToken,
    byte_budget: Option<u64>,
) -> Result<u64> {
    let status = resp.status().as_u16();
    if status != 200 && status != 206 {
        let diag = format_response_diag(resp.headers());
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
    if total > 0 {
        buf.set_total(total);
    }

    let mut file = tokio::fs::File::create(buf.part_path()).await?;
    let mut written: u64 = 0;
    let mut since_flush: u64 = 0;

    loop {
        let next = tokio::select! {
            c = tokio::time::timeout(Duration::from_secs(10), resp.chunk()) => match c {
                Ok(inner) => inner?,
                Err(_) => {
                    drop(file);
                    return Err(CoreError::InvalidState("streaming GET chunk read timeout".into()));
                }
            },
            _ = cancel.cancelled() => {
                drop(file);
                return Err(CoreError::InvalidState("download cancelled".into()));
            }
        };
        let Some(chunk) = next else {
            break;
        };
        if written == 0 && !chunk.is_empty() {
            buf.record_first_byte_ms(sent.elapsed().as_secs_f64() * 1000.0);
        }
        if written.saturating_add(chunk.len() as u64) > MAX_AUDIO_FILE_BYTES {
            drop(file);
            return Err(CoreError::InvalidState(
                "streaming audio exceeded max size cap".into(),
            ));
        }
        let take = byte_budget.map_or(chunk.len(), |b| {
            b.saturating_sub(written).min(chunk.len() as u64) as usize
        });
        file.write_all(&chunk[..take]).await?;
        written += take as u64;
        since_flush += take as u64;
        if since_flush >= SINGLE_GET_FLUSH_INTERVAL {
            file.flush().await?;
            buf.record_written(written);
            since_flush = 0;
        }
        if let Some(budget) = byte_budget {
            if written >= budget {
                file.flush().await?;
                buf.record_written(written);
                drop(file);
                return Ok(written);
            }
        }
    }

    if written == 0 {
        return Err(CoreError::InvalidState(
            "streaming GET returned 0 bytes".into(),
        ));
    }
    file.flush().await?;
    file.sync_all().await?;
    buf.record_written(written);
    drop(file);
    buf.mark_complete();
    Ok(written)
}

#[derive(Debug)]
enum RangeReply {
    Partial(Vec<u8>, Option<u64>),
    StreamedPartial(u64, Option<u64>, tokio::fs::File),
    Full(reqwest::Response),
}

#[allow(clippy::too_many_arguments)]
async fn fetch_chunk_with_fallback_cancel(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    from: u64,
    to: u64,
    cancel: &CancelToken,
    metrics: Option<&PlaybackMetrics>,
    timing: Option<(&ProgressiveBuffer, Instant)>,
) -> Result<RangeReply> {
    match fetch_range_once_cancel(
        http, url, user_agent, origin, from, to, false, cancel, timing,
    )
    .await
    {
        Ok(v) => Ok(v),
        Err(CoreError::Http {
            status: 403,
            message,
        }) => {
            if cancel.is_cancelled() {
                return Err(CoreError::InvalidState("download cancelled".into()));
            }
            if let Some(m) = metrics {
                m.recovery_attempts.fetch_add(1, Ordering::Relaxed);
                m.network_requests.fetch_add(1, Ordering::Relaxed);
            }
            tracing::warn!(
                "HTTP Range header rejected (403) for bytes {from}-{to}: {message}; retrying with &range= query param"
            );
            let range_url = with_range_query_param(url, from, to);
            fetch_range_once_cancel(
                http, &range_url, user_agent, origin, from, to, true, cancel, timing,
            )
            .await
        }
        Err(e) => Err(e),
    }
}

// Only accept a range rejection as EOF when the server confirms our exact offset.
fn confirmed_range_end(headers: &HeaderMap, offset: u64) -> bool {
    let Some(value) = headers.get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some((unit, size)) = value.split_once(" */") else {
        return false;
    };
    offset > 0 && unit.eq_ignore_ascii_case("bytes") && size.parse::<u64>() == Ok(offset)
}

#[allow(clippy::too_many_arguments)]
async fn fetch_range_once_cancel(
    http: &reqwest::Client,
    url: &str,
    user_agent: &str,
    origin: Option<&str>,
    from: u64,
    to: u64,
    use_query_param_only: bool,
    cancel: &CancelToken,
    timing: Option<(&ProgressiveBuffer, Instant)>,
) -> Result<RangeReply> {
    let mut last_err: Option<CoreError> = None;
    for attempt in 0..2u32 {
        if cancel.is_cancelled() {
            return Err(CoreError::InvalidState("download cancelled".into()));
        }
        let mut req = http
            .get(url)
            .headers(build_media_headers(user_agent, origin))
            .timeout(Duration::from_secs(if from == 0 { 6 } else { 8 }));
        if !use_query_param_only {
            req = req.header(RANGE, format!("bytes={from}-{to}"));
        }

        let resp_res = tokio::select! {
            r = req.send() => r,
            _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
        };
        match resp_res {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if status == 416 && !confirmed_range_end(resp.headers(), from) {
                    return Err(CoreError::InvalidState("unverified range end".into()));
                }
                if status == 200 && from > 0 {
                    let diag = format_response_diag(resp.headers());
                    return Err(CoreError::Http {
                        status: 200,
                        message: format!("unexpected full-body 200 for range {from}-{to} ({diag})"),
                    });
                }
                // A server ignoring Range can send an entire track. Stream it directly.
                if status == 200 && from == 0 {
                    if let Some(ct) = resp
                        .headers()
                        .get(CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                    {
                        if is_non_media_content_type(ct) {
                            return Err(CoreError::InvalidState(format!(
                                "rejected non-media content-type '{ct}'"
                            )));
                        }
                    }
                    return Ok(RangeReply::Full(resp));
                }
                if status == 206 {
                    if let Some(ct) = resp
                        .headers()
                        .get(CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                    {
                        if is_non_media_content_type(ct) {
                            return Err(CoreError::InvalidState(format!(
                                "rejected non-media content-type '{ct}'"
                            )));
                        }
                    }
                    let cr = resp
                        .headers()
                        .get(CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok());
                    if let Some(cr_val) = cr {
                        if let Some(start) = parse_content_range_start(cr_val) {
                            if start != from {
                                return Err(CoreError::InvalidState(format!(
                                    "mismatched Content-Range start {start} != requested {from}"
                                )));
                            }
                        }
                    }
                    let total = cr.and_then(parse_content_range_total);
                    if from == 0 {
                        if let Some((buf, start)) = timing {
                            return stream_initial_range_to_part(
                                resp, buf, start, total, from, to, cancel,
                            )
                            .await;
                        }
                    }
                    let bytes = tokio::select! {
                        b = read_timed(resp, MAX_RANGE_MEM_BYTES,timing) => b?,
                        _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
                    };
                    if bytes.is_empty() {
                        return Err(CoreError::InvalidState(format!(
                            "empty range response for {from}-{to}"
                        )));
                    }
                    return Ok(RangeReply::Partial(bytes, total));
                }

                let diag = format_response_diag(resp.headers());
                let err = CoreError::Http {
                    status,
                    message: format!("range {from}-{to} failed ({diag})"),
                };
                if matches!(status, 403 | 404 | 410 | 416) {
                    return Err(err);
                }
                last_err = Some(err);
            }
            Err(e) => {
                last_err = Some(CoreError::from(e));
            }
        }
        if attempt == 0 {
            let delay = jittered_backoff_ms(180, attempt, 600, from ^ to);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
            }
        }
    }
    Err(last_err.unwrap_or_else(|| CoreError::InvalidState("range request failed".into())))
}

async fn stream_initial_range_to_part(
    mut resp: reqwest::Response,
    buf: &ProgressiveBuffer,
    start: Instant,
    total: Option<u64>,
    from: u64,
    to: u64,
    cancel: &CancelToken,
) -> Result<RangeReply> {
    if let Some(t) = total {
        if t > MAX_AUDIO_FILE_BYTES {
            return Err(CoreError::InvalidState(format!(
                "audio stream exceeds max size cap ({t} > {MAX_AUDIO_FILE_BYTES})"
            )));
        }
        buf.set_total(t);
    }
    if let Some(cl) = resp.content_length() {
        if cl as usize > MAX_RANGE_MEM_BYTES {
            return Err(CoreError::InvalidState(format!(
                "response exceeded size limit ({cl} > {MAX_RANGE_MEM_BYTES})"
            )));
        }
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(buf.part_path())
        .await?;
    let mut written: u64 = 0;
    let mut unflushed: u64 = 0;
    loop {
        let next = tokio::select! {
            c = resp.chunk() => c?,
            _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
        };
        let Some(chunk) = next else {
            break;
        };
        if chunk.is_empty() {
            continue;
        }
        if written == 0 {
            buf.record_first_byte_ms(start.elapsed().as_secs_f64() * 1000.0);
        }
        if written.saturating_add(chunk.len() as u64) > MAX_RANGE_MEM_BYTES as u64 {
            return Err(CoreError::InvalidState(format!(
                "response body exceeded size limit ({MAX_RANGE_MEM_BYTES})"
            )));
        }
        file.write_all(&chunk).await?;
        written = written.saturating_add(chunk.len() as u64);
        unflushed = unflushed.saturating_add(chunk.len() as u64);
        if unflushed >= SINGLE_GET_FLUSH_INTERVAL {
            file.flush().await?;
            buf.record_written(written);
            unflushed = 0;
        }
    }
    if written == 0 {
        return Err(CoreError::InvalidState(format!(
            "empty range response for {from}-{to}"
        )));
    }
    if unflushed > 0 {
        file.flush().await?;
        buf.record_written(written);
    }
    Ok(RangeReply::StreamedPartial(written, total, file))
}

/// Progressively downloads a YouTube HLS audio stream (`itag 234`/`233` ADTS AAC segments),
/// publishing bytes to `buf` after segment 0 and every subsequent segment so playback starts early.
pub async fn download_hls_progressive(
    http: &reqwest::Client,
    master_url: &str,
    user_agent: &str,
    origin: Option<&str>,
    buf: Arc<ProgressiveBuffer>,
    cancel: CancelToken,
    metrics: Option<&PlaybackMetrics>,
) -> Result<u64> {
    let mut guard = ProgressiveAbortGuard::new(buf.clone());
    let res =
        download_hls_progressive_inner(http, master_url, user_agent, origin, buf, cancel, metrics)
            .await;
    match &res {
        Ok(_) => guard.disarm(),
        Err(e) => guard.fail_and_disarm(&e.to_string()),
    }
    res
}

async fn download_hls_progressive_inner(
    http: &reqwest::Client,
    master_url: &str,
    user_agent: &str,
    origin: Option<&str>,
    buf: Arc<ProgressiveBuffer>,
    cancel: CancelToken,
    metrics: Option<&PlaybackMetrics>,
) -> Result<u64> {
    if !is_allowed_media_url(master_url) {
        return Err(CoreError::InvalidState(
            "HLS master manifest URL rejected by allowlist".into(),
        ));
    }
    if cancel.is_cancelled() {
        return Err(CoreError::InvalidState("download cancelled".into()));
    }
    if let Some(parent) = buf.part_path().parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let _ = tokio::fs::remove_file(buf.part_path()).await;

    if let Some(m) = metrics {
        m.network_requests.fetch_add(1, Ordering::Relaxed);
    }
    let master_resp = tokio::select! {
        r = http.get(master_url).headers(build_media_headers(user_agent, origin)).timeout(Duration::from_secs(6)).send() => r?,
        _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
    };
    let m_status = master_resp.status().as_u16();
    if m_status != 200 {
        return Err(CoreError::Http {
            status: m_status,
            message: format!(
                "HLS master manifest failed ({})",
                format_response_diag(master_resp.headers())
            ),
        });
    }
    let master_bytes = tokio::select! {
        b = read_response_capped(master_resp, MAX_HLS_MANIFEST_BYTES) => b?,
        _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
    };
    let master_text = String::from_utf8_lossy(&master_bytes);
    let audio_pl_url = parse_hls_audio_playlist_url(&master_text).ok_or_else(|| {
        CoreError::NotFound("No audio-only playlist found in HLS master manifest".into())
    })?;

    if let Some(m) = metrics {
        m.network_requests.fetch_add(1, Ordering::Relaxed);
    }
    let pl_resp = tokio::select! {
        r = http.get(&audio_pl_url).headers(build_media_headers(user_agent, origin)).timeout(Duration::from_secs(6)).send() => r?,
        _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
    };
    let p_status = pl_resp.status().as_u16();
    if p_status != 200 {
        return Err(CoreError::Http {
            status: p_status,
            message: format!(
                "HLS audio playlist failed ({})",
                format_response_diag(pl_resp.headers())
            ),
        });
    }
    let pl_bytes = tokio::select! {
        b = read_response_capped(pl_resp, MAX_HLS_MANIFEST_BYTES) => b?,
        _ = cancel.cancelled() => return Err(CoreError::InvalidState("download cancelled".into())),
    };
    let pl_text = String::from_utf8_lossy(&pl_bytes);
    let segments = parse_hls_segment_urls(&pl_text);
    if segments.is_empty() {
        return Err(CoreError::NotFound(
            "HLS audio playlist contained 0 segments".into(),
        ));
    }

    let mut file = tokio::fs::File::create(buf.part_path()).await?;
    let mut written: u64 = 0;

    for (idx, seg_url) in segments.iter().enumerate() {
        if cancel.is_cancelled() {
            drop(file);
            return Err(CoreError::InvalidState("download cancelled".into()));
        }
        let mut last_err: Option<CoreError> = None;
        let mut seg_bytes: Option<Vec<u8>> = None;
        for attempt in 0..2u32 {
            if let Some(m) = metrics {
                m.network_requests.fetch_add(1, Ordering::Relaxed);
            }
            let send_fut = http
                .get(seg_url)
                .headers(build_media_headers(user_agent, origin))
                .timeout(Duration::from_secs(8))
                .send();
            match tokio::select! {
                r = send_fut => r,
                _ = cancel.cancelled() => {
                    drop(file);
                    return Err(CoreError::InvalidState("download cancelled".into()));
                }
            } {
                Ok(resp) => {
                    let s = resp.status().as_u16();
                    if s == 200 || s == 206 {
                        let raw_bytes = tokio::select! {
                            b = read_response_capped(resp, MAX_HLS_SEGMENT_BYTES) => b?,
                            _ = cancel.cancelled() => {
                                drop(file);
                                return Err(CoreError::InvalidState("download cancelled".into()));
                            }
                        };
                        seg_bytes = Some(raw_bytes);
                        break;
                    }
                    let err = CoreError::Http {
                        status: s,
                        message: format!(
                            "HLS segment {idx} failed ({})",
                            format_response_diag(resp.headers())
                        ),
                    };
                    if matches!(s, 403 | 404 | 410) {
                        drop(file);
                        return Err(err);
                    }
                    last_err = Some(err);
                }
                Err(e) => last_err = Some(CoreError::from(e)),
            }
            if attempt == 0 {
                let d = jittered_backoff_ms(180, attempt, 500, idx as u64);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(d)) => {}
                    _ = cancel.cancelled() => {
                        drop(file);
                        return Err(CoreError::InvalidState("download cancelled".into()));
                    }
                }
            }
        }
        let Some(raw) = seg_bytes else {
            drop(file);
            return Err(
                last_err.unwrap_or_else(|| CoreError::InvalidState("HLS segment failed".into()))
            );
        };
        let stripped = strip_leading_id3v2(&raw);
        if written.saturating_add(stripped.len() as u64) > MAX_AUDIO_FILE_BYTES {
            drop(file);
            return Err(CoreError::InvalidState(
                "HLS audio download exceeded max size cap".into(),
            ));
        }
        file.write_all(stripped).await?;
        file.flush().await?;
        written += stripped.len() as u64;
        buf.record_written(written);
    }

    if written == 0 {
        return Err(CoreError::InvalidState(
            "HLS audio stream produced 0 bytes".into(),
        ));
    }
    file.sync_all().await?;
    drop(file);
    buf.mark_complete();
    Ok(written)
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

    let first_res =
        fetch_chunk_with_fallback(http, url, user_agent, origin, 0, FIRST_CHUNK_BYTES - 1).await;

    let (first_bytes, total_opt) = match first_res {
        Ok(res) => res,
        Err(CoreError::Http {
            status: 403,
            message,
        }) => {
            tracing::warn!(
                "Range 0 failed with 403 ({message}); trying streaming single-GET fallback"
            );
            return download_streaming_get(
                http,
                url,
                user_agent,
                origin,
                &part_path,
                dest,
                on_progress,
            )
            .await;
        }
        Err(e) => return Err(e),
    };

    // Only treat chunk 0 as complete when total is known and fits, or the server returned
    // a short response. Never truncate a full 256 KiB slice when Content-Range total is "*".
    let total = match total_opt {
        Some(t) if t > MAX_AUDIO_FILE_BYTES => {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CoreError::InvalidState(format!(
                "audio stream exceeds max size cap ({t} > {MAX_AUDIO_FILE_BYTES})"
            )));
        }
        Some(t) if t > first_bytes.len() as u64 => t,
        Some(_) => {
            let mut file = tokio::fs::File::create(&part_path).await?;
            file.write_all(&first_bytes).await?;
            file.flush().await?;
            file.sync_all().await?;
            tokio::fs::rename(&part_path, dest).await?;
            if let Some(cb) = on_progress {
                cb(1.0);
            }
            return Ok(());
        }
        None if (first_bytes.len() as u64) < FIRST_CHUNK_BYTES => {
            let mut file = tokio::fs::File::create(&part_path).await?;
            file.write_all(&first_bytes).await?;
            file.flush().await?;
            file.sync_all().await?;
            tokio::fs::rename(&part_path, dest).await?;
            if let Some(cb) = on_progress {
                cb(1.0);
            }
            return Ok(());
        }
        None => 0,
    };

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&part_path)
        .await?;
    if total > 0 {
        file.set_len(total).await?;
    }
    file.seek(SeekFrom::Start(0)).await?;
    file.write_all(&first_bytes).await?;

    let mut offset = first_bytes.len() as u64;
    let total_chunks = if total > 0 {
        ((total.saturating_sub(1)) / CHUNK_BYTES + 1).max(1) as f64
    } else {
        1.0
    };
    let mut completed = 1usize;
    if total > 0 {
        if let Some(ref cb) = on_progress {
            cb((completed as f64 / total_chunks).min(1.0));
        }
    }

    // Sequential gently paced chunk loop (`MAX_CONCURRENT_CHUNKS == 1`)
    debug_assert_eq!(MAX_CONCURRENT_CHUNKS, 1);
    while total == 0 || offset < total {
        let end = if total > 0 {
            (offset + CHUNK_BYTES).min(total) - 1
        } else {
            offset + CHUNK_BYTES - 1
        };
        tokio::time::sleep(std::time::Duration::from_millis(CHUNK_PACE_MS)).await;

        match fetch_chunk_with_fallback(http, url, user_agent, origin, offset, end).await {
            Ok((bytes, _)) => {
                if bytes.is_empty() {
                    break;
                }
                if offset.saturating_add(bytes.len() as u64) > MAX_AUDIO_FILE_BYTES {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(CoreError::InvalidState(format!(
                        "audio stream exceeded max size cap ({MAX_AUDIO_FILE_BYTES})"
                    )));
                }
                file.seek(SeekFrom::Start(offset)).await?;
                file.write_all(&bytes).await?;
                let got = bytes.len() as u64;
                offset = offset.saturating_add(got);
                completed += 1;
                if total > 0 {
                    if let Some(ref cb) = on_progress {
                        cb((completed as f64 / total_chunks).min(1.0));
                    }
                }
                if total == 0 && got < CHUNK_BYTES {
                    break;
                }
            }
            Err(CoreError::Http { status: 416, .. }) if total == 0 && offset > 0 => {
                break;
            }
            Err(CoreError::Http {
                status: 403,
                message,
            }) => {
                tracing::warn!(
                    "Range {offset}-{end} returned 403 ({message}); switching to streaming single-GET fallback"
                );
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return download_streaming_get(
                    http,
                    url,
                    user_agent,
                    origin,
                    &part_path,
                    dest,
                    on_progress,
                )
                .await;
            }
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(e);
            }
        }
    }

    file.flush().await?;
    file.sync_all().await?;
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
        Err(CoreError::Http {
            status: 403,
            message,
        }) => {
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
                if status == 416 && !confirmed_range_end(resp.headers(), from) {
                    return Err(CoreError::InvalidState("unverified range end".into()));
                }
                if status == 200 && from > 0 {
                    let diag = format_response_diag(resp.headers());
                    return Err(CoreError::Http {
                        status: 200,
                        message: format!("unexpected full-body 200 for range {from}-{to} ({diag})"),
                    });
                }
                if status == 206 || status == 200 {
                    if let Some(ct) = resp
                        .headers()
                        .get(CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                    {
                        if is_non_media_content_type(ct) {
                            return Err(CoreError::InvalidState(format!(
                                "rejected non-media content-type '{ct}'"
                            )));
                        }
                    }
                    let cr = resp
                        .headers()
                        .get(CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok());
                    if status == 206 {
                        if let Some(start) = cr.and_then(parse_content_range_start) {
                            if start != from {
                                return Err(CoreError::InvalidState(format!(
                                    "mismatched Content-Range start {start} != requested {from}"
                                )));
                            }
                        }
                    }
                    let total = cr.and_then(parse_content_range_total).or_else(|| {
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
                // Do not waste retries on 403/404/410/416 inside the same mode; escalate immediately
                if matches!(status, 403 | 404 | 410 | 416) {
                    return Err(err);
                }
                last_err = Some(err);
            }
            Err(e) => {
                last_err = Some(CoreError::from(e));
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
        return Err(CoreError::InvalidState(
            "streaming GET returned 0 bytes".into(),
        ));
    }

    file.flush().await?;
    file.sync_all().await?;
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
    let ua = HeaderValue::from_str(user_agent).unwrap_or_else(|_| {
        HeaderValue::from_static(crate::innertube::client::ANDROID_VR.user_agent)
    });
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
    let keys = [
        "server",
        "content-type",
        "content-length",
        "x-content-type-options",
        "x-restrict",
        "date",
    ];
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

/// Extracts start byte offset from `Content-Range: bytes 1024-2047/6012345`.
pub fn parse_content_range_start(header_val: &str) -> Option<u64> {
    let rest = header_val
        .trim()
        .strip_prefix("bytes ")
        .or_else(|| header_val.trim().strip_prefix("BYTES "))?;
    let (range_part, _) = rest.split_once('/')?;
    let (start_str, _) = range_part.split_once('-')?;
    start_str.trim().parse::<u64>().ok()
}

/// Rejects obvious non-media error responses (HTML/JSON/plain text) before writing to audio cache.
pub fn is_non_media_content_type(header_val: &str) -> bool {
    let mime = header_val
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    mime.starts_with("text/") || mime == "application/json" || mime == "application/xml"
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
        return Err(CoreError::NotFound(
            "HLS audio playlist contained 0 segments".into(),
        ));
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
                    last_err = Some(CoreError::from(e));
                }
            }
            if attempt == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
        let Some(raw) = seg_bytes else {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(
                last_err.unwrap_or_else(|| CoreError::InvalidState("HLS segment failed".into()))
            );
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
        return Err(CoreError::InvalidState(
            "HLS audio stream produced 0 bytes".into(),
        ));
    }

    file.flush().await?;
    let _ = file.sync_all().await;
    drop(file);
    tokio::fs::rename(&part_path, dest).await?;
    tracing::info!(
        "Downloaded HLS ADTS AAC ({} segments, {written} bytes)",
        segments.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_rejection_requires_exact_confirmed_length() {
        let mut headers = HeaderMap::new();
        assert!(!confirmed_range_end(&headers, 32));
        headers.insert(CONTENT_RANGE, HeaderValue::from_static("bytes */64"));
        assert!(!confirmed_range_end(&headers, 32));
        assert!(!confirmed_range_end(&headers, 96));
        assert!(confirmed_range_end(&headers, 64));
        headers.insert(CONTENT_RANGE, HeaderValue::from_static("bytes */*"));
        assert!(!confirmed_range_end(&headers, 64));
    }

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
        assert_eq!(
            headers.get(CONNECTION).unwrap().to_str().unwrap(),
            "keep-alive"
        );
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
                if let Some(line) = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("user-agent:"))
                {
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
        let seg = [
            b'I', b'D', b'3', 3, 0, 0, 0, 0, 0, 4, 1, 2, 3, 4, 0xff, 0xf1, 0x50,
        ];
        assert_eq!(strip_leading_id3v2(&seg), &[0xff, 0xf1, 0x50]);
    }

    #[test]
    fn media_url_allowlist_blocks_untrusted_and_non_https_hosts() {
        assert!(is_allowed_media_url(
            "https://rr1---sn.googlevideo.com/videoplayback?itag=140"
        ));
        assert!(is_allowed_media_url(
            "https://manifest.googlevideo.com/api/manifest/hls_playlist/x"
        ));
        assert!(!is_allowed_media_url(
            "https://evil.example/googlevideo.com/audio.m4a"
        ));
        assert!(!is_allowed_media_url(
            "https://user:pass@rr1.googlevideo.com/a"
        ));
        assert!(!is_allowed_media_url("https://rr1.googlevideo.com:8443/a"));
        assert!(!is_allowed_media_url("http://rr1.googlevideo.com/a"));
        assert!(!is_allowed_media_url("file:///etc/passwd"));
    }

    #[tokio::test]
    async fn ignored_range_streams_large_body_once_with_exact_prefetch_cap() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for budget in [None, Some(12345_u64)] {
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = server.local_addr().unwrap();
            let n = MAX_RANGE_MEM_BYTES + 333;
            let srv = tokio::spawn(async move {
                let (mut socket, _) = server.accept().await.unwrap();
                let mut req = [0u8; 4096];
                assert!(socket.read(&mut req).await.unwrap() > 0);
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                let _ = socket.write_all(&vec![42u8; n]).await;
            });
            let tmp = tempfile::tempdir().unwrap();
            let cancel = CancelToken::new();
            let pb = ProgressiveBuffer::new(
                tmp.path().join("track.part"),
                tmp.path().join("track.bin"),
                cancel.clone(),
            );
            let written = download_progressive_with_headers(
                &reqwest::Client::new(),
                &format!("http://{addr}/videoplayback"),
                "test",
                None,
                pb.clone(),
                cancel,
                None,
                0,
                budget,
            )
            .await
            .unwrap();
            assert_eq!(written, budget.unwrap_or(n as u64));
            assert_eq!(pb.is_complete(), budget.is_none());
            assert_eq!(std::fs::metadata(pb.active_path()).unwrap().len(), written);
            srv.await.unwrap();
        }
    }

    #[tokio::test]
    async fn progressive_streaming_starts_before_full_body_finishes() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let total_size = 768 * 1024usize;
        let payload: Vec<u8> = (0..total_size).map(|i| (i % 251) as u8).collect();
        let payload_srv = payload.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let Ok(n) = sock.read(&mut buf).await else {
                    continue;
                };
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let range_line = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    .unwrap_or("Range: bytes=0-262143");
                let spec = range_line.split('=').nth(1).unwrap_or("0-262143").trim();
                let (s_str, e_str) = spec.split_once('-').unwrap_or(("0", "262143"));
                let start = s_str.parse::<usize>().unwrap_or(0);
                let end = e_str
                    .parse::<usize>()
                    .unwrap_or(total_size - 1)
                    .min(total_size - 1);
                if start == 0 {
                    assert_eq!(end + 1, 192 * 1024);
                }
                if start > 0 {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                let slice = &payload_srv[start..=end];
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total_size}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(slice).await;
                if end + 1 >= total_size {
                    break;
                }
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("prog.part");
        let dest = tmp.path().join("prog.m4a");
        let cancel = CancelToken::new();
        let pb = ProgressiveBuffer::new(part, dest.clone(), cancel.clone());
        let client = reqwest::Client::new();
        let pb_dl = pb.clone();
        let dl_task = tokio::spawn(async move {
            download_progressive_with_headers(
                &client,
                &format!("http://{addr}/videoplayback?itag=140"),
                "SanjeVibeTest/2.0",
                None,
                pb_dl,
                cancel,
                Some(&PlaybackMetrics::default()),
                0,
                None,
            )
            .await
        });

        let t0 = Instant::now();
        pb.wait_for_bytes(192 * 1024)
            .await
            .expect("initial playable chunk ready");
        assert!(t0.elapsed() < Duration::from_millis(400));
        assert!(!pb.is_complete());
        assert!(pb.first_byte_ms() > 0.0);

        dl_task
            .await
            .unwrap()
            .expect("progressive download completes");
        srv.await.unwrap();
        assert!(pb.is_complete());
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }

    #[tokio::test]
    async fn unknown_total_206_does_not_truncate_at_first_chunk() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let total_size = FIRST_CHUNK_BYTES as usize + 50_000;
        let payload: Vec<u8> = (0..total_size).map(|i| (i % 239) as u8).collect();
        let payload_srv = payload.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let range_line = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    .unwrap_or("Range: bytes=0-0");
                let spec = range_line.split('=').nth(1).unwrap_or("0-0").trim();
                let (s_str, e_str) = spec.split_once('-').unwrap_or(("0", "0"));
                let start = s_str.parse::<usize>().unwrap();
                let end = e_str.parse::<usize>().unwrap().min(total_size - 1);
                let slice = &payload_srv[start..=end];
                // Intentionally emit wildcard total `*` so total_opt is None!
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/*\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                sock.write_all(hdr.as_bytes()).await.unwrap();
                sock.write_all(slice).await.unwrap();
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("wildcard.part");
        let dest = tmp.path().join("wildcard.m4a");
        let pb = ProgressiveBuffer::new(part, dest.clone(), CancelToken::new());
        let client = reqwest::Client::new();
        let got = download_progressive_with_headers(
            &client,
            &format!("http://{addr}/videoplayback?itag=140"),
            "SanjeVibeTest/2.0",
            None,
            pb.clone(),
            CancelToken::new(),
            None,
            0,
            None,
        )
        .await
        .expect("wildcard total download should fetch full body");
        srv.await.unwrap();
        assert_eq!(got, total_size as u64);
        assert!(pb.is_complete());
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }

    #[tokio::test]
    async fn range_200_on_nonzero_offset_is_rejected() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let body = b"FULL_BODY_SHOULD_NOT_APPEND";
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(body).await;
        });

        let client = reqwest::Client::new();
        let err = fetch_range_once_cancel(
            &client,
            &format!("http://{addr}/videoplayback?itag=140"),
            "SanjeVibeTest/2.0",
            None,
            1024,
            2047,
            false,
            &CancelToken::new(),
            None,
        )
        .await
        .expect_err("200 on offset > 0 must be rejected");
        srv.await.unwrap();
        assert!(matches!(err, CoreError::Http { status: 200, .. }));
    }

    #[tokio::test]
    async fn progressive_error_marks_buffer_failed_so_wait_for_bytes_returns() {
        let tmp = tempfile::tempdir().unwrap();
        let pb = ProgressiveBuffer::new(
            tmp.path().join("bad.part"),
            tmp.path().join("bad.m4a"),
            CancelToken::new(),
        );
        let client = reqwest::Client::new();
        let pb_dl = pb.clone();
        let _dl_task = tokio::spawn(async move {
            download_progressive_with_headers(
                &client,
                "https://evil.example/audio.m4a",
                "SanjeVibeTest/2.0",
                None,
                pb_dl,
                CancelToken::new(),
                None,
                0,
                None,
            )
            .await
        });
        let res = tokio::time::timeout(Duration::from_secs(1), pb.wait_for_bytes(1024))
            .await
            .expect("wait_for_bytes must not hang when download fails");
        assert!(res.is_err());
        assert!(pb.is_failed());
    }

    #[test]
    fn content_range_start_and_non_media_content_type_guards() {
        assert_eq!(parse_content_range_start("bytes 0-1023/4096"), Some(0));
        assert_eq!(
            parse_content_range_start("bytes 65536-131071/*"),
            Some(65536)
        );
        assert_eq!(parse_content_range_start("BYTES 512-1023/2048"), Some(512));
        assert_eq!(parse_content_range_start("bytes */0"), None);
        assert!(is_non_media_content_type("text/html; charset=utf-8"));
        assert!(is_non_media_content_type("text/plain"));
        assert!(is_non_media_content_type("application/json"));
        assert!(!is_non_media_content_type("audio/mp4"));
        assert!(!is_non_media_content_type("audio/webm; codecs=opus"));
        assert!(!is_non_media_content_type("application/octet-stream"));
    }
}
