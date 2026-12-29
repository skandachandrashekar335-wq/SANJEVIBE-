use crate::models::{LyricLine, LyricWord};
use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

fn bracket_noise_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[][^\)\]]*(official|lyric|video|audio|visualizer|mv|hd|4k)[^\)\]]*[\)\]]",
        )
        .unwrap()
    })
}

fn any_brackets_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*[\(\[][^\)\]]*[\)\]]").unwrap())
}

fn feat_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\s+(ft\.?|feat\.?|featuring)\s.*$").unwrap())
}

fn word_stamp_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<(\d{1,2}):(\d{2}(?:\.\d+)?)>").unwrap())
}

/// Drops "(Official Video)", "[Lyrics]", etc. from YouTube titles.
pub fn clean_title(title: &str) -> String {
    bracket_noise_re().replace_all(title, "").trim().to_string()
}

/// Extracts core song name by stripping "Artist - " prefix, "| Movie | Singer" tail, brackets, and featured credits.
pub fn base_title(title: &str, artist: &str) -> String {
    let mut t = title.to_string();
    if let Some((prefix, rest)) = t.split_once(" - ") {
        if artist.is_empty() || prefix.to_lowercase().contains(&artist.to_lowercase()) {
            t = rest.to_string();
        }
    }
    if let Some((before_bar, _)) = t.split_once('|') {
        t = before_bar.to_string();
    }
    t = any_brackets_re().replace_all(&t, "").to_string();
    t = feat_re().replace_all(&t, "").to_string();
    t.trim().to_string()
}

/// Builds strict-to-loose LRCLIB search query pairs, deduplicated and non-empty.
pub fn build_lrclib_queries(title: &str, artist: &str) -> Vec<Vec<(&'static str, String)>> {
    let base = base_title(title, artist);
    let clean = clean_title(title);
    let candidates = vec![
        vec![
            ("track_name", base.clone()),
            ("artist_name", artist.to_string()),
        ],
        vec![("track_name", clean), ("artist_name", artist.to_string())],
        vec![("q", format!("{base} {artist}").trim().to_string())],
        vec![("q", base)],
    ];
    let mut out: Vec<Vec<(&'static str, String)>> = Vec::new();
    for q in candidates {
        if q.iter().any(|(_, v)| v.trim().is_empty()) {
            continue;
        }
        if !out.contains(&q) {
            out.push(q);
        }
    }
    out
}

#[derive(Debug, Deserialize)]
struct LyricsPlusResponse {
    lyrics: Option<Vec<LyricsPlusLine>>,
}

#[derive(Debug, Deserialize)]
struct LyricsPlusLine {
    time: Option<f64>,
    duration: Option<f64>,
    text: Option<String>,
    #[serde(default)]
    syllabus: Option<Vec<LyricsPlusWord>>,
    #[serde(default)]
    words: Option<Vec<LyricsPlusWord>>,
}

#[derive(Debug, Deserialize)]
struct LyricsPlusWord {
    time: Option<f64>,
    duration: Option<f64>,
    text: Option<String>,
}

/// Parses LyricsPlus `/v2/lyrics/get` JSON payload (supports line-synced and word-synced syllabus/words).
pub fn parse_lyrics_plus(data: &[u8]) -> Vec<LyricLine> {
    let Ok(parsed) = serde_json::from_slice::<LyricsPlusResponse>(data) else {
        return Vec::new();
    };
    let Some(lines) = parsed.lyrics else {
        return Vec::new();
    };
    let synced = lines.iter().all(|l| l.time.is_some());

    lines
        .into_iter()
        .enumerate()
        .map(|(id, l)| {
            let line_time_sec = if synced {
                l.time.map(|ms| ms / 1000.0)
            } else {
                None
            };
            let line_dur_sec = l.duration.map(|ms| ms / 1000.0);
            let raw_words = l.syllabus.or(l.words).unwrap_or_default();
            let words: Vec<LyricWord> = raw_words
                .into_iter()
                .filter_map(|w| {
                    let t = w.time? / 1000.0;
                    let d = w.duration.unwrap_or(250.0) / 1000.0;
                    let txt = w.text.unwrap_or_default();
                    Some(LyricWord {
                        time_sec: t,
                        duration_sec: d,
                        text: txt,
                    })
                })
                .collect();

            LyricLine {
                id,
                time_sec: line_time_sec,
                duration_sec: line_dur_sec,
                text: l.text.unwrap_or_default(),
                romanized: None,
                words,
            }
        })
        .collect()
}

/// Parses standard LRC (`[01:23.45] line`) and enhanced LRC (`[01:23.45] <01:23.45> word <01:24.10> next`).
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut entries: Vec<(f64, String, Vec<LyricWord>)> = Vec::new();

    for raw in lrc.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let stamp = &rest[1..close];
            if let Some(secs) = parse_timestamp(stamp) {
                times.push(secs);
            }
            rest = &rest[close + 1..];
        }
        if times.is_empty() {
            continue;
        }
        let body = rest.trim();
        let (clean_body, words) = parse_enhanced_words(body);
        for t in times {
            entries.push((t, clean_body.clone(), words.clone()));
        }
    }

    entries.sort_by(|a, b| a.0.total_cmp(&b.0));
    entries
        .into_iter()
        .enumerate()
        .map(|(id, (time_sec, text, words))| LyricLine {
            id,
            time_sec: Some(time_sec),
            duration_sec: None,
            text,
            romanized: None,
            words,
        })
        .collect()
}

fn parse_enhanced_words(body: &str) -> (String, Vec<LyricWord>) {
    let re = word_stamp_re();
    let matches: Vec<_> = re.find_iter(body).collect();
    if matches.is_empty() {
        return (body.to_string(), Vec::new());
    }

    let mut words = Vec::new();
    let mut full_text = String::new();
    let caps: Vec<_> = re.captures_iter(body).collect();
    for (idx, m) in matches.iter().enumerate() {
        let start = m.end();
        let end = matches
            .get(idx + 1)
            .map(|n| n.start())
            .unwrap_or(body.len());
        let fragment = body[start..end].to_string();
        if let (Some(mins), Some(secs)) = (
            caps[idx]
                .get(1)
                .and_then(|g| g.as_str().parse::<f64>().ok()),
            caps[idx]
                .get(2)
                .and_then(|g| g.as_str().parse::<f64>().ok()),
        ) {
            let t = mins * 60.0 + secs;
            full_text.push_str(&fragment);
            words.push(LyricWord {
                time_sec: t,
                duration_sec: 0.35,
                text: fragment,
            });
        }
    }
    // Backfill word durations from consecutive timestamps
    for i in 0..words.len().saturating_sub(1) {
        let delta = (words[i + 1].time_sec - words[i].time_sec).max(0.05);
        words[i].duration_sec = delta;
    }

    (full_text.trim().to_string(), words)
}

fn parse_timestamp(stamp: &str) -> Option<f64> {
    let (m_str, s_str) = stamp.split_once(':')?;
    let mins: f64 = m_str.trim().parse().ok()?;
    let secs: f64 = s_str.trim().parse().ok()?;
    Some(mins * 60.0 + secs)
}

/// Returns the index of the active lyric line at playback position `time_sec` (+0.2s lead).
pub fn active_line_index(lines: &[LyricLine], time_sec: f64) -> Option<usize> {
    lines
        .iter()
        .rposition(|l| l.time_sec.is_some_and(|t| t <= time_sec + 0.2))
}
