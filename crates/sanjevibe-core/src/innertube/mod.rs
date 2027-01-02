pub mod auth;
pub mod client;
pub mod parser;

use crate::error::{CoreError, Result};
use crate::innertube::auth::{
    extract_sapisid, is_innertube_response_logged_out, is_innertube_response_signed_in,
    merge_set_cookie_headers, normalize_auth_state, save_auth_to_keychain,
};
use crate::innertube::client::{
    compute_sapisidhash_header, ANDROID_VR, API_URL_YOUTUBE_MUSIC, IOS, ORIGIN_YOUTUBE,
    TVHTML5_SIMPLY_EMBEDDED_PLAYER, VISIONOS, WEB, WEB_REMIX,
};
use crate::innertube::parser::{
    extract_continuation_token, parse_browse_page, parse_google_suggestions,
    parse_hls_manifest_url, parse_innertube_suggestions, parse_search_page, parse_songs,
    parse_stream_candidates, rank_items_for_short_query,
};
use crate::lyrics::clean_title;
use crate::models::{
    BrowseItem, BrowsePage, BrowseSection, LocalAuthState, RefKind, SearchFilter, SearchPage, Song,
};
use reqwest::header::{
    HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN, REFERER, USER_AGENT,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};

/// Exponential backoff tracker for silent `RotateCookies` retries so stale cookies never spam
/// `401`/`403` requests on every focus or sync event.
#[derive(Debug, Default)]
pub struct CookieRefreshBackoff {
    failures: u32,
    next_allowed_at: Option<Instant>,
}

impl CookieRefreshBackoff {
    pub const BASE_DELAY: Duration = Duration::from_secs(60);
    pub const MAX_DELAY: Duration = Duration::from_secs(30 * 60);

    pub fn should_skip(&self, now: Instant) -> bool {
        self.next_allowed_at.is_some_and(|t| now < t)
    }

    pub fn record_failure(&mut self, now: Instant) -> Duration {
        let shift = self.failures.min(5);
        let delay = Self::BASE_DELAY
            .saturating_mul(1u32 << shift)
            .min(Self::MAX_DELAY);
        self.failures = self.failures.saturating_add(1);
        self.next_allowed_at = Some(now + delay);
        delay
    }

    pub fn record_success(&mut self) {
        self.failures = 0;
        self.next_allowed_at = None;
    }

    pub fn failure_count(&self) -> u32 {
        self.failures
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedStream {
    pub url: String,
    pub hls_manifest_url: Option<String>,
    pub duration_secs: Option<u32>,
    pub mime_type: String,
    pub client_name: &'static str,
    pub user_agent: &'static str,
    pub origin: Option<&'static str>,
}

#[derive(Debug, Clone)]
struct CachedStream {
    stream: ResolvedStream,
    expires_at: Instant,
}

/// Pure Rust YouTube Music InnerTube client.
/// Privacy-first: communicates strictly with YouTube/InnerTube and Google Search Suggestions.
pub struct InnerTubeClient {
    http: reqwest::Client,
    gl: RwLock<String>,
    hl: RwLock<String>,
    auth: RwLock<LocalAuthState>,
    app_dir: std::sync::OnceLock<PathBuf>,
    cookie_backoff: Mutex<CookieRefreshBackoff>,
    last_visitor_data: RwLock<Option<String>>,
    own_visitors: RwLock<HashMap<String, String>>,
    stream_cache: RwLock<HashMap<String, CachedStream>>,
    /// Bounded LRU search cache (25 queries, 5-min TTL) for instant Search -> tap -> play.
    search_cache: RwLock<HashMap<String, (Instant, SearchPage)>>,
    /// Optional base URL override strictly for deterministic loopback mock tests.
    api_base_override: RwLock<Option<String>>,
}

fn is_allowed_innertube_redirect(url: &url::Url) -> bool {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if let Some(port) = url.port() {
        if port != 443 {
            return false;
        }
    }
    let Some(host) = url
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
        return false;
    };
    const SUFFIXES: &[&str] = &[
        "youtube.com",
        "google.com",
        "googlevideo.com",
        "googleapis.com",
        "youtube-nocookie.com",
    ];
    SUFFIXES
        .iter()
        .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

fn truncate_error_body(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

impl InnerTubeClient {
    pub fn new() -> Result<Self> {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !is_allowed_innertube_redirect(attempt.url()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        });
        // No global whole-body timeout here: this pooled client is shared with streaming audio
        // downloads (>12s tracks). InnerTube JSON endpoints apply per-request timeouts instead.
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .tcp_nodelay(true)
            .redirect(redirect_policy)
            .gzip(true)
            .deflate(true)
            .build()?;

        Ok(Self {
            http,
            gl: RwLock::new("US".to_string()),
            hl: RwLock::new("en".to_string()),
            auth: RwLock::new(LocalAuthState::default()),
            app_dir: std::sync::OnceLock::new(),
            cookie_backoff: Mutex::new(CookieRefreshBackoff::default()),
            last_visitor_data: RwLock::new(None),
            own_visitors: RwLock::new(HashMap::new()),
            stream_cache: RwLock::new(HashMap::new()),
            search_cache: RwLock::new(HashMap::new()),
            api_base_override: RwLock::new(None),
        })
    }

    /// Returns a clone of the pooled `reqwest::Client` so audio downloads share DNS/TCP/TLS
    /// connections warmed by InnerTube API requests.
    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    /// Background startup pre-warm: warms DNS/TLS to `music.youtube.com` and mints the
    /// `VISIONOS` `visitorData` token so cold first-play avoids 2–5s of handshake overhead.
    pub async fn prewarm(&self) {
        let t0 = Instant::now();
        let ytmusic_ping = async {
            let _ = tokio::time::timeout(
                Duration::from_millis(2500),
                self.http
                    .head("https://music.youtube.com/generate_204")
                    .send(),
            )
            .await;
        };
        let (_, _) = tokio::join!(self.mint_visitor_id(&VISIONOS), ytmusic_ping);
        tracing::info!(
            "innertube prewarm completed in {} ms (visionos_visitor_ready={})",
            t0.elapsed().as_millis(),
            self.own_visitors
                .read()
                .await
                .contains_key(VISIONOS.client_name)
        );
    }

    /// Overrides the YouTube Music InnerTube base URL (e.g. `http://127.0.0.1:PORT/youtubei/v1`)
    /// strictly for automated loopback integration tests and isolates tests from host Keychain.
    pub async fn set_api_base_url_for_tests(&self, base_url: Option<String>) {
        crate::innertube::auth::set_keychain_disabled_for_tests(base_url.is_some());
        *self.api_base_override.write().await = base_url;
    }

    async fn ytmusic_api_base(&self) -> String {
        self.api_base_override
            .read()
            .await
            .clone()
            .unwrap_or_else(|| API_URL_YOUTUBE_MUSIC.to_string())
    }

    async fn youtube_web_api_base(&self) -> String {
        self.api_base_override
            .read()
            .await
            .clone()
            .unwrap_or_else(|| format!("{ORIGIN_YOUTUBE}/youtubei/v1"))
    }

    pub fn set_app_dir_sync(&self, dir: PathBuf) {
        let _ = self.app_dir.set(dir);
    }

    pub async fn set_app_dir(&self, dir: PathBuf) {
        let _ = self.app_dir.set(dir);
    }

    pub async fn set_locale(&self, gl: impl Into<String>, hl: impl Into<String>) {
        *self.gl.write().await = gl.into();
        *self.hl.write().await = hl.into();
    }

    pub async fn set_auth(&self, state: LocalAuthState) {
        let normalized = normalize_auth_state(state);
        *self.auth.write().await = normalized;
        // Drop any stale guest/previous-account WEB_REMIX visitorData so browse calls mint a
        // fresh auth-bound visitorData WITH cookies. Keep VISIONOS/ANDROID_VR/IOS untouched so
        // stream playback isolation is strictly preserved!
        *self.last_visitor_data.write().await = None;
        self.own_visitors.write().await.remove("WEB_REMIX");
        self.stream_cache.write().await.clear();
        self.search_cache.write().await.clear();
        self.cookie_backoff.lock().await.record_success();
    }

    pub async fn auth_state(&self) -> LocalAuthState {
        self.auth.read().await.clone()
    }

    /// Search YouTube Music with optional filter (`All/Songs/Albums/Artists/Videos/Playlists`)
    /// or a dynamic InnerTube chip `params` token.
    pub async fn search(
        &self,
        query: &str,
        filter: SearchFilter,
        custom_params: Option<&str>,
    ) -> Result<SearchPage> {
        let cache_key = format!(
            "{}|{:?}|{}",
            query.trim().to_lowercase(),
            filter,
            custom_params.unwrap_or("")
        );
        {
            let guard = self.search_cache.read().await;
            if let Some((cached_at, page)) = guard.get(&cache_key) {
                if cached_at.elapsed() < Duration::from_secs(5 * 60) {
                    return Ok(page.clone());
                }
            }
        }
        let params = custom_params.or_else(|| filter.innertube_params());
        let mut body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, false, None, None).await,
            "query": query,
        });
        if let Some(p) = params {
            body["params"] = serde_json::Value::String(p.to_string());
        }
        let api_base = self.ytmusic_api_base().await;
        let json = self
            .post_innertube(&WEB_REMIX, &format!("{api_base}/search"), body, true)
            .await?;
        let mut page = parse_search_page(&json);
        page.items = rank_items_for_short_query(page.items, query);
        {
            let mut guard = self.search_cache.write().await;
            if guard.len() >= 25 {
                if let Some(oldest_k) = guard
                    .iter()
                    .min_by_key(|(_, (ts, _))| *ts)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_k);
                }
            }
            guard.insert(cache_key, (Instant::now(), page.clone()));
        }
        Ok(page)
    }

    /// Live search autocomplete suggestions using Google's YouTube suggestion endpoint,
    /// merged with InnerTube's own music search suggestions when available.
    pub async fn suggestions(&self, query: &str) -> Result<Vec<String>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let gl = self.gl.read().await.clone();
        let mut url = url::Url::parse("https://suggestqueries.google.com/complete/search")?;
        url.query_pairs_mut()
            .append_pair("client", "firefox")
            .append_pair("ds", "yt")
            .append_pair("oe", "utf8")
            .append_pair("q", query)
            .append_pair("gl", &gl);

        let mut merged = Vec::new();
        if let Ok(resp) = self
            .http
            .get(url)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            if let Ok(json) = resp.json::<Value>().await {
                merged = parse_google_suggestions(&json);
            }
        }

        if merged.is_empty() {
            let body = serde_json::json!({
                "context": self.build_context(&WEB_REMIX, false, None, None).await,
                "input": query,
            });
            let api_base = self.ytmusic_api_base().await;
            if let Ok(json) = self
                .post_innertube(
                    &WEB_REMIX,
                    &format!("{api_base}/music/get_search_suggestions"),
                    body,
                    false,
                )
                .await
            {
                merged = parse_innertube_suggestions(&json);
            }
        }
        Ok(merged)
    }

    /// YouTube Music Home feed (`FEmusic_home`), personalized when local Google sign-in cookies are set.
    /// Ensures a `visitorData` id is present so YouTube returns full multi-shelf results.
    pub async fn home(&self) -> Result<Vec<BrowseSection>> {
        if self.last_visitor_data.read().await.is_none()
            && self.auth.read().await.visitor_data.is_none()
        {
            let _ = self.mint_visitor_id(&WEB_REMIX).await;
        }
        let page = self.browse("FEmusic_home", None).await?;
        Ok(page.sections)
    }

    /// Authenticated listening history (`FEmusic_history`, up to 100 tracks via bounded
    /// continuations). Returns empty when signed out.
    pub async fn history(&self) -> Result<Vec<Song>> {
        self.fetch_songs_paginated("FEmusic_history", 100, 3).await
    }

    /// Authenticated liked playlists (`FEmusic_liked_playlists`, up to 50 items via bounded
    /// continuations). Returns empty when signed out.
    pub async fn liked_playlists(&self) -> Result<Vec<BrowseSection>> {
        let api_base = self.ytmusic_api_base().await;
        let url = format!("{api_base}/browse");
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "browseId": "FEmusic_liked_playlists",
        });
        let json = self.post_innertube(&WEB_REMIX, &url, body, true).await?;
        if is_innertube_response_logged_out(&json) {
            return Ok(Vec::new());
        }
        let mut sections = parse_browse_page(&json).sections;
        let mut next_tok = extract_continuation_token(&json);
        let mut pages = 1usize;
        let mut total_items: usize = sections.iter().map(|s| s.items.len()).sum();
        while let Some(tok) = next_tok {
            if pages >= 3 || total_items >= 50 {
                break;
            }
            let cont_body = serde_json::json!({
                "context": self.build_context(&WEB_REMIX, true, None, None).await,
                "continuation": tok,
            });
            let Ok(cont_json) = self.post_innertube(&WEB_REMIX, &url, cont_body, true).await else {
                break;
            };
            if is_innertube_response_logged_out(&cont_json) {
                break;
            }
            let extra = parse_browse_page(&cont_json).sections;
            let added: usize = extra.iter().map(|s| s.items.len()).sum();
            if added == 0 {
                break;
            }
            total_items += added;
            sections.extend(extra);
            next_tok = extract_continuation_token(&cont_json);
            pages += 1;
        }
        Ok(sections)
    }

    /// Authenticated Liked Songs (`VLLM`, with `LM` and `FEmusic_liked_videos` fallbacks,
    /// fetching up to 200 tracks via bounded continuations). Returns empty when signed out.
    pub async fn liked_songs(&self) -> Result<Vec<Song>> {
        for browse_id in ["VLLM", "LM", "FEmusic_liked_videos"] {
            match self.fetch_songs_paginated(browse_id, 200, 4).await {
                Ok(songs) if !songs.is_empty() => return Ok(songs),
                Ok(_) => continue,
                Err(_) if browse_id != "VLLM" => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(Vec::new())
    }

    async fn fetch_songs_paginated(
        &self,
        browse_id: &str,
        max_songs: usize,
        max_pages: usize,
    ) -> Result<Vec<Song>> {
        let api_base = self.ytmusic_api_base().await;
        let url = format!("{api_base}/browse");
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "browseId": browse_id,
        });
        let json = self.post_innertube(&WEB_REMIX, &url, body, true).await?;
        if is_innertube_response_logged_out(&json) {
            return Ok(Vec::new());
        }
        let mut seen = std::collections::HashSet::new();
        let mut out: Vec<Song> = Vec::new();
        for s in parse_songs(&json) {
            if seen.insert(s.id.clone()) {
                out.push(s);
            }
            if out.len() >= max_songs {
                return Ok(out);
            }
        }
        let mut next_tok = extract_continuation_token(&json);
        let mut pages = 1usize;
        while let Some(tok) = next_tok {
            if pages >= max_pages || out.len() >= max_songs {
                break;
            }
            let cont_body = serde_json::json!({
                "context": self.build_context(&WEB_REMIX, true, None, None).await,
                "continuation": tok,
            });
            let Ok(cont_json) = self.post_innertube(&WEB_REMIX, &url, cont_body, true).await else {
                break;
            };
            if is_innertube_response_logged_out(&cont_json) {
                break;
            }
            let mut added = 0usize;
            for s in parse_songs(&cont_json) {
                if seen.insert(s.id.clone()) {
                    out.push(s);
                    added += 1;
                }
                if out.len() >= max_songs {
                    break;
                }
            }
            if added == 0 {
                break;
            }
            next_tok = extract_continuation_token(&cont_json);
            pages += 1;
        }
        Ok(out)
    }

    /// Reads the signed-in account display name from `account/account_menu` (returns `None`
    /// if logged out or missing). Never logs account cookies.
    pub async fn fetch_account_label(&self) -> Option<String> {
        let api_base = self.ytmusic_api_base().await;
        let url = format!("{api_base}/account/account_menu");
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
        });
        let json = self
            .post_innertube(&WEB_REMIX, &url, body, true)
            .await
            .ok()?;
        if is_innertube_response_logged_out(&json) {
            return None;
        }
        json.pointer("/actions/0/openPopupAction/popup/multiPageMenuRenderer/header/activeAccountHeaderRenderer/accountName/runs/0/text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    /// Session canary check: YouTube returns HTTP 200 with a logged-out `messageRenderer` on
    /// invalid/expired cookies, so verify signed-in account metadata is actually present.
    pub async fn is_session_valid(&self) -> bool {
        let auth = self.auth.read().await.clone();
        let Some(ref cookie) = auth.cookie else {
            return false;
        };
        if extract_sapisid(cookie).is_none() {
            return false;
        }
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
        });
        let api_base = self.ytmusic_api_base().await;
        if let Ok(json) = self
            .post_innertube(
                &WEB_REMIX,
                &format!("{api_base}/account/account_menu"),
                body,
                true,
            )
            .await
        {
            return is_innertube_response_signed_in(&json);
        }
        // Fallback canary via FEmusic_home responseContext
        let home_body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "browseId": "FEmusic_home",
        });
        match self
            .post_innertube(&WEB_REMIX, &format!("{api_base}/browse"), home_body, true)
            .await
        {
            Ok(json) => is_innertube_response_signed_in(&json),
            Err(_) => false,
        }
    }

    /// Fetches personalized YouTube Music Radio (`RDAMVM<video_id>`) directly for Featured Selection.
    pub async fn radio_mix(&self, video_id: &str) -> Result<Vec<Song>> {
        let radio_id = format!("RDAMVM{video_id}");
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "videoId": video_id,
            "playlistId": radio_id,
        });
        let api_base = self.ytmusic_api_base().await;
        let json = tokio::time::timeout(
            Duration::from_secs(6),
            self.post_innertube(&WEB_REMIX, &format!("{api_base}/next"), body, true),
        )
        .await
        .map_err(|_| CoreError::NotFound("radio_mix timed out".into()))??;
        Ok(parse_songs(&json)
            .into_iter()
            .filter(|s| s.duration == 0 || s.duration <= 12 * 60)
            .map(|mut s| {
                s.title = clean_display_title(&s.title, &s.artist);
                s
            })
            .collect())
    }

    /// YouTube Music Explore feed (`FEmusic_explore`): new releases, charts, moods & genres.
    pub async fn explore(&self) -> Result<Vec<BrowseSection>> {
        let page = self.browse("FEmusic_explore", None).await?;
        Ok(page.sections)
    }

    /// Browse an album and backfill missing track thumbnails/artists from the album header.
    pub async fn album(&self, browse_id: &str) -> Result<BrowsePage> {
        let mut page = self.browse(browse_id, None).await?;
        if let (Some(header), Some(first)) = (page.header.clone(), page.sections.first_mut()) {
            let fallback_artist = header
                .subtitle
                .split(" • ")
                .next()
                .unwrap_or("")
                .to_string();
            for item in &mut first.items {
                if let BrowseItem::Song { ref mut song } = item {
                    if song.thumbnail.is_none() {
                        song.thumbnail = header.thumbnail.clone();
                    }
                    if song.artist.is_empty() {
                        song.artist = fallback_artist.clone();
                    }
                }
            }
        }
        Ok(page)
    }

    pub async fn artist(&self, browse_id: &str) -> Result<BrowsePage> {
        self.browse(browse_id, None).await
    }

    pub async fn category(&self, browse_id: &str, params: Option<&str>) -> Result<BrowsePage> {
        self.browse(browse_id, params).await
    }

    pub async fn playlist(&self, playlist_id: &str) -> Result<Vec<Song>> {
        let clean_id = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "playlistId": clean_id,
        });
        let api_base = self.ytmusic_api_base().await;
        let json = self
            .post_innertube(&WEB_REMIX, &format!("{api_base}/next"), body, true)
            .await?;
        Ok(parse_songs(&json))
    }

    /// Fetches main YouTube (`www.youtube.com`) Mix queue via `WEB /next`
    /// (`RD<videoId>` or `RDMM`), returning `(songs, continuation_token)`.
    pub async fn youtube_web_mix(
        &self,
        video_id: Option<&str>,
        playlist_id: &str,
    ) -> Result<(Vec<Song>, Option<String>)> {
        let has_login = self.auth.read().await.cookie.is_some();
        let mut body = serde_json::json!({
            "context": self.build_context(&WEB, has_login, None, None).await,
            "playlistId": playlist_id,
        });
        if let Some(vid) = video_id.filter(|s| !s.trim().is_empty()) {
            body["videoId"] = serde_json::Value::String(vid.to_string());
        }
        let base = self.youtube_web_api_base().await;
        let json = tokio::time::timeout(
            Duration::from_secs(6),
            self.post_innertube(&WEB, &format!("{base}/next"), body, has_login),
        )
        .await
        .map_err(|_| CoreError::NotFound("youtube_web_mix timed out".into()))??;

        let cont = parser::extract_continuation_token(&json);
        let songs = parser::parse_youtube_web_mix(&json)
            .into_iter()
            .filter(|s| {
                video_id.is_none_or(|v| s.id != v) && (s.duration == 0 || s.duration <= 12 * 60)
            })
            .collect();
        Ok((songs, cont))
    }

    /// Fetches the signed-in user's personalized main-YouTube `My Mix` (`RDMM`) via `WEB /next`.
    /// Note: Standalone `/playlist?list=RDMM` returns empty; `WEB /next` requires `playlistId: "RDMM"`.
    pub async fn youtube_my_mix(&self, seed_video_id: Option<&str>) -> Result<Vec<Song>> {
        if self.auth.read().await.cookie.is_none() {
            return Ok(Vec::new());
        }
        match self.youtube_web_mix(seed_video_id, "RDMM").await {
            Ok((songs, _)) => Ok(songs),
            Err(e) => {
                tracing::debug!("RDMM fetch unavailable: {e}");
                Ok(Vec::new())
            }
        }
    }

    /// Dual-graph Up Next fetcher combining:
    /// `(web_rd_songs, ytmusic_rdamvm_songs, related_songs, rdmm_songs)` in parallel with tight timeouts.
    pub async fn up_next_dual_graph(
        &self,
        video_id: &str,
    ) -> Result<(Vec<Song>, Vec<Song>, Vec<Song>, Vec<Song>)> {
        let rd_id = format!("RD{video_id}");
        let (web_res, ytm_res, rdmm_res) = tokio::join!(
            self.youtube_web_mix(Some(video_id), &rd_id),
            self.up_next_mix_with_related(video_id),
            self.youtube_my_mix(Some(video_id)),
        );
        let web_rd = web_res.map(|(s, _)| s).unwrap_or_default();
        let (ytm_radio, related) = ytm_res.unwrap_or_default();
        let rdmm = rdmm_res.unwrap_or_default();
        if web_rd.is_empty() && ytm_radio.is_empty() && related.is_empty() && rdmm.is_empty() {
            return Err(CoreError::NotFound(format!(
                "no dual-graph mix candidates returned for {video_id}"
            )));
        }
        Ok((web_rd, ytm_radio, related, rdmm))
    }

    /// Returns `(radio_songs, related_songs)` by fusing `RDAMVM<videoId>` with the `"Related"`
    /// tab browse endpoint when YouTube Music provides it inside `/next`.
    pub async fn up_next_mix_with_related(&self, video_id: &str) -> Result<(Vec<Song>, Vec<Song>)> {
        let radio_id = format!("RDAMVM{video_id}");
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "videoId": video_id,
            "playlistId": radio_id,
        });
        let api_base = self.ytmusic_api_base().await;
        if let Ok(Ok(json)) = tokio::time::timeout(
            Duration::from_secs(6),
            self.post_innertube(&WEB_REMIX, &format!("{api_base}/next"), body, true),
        )
        .await
        {
            let radio_songs: Vec<Song> = parse_songs(&json)
                .into_iter()
                .filter(|s| s.id != video_id && (s.duration == 0 || s.duration <= 12 * 60))
                .map(|mut s| {
                    s.title = clean_display_title(&s.title, &s.artist);
                    s
                })
                .collect();

            // Optionally fetch the "Related" tab browseId inside `/next` (fast 4s cap)
            let mut related_songs = Vec::new();
            if let Some(rel_id) = extract_related_browse_id(&json) {
                let rel_body = serde_json::json!({
                    "context": self.build_context(&WEB_REMIX, true, None, None).await,
                    "browseId": rel_id,
                });
                if let Ok(Ok(rel_json)) = tokio::time::timeout(
                    Duration::from_secs(4),
                    self.post_innertube(&WEB_REMIX, &format!("{api_base}/browse"), rel_body, true),
                )
                .await
                {
                    related_songs = parse_songs(&rel_json)
                        .into_iter()
                        .filter(|s| s.id != video_id && (s.duration == 0 || s.duration <= 12 * 60))
                        .map(|mut s| {
                            s.title = clean_display_title(&s.title, &s.artist);
                            s
                        })
                        .take(15)
                        .collect();
                }
            }

            if !radio_songs.is_empty() || !related_songs.is_empty() {
                return Ok((radio_songs, related_songs));
            }
        }

        let fallback = self.up_next_mix(video_id).await?;
        Ok((fallback, Vec::new()))
    }

    /// Up Next Mix / AutoPlay Radio for a song. Routes through authenticated `WEB_REMIX`
    /// (`music.youtube.com/youtubei/v1/next`) first so it shares the exact same auth headers as
    /// Home/Explore/Search/Library, falling back to `WEB` only if empty or unreachable.
    pub async fn up_next_mix(&self, video_id: &str) -> Result<Vec<Song>> {
        let radio_id = format!("RDAMVM{video_id}");
        let body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "videoId": video_id,
            "playlistId": radio_id,
        });
        let api_base = self.ytmusic_api_base().await;
        if let Ok(json) = self
            .post_innertube(&WEB_REMIX, &format!("{api_base}/next"), body, true)
            .await
        {
            let songs: Vec<Song> = parse_songs(&json)
                .into_iter()
                .filter(|s| s.id != video_id && (s.duration == 0 || s.duration <= 12 * 60))
                .map(|mut s| {
                    s.title = clean_display_title(&s.title, &s.artist);
                    s
                })
                .collect();
            if !songs.is_empty() {
                return Ok(songs);
            }
        }

        // Fallback to YouTube `RD{videoId}` if YT Music Radio returned empty.
        // Send login auth when available so recommendations match the user's real YouTube account.
        let has_login = self.auth.read().await.cookie.is_some();
        let rd_playlist = format!("RD{video_id}");
        let body = serde_json::json!({
            "context": self.build_context(&WEB, has_login, None, None).await,
            "videoId": video_id,
            "playlistId": rd_playlist,
        });
        let web_base = self.youtube_web_api_base().await;
        let json = self
            .post_innertube(&WEB, &format!("{web_base}/next"), body, has_login)
            .await?;
        Ok(parse_songs(&json)
            .into_iter()
            .filter(|s| s.id != video_id && (s.duration == 0 || s.duration <= 12 * 60))
            .map(|mut s| {
                s.title = clean_display_title(&s.title, &s.artist);
                s
            })
            .collect())
    }

    /// Fallback similar-track discovery via song search when `/next` radio returns empty/times out.
    pub async fn search_similar_tracks(&self, artist: &str, title: &str) -> Result<Vec<Song>> {
        let query = if !artist.trim().is_empty() {
            format!("{} similar songs", artist.trim())
        } else {
            format!("{} mix", title.trim())
        };
        let page = self.search(&query, SearchFilter::Songs, None).await?;
        let mut songs = Vec::new();
        if let Some(BrowseItem::Song { song }) = page.top {
            songs.push(song);
        }
        for item in page.items {
            if let BrowseItem::Song { song } = item {
                songs.push(song);
            }
        }
        Ok(songs)
    }

    pub async fn browse_ref(
        &self,
        kind: RefKind,
        id: &str,
        params: Option<&str>,
    ) -> Result<BrowsePage> {
        match kind {
            RefKind::Album => self.album(id).await,
            RefKind::Artist => self.artist(id).await,
            RefKind::Category => self.category(id, params).await,
            RefKind::Playlist => {
                let songs = self.playlist(id).await?;
                Ok(BrowsePage {
                    header: None,
                    sections: vec![BrowseSection {
                        title: "Playlist".to_string(),
                        items: songs
                            .into_iter()
                            .map(|song| BrowseItem::Song { song })
                            .collect(),
                    }],
                })
            }
        }
    }

    /// Resolves a playable direct audio stream URL across multiple InnerTube client identities,
    /// caching resolved URLs until 60 seconds before their `expire` parameter.
    pub async fn resolve_stream(&self, video_id: &str) -> Result<ResolvedStream> {
        self.resolve_stream_excluding(video_id, &[]).await
    }

    /// Resolves a playable audio stream while skipping clients that already failed (e.g., HTTP 403).
    /// Prioritizes direct-stream clients that don't require signature deciphering or `poToken`:
    /// `VISIONOS`, `ANDROID_VR`, `IOS`, `TVHTML5_SIMPLY_EMBEDDED_PLAYER`.
    pub async fn resolve_stream_excluding(
        &self,
        video_id: &str,
        excluded_clients: &[&str],
    ) -> Result<ResolvedStream> {
        let cancel = crate::perf::CancelToken::new();
        self.resolve_stream_excluding_with_cancel(video_id, excluded_clients, &cancel)
            .await
    }

    /// Cancellation-aware stream resolver with tight per-client timeouts (4s) and zero redundant
    /// byte-1MiB probe RTT on `VISIONOS` (which bypasses the byte-1MiB 403 gate directly).
    pub async fn resolve_stream_excluding_with_cancel(
        &self,
        video_id: &str,
        excluded_clients: &[&str],
        cancel: &crate::perf::CancelToken,
    ) -> Result<ResolvedStream> {
        if cancel.is_cancelled() {
            return Err(CoreError::InvalidState(
                "stream resolution cancelled".into(),
            ));
        }
        if excluded_clients.is_empty() {
            let cache = self.stream_cache.read().await;
            if let Some(entry) = cache.get(video_id) {
                if Instant::now() < entry.expires_at {
                    return Ok(entry.stream.clone());
                }
            }
        }

        // VISIONOS goes FIRST: it mints its own visitorData and avoids the byte-1MiB 403 gate
        // currently enforced on ANDROID_VR / IOS direct URLs.
        let clients = [
            &VISIONOS,
            &ANDROID_VR,
            &IOS,
            &TVHTML5_SIMPLY_EMBEDDED_PLAYER,
        ];
        for profile in clients {
            if cancel.is_cancelled() {
                return Err(CoreError::InvalidState(
                    "stream resolution cancelled".into(),
                ));
            }
            if excluded_clients.contains(&profile.client_name) {
                continue;
            }
            let visitor = if profile.own_visitor_id {
                tokio::select! {
                    r = tokio::time::timeout(Duration::from_secs(3), self.mint_visitor_id(profile)) => {
                        r.ok().and_then(std::result::Result::ok)
                    }
                    _ = cancel.cancelled() => return Err(CoreError::InvalidState("stream resolution cancelled".into())),
                }
            } else {
                None
            };
            let body = serde_json::json!({
                "context": self.build_context(
                    profile,
                    profile.login_supported,
                    visitor.as_deref(),
                    if profile.is_embedded { Some(video_id) } else { None }
                ).await,
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            let url = if let Some(ref ovr) = *self.api_base_override.read().await {
                format!("{ovr}/player")
            } else {
                format!("{}/youtubei/v1/player", profile.api_origin)
            };
            let player_fut = tokio::time::timeout(
                Duration::from_secs(4),
                self.post_innertube_with_visitor(
                    profile,
                    &url,
                    body,
                    profile.login_supported,
                    visitor.as_deref(),
                ),
            );
            let json = match tokio::select! {
                res = player_fut => res,
                _ = cancel.cancelled() => return Err(CoreError::InvalidState("stream resolution cancelled".into())),
            } {
                Ok(Ok(j)) => j,
                Ok(Err(e)) => {
                    tracing::warn!(
                        "InnerTube player request failed for video={video_id} client={}: {e}",
                        profile.client_name
                    );
                    continue;
                }
                Err(_) => {
                    tracing::warn!(
                        "InnerTube player request timed out (>4s) for video={video_id} client={}",
                        profile.client_name
                    );
                    continue;
                }
            };

            let origin = if profile.is_native_app() {
                None
            } else {
                Some(profile.api_origin)
            };

            let hls_manifest_url = parse_hls_manifest_url(&json);
            let candidates = parse_stream_candidates(&json);
            if candidates.is_empty() {
                tracing::info!(
                    "No direct audio candidates from client={} for video={video_id} (hls={})",
                    profile.client_name,
                    hls_manifest_url.is_some()
                );
            }
            let skip_probe = profile.client_name == VISIONOS.client_name;
            for cand in candidates.into_iter().take(2) {
                if cancel.is_cancelled() {
                    return Err(CoreError::InvalidState(
                        "stream resolution cancelled".into(),
                    ));
                }
                let ok = if skip_probe {
                    true
                } else {
                    tokio::select! {
                        p = self.probe_stream_url(&cand.url, profile.user_agent, origin, profile.client_name) => p,
                        _ = cancel.cancelled() => return Err(CoreError::InvalidState("stream resolution cancelled".into())),
                    }
                };
                if ok {
                    let resolved = ResolvedStream {
                        url: cand.url.clone(),
                        hls_manifest_url: hls_manifest_url.clone(),
                        duration_secs: cand.duration_secs,
                        mime_type: cand.mime_type,
                        client_name: profile.client_name,
                        user_agent: profile.user_agent,
                        origin,
                    };
                    let host = url::Url::parse(&cand.url)
                        .ok()
                        .and_then(|u| u.host_str().map(|s| s.to_string()))
                        .unwrap_or_else(|| "unknown".into());
                    tracing::info!(
                        "Resolved stream for video={video_id} via client={} mime={} host={host} probed={}",
                        profile.client_name,
                        resolved.mime_type,
                        !skip_probe
                    );
                    let ttl = parse_expire_ttl(&cand.url);
                    let mut cache = self.stream_cache.write().await;
                    insert_bounded_stream_cache(
                        &mut cache,
                        video_id.to_string(),
                        CachedStream {
                            stream: resolved.clone(),
                            expires_at: Instant::now() + ttl,
                        },
                        Instant::now(),
                    );
                    drop(cache);
                    return Ok(resolved);
                }
            }
        }

        Err(CoreError::NotFound(format!(
            "No playable audio stream resolved for videoId '{video_id}' (excluded={excluded_clients:?})"
        )))
    }

    /// Resolves a VISIONOS HLS audio manifest (`hlsManifestUrl`) carrying raw ADTS AAC segments
    /// (`itag 234` 128 kbps / `itag 233`), which do not suffer from direct `googlevideo.com` range 403s.
    pub async fn resolve_hls_stream(&self, video_id: &str) -> Result<ResolvedStream> {
        let profile = &VISIONOS;
        let visitor = self.mint_visitor_id(profile).await.ok();
        let body = serde_json::json!({
            "context": self.build_context(profile, false, visitor.as_deref(), None).await,
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let url = format!("{}/youtubei/v1/player", profile.api_origin);
        let json = self
            .post_innertube_with_visitor(profile, &url, body, false, visitor.as_deref())
            .await?;
        let hls_url = parse_hls_manifest_url(&json).ok_or_else(|| {
            CoreError::NotFound(format!("No HLS manifest returned for videoId '{video_id}'"))
        })?;
        let duration_secs = json
            .get("videoDetails")
            .and_then(|v| v.get("lengthSeconds"))
            .and_then(|l| l.as_str())
            .and_then(|s| s.parse::<u32>().ok());
        tracing::info!(
            "Resolved HLS manifest for video={video_id} via client={}",
            profile.client_name
        );
        Ok(ResolvedStream {
            url: String::new(),
            hls_manifest_url: Some(hls_url),
            duration_secs,
            mime_type: "audio/aac".to_string(),
            client_name: profile.client_name,
            user_agent: profile.user_agent,
            origin: None,
        })
    }

    pub async fn invalidate_stream(&self, video_id: &str) {
        self.stream_cache.write().await.remove(video_id);
    }

    async fn browse(&self, browse_id: &str, params: Option<&str>) -> Result<BrowsePage> {
        let mut body = serde_json::json!({
            "context": self.build_context(&WEB_REMIX, true, None, None).await,
            "browseId": browse_id,
        });
        if let Some(p) = params {
            body["params"] = serde_json::Value::String(p.to_string());
        }
        let api_base = self.ytmusic_api_base().await;
        let json = self
            .post_innertube(&WEB_REMIX, &format!("{api_base}/browse"), body, true)
            .await?;
        Ok(parse_browse_page(&json))
    }

    async fn mint_visitor_id(&self, profile: &client::ClientProfile) -> Result<String> {
        {
            let map = self.own_visitors.read().await;
            if let Some(v) = map.get(profile.client_name) {
                return Ok(v.clone());
            }
        }
        let body = serde_json::json!({
            "context": self.build_context(profile, false, None, None).await,
        });
        let url = if profile.client_name == "WEB_REMIX" {
            let api_base = self.ytmusic_api_base().await;
            format!("{api_base}/visitor_id")
        } else {
            format!("{}/youtubei/v1/visitor_id", profile.api_origin)
        };
        let json = tokio::time::timeout(
            Duration::from_secs(3),
            self.post_innertube_with_visitor(profile, &url, body, false, None),
        )
        .await
        .map_err(|_| CoreError::InvalidState("visitor_id mint timed out (>3s)".into()))??;
        let visitor = json
            .get("responseContext")
            .and_then(|c| c.get("visitorData"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| {
                CoreError::NotFound("visitorData missing in visitor_id response".into())
            })?;
        self.own_visitors
            .write()
            .await
            .insert(profile.client_name.to_string(), visitor.clone());
        Ok(visitor)
    }

    async fn build_context(
        &self,
        profile: &client::ClientProfile,
        with_login: bool,
        visitor_override: Option<&str>,
        embed_video_id: Option<&str>,
    ) -> Value {
        let gl = self.gl.read().await.clone();
        let hl = self.hl.read().await.clone();
        let auth = self.auth.read().await.clone();
        let fallback_visitor = self.last_visitor_data.read().await.clone();
        let visitor = visitor_override
            .or(auth.visitor_data.as_deref())
            .or(fallback_visitor.as_deref());
        // Prefer explicit 21-digit Brand Account `page_id` when configured, otherwise `data_sync_id`
        let on_behalf_of = if with_login {
            auth.page_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    auth.data_sync_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
        } else {
            None
        };
        profile.context_json(&gl, &hl, visitor, on_behalf_of, embed_video_id)
    }

    async fn post_innertube(
        &self,
        profile: &client::ClientProfile,
        endpoint_url: &str,
        body: Value,
        set_login: bool,
    ) -> Result<Value> {
        self.post_innertube_with_visitor(profile, endpoint_url, body, set_login, None)
            .await
    }

    async fn absorb_set_cookies(&self, headers: &HeaderMap) -> bool {
        let raw_cookies: Vec<String> = headers
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(String::from))
            .collect();
        if raw_cookies.is_empty() {
            return false;
        }
        let updated_state = {
            let mut auth = self.auth.write().await;
            let Some(ref existing) = auth.cookie else {
                return false;
            };
            let Some(merged) = merge_set_cookie_headers(existing, &raw_cookies) else {
                return false;
            };
            auth.cookie = Some(merged);
            auth.clone()
        };
        self.persist_rotated_auth(&updated_state).await;
        true
    }

    async fn persist_rotated_auth(&self, state: &LocalAuthState) {
        // Never silently downgrade rotated session cookies to plaintext files or SQLite.
        // Desktop & iOS persist strictly to OS Keychain; Android holds rotated cookies in RAM.
        #[cfg(not(target_os = "android"))]
        {
            let _ = save_auth_to_keychain(state);
        }
        #[cfg(target_os = "android")]
        {
            let _ = state;
        }
    }

    /// Attempts one silent `RotateCookies` call against Google's session rotation endpoint.
    /// Returns `true` only if new auth cookies were received and persisted.
    async fn try_silent_cookie_rotation(&self) -> bool {
        if self.api_base_override.read().await.is_some() {
            return false;
        }
        let now = Instant::now();
        {
            let backoff = self.cookie_backoff.lock().await;
            if backoff.should_skip(now) {
                return false;
            }
        }
        let Some(cookie) = self.auth.read().await.cookie.clone() else {
            return false;
        };
        let Ok(cookie_hdr) = HeaderValue::from_str(&cookie) else {
            return false;
        };
        let resp = self
            .http
            .post("https://accounts.google.com/RotateCookies")
            .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .header(COOKIE, cookie_hdr)
            .header(
                ORIGIN,
                HeaderValue::from_static("https://music.youtube.com"),
            )
            .header(USER_AGENT, HeaderValue::from_static(client::USER_AGENT_WEB))
            .body(r#"[000,"-0000000000000000000"]"#)
            .timeout(Duration::from_secs(10))
            .send()
            .await;

        let rotated = match resp {
            Ok(r) if r.status().is_success() => self.absorb_set_cookies(r.headers()).await,
            _ => false,
        };
        if rotated {
            // Do NOT reset backoff here — only reset after an authenticated InnerTube 2xx response.
            tracing::debug!(
                "Silently rotated YouTube Music session cookies; retrying request once"
            );
        } else {
            let delay = self
                .cookie_backoff
                .lock()
                .await
                .record_failure(Instant::now());
            tracing::debug!(
                "Silent cookie rotation did not refresh session; backing off for {}s",
                delay.as_secs()
            );
        }
        rotated
    }

    async fn post_innertube_with_visitor(
        &self,
        profile: &client::ClientProfile,
        endpoint_url: &str,
        body: Value,
        set_login: bool,
        visitor_override: Option<&str>,
    ) -> Result<Value> {
        self.post_innertube_inner(
            profile,
            endpoint_url,
            body,
            set_login,
            visitor_override,
            false,
        )
        .await
    }

    async fn post_innertube_inner(
        &self,
        profile: &client::ClientProfile,
        endpoint_url: &str,
        body: Value,
        set_login: bool,
        visitor_override: Option<&str>,
        is_retry: bool,
    ) -> Result<Value> {
        let auth = self.auth.read().await.clone();
        let has_login_cookie = set_login && profile.login_supported && auth.cookie.is_some();
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(
            USER_AGENT,
            HeaderValue::from_str(profile.user_agent)
                .unwrap_or_else(|_| HeaderValue::from_static(client::USER_AGENT_WEB)),
        );
        headers.insert(
            "X-Goog-Api-Format-Version",
            HeaderValue::from_static(profile.api_format_version),
        );
        headers.insert(
            "X-YouTube-Client-Name",
            HeaderValue::from_static(profile.client_id),
        );
        headers.insert(
            "X-YouTube-Client-Version",
            HeaderValue::from_static(profile.client_version),
        );
        if !profile.is_native_app() {
            if let Ok(orig) = HeaderValue::from_str(profile.api_origin) {
                headers.insert(ORIGIN, orig.clone());
                headers.insert("X-Origin", orig);
            }
            if let Ok(ref_hdr) = HeaderValue::from_str(&format!("{}/", profile.api_origin)) {
                headers.insert(REFERER, ref_hdr);
            }
        }
        let fallback_visitor = self.last_visitor_data.read().await.clone();
        if let Some(v) = visitor_override
            .or(auth.visitor_data.as_deref())
            .or(fallback_visitor.as_deref())
        {
            if let Ok(hv) = HeaderValue::from_str(v) {
                headers.insert("X-Goog-Visitor-Id", hv);
            }
        }
        if has_login_cookie {
            if let Some(ref cookie) = auth.cookie {
                match HeaderValue::from_str(cookie) {
                    Ok(ch) => {
                        headers.insert(COOKIE, ch);
                    }
                    Err(_) => {
                        // Never log cookie contents — only the fact that the header was rejected.
                        tracing::warn!(
                            "auth cookie header rejected by HTTP client (invalid characters); sending unauthenticated request"
                        );
                    }
                }
                if let Some(hash) = compute_sapisidhash_header(
                    cookie,
                    profile.api_origin,
                    auth.data_sync_id.as_deref(),
                ) {
                    if let Ok(ah) = HeaderValue::from_str(&hash) {
                        headers.insert(AUTHORIZATION, ah);
                    }
                }
                let auth_user = auth.auth_user.as_deref().unwrap_or("0");
                if let Ok(au) = HeaderValue::from_str(auth_user) {
                    headers.insert("X-Goog-AuthUser", au);
                }
                if let Some(ref page_id) = auth.page_id {
                    let trimmed = page_id.trim();
                    if !trimmed.is_empty() {
                        if let Ok(pv) = HeaderValue::from_str(trimmed) {
                            headers.insert("X-Goog-PageId", pv);
                        }
                    }
                }
            }
        }

        let resp = self
            .http
            .post(endpoint_url)
            .query(&[("prettyPrint", "false")])
            .headers(headers)
            .timeout(Duration::from_secs(12))
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        self.absorb_set_cookies(resp.headers()).await;
        if !status.is_success() {
            let code = status.as_u16();
            let text = resp.text().await.unwrap_or_default();
            // Do not rotate cookies on non-auth 403s (e.g. geo-blocked/unavailable /player tracks).
            let lower = text.to_ascii_lowercase();
            let is_player_non_auth = endpoint_url.contains("/player")
                || lower.contains("geo")
                || lower.contains("country")
                || lower.contains("unplayable");
            let should_try_rotation = code == 401 || (code == 403 && !is_player_non_auth);

            if has_login_cookie && should_try_rotation {
                if !is_retry && self.try_silent_cookie_rotation().await {
                    return Box::pin(self.post_innertube_inner(
                        profile,
                        endpoint_url,
                        body,
                        set_login,
                        visitor_override,
                        true,
                    ))
                    .await;
                }
                if is_retry {
                    let delay = self
                        .cookie_backoff
                        .lock()
                        .await
                        .record_failure(Instant::now());
                    tracing::debug!(
                        "Retried authenticated InnerTube request still returned HTTP {code}; backing off for {}s",
                        delay.as_secs()
                    );
                }
            }
            return Err(CoreError::Http {
                status: code,
                message: truncate_error_body(&text, 512),
            });
        }
        if has_login_cookie {
            self.cookie_backoff.lock().await.record_success();
        }
        let json = resp.json::<Value>().await?;
        if let Some(v) = json
            .pointer("/responseContext/visitorData")
            .and_then(|x| x.as_str())
        {
            if !v.is_empty() {
                *self.last_visitor_data.write().await = Some(v.to_string());
            }
        }
        Ok(json)
    }

    async fn probe_stream_url(
        &self,
        url: &str,
        user_agent: &str,
        origin: Option<&str>,
        client_name: &str,
    ) -> bool {
        // Probe byte range past 1 MiB with matching client headers to reject throttled/403 URLs early.
        let headers = crate::cache::downloader::build_media_headers(user_agent, origin);
        let Ok(resp) = self
            .http
            .get(url)
            .headers(headers)
            .header("Range", "bytes=1048576-1048577")
            .timeout(Duration::from_millis(2500))
            .send()
            .await
        else {
            tracing::warn!("Stream probe network failure for client={client_name}");
            return false;
        };
        let code = resp.status().as_u16();
        if code == 206 || code == 200 || code == 416 {
            true
        } else {
            tracing::warn!(
                "Stream probe rejected for client={client_name}: HTTP {code} (server={:?}, content-type={:?})",
                resp.headers().get("server").and_then(|v| v.to_str().ok()),
                resp.headers().get("content-type").and_then(|v| v.to_str().ok()),
            );
            false
        }
    }
}

pub type SharedInnerTube = Arc<InnerTubeClient>;

fn extract_related_browse_id(json: &Value) -> Option<String> {
    let tabs = json.pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs")?.as_array()?;
    for t in tabs {
        let tr = t.get("tabRenderer")?;
        let title = tr.get("title").and_then(|v| v.as_str()).unwrap_or("");
        if title.eq_ignore_ascii_case("related") {
            if let Some(id) = tr
                .pointer("/endpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
            {
                if !id.is_empty() {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

fn clean_display_title(title: &str, artist: &str) -> String {
    let cleaned = clean_title(title);
    if !artist.is_empty() {
        if let Some((prefix, rest)) = cleaned.split_once(" - ") {
            if prefix.to_lowercase().contains(&artist.to_lowercase()) {
                return rest.trim().to_string();
            }
        }
    }
    cleaned
}

fn parse_expire_ttl(raw_url: &str) -> Duration {
    if let Ok(parsed) = url::Url::parse(raw_url) {
        for (k, v) in parsed.query_pairs() {
            if k == "expire" {
                if let Ok(exp) = v.parse::<u64>() {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    if exp > now + 60 {
                        return Duration::from_secs(exp - now - 60);
                    }
                }
            }
        }
    }
    Duration::from_secs(25 * 60)
}

const MAX_STREAM_CACHE_ENTRIES: usize = 20;

fn insert_bounded_stream_cache(
    cache: &mut HashMap<String, CachedStream>,
    video_id: String,
    entry: CachedStream,
    now: Instant,
) {
    cache.retain(|_, v| now < v.expires_at);
    if !cache.contains_key(&video_id) && cache.len() >= MAX_STREAM_CACHE_ENTRIES {
        if let Some(evict_key) = cache
            .iter()
            .min_by_key(|(_, v)| v.expires_at)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&evict_key);
        }
    }
    cache.insert(video_id, entry);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::innertube::client::{compute_sapisidhash_at, ORIGIN_YOUTUBE_MUSIC};
    use serde_json::json;

    #[test]
    fn sapisidhash_header_matches_spec_format() {
        let header = compute_sapisidhash_at("my_sapisid_123", ORIGIN_YOUTUBE_MUSIC, 1700000000);
        assert!(header.starts_with("SAPISIDHASH 1700000000_"));
        let hex = header.split('_').nth(1).unwrap();
        assert_eq!(hex.len(), 40);
        assert!(hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        // Deterministic value check
        let again = compute_sapisidhash_at("my_sapisid_123", ORIGIN_YOUTUBE_MUSIC, 1700000000);
        assert_eq!(header, again);

        // Multi-variant SAPISID1PHASH / SAPISID3PHASH with optional DATASYNC_ID
        let multi = crate::innertube::client::compute_sapisidhash_header_at(
            "SAPISID=aaa; __Secure-1PAPISID=bbb; __Secure-3PAPISID=ccc",
            ORIGIN_YOUTUBE_MUSIC,
            Some("sync-999"),
            1700000000,
        )
        .expect("multi hash");
        assert!(multi.contains("SAPISIDHASH 1700000000_"));
        assert!(multi.contains("SAPISID1PHASH 1700000000_"));
        assert!(multi.contains("SAPISID3PHASH 1700000000_"));
    }

    #[test]
    fn brand_account_on_behalf_of_user_serializes_when_set() {
        let ctx_with_brand = WEB_REMIX.context_json(
            "US",
            "en",
            Some("vis123"),
            Some("112233445566778899001"),
            None,
        );
        assert_eq!(
            ctx_with_brand
                .pointer("/user/onBehalfOfUser")
                .and_then(|v| v.as_str()),
            Some("112233445566778899001")
        );

        let ctx_without = WEB_REMIX.context_json("US", "en", None, None, None);
        assert!(ctx_without.pointer("/user/onBehalfOfUser").is_none());
    }

    #[test]
    fn session_canary_distinguishes_logged_out_http_200_vs_signed_in() {
        let logged_out_200 = json!({
            "responseContext": {
                "serviceTrackingParams": [{
                    "service": "GFEEDBACK",
                    "params": [{ "key": "logged_in", "value": "0" }]
                }]
            },
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "messageRenderer": {
                                            "text": { "runs": [{ "text": "Sign in to see your listening history" }] }
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        assert!(!is_innertube_response_signed_in(&logged_out_200));

        let signed_in_menu = json!({
            "actions": [{
                "openPopupAction": {
                    "popup": {
                        "multiPageMenuRenderer": {
                            "header": {
                                "activeAccountHeaderRenderer": {
                                    "accountName": { "simpleText": "Skanda" }
                                }
                            }
                        }
                    }
                }
            }]
        });
        assert!(is_innertube_response_signed_in(&signed_in_menu));

        let signed_in_ctx = json!({
            "responseContext": {
                "serviceTrackingParams": [{
                    "service": "GFEEDBACK",
                    "params": [{ "key": "logged_in", "value": "1" }]
                }]
            }
        });
        assert!(is_innertube_response_signed_in(&signed_in_ctx));

        // Negative gate used by history / liked songs / liked playlists: detect the logged-out
        // canary, but never drop a signed-in payload that merely omits `logged_in` tracking
        // (that false negative is what silently zeroed out favorites).
        assert!(is_innertube_response_logged_out(&logged_out_200));
        assert!(!is_innertube_response_logged_out(&signed_in_menu));
        assert!(!is_innertube_response_logged_out(&signed_in_ctx));
    }

    #[test]
    fn merge_set_cookie_headers_updates_psidts_and_ignores_expired() {
        let existing = "SAPISID=old_sapi; __Secure-1PSIDTS=old_ts; OTHER=keep";
        let incoming = vec![
            "__Secure-1PSIDTS=new_ts; Path=/; Secure; HttpOnly".to_string(),
            "__Secure-3PSIDTS=deleted; Max-Age=0; Path=/".to_string(),
            "VISITOR_INFO1_LIVE=ignore_me; Path=/".to_string(),
        ];
        let merged = merge_set_cookie_headers(existing, &incoming).expect("should detect change");
        assert!(merged.contains("__Secure-1PSIDTS=new_ts"));
        assert!(merged.contains("SAPISID=old_sapi"));
        assert!(merged.contains("OTHER=keep"));
        assert!(!merged.contains("__Secure-3PSIDTS=deleted"));
        assert!(!merged.contains("VISITOR_INFO1_LIVE"));

        // Identical value produces None so we don't churn disk/keychain writes
        let noop = vec!["__Secure-1PSIDTS=new_ts; Path=/; Secure".to_string()];
        assert!(merge_set_cookie_headers(&merged, &noop).is_none());
    }

    #[test]
    fn cookie_refresh_backoff_exponentially_delays_and_resets() {
        let mut backoff = CookieRefreshBackoff::default();
        let t0 = Instant::now();
        assert!(!backoff.should_skip(t0));

        let d1 = backoff.record_failure(t0);
        assert_eq!(d1, Duration::from_secs(60));
        assert!(backoff.should_skip(t0 + Duration::from_secs(30)));
        assert!(!backoff.should_skip(t0 + Duration::from_secs(61)));

        let d2 = backoff.record_failure(t0 + Duration::from_secs(61));
        assert_eq!(d2, Duration::from_secs(120));
        assert_eq!(backoff.failure_count(), 2);

        backoff.record_success();
        assert_eq!(backoff.failure_count(), 0);
        assert!(!backoff.should_skip(t0));
    }

    #[test]
    fn stream_cache_prunes_expired_and_caps_at_twenty_entries() {
        let mut cache = HashMap::new();
        let now = Instant::now();
        let mk = |id: &str, secs: u64| CachedStream {
            stream: ResolvedStream {
                url: format!("https://example.com/{id}"),
                hls_manifest_url: None,
                duration_secs: Some(180),
                mime_type: "audio/mp4".into(),
                client_name: "VISIONOS",
                user_agent: "ua",
                origin: None,
            },
            expires_at: now + Duration::from_secs(secs),
        };
        // Insert an expired entry first — it must be pruned on the next insert.
        cache.insert(
            "expired".into(),
            CachedStream {
                expires_at: now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
                ..mk("expired", 1)
            },
        );
        for i in 0..25 {
            insert_bounded_stream_cache(
                &mut cache,
                format!("v{i}"),
                mk(&format!("v{i}"), 100 + i as u64),
                now,
            );
        }
        assert_eq!(cache.len(), MAX_STREAM_CACHE_ENTRIES);
        assert!(!cache.contains_key("expired"));
        assert!(!cache.contains_key("v0"));
        assert!(cache.contains_key("v24"));
    }
}
