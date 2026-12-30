use crate::lyrics::clean_title;
use crate::models::{
    BrowseHeader, BrowseItem, BrowsePage, BrowseSection, PageRef, RefKind, SearchFilterChip,
    SearchPage, Shelf, Song,
};
use serde_json::Value;
use std::collections::HashSet;

const SONG_KEYS: &[&str] = &[
    "musicCardShelfRenderer",
    "musicResponsiveListItemRenderer",
    "musicTwoRowItemRenderer",
    "playlistPanelVideoRenderer",
];
const KIND_LABELS: &[&str] = &["Song", "Video", "Single", "EP", "Album", "Episode"];
const SKIPPED_KINDS: &[&str] = &["Episode", "Podcast", "Profile"];
const ALLOWED_FILTERS: &[&str] = &[
    "Songs",
    "Albums",
    "Artists",
    "Videos",
    "Featured playlists",
    "Community playlists",
    "Playlists",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCandidate {
    pub itag: u32,
    pub url: String,
    pub mime_type: String,
    pub bitrate: u64,
    pub duration_secs: Option<u32>,
}

/// Extracts the first continuation token from a YouTube Music browse response
/// (supporting both `nextContinuationData.continuation` and
/// `continuationItemRenderer.continuationEndpoint.continuationCommand.token`).
pub fn extract_continuation_token(json: &Value) -> Option<String> {
    if let Some(tok) = find_continuation_recursive(json) {
        if !tok.trim().is_empty() {
            return Some(tok);
        }
    }
    None
}

fn find_continuation_recursive(v: &Value) -> Option<String> {
    match v {
        Value::Object(map) => {
            if let Some(tok) = map
                .get("nextContinuationData")
                .and_then(|d| d.get("continuation"))
                .and_then(|c| c.as_str())
            {
                return Some(tok.to_string());
            }
            if let Some(tok) = map
                .get("continuationItemRenderer")
                .and_then(|r| r.pointer("/continuationEndpoint/continuationCommand/token"))
                .and_then(|t| t.as_str())
            {
                return Some(tok.to_string());
            }
            for child in map.values() {
                if let Some(tok) = find_continuation_recursive(child) {
                    return Some(tok);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(tok) = find_continuation_recursive(item) {
                    return Some(tok);
                }
            }
            None
        }
        _ => None,
    }
}

pub fn parse_songs(json: &Value) -> Vec<Song> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk_keys(json, SONG_KEYS, &["musicCardShelfRenderer"], &mut |_, r| {
        if let Some(s) = parse_song(r) {
            if seen.insert(s.id.clone()) {
                out.push(s);
            }
        }
    });
    out
}

pub fn parse_shelves(json: &Value) -> Vec<Shelf> {
    let mut out = Vec::new();
    walk_keys(
        json,
        &["musicCarouselShelfRenderer"],
        &[],
        &mut |_, shelf| {
            let title = shelf
                .get("header")
                .and_then(|h| h.get("musicCarouselShelfBasicHeaderRenderer"))
                .and_then(|h| runs_text(h.get("title")))
                .unwrap_or_default();
            if title.is_empty() {
                return;
            }
            let songs = shelf.get("contents").map(parse_songs).unwrap_or_default();
            if !songs.is_empty() {
                out.push(Shelf { title, songs });
            }
        },
    );
    out
}

pub fn parse_search_page(json: &Value) -> SearchPage {
    let mut page = SearchPage::default();
    walk_keys(json, &["chipCloudChipRenderer"], &[], &mut |_, chip| {
        let title = runs_text(chip.get("text")).unwrap_or_default();
        let params = chip
            .get("navigationEndpoint")
            .and_then(|e| e.get("searchEndpoint"))
            .and_then(|e| e.get("params"))
            .and_then(|v| v.as_str())
            .map(percent_decode_simple);
        if let Some(params) = params {
            if ALLOWED_FILTERS.contains(&title.as_str()) {
                page.filters.push(SearchFilterChip { title, params });
            }
        }
    });

    let mut seen = HashSet::new();
    walk_keys(
        json,
        &["musicCardShelfRenderer", "musicResponsiveListItemRenderer"],
        &["musicCardShelfRenderer"],
        &mut |key, r| {
            if let Some(item) = parse_item(r) {
                if seen.insert(item.id()) {
                    if key == "musicCardShelfRenderer" && page.top.is_none() {
                        page.top = Some(item);
                    } else {
                        page.items.push(item);
                    }
                }
            }
        },
    );
    page
}

pub fn parse_browse_page(json: &Value) -> BrowsePage {
    let mut header: Option<BrowseHeader> = None;
    walk_keys(
        json,
        &[
            "musicResponsiveHeaderRenderer",
            "musicImmersiveHeaderRenderer",
            "musicVisualHeaderRenderer",
            "musicDetailHeaderRenderer",
        ],
        &[],
        &mut |_, h| {
            if header.is_some() {
                return;
            }
            let title = runs_text(h.get("title")).unwrap_or_default();
            let parts: Vec<String> = ["straplineTextOne", "subtitle", "secondSubtitle"]
                .iter()
                .filter_map(|k| runs_text(h.get(*k)))
                .filter(|s| !s.is_empty())
                .collect();
            let subtitle = format_subtitle_runs(parts);
            header = Some(BrowseHeader {
                title,
                subtitle,
                thumbnail: thumbnail_url(h),
            });
        },
    );

    let mut sections = Vec::new();
    walk_keys(
        json,
        &[
            "musicShelfRenderer",
            "musicImmersiveCarouselShelfRenderer",
            "musicCarouselShelfRenderer",
            "gridRenderer",
            "musicPlaylistShelfRenderer",
        ],
        &[],
        &mut |_, shelf| {
            let hdr = shelf.get("header");
            let title_val = shelf
                .get("title")
                .or_else(|| {
                    hdr.and_then(|h| h.get("musicCarouselShelfBasicHeaderRenderer"))
                        .and_then(|h| h.get("title"))
                })
                .or_else(|| {
                    hdr.and_then(|h| h.get("musicImmersiveCarouselShelfBasicHeaderRenderer"))
                        .and_then(|h| h.get("title"))
                })
                .or_else(|| {
                    hdr.and_then(|h| h.get("gridHeaderRenderer"))
                        .and_then(|h| h.get("title"))
                });
            let title = runs_text(title_val).unwrap_or_default();
            let entries = shelf
                .get("contents")
                .or_else(|| shelf.get("items"))
                .and_then(|v| v.as_array());
            let mut items = Vec::new();
            if let Some(entries) = entries {
                for entry in entries {
                    if let Some(obj) = entry.as_object() {
                        for val in obj.values() {
                            if let Some(item) = parse_item(val) {
                                items.push(item);
                                break;
                            }
                        }
                    }
                }
            }
            if !items.is_empty() {
                sections.push(BrowseSection { title, items });
            }
        },
    );

    BrowsePage { header, sections }
}

pub fn parse_item(r: &Value) -> Option<BrowseItem> {
    if r.get("buttonText").is_some() {
        if let Some(nav) = r
            .get("clickCommand")
            .or_else(|| r.get("navigationEndpoint"))
        {
            if let Some(browse) = nav.get("browseEndpoint") {
                if let Some(id) = browse.get("browseId").and_then(|v| v.as_str()) {
                    let title = runs_text(r.get("buttonText")).unwrap_or_default();
                    let color = r
                        .get("solid")
                        .and_then(|s| s.get("leftStripeColor"))
                        .and_then(|c| c.as_u64())
                        .map(|c| c as u32);
                    let params = browse
                        .get("params")
                        .and_then(|p| p.as_str())
                        .map(|s| s.to_string());
                    return Some(BrowseItem::Page {
                        page: PageRef {
                            kind: RefKind::Category,
                            id: id.to_string(),
                            title,
                            subtitle: String::new(),
                            thumbnail: None,
                            params,
                            color,
                        },
                    });
                }
            }
        }
    }

    let subtitle_runs = subtitle_texts(r);
    if let Some(first) = subtitle_runs.first() {
        if SKIPPED_KINDS.contains(&first.as_str()) {
            return None;
        }
    }

    if let Some((kind, id)) = browse_target(r) {
        let title = title_text(r)?;
        if title.is_empty() {
            return None;
        }
        let mut sub = subtitle_runs;
        if let Some(first) = sub.first() {
            if matches!(
                first.as_str(),
                "Album" | "Single" | "EP" | "Artist" | "Playlist"
            ) && kind != RefKind::Album
            {
                sub.remove(0);
            }
        }
        let clean_id = if kind == RefKind::Playlist && id.starts_with("VL") {
            id.strip_prefix("VL").unwrap_or(&id).to_string()
        } else {
            id
        };
        return Some(BrowseItem::Page {
            page: PageRef {
                kind,
                id: clean_id,
                title,
                subtitle: format_subtitle_runs(sub),
                thumbnail: thumbnail_url(r),
                params: None,
                color: None,
            },
        });
    }

    parse_song(r).map(|song| BrowseItem::Song { song })
}

pub fn parse_song(r: &Value) -> Option<Song> {
    let id = extract_video_id(r)?;
    let (title_opt, mut byline_runs) =
        if let Some(flex) = r.get("flexColumns").and_then(|v| v.as_array()) {
            let t = flex_runs(flex, 0).into_iter().next();
            let b = flex_runs(flex, 1);
            (t, b)
        } else {
            let t = runs_text(r.get("title"));
            let byline = r
                .get("longBylineText")
                .or_else(|| r.get("shortBylineText"))
                .or_else(|| r.get("subtitle"));
            (t, runs_texts(byline))
        };

    if let Some(first) = byline_runs.first() {
        if KIND_LABELS.contains(&first.trim()) {
            byline_runs.remove(0);
        }
    }
    let raw_title = title_opt?;
    let title = clean_title(&raw_title);
    if title.is_empty() {
        return None;
    }
    let artist = byline_runs
        .into_iter()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty() && !is_separator_run(s))
        .unwrap_or_default();
    let duration = extract_duration_secs(r);

    Some(Song {
        id,
        title,
        artist,
        thumbnail: thumbnail_url(r),
        duration,
    })
}

pub fn rank_items_for_short_query(items: Vec<BrowseItem>, query: &str) -> Vec<BrowseItem> {
    let q = query.trim().to_lowercase();
    if q.chars().count() > 3 || q.is_empty() {
        return items;
    }
    let mut prefix = Vec::new();
    let mut other = Vec::new();
    for item in items {
        let t = match &item {
            BrowseItem::Song { song } => song.title.to_lowercase(),
            BrowseItem::Page { page } => page.title.to_lowercase(),
        };
        if t.starts_with(&q) {
            prefix.push(item);
        } else {
            other.push(item);
        }
    }
    prefix.extend(other);
    prefix
}

/// Parses Google search suggestions (`["query", ["sug1", "sug2", ...]]`).
pub fn parse_google_suggestions(json: &Value) -> Vec<String> {
    json.as_array()
        .and_then(|arr| arr.get(1))
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Parses InnerTube `music/get_search_suggestions` query strings.
pub fn parse_innertube_suggestions(json: &Value) -> Vec<String> {
    let mut out = Vec::new();
    walk_keys(json, &["searchSuggestionRenderer"], &[], &mut |_, r| {
        if let Some(text) = runs_text(r.get("suggestion")) {
            if !text.is_empty() && !out.contains(&text) {
                out.push(text);
            }
        }
    });
    out
}

/// Extracts the HLS master manifest URL (`streamingData.hlsManifestUrl`) when present.
/// Used as a reliable ADTS AAC fallback whenever `googlevideo.com` direct adaptive URLs return 403.
pub fn parse_hls_manifest_url(json: &Value) -> Option<String> {
    let status = json
        .get("playabilityStatus")
        .and_then(|p| p.get("status"))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    if status != "OK" {
        return None;
    }
    json.get("streamingData")
        .and_then(|s| s.get("hlsManifestUrl"))
        .and_then(|u| u.as_str())
        .filter(|u| !u.is_empty())
        .map(|s| s.to_string())
}

fn is_symphonia_supported_mime(mime: &str) -> bool {
    let m = mime.to_ascii_lowercase();
    if !m.starts_with("audio/") {
        return false;
    }
    if m.contains("ac-3") || m.contains("ec-3") || m.contains("eac3") || m.contains("ac3") {
        return false;
    }
    true
}

/// Parses playable adaptive audio formats from a `/youtubei/v1/player` JSON response.
/// Supports AAC/MP4, WebM/Opus, Ogg/Opus/Vorbis, FLAC, MP3, ALAC, and PCM (filters out
/// proprietary Dolby `ac-3`/`ec-3`). Ranks AAC/MP4 (`itag` 140/141/139) ahead of Opus/WebM.
pub fn parse_stream_candidates(json: &Value) -> Vec<StreamCandidate> {
    let status = json
        .get("playabilityStatus")
        .and_then(|p| p.get("status"))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    if status != "OK" {
        return Vec::new();
    }

    let duration_secs = json
        .get("videoDetails")
        .and_then(|v| v.get("lengthSeconds"))
        .and_then(|l| l.as_str())
        .and_then(|s| s.parse::<u32>().ok());

    let formats = match json
        .get("streamingData")
        .and_then(|s| s.get("adaptiveFormats"))
        .and_then(|f| f.as_array())
    {
        Some(f) => f,
        None => return Vec::new(),
    };

    let mut out = Vec::new();
    for fmt in formats {
        let mime = fmt
            .get("mimeType")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !is_symphonia_supported_mime(&mime) {
            continue;
        }
        // Skip auto-dubbed secondary tracks
        if fmt
            .get("audioTrack")
            .and_then(|t| t.get("isAutoDubbed"))
            .and_then(|b| b.as_bool())
            == Some(true)
        {
            continue;
        }
        let url = match fmt.get("url").and_then(|v| v.as_str()) {
            Some(u) if !u.is_empty() => u.to_string(),
            _ => continue,
        };
        let itag = fmt.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let bitrate = fmt
            .get("averageBitrate")
            .or_else(|| fmt.get("bitrate"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let fmt_duration = fmt
            .get("approxDurationMs")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .map(|ms| (ms / 1000) as u32)
            .or(duration_secs);

        out.push(StreamCandidate {
            itag,
            url,
            mime_type: mime,
            bitrate,
            duration_secs: fmt_duration,
        });
    }

    // Prefer AAC in MP4 container (decodable natively everywhere by Symphonia pure Rust), highest bitrate first.
    out.sort_by(|a, b| {
        let a_aac = a.mime_type.contains("mp4a") || a.itag == 140 || a.itag == 139 || a.itag == 141;
        let b_aac = b.mime_type.contains("mp4a") || b.itag == 140 || b.itag == 139 || b.itag == 141;
        b_aac.cmp(&a_aac).then_with(|| b.bitrate.cmp(&a.bitrate))
    });
    out
}

fn walk_keys<F>(node: &Value, keys: &[&str], descend_into: &[&str], visit: &mut F)
where
    F: FnMut(&str, &Value),
{
    match node {
        Value::Object(map) => {
            // Deterministic traversal: "header" first, then sorted keys
            let mut sorted_keys: Vec<&String> = map.keys().collect();
            sorted_keys.sort_by_key(|k| (if k.as_str() == "header" { 0 } else { 1 }, k.as_str()));
            for k in sorted_keys {
                let v = &map[k];
                if keys.contains(&k.as_str()) && v.is_object() {
                    visit(k.as_str(), v);
                    if !descend_into.contains(&k.as_str()) {
                        continue;
                    }
                }
                walk_keys(v, keys, descend_into, visit);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                walk_keys(v, keys, descend_into, visit);
            }
        }
        _ => {}
    }
}

fn runs_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    if let Some(simple) = val.get("simpleText").and_then(|v| v.as_str()) {
        return Some(simple.to_string());
    }
    let runs = val.get("runs")?.as_array()?;
    let mut joined = String::new();
    for r in runs {
        if let Some(t) = r.get("text").and_then(|v| v.as_str()) {
            joined.push_str(t);
        }
    }
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn runs_texts(val: Option<&Value>) -> Vec<String> {
    let Some(val) = val else {
        return Vec::new();
    };
    if let Some(simple) = val.get("simpleText").and_then(|v| v.as_str()) {
        return vec![simple.to_string()];
    }
    val.get("runs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn flex_runs(flex: &[Value], idx: usize) -> Vec<String> {
    let Some(entry) = flex.get(idx) else {
        return Vec::new();
    };
    let col = entry
        .get("musicResponsiveListItemFlexColumnRenderer")
        .or_else(|| entry.get("musicResponsiveListItemColumnRenderer"));
    runs_texts(col.and_then(|c| c.get("text")))
}

fn title_text(r: &Value) -> Option<String> {
    if let Some(flex) = r.get("flexColumns").and_then(|v| v.as_array()) {
        return flex_runs(flex, 0).into_iter().next();
    }
    runs_text(r.get("title"))
}

/// Returns `true` when an InnerTube text run is purely a separator or punctuation/whitespace
/// (e.g. `","`, `"•"`, `"&"`, `"and"`, `"·"`, `"|"`, `" • "`).
pub fn is_separator_run(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return true;
    }
    if matches!(
        trimmed,
        "," | "•" | "·" | "&" | "|" | "/" | "-" | "–" | "—" | ":" | ";"
    ) {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("and") {
        return true;
    }
    trimmed.chars().all(|c| {
        c.is_whitespace() || matches!(c, ',' | '•' | '·' | '&' | '|' | '/' | '-' | ';' | ':')
    })
}

/// Cleans InnerTube subtitle runs by removing separator-only runs, trimming stray boundary
/// separators, deduplicating consecutive identical entries, and joining with `" • "`.
pub fn format_subtitle_runs(runs: Vec<String>) -> String {
    let mut cleaned: Vec<String> = Vec::new();
    for raw in runs {
        if is_separator_run(&raw) {
            continue;
        }
        let item = raw
            .trim()
            .trim_matches(|c: char| matches!(c, ',' | '•' | '·' | '|' | ';'))
            .trim()
            .to_string();
        if item.is_empty() || is_separator_run(&item) {
            continue;
        }
        if cleaned
            .last()
            .is_some_and(|prev| prev.eq_ignore_ascii_case(&item))
        {
            continue;
        }
        cleaned.push(item);
    }
    cleaned.join(" • ")
}

fn subtitle_texts(r: &Value) -> Vec<String> {
    let raw = if let Some(flex) = r.get("flexColumns").and_then(|v| v.as_array()) {
        if flex.len() > 1 {
            flex_runs(flex, 1)
        } else {
            Vec::new()
        }
    } else {
        runs_texts(r.get("subtitle"))
    };
    raw.into_iter()
        .filter(|s| !is_separator_run(s))
        .map(|s| {
            s.trim()
                .trim_matches(|c: char| matches!(c, ',' | '•' | '·' | '|' | ';'))
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn browse_target(r: &Value) -> Option<(RefKind, String)> {
    if let Some(t) = page_type(r.get("navigationEndpoint")).or_else(|| page_type(r.get("onTap"))) {
        return Some(t);
    }
    if r.get("flexColumns").is_none() {
        let first_run = r
            .get("title")
            .and_then(|t| t.get("runs"))
            .and_then(|arr| arr.as_array())
            .and_then(|arr| arr.first())?;
        return page_type(first_run.get("navigationEndpoint"));
    }
    None
}

fn page_type(endpoint: Option<&Value>) -> Option<(RefKind, String)> {
    let browse = endpoint?.get("browseEndpoint")?;
    let id = browse.get("browseId")?.as_str()?.to_string();
    let page_type = browse
        .get("browseEndpointContextSupportedConfigs")
        .and_then(|c| c.get("browseEndpointContextMusicConfig"))
        .and_then(|c| c.get("pageType"))
        .and_then(|p| p.as_str())
        .unwrap_or("");
    let kind = match page_type {
        "MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK" => RefKind::Album,
        "MUSIC_PAGE_TYPE_ARTIST" => RefKind::Artist,
        "MUSIC_PAGE_TYPE_PLAYLIST" => RefKind::Playlist,
        _ => return None,
    };
    Some((kind, id))
}

fn extract_video_id(r: &Value) -> Option<String> {
    if let Some(id) = r.get("videoId").and_then(|v| v.as_str()) {
        return Some(id.to_string());
    }
    if let Some(id) = r
        .get("playlistItemData")
        .and_then(|d| d.get("videoId"))
        .and_then(|v| v.as_str())
    {
        return Some(id.to_string());
    }
    // Check explicit top-level navigation endpoints before buttons/runs
    for key in ["navigationEndpoint", "onTap"] {
        if let Some(id) = r
            .get(key)
            .and_then(|e| e.get("watchEndpoint"))
            .and_then(|w| w.get("videoId"))
            .and_then(|v| v.as_str())
        {
            return Some(id.to_string());
        }
    }
    // musicCardShelfRenderer Play button command binding
    if let Some(btns) = r.get("buttons").and_then(|v| v.as_array()) {
        for b in btns {
            if let Some(id) = b
                .get("buttonRenderer")
                .and_then(|br| br.get("command"))
                .and_then(|c| c.get("watchEndpoint"))
                .and_then(|w| w.get("videoId"))
                .and_then(|v| v.as_str())
            {
                return Some(id.to_string());
            }
        }
    }
    if let Some(runs) = r
        .get("title")
        .and_then(|t| t.get("runs"))
        .and_then(|arr| arr.as_array())
    {
        if let Some(id) = runs
            .first()
            .and_then(|run| run.get("navigationEndpoint"))
            .and_then(|e| e.get("watchEndpoint"))
            .and_then(|w| w.get("videoId"))
            .and_then(|v| v.as_str())
        {
            return Some(id.to_string());
        }
    }
    if let Some(flex) = r.get("flexColumns").and_then(|v| v.as_array()) {
        if let Some(id) = flex
            .first()
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .and_then(|c| c.get("text"))
            .and_then(|t| t.get("runs"))
            .and_then(|arr| arr.as_array())
            .and_then(|arr| arr.first())
            .and_then(|run| run.get("navigationEndpoint"))
            .and_then(|e| e.get("watchEndpoint"))
            .and_then(|w| w.get("videoId"))
            .and_then(|v| v.as_str())
        {
            return Some(id.to_string());
        }
    }
    None
}

fn thumbnail_url(r: &Value) -> Option<String> {
    for key in ["thumbnail", "thumbnailRenderer"] {
        if let Some(t) = r.get(key) {
            let inner = t
                .get("musicThumbnailRenderer")
                .or_else(|| t.get("croppedSquareThumbnailRenderer"))
                .unwrap_or(t);
            if let Some(url) = best_thumb(inner.get("thumbnail").and_then(|x| x.get("thumbnails")))
                .or_else(|| best_thumb(inner.get("thumbnails")))
            {
                return Some(url);
            }
        }
    }
    best_thumb(
        r.get("thumbnail")
            .and_then(|t| t.get("musicThumbnailRenderer"))
            .and_then(|m| m.get("thumbnail"))
            .and_then(|t| t.get("thumbnails")),
    )
}

/// Selects the highest-resolution valid thumbnail URL by `width` (falling back to array order).
fn best_thumb(val: Option<&Value>) -> Option<String> {
    let arr = val?.as_array()?;
    let mut best: Option<(u64, &str)> = None;
    for (idx, item) in arr.iter().enumerate() {
        let Some(url) = item
            .get("url")
            .and_then(|u| u.as_str())
            .filter(|u| !u.trim().is_empty())
        else {
            continue;
        };
        let width = item
            .get("width")
            .and_then(|w| w.as_u64())
            .unwrap_or(idx as u64 + 1);
        if best.is_none_or(|(bw, _)| width >= bw) {
            best = Some((width, url));
        }
    }
    best.map(|(_, url)| {
        if url.starts_with("//") {
            format!("https:{url}")
        } else {
            url.to_string()
        }
    })
}

fn extract_duration_secs(r: &Value) -> u32 {
    if let Some(fixed) = r.get("fixedColumns").and_then(|v| v.as_array()) {
        for col in fixed {
            let text = col
                .get("musicResponsiveListItemFixedColumnRenderer")
                .and_then(|c| runs_text(c.get("text")));
            if let Some(t) = text {
                if let Some(sec) = parse_clock_duration(&t) {
                    return sec;
                }
            }
        }
    }
    if let Some(t) = runs_text(r.get("lengthText")) {
        if let Some(sec) = parse_clock_duration(&t) {
            return sec;
        }
    }
    if let Some(flex) = r.get("flexColumns").and_then(|v| v.as_array()) {
        for token in flex_runs(flex, 1) {
            if let Some(sec) = parse_clock_duration(&token) {
                return sec;
            }
        }
    }
    0
}

/// Parses modern and legacy `www.youtube.com/youtubei/v1/next` responses (`RD<id>` / `RDMM`),
/// supporting `playlistPanelVideoRenderer`, `compactVideoRenderer`, and 2026 `lockupViewModel`.
pub fn parse_youtube_web_mix(json: &Value) -> Vec<Song> {
    const WEB_KEYS: &[&str] = &[
        "playlistPanelVideoRenderer",
        "compactVideoRenderer",
        "lockupViewModel",
    ];
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk_keys(json, WEB_KEYS, &[], &mut |key, r| {
        let parsed = match key {
            "playlistPanelVideoRenderer" => parse_playlist_panel_video(r),
            "compactVideoRenderer" => parse_compact_video(r),
            "lockupViewModel" => parse_lockup_view_model(r),
            _ => None,
        };
        if let Some(s) = parsed {
            if seen.insert(s.id.clone()) {
                out.push(s);
            }
        }
    });
    out
}

fn first_text_field(val: &Value) -> Option<String> {
    if let Some(s) = val.get("simpleText").and_then(Value::as_str) {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(runs) = val.get("runs").and_then(Value::as_array) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        let t = joined.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(s) = val.get("content").and_then(Value::as_str) {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    None
}

fn best_thumb_url(v: Option<&Value>) -> Option<String> {
    let arr = v?.as_array()?;
    arr.iter()
        .filter_map(|t| {
            let url = t.get("url").and_then(Value::as_str)?.trim();
            if url.is_empty() {
                return None;
            }
            let w = t.get("width").and_then(Value::as_u64).unwrap_or(0);
            Some((w, url.to_string()))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, u)| u)
}

fn parse_playlist_panel_video(r: &Value) -> Option<Song> {
    let id = r.get("videoId").and_then(Value::as_str)?.trim();
    if id.is_empty() {
        return None;
    }
    let title = r.get("title").and_then(first_text_field)?;
    let artist = r
        .get("shortBylineText")
        .or_else(|| r.get("longBylineText"))
        .and_then(first_text_field)
        .unwrap_or_default();
    let duration = r
        .get("lengthText")
        .and_then(first_text_field)
        .and_then(|t| parse_clock_duration(&t))
        .unwrap_or(0);
    let thumbnail = best_thumb_url(r.pointer("/thumbnail/thumbnails"));
    Some(Song {
        id: id.to_string(),
        title,
        artist,
        thumbnail,
        duration,
    })
}

fn parse_compact_video(r: &Value) -> Option<Song> {
    let id = r.get("videoId").and_then(Value::as_str)?.trim();
    if id.is_empty() {
        return None;
    }
    let title = r.get("title").and_then(first_text_field)?;
    let artist = r
        .get("shortBylineText")
        .or_else(|| r.get("longBylineText"))
        .and_then(first_text_field)
        .unwrap_or_default();
    let duration = r
        .get("lengthText")
        .and_then(first_text_field)
        .and_then(|t| parse_clock_duration(&t))
        .unwrap_or(0);
    let thumbnail = best_thumb_url(r.pointer("/thumbnail/thumbnails"));
    Some(Song {
        id: id.to_string(),
        title,
        artist,
        thumbnail,
        duration,
    })
}

fn parse_lockup_view_model(r: &Value) -> Option<Song> {
    let id = r.get("contentId").and_then(Value::as_str)?.trim();
    // Filter out playlist/mix lockups (`RD...`, `PL...`, `OLAK...`) so only 11-char video IDs enter queues
    if id.len() != 11
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let title = r
        .pointer("/metadata/lockupMetadataViewModel/title")
        .and_then(first_text_field)?;
    let artist = r
        .pointer("/metadata/lockupMetadataViewModel/metadata/contentMetadataViewModel/metadataRows")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
        .and_then(|row| row.get("metadataParts"))
        .and_then(Value::as_array)
        .and_then(|parts| parts.first())
        .and_then(|p| p.get("text"))
        .and_then(first_text_field)
        .unwrap_or_default();
    let thumbnail = best_thumb_url(
        r.pointer("/contentImage/thumbnailViewModel/image/sources")
            .or_else(|| r.pointer("/contentImage/collectionThumbnailViewModel/primaryThumbnail/thumbnailViewModel/image/sources")),
    );
    Some(Song {
        id: id.to_string(),
        title,
        artist,
        thumbnail,
        duration: 0,
    })
}

pub fn parse_clock_duration(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    if !trimmed.contains(':') {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.as_slice() {
        [m, s] => {
            let mins: u32 = m.parse().ok()?;
            let secs: u32 = s.parse().ok()?;
            Some(mins * 60 + secs)
        }
        [h, m, s] => {
            let hrs: u32 = h.parse().ok()?;
            let mins: u32 = m.parse().ok()?;
            let secs: u32 = s.parse().ok()?;
            Some(hrs * 3600 + mins * 60 + secs)
        }
        _ => None,
    }
}

fn percent_decode_simple(s: &str) -> String {
    s.replace("%3D", "=")
        .replace("%2B", "+")
        .replace("%2F", "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_web_mix_panel_compact_and_2026_lockup_view_models() {
        let fixture = json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "playlist": {
                        "playlist": {
                            "contents": [
                                {
                                    "playlistPanelVideoRenderer": {
                                        "videoId": "abcDEF12345",
                                        "title": { "simpleText": "Track One (Visualizer) | Film A" },
                                        "shortBylineText": { "runs": [{ "text": "Label One" }] },
                                        "lengthText": { "simpleText": "2:58" },
                                        "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/abcDEF12345/hqdefault.jpg", "width": 480 }] }
                                    }
                                }
                            ]
                        }
                    },
                    "secondaryResults": {
                        "secondaryResults": {
                            "results": [
                                {
                                    "compactVideoRenderer": {
                                        "videoId": "xyzXYZ98765",
                                        "title": { "runs": [{ "text": "Track Two Lyric Video" }] },
                                        "shortBylineText": { "runs": [{ "text": "Label Two" }] },
                                        "lengthText": { "simpleText": "3:20" }
                                    }
                                },
                                {
                                    "lockupViewModel": {
                                        "contentId": "lck12345678",
                                        "metadata": {
                                            "lockupMetadataViewModel": {
                                                "title": { "content": "Modern Lockup Track" },
                                                "metadata": {
                                                    "contentMetadataViewModel": {
                                                        "metadataRows": [{
                                                            "metadataParts": [{ "text": { "content": "Indie Label" } }]
                                                        }]
                                                    }
                                                }
                                            }
                                        },
                                        "contentImage": {
                                            "thumbnailViewModel": {
                                                "image": {
                                                    "sources": [{ "url": "https://i.ytimg.com/vi/lck12345678/sddefault.jpg", "width": 640 }]
                                                }
                                            }
                                        }
                                    }
                                },
                                {
                                    "lockupViewModel": {
                                        "contentId": "RDMM",
                                        "metadata": { "lockupMetadataViewModel": { "title": { "content": "My Mix" } } }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });
        let songs = parse_youtube_web_mix(&fixture);
        assert_eq!(songs.len(), 3);
        assert_eq!(songs[0].id, "abcDEF12345");
        assert_eq!(songs[0].duration, 178);
        assert_eq!(songs[1].id, "xyzXYZ98765");
        assert_eq!(songs[2].id, "lck12345678");
        assert_eq!(songs[2].artist, "Indie Label");
    }

    #[test]
    fn parses_search_page_chips_top_card_and_songs() {
        let fixture = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicShelfRenderer": {
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "playlistItemData": { "videoId": "vid123" },
                                                        "flexColumns": [
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Midnight Engine (Official Video)" }] } } },
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song" }, { "text": " • " }, { "text": "Test Artist" }, { "text": " • " }, { "text": "3:45" }] } } }
                                                        ],
                                                        "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://example.com/art=w120" }] } } }
                                                    }
                                                }]
                                            }
                                        }
                                    ],
                                    "header": {
                                        "chipCloudRenderer": {
                                            "chips": [{
                                                "chipCloudChipRenderer": {
                                                    "text": { "runs": [{ "text": "Songs" }] },
                                                    "navigationEndpoint": { "searchEndpoint": { "params": "EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D" } }
                                                }
                                            }]
                                        }
                                    }
                                }
                            }
                        }
                    }]
                }
            }
        });

        let page = parse_search_page(&fixture);
        assert_eq!(page.filters.len(), 1);
        assert_eq!(page.filters[0].title, "Songs");
        assert_eq!(page.filters[0].params, "EgWKAQIIAWoKEAMQBBAJEAoQBQ==");
        assert_eq!(page.items.len(), 1);
        match &page.items[0] {
            BrowseItem::Song { song } => {
                assert_eq!(song.id, "vid123");
                assert_eq!(song.title, "Midnight Engine");
                assert_eq!(song.artist, "Test Artist");
                assert_eq!(song.duration, 225);
            }
            _ => panic!("expected song"),
        }
    }

    #[test]
    fn ranks_aac_formats_for_symphonia() {
        let player = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "lengthSeconds": "210" },
            "streamingData": {
                "adaptiveFormats": [
                    { "itag": 251, "url": "https://example.com/opus", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000 },
                    { "itag": 140, "url": "https://example.com/aac", "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 128000 }
                ]
            }
        });
        let cands = parse_stream_candidates(&player);
        assert_eq!(cands.len(), 2);
        assert_eq!(cands[0].itag, 140);
        assert_eq!(cands[1].itag, 251);
        assert_eq!(cands[0].duration_secs, Some(210));
    }

    #[test]
    fn filters_out_unsupported_dolby_and_accepts_opus_webm() {
        let player = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    { "itag": 251, "url": "https://example.com/opus", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000 },
                    { "itag": 249, "url": "https://example.com/webm", "mimeType": "audio/webm; codecs=\"vorbis\"", "bitrate": 64000 },
                    { "itag": 328, "url": "https://example.com/ec3", "mimeType": "audio/mp4; codecs=\"ec-3\"", "bitrate": 384000 },
                    { "itag": 325, "url": "https://example.com/ac3", "mimeType": "audio/mp4; codecs=\"ac-3\"", "bitrate": 384000 }
                ]
            }
        });
        let cands_mixed = parse_stream_candidates(&player);
        assert_eq!(cands_mixed.len(), 2); // Opus + Vorbis accepted; Dolby ec-3/ac-3 filtered out
        assert!(cands_mixed.iter().all(|c| c.itag != 328 && c.itag != 325));

        let supported = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    { "itag": 901, "url": "https://example.com/ogg", "mimeType": "audio/ogg; codecs=\"vorbis\"", "bitrate": 192000 },
                    { "itag": 902, "url": "https://example.com/flac", "mimeType": "audio/flac", "bitrate": 900000 },
                    { "itag": 140, "url": "https://example.com/aac", "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 128000 }
                ]
            }
        });
        let cands = parse_stream_candidates(&supported);
        assert_eq!(cands.len(), 3);
        assert_eq!(cands[0].itag, 140);
    }

    #[test]
    fn parses_radhimaa_top_result_without_leaking_nested_ids() {
        let fixture = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicCardShelfRenderer": {
                                            "title": {
                                                "runs": [{
                                                    "text": "Radhimaa",
                                                    "navigationEndpoint": {
                                                        "watchEndpoint": { "videoId": "jR3rWCBeO6M" }
                                                    }
                                                }]
                                            },
                                            "subtitle": {
                                                "runs": [
                                                    { "text": "Video" },
                                                    { "text": " • " },
                                                    { "text": "Sai Abhyankkar, Nargis Teji, Asma Teji & Sai Smriti" },
                                                    { "text": " • " },
                                                    { "text": "151M views" },
                                                    { "text": " • " },
                                                    { "text": "5:48" }
                                                ]
                                            },
                                            "onTap": { "watchEndpoint": { "videoId": "jR3rWCBeO6M" } },
                                            "buttons": [
                                                { "buttonRenderer": { "text": { "runs": [{ "text": "Play" }] }, "command": { "watchEndpoint": { "videoId": "jR3rWCBeO6M" } } } }
                                            ],
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": { "videoId": "b68HETiNO98" },
                                                    "flexColumns": [
                                                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Pavazha Malli" }] } } },
                                                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song" }, { "text": " • " }, { "text": "Think Music India" }] } } }
                                                    ]
                                                }
                                            }],
                                            "thumbnail": {
                                                "musicThumbnailRenderer": {
                                                    "thumbnail": {
                                                        "thumbnails": [{ "url": "https://i.ytimg.com/vi/jR3rWCBeO6M/hqdefault.jpg" }]
                                                    }
                                                }
                                            }
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let page = parse_search_page(&fixture);
        match page.top {
            Some(BrowseItem::Song { song }) => {
                assert_eq!(song.id, "jR3rWCBeO6M");
                assert_eq!(song.title, "Radhimaa");
                assert!(song.artist.contains("Sai Abhyankkar"));
                assert_ne!(song.id, "b68HETiNO98");
            }
            other => panic!("expected Top Result Song Radhimaa, got {other:?}"),
        }
        assert_eq!(page.items.len(), 1);
        match &page.items[0] {
            BrowseItem::Song { song } => assert_eq!(song.id, "b68HETiNO98"),
            _ => panic!("expected nested song item separately"),
        }
    }

    #[test]
    fn cleans_subtitle_separator_runs_without_comma_bullets() {
        let formatted = format_subtitle_runs(vec![
            "Arijit Singh".into(),
            " , ".into(),
            "Pritam".into(),
            " • ".into(),
            ",".into(),
            "&".into(),
            "Pritam".into(),
            " ".into(),
            "Shreya Ghoshal".into(),
        ]);
        assert_eq!(formatted, "Arijit Singh • Pritam • Shreya Ghoshal");

        let card = json!({
            "title": {
                "runs": [{
                    "text": "Uncut Bollywood",
                    "navigationEndpoint": {
                        "browseEndpoint": {
                            "browseId": "VLPL123",
                            "browseEndpointContextSupportedConfigs": {
                                "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_PLAYLIST" }
                            }
                        }
                    }
                }]
            },
            "subtitle": {
                "runs": [
                    { "text": "Arijit Singh" },
                    { "text": ", " },
                    { "text": "Pritam" },
                    { "text": ", " },
                    { "text": "Vishal-Shekhar" },
                    { "text": " & " },
                    { "text": "Shreya Ghoshal" }
                ]
            }
        });
        match parse_item(&card) {
            Some(BrowseItem::Page { page }) => {
                assert_eq!(
                    page.subtitle,
                    "Arijit Singh • Pritam • Vishal-Shekhar • Shreya Ghoshal"
                );
                assert!(!page.subtitle.contains("• , •"));
            }
            other => panic!("expected PageRef, got {other:?}"),
        }
    }

    #[test]
    fn parses_explore_category_tiles_separately_and_picks_highest_res_thumbnail() {
        let nav_btn = json!({
            "buttonText": { "runs": [{ "text": "New releases" }] },
            "solid": { "leftStripeColor": 4294923520u64 },
            "clickCommand": {
                "browseEndpoint": {
                    "browseId": "FEmusic_new_releases",
                    "params": "ggMPOg1uX19uZXc="
                }
            }
        });
        match parse_item(&nav_btn) {
            Some(BrowseItem::Page { page }) => {
                assert_eq!(page.kind, RefKind::Category);
                assert_eq!(page.title, "New releases");
                assert!(page.thumbnail.is_none());
                assert_eq!(page.color, Some(4294923520));
                assert_eq!(page.params.as_deref(), Some("ggMPOg1uX19uZXc="));
            }
            other => panic!("expected Category PageRef, got {other:?}"),
        }

        let two_row = json!({
            "title": { "runs": [{ "text": "Coolie" }] },
            "subtitle": { "runs": [{ "text": "Album" }, { "text": " • " }, { "text": "Anirudh Ravichander" }, { "text": " • " }, { "text": "2026" }] },
            "thumbnailRenderer": {
                "musicThumbnailRenderer": {
                    "thumbnail": {
                        "thumbnails": [
                            { "url": "https://lh3.googleusercontent.com/art=w544-h544", "width": 544 },
                            { "url": "//lh3.googleusercontent.com/art=w226-h226", "width": 226 }
                        ]
                    }
                }
            },
            "navigationEndpoint": {
                "browseEndpoint": {
                    "browseId": "MPREb_coolie",
                    "browseEndpointContextSupportedConfigs": {
                        "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ALBUM" }
                    }
                }
            }
        });
        match parse_item(&two_row) {
            Some(BrowseItem::Page { page }) => {
                assert_eq!(page.kind, RefKind::Album);
                assert_eq!(
                    page.thumbnail.as_deref(),
                    Some("https://lh3.googleusercontent.com/art=w544-h544")
                );
            }
            other => panic!("expected Album PageRef, got {other:?}"),
        }
    }
}
