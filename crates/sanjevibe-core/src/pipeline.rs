// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Clean 7-stage audio & metadata pipeline contract mirroring Lumo's linear clarity:
//!
//! 1. **YouTube Music API** (`innertube`): Search, browse, artist/album/playlist, `RDAMVM<id>` radio.
//! 2. **Song Metadata** (`pipeline::enrich_metadata`): Normalize title/artist/artwork + detect language & era.
//! 3. **Audio Stream Resolution** (`innertube::client`): Client fallback chain with 403 awareness.
//! 4. **Downloading / Buffering** (`cache::downloader`): Progressive chunked fetch with cancellation.
//! 5. **Local Audio Cache** (`cache::lru`): Bounded disk cache in `app_data_dir` (offline-first).
//! 6. **Native Audio Engine** (`audio::engine`): Lazy Android init, lock-free two-deck DSP pipeline.
//! 7. **Player UI**: React Desktop & Mobile (`< 768px`) views subscribing to clean IPC state.

use crate::models::Song;
use crate::taste::{detect_track_language, is_retro_or_classic_text, TrackLanguage};
use serde::{Deserialize, Serialize};

/// Stage 2 normalized metadata snapshot for a track, decoupled from UI & auth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongMetadata {
    pub song: Song,
    pub language: TrackLanguage,
    pub is_retro: bool,
    pub artwork_hd: Option<String>,
}

/// Executes Stage 2 normalization: upgrades artwork URL, classifies language via Unicode script
/// and curated artist/title tokens, and marks retro/classic eras.
pub fn enrich_metadata(song: &Song) -> SongMetadata {
    let language = detect_track_language(&song.title, &song.artist);
    let hay = format!("{} {}", song.title, song.artist);
    let is_retro = is_retro_or_classic_text(&hay);
    let artwork_hd = {
        let u = song.artwork_url(1200);
        if u.is_empty() {
            None
        } else {
            Some(u)
        }
    };

    SongMetadata {
        song: song.clone(),
        language,
        is_retro,
        artwork_hd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_stage2_enriches_tamil_modern_and_hindi_retro_cleanly() {
        let tamil = Song {
            id: "ta1".into(),
            title: "Oorum Blood".into(),
            artist: "Sai Abhyankkar".into(),
            thumbnail: Some("https://i.ytimg.com/vi/ta1/hqdefault.jpg".into()),
            duration: 210,
        };
        let m1 = enrich_metadata(&tamil);
        assert_eq!(m1.language, TrackLanguage::Tamil);
        assert!(!m1.is_retro);
        assert!(m1
            .artwork_hd
            .as_deref()
            .is_some_and(|u| u.contains("maxresdefault")));

        let hindi_retro = Song {
            id: "hi1".into(),
            title: "Tujhe Dekha To (90s Classic)".into(),
            artist: "Kumar Sanu, Lata Mangeshkar".into(),
            thumbnail: None,
            duration: 300,
        };
        let m2 = enrich_metadata(&hindi_retro);
        assert_eq!(m2.language, TrackLanguage::Hindi);
        assert!(m2.is_retro);
    }
}
