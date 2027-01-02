// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! DPR-tiered, low-RAM artwork URL normalization and fallback chain engine.
//!
//! Tiers match physical pixel targets while keeping decoded bitmap memory tight:
//! - `Bg` (`64px`): ~16 KB decoded — blurred ambient backdrops save 10–15 MB vs 4K blur.
//! - `Sm` (`180px`): ~0.13 MB decoded — queue rows, mini-player, compact lists.
//! - `Md` (`544px`): ~1.18 MB decoded — Home/Search/Library 2–4 column grids (2×–3× sharp).
//! - `Hero` (`1000px`): ~4.0 MB decoded — single visible Now Playing / Vinyl hero cover.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtworkTier {
    Bg,
    Sm,
    Md,
    Hero,
}

impl ArtworkTier {
    pub const fn target_px(self) -> u32 {
        match self {
            Self::Bg => 64,
            Self::Sm => 180,
            Self::Md => 544,
            Self::Hero => 1000,
        }
    }

    pub const fn estimated_decoded_bytes(self) -> usize {
        let side = self.target_px() as usize;
        side * side * 4
    }

    pub fn from_px(px: u32) -> Self {
        if px <= 96 {
            Self::Bg
        } else if px <= 240 {
            Self::Sm
        } else if px <= 640 {
            Self::Md
        } else {
            Self::Hero
        }
    }
}

/// Ready-to-render tiered artwork URLs bundled for thin UI clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TieredArtwork {
    pub bg: String,
    pub sm: String,
    pub md: String,
    pub hero: String,
    pub hero_fallbacks: Vec<String>,
}

/// Detects YouTube's gray `120×90` missing-`maxresdefault` placeholder image.
pub const fn is_yt_placeholder_dimensions(width: u32, height: u32) -> bool {
    width == 120 && height == 90
}

fn ytimg_variant_for_size(size: u32) -> &'static str {
    if size >= 800 {
        "maxresdefault.jpg"
    } else if size >= 360 {
        "sddefault.jpg"
    } else {
        "hqdefault.jpg"
    }
}

fn extract_ytimg_video_id(url: &str) -> Option<&str> {
    let idx = url.find("i.ytimg.com/vi/")?;
    let rest = &url[idx + "i.ytimg.com/vi/".len()..];
    let id = rest.split(['/', '?', '#']).next()?;
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// Rewrites a YouTube / Google thumbnail URL cleanly for the requested pixel size,
/// rejecting unsafe non-http(s) schemes and preserving query strings on non-sized hosts.
pub fn upgrade_artwork_url(url: Option<&str>, video_id: Option<&str>, size: u32) -> String {
    let clean_size = size.clamp(64, 1200);
    let quality = if clean_size <= 96 {
        60
    } else if clean_size <= 240 {
        85
    } else {
        90
    };

    if let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.starts_with("http://") || raw.starts_with("https://") {
            let is_google_img = raw.contains("lh3.googleusercontent.com")
                || raw.contains("googleusercontent.com")
                || raw.contains("yt3.ggpht.com");
            if is_google_img {
                let (base_and_params, query_suffix) = match raw.find(['?', '#']) {
                    Some(i) => (&raw[..i], &raw[i..]),
                    None => (raw, ""),
                };
                if let Some(eq_idx) = base_and_params.rfind('=') {
                    let param = &base_and_params[eq_idx + 1..];
                    if param.starts_with('w') && param.contains("-h") {
                        return format!(
                            "{}=w{clean_size}-h{clean_size}-l{quality}-rj{query_suffix}",
                            &base_and_params[..eq_idx]
                        );
                    }
                    if param.starts_with('s')
                        && param[1..]
                            .chars()
                            .take_while(|c| c.is_ascii_digit())
                            .count()
                            > 0
                    {
                        return format!(
                            "{}=s{clean_size}{query_suffix}",
                            &base_and_params[..eq_idx]
                        );
                    }
                }
                if !base_and_params.contains('=') {
                    return format!(
                        "{base_and_params}=w{clean_size}-h{clean_size}-l{quality}-rj{query_suffix}"
                    );
                }
                return raw.to_string();
            }

            if let Some(id) = extract_ytimg_video_id(raw) {
                return format!(
                    "https://i.ytimg.com/vi/{id}/{}",
                    ytimg_variant_for_size(clean_size)
                );
            }
            return raw.to_string();
        }
        if raw.starts_with('/') && !raw.starts_with("//") {
            return raw.to_string();
        }
    }

    if let Some(vid) = video_id.map(str::trim).filter(|s| !s.is_empty()) {
        return format!(
            "https://i.ytimg.com/vi/{vid}/{}",
            ytimg_variant_for_size(clean_size)
        );
    }
    "/logo.png".to_string()
}

/// Ordered deduplicated fallback chain for an artwork URL + optional video ID.
pub fn artwork_fallback_chain(url: Option<&str>, video_id: Option<&str>, size: u32) -> Vec<String> {
    let mut chain: Vec<String> = Vec::with_capacity(6);
    let mut push_unique = |cand: String| {
        let trimmed = cand.trim();
        if !trimmed.is_empty() && !chain.iter().any(|existing| existing == trimmed) {
            chain.push(trimmed.to_string());
        }
    };

    push_unique(upgrade_artwork_url(url, video_id, size));

    let id_from_url = url.and_then(extract_ytimg_video_id);
    if let Some(vid) = video_id.filter(|s| !s.trim().is_empty()).or(id_from_url) {
        if size >= 800 {
            push_unique(format!("https://i.ytimg.com/vi/{vid}/maxresdefault.jpg"));
            push_unique(upgrade_artwork_url(url, Some(vid), 720));
        }
        if size >= 360 {
            push_unique(format!("https://i.ytimg.com/vi/{vid}/sddefault.jpg"));
        }
        push_unique(format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"));
    }

    if let Some(raw) = url.map(str::trim) {
        if raw.starts_with("http://") || raw.starts_with("https://") {
            push_unique(raw.to_string());
        }
    }
    push_unique("/logo.png".to_string());
    chain
}

/// Computes all 4 DPR-tiered artwork URLs (`bg`, `sm`, `md`, `hero`) + fallback chain in one shot.
pub fn build_tiered_artwork(url: Option<&str>, video_id: Option<&str>) -> TieredArtwork {
    TieredArtwork {
        bg: upgrade_artwork_url(url, video_id, ArtworkTier::Bg.target_px()),
        sm: upgrade_artwork_url(url, video_id, ArtworkTier::Sm.target_px()),
        md: upgrade_artwork_url(url, video_id, ArtworkTier::Md.target_px()),
        hero: upgrade_artwork_url(url, video_id, ArtworkTier::Hero.target_px()),
        hero_fallbacks: artwork_fallback_chain(url, video_id, ArtworkTier::Hero.target_px()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_lh3_and_yt3_across_all_four_tiers_preserving_query() {
        let src = "https://lh3.googleusercontent.com/abc123=w120-h120-l90-rj?sqp=1";
        let tiered = build_tiered_artwork(Some(src), None);
        assert_eq!(
            tiered.bg,
            "https://lh3.googleusercontent.com/abc123=w64-h64-l60-rj?sqp=1"
        );
        assert_eq!(
            tiered.sm,
            "https://lh3.googleusercontent.com/abc123=w180-h180-l85-rj?sqp=1"
        );
        assert_eq!(
            tiered.md,
            "https://lh3.googleusercontent.com/abc123=w544-h544-l90-rj?sqp=1"
        );
        assert_eq!(
            tiered.hero,
            "https://lh3.googleusercontent.com/abc123=w1000-h1000-l90-rj?sqp=1"
        );

        let yt3 = "https://yt3.ggpht.com/avatar=s88";
        assert_eq!(
            upgrade_artwork_url(Some(yt3), None, 544),
            "https://yt3.ggpht.com/avatar=s544"
        );
    }

    #[test]
    fn ytimg_builds_ordered_fallback_chain_and_rejects_placeholder_and_bad_schemes() {
        let chain = artwork_fallback_chain(
            Some("https://i.ytimg.com/vi/LT9kzvUfvsk/hqdefault.jpg"),
            Some("LT9kzvUfvsk"),
            1000,
        );
        assert_eq!(
            chain[0],
            "https://i.ytimg.com/vi/LT9kzvUfvsk/maxresdefault.jpg"
        );
        assert!(chain.iter().any(|u| u.ends_with("/sddefault.jpg")));
        assert!(chain.iter().any(|u| u.ends_with("/hqdefault.jpg")));
        assert_eq!(chain.last().map(String::as_str), Some("/logo.png"));

        const { assert!(is_yt_placeholder_dimensions(120, 90)) };
        const { assert!(!is_yt_placeholder_dimensions(1280, 720)) };

        // Rejects javascript:/data: non-http URLs safely
        assert_eq!(
            upgrade_artwork_url(Some("javascript:alert(1)"), Some("xyz"), 544),
            "https://i.ytimg.com/vi/xyz/sddefault.jpg"
        );
        assert_eq!(upgrade_artwork_url(None, None, 1000), "/logo.png");
    }

    #[test]
    fn decoded_bitmap_ram_estimates_match_low_ram_targets() {
        assert_eq!(ArtworkTier::Bg.estimated_decoded_bytes(), 16_384); // 16 KB
        assert!(ArtworkTier::Sm.estimated_decoded_bytes() < 200_000); // ~0.13 MB
        assert!(ArtworkTier::Md.estimated_decoded_bytes() < 1_300_000); // ~1.18 MB
        assert_eq!(ArtworkTier::Hero.estimated_decoded_bytes(), 4_000_000); // 4.0 MB single active hero
    }
}
