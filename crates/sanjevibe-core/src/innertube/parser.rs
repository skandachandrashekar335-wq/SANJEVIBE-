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
    walk_keys(json, &["musicCarouselShelfRenderer"], &[], &mut |_, shelf| {
        let title = shelf
            .get("header")
            .and_then(|h| h.get("musicCarouselShelfBasicHeaderRenderer"))
            .and_then(|h| runs_text(h.get("title")))
            .unwrap_or_default();
        if title.is_empty() {
            return;
        }
        let songs = shelf
            .get("contents")
            .map(parse_songs)
            .unwrap_or_default();
        if !songs.is_empty() {
            out.push(Shelf { title, songs });
        }
    });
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
            let subtitle = parts.join(" • ");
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
        if let Some(nav) = r.get("clickCommand").or_else(|| r.get("navigationEndpoint")) {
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
                subtitle: sub.join(" • "),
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
    let (title_opt, mut byline_runs) = if let Some(flex) = r.get("flexColumns").and_then(|v| v.as_array()) {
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
        .find(|s| s != "•" && !s.is_empty())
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

/// Parses playable adaptive audio formats from a `/youtubei/v1/player` JSON response.
/// Ranks Symphonia-friendly AAC/MP4 formats (`itag` 140/141/139) ahead of Opus/WebM formats.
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
        if !mime.starts_with("audio/") {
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
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "•")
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
            let inner = t.get("musicThumbnailRenderer").unwrap_or(t);
            if let Some(url) = last_thumb(inner.get("thumbnail").and_then(|x| x.get("thumbnails")))
                .or_else(|| last_thumb(inner.get("thumbnails")))
            {
                return Some(url);
            }
        }
    }
    last_thumb(
        r.get("thumbnail")
            .and_then(|t| t.get("musicThumbnailRenderer"))
            .and_then(|m| m.get("thumbnail"))
            .and_then(|t| t.get("thumbnails")),
    )
}

fn last_thumb(val: Option<&Value>) -> Option<String> {
    val?.as_array()?
        .last()?
        .get("url")
        .and_then(|u| u.as_str())
        .map(|s| s.to_string())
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
    s.replace("%3D", "=").replace("%2B", "+").replace("%2F", "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert_eq!(cands[0].duration_secs, Some(210));
    }
}
