pub mod parser;
pub mod transliterate;

pub use parser::{
    active_line_index, base_title, build_lrclib_queries, clean_title, parse_lrc, parse_lyrics_plus,
};
pub use transliterate::{needs_romanization, romanize};

use crate::error::Result;
use crate::models::{LyricLine, Song};
use serde::Deserialize;
use std::time::Duration;

const LYRICSPLUS_SERVERS: &[&str] = &[
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.my.id",
];
const USER_AGENT_STR: &str =
    "SanjeVibe/1.8 (https://github.com/skandachandrashekar335-wq/SANJEVIBE-)";
const MAX_LYRICS_RESPONSE_BYTES: usize = 1024 * 1024; // 1 MiB cap

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibResult {
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

async fn read_capped_bytes(mut resp: reqwest::Response, max_bytes: usize) -> Option<Vec<u8>> {
    if let Some(cl) = resp.content_length() {
        if cl as usize > max_bytes {
            return None;
        }
    }
    let mut out = Vec::with_capacity(16 * 1024);
    while let Ok(Some(chunk)) = resp.chunk().await {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        out.extend_from_slice(&chunk);
    }
    Some(out)
}

/// Async lyrics client: LyricsPlus primary (word-synced) -> LRCLIB fallback -> romanization.
pub struct LyricsClient {
    http: reqwest::Client,
}

impl LyricsClient {
    pub fn new() -> Result<Self> {
        let redirect = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        });
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(12))
            .redirect(redirect)
            .user_agent(USER_AGENT_STR)
            .build()?;
        Ok(Self { http })
    }

    pub async fn fetch_for_song(&self, song: &Song) -> Result<Vec<LyricLine>> {
        self.search_manual(&song.title, &song.artist, song.duration)
            .await
    }

    /// Manual "Search Lyrics" entry point when YouTube's title differs from the official track name.
    pub async fn search_manual(
        &self,
        title: &str,
        artist: &str,
        duration_secs: u32,
    ) -> Result<Vec<LyricLine>> {
        let clean = base_title(title, artist);
        let mut lines = self.fetch_lyricsplus(&clean, artist, duration_secs).await;

        if lines.is_empty() {
            lines = self.fetch_lrclib(title, artist, duration_secs).await;
        }

        if needs_romanization(&lines) {
            for line in &mut lines {
                line.romanized = Some(romanize(&line.text));
            }
        }
        Ok(lines)
    }

    async fn fetch_lyricsplus(
        &self,
        title: &str,
        artist: &str,
        duration_secs: u32,
    ) -> Vec<LyricLine> {
        for server in LYRICSPLUS_SERVERS {
            let Ok(mut url) = url::Url::parse(&format!("{server}/v2/lyrics/get")) else {
                continue;
            };
            {
                let mut qp = url.query_pairs_mut();
                qp.append_pair("title", title);
                qp.append_pair("artist", artist);
                if duration_secs > 0 {
                    qp.append_pair("duration", &duration_secs.to_string());
                }
            }
            let Ok(resp) = self
                .http
                .get(url)
                .timeout(Duration::from_secs(8))
                .send()
                .await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Some(bytes) = read_capped_bytes(resp, MAX_LYRICS_RESPONSE_BYTES).await else {
                continue;
            };
            let parsed = parse_lyrics_plus(&bytes);
            if !parsed.is_empty() {
                return parsed;
            }
            // Server answered cleanly with empty -> don't hit mirror with identical catalog
            return Vec::new();
        }
        Vec::new()
    }

    async fn fetch_lrclib(&self, title: &str, artist: &str, duration_secs: u32) -> Vec<LyricLine> {
        for query in build_lrclib_queries(title, artist) {
            let Ok(mut url) = url::Url::parse("https://lrclib.net/api/search") else {
                continue;
            };
            {
                let mut qp = url.query_pairs_mut();
                for (k, v) in &query {
                    qp.append_pair(k, v);
                }
            }
            let Ok(resp) = self.http.get(url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Some(bytes) = read_capped_bytes(resp, MAX_LYRICS_RESPONSE_BYTES).await else {
                continue;
            };
            let Ok(mut results) = serde_json::from_slice::<Vec<LrclibResult>>(&bytes) else {
                continue;
            };

            let is_free_text = query.iter().any(|(k, _)| *k == "q");
            if is_free_text && duration_secs > 0 {
                let target = duration_secs as f64;
                results.retain(|r| (r.duration.unwrap_or(0.0) - target).abs() <= 15.0);
            }

            let target = duration_secs as f64;
            let best_synced = results
                .iter()
                .filter(|r| r.synced_lyrics.as_ref().is_some_and(|s| !s.is_empty()))
                .min_by(|a, b| {
                    let da = (a.duration.unwrap_or(0.0) - target).abs();
                    let db = (b.duration.unwrap_or(0.0) - target).abs();
                    da.total_cmp(&db)
                });
            if let Some(synced) = best_synced.and_then(|r| r.synced_lyrics.as_deref()) {
                return parse_lrc(synced);
            }
            if let Some(plain) = results
                .iter()
                .find_map(|r| r.plain_lyrics.as_deref().filter(|p| !p.is_empty()))
            {
                return plain
                    .lines()
                    .enumerate()
                    .map(|(id, text)| LyricLine {
                        id,
                        time_sec: None,
                        duration_sec: None,
                        text: text.to_string(),
                        romanized: None,
                        words: Vec::new(),
                    })
                    .collect();
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_word_synced_lyrics_plus_json() {
        let json = br#"{
            "lyrics": [
                {
                    "time": 1200,
                    "duration": 2000,
                    "text": "Hello world",
                    "syllabus": [
                        { "time": 1200, "duration": 600, "text": "Hello " },
                        { "time": 1800, "duration": 900, "text": "world" }
                    ]
                }
            ]
        }"#;
        let lines = parse_lyrics_plus(json);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].time_sec, Some(1.2));
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].words[1].text, "world");
        assert!((lines[0].words[1].time_sec - 1.8).abs() < 1e-6);
    }

    #[test]
    fn parses_lrc_and_active_index() {
        let lrc = "[00:10.50] First line\n[00:20.00][01:05.00] Chorus";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].text, "Chorus");
        assert_eq!(active_line_index(&lines, 20.1), Some(1));
        assert_eq!(active_line_index(&lines, 65.0), Some(2));
    }
}
