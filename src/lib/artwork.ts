export function upgradeArtworkUrl(
  url: string | null | undefined,
  videoId?: string | null,
  size = 1200
): string {
  const cleanSize = Math.max(64, Math.round(size));
  if (url) {
    const trimmed = url.trim();
    if (
      trimmed.includes("lh3.googleusercontent.com") ||
      trimmed.includes("yt3.ggpht.com")
    ) {
      if (/=w\d+-h\d+[^?#]*/.test(trimmed)) {
        return trimmed.replace(
          /=w\d+-h\d+[^?#]*/,
          `=w${cleanSize}-h${cleanSize}-l90-rj`
        );
      }
      if (/=s\d+[^?#]*/.test(trimmed)) {
        return trimmed.replace(/=s\d+[^?#]*/, `=s${cleanSize}`);
      }
      if (!trimmed.includes("=")) {
        return `${trimmed}=w${cleanSize}-h${cleanSize}-l90-rj`;
      }
      return trimmed;
    }

    const ytMatch = trimmed.match(/i\.ytimg\.com\/vi\/([^/?#]+)\/[^/?#]+\.jpg/);
    if (ytMatch?.[1]) {
      return `https://i.ytimg.com/vi/${ytMatch[1]}/${ytimgVariantForSize(cleanSize)}`;
    }
    return trimmed;
  }

  if (videoId) {
    return `https://i.ytimg.com/vi/${videoId}/${ytimgVariantForSize(cleanSize)}`;
  }
  return "/logo.png";
}

function ytimgVariantForSize(size: number): string {
  if (size >= 800) return "maxresdefault.jpg";
  if (size >= 480) return "sddefault.jpg";
  return "hqdefault.jpg";
}

export function getArtworkFallbackChain(
  url: string | null | undefined,
  videoId?: string | null,
  size = 1200
): string[] {
  const chain: string[] = [];
  const pushUnique = (cand: string | null | undefined) => {
    if (cand && cand.trim() && !chain.includes(cand.trim())) {
      chain.push(cand.trim());
    }
  };

  pushUnique(upgradeArtworkUrl(url, videoId, size));

  const idFromUrl = url?.match(/i\.ytimg\.com\/vi\/([^/?#]+)\//)?.[1] ?? null;
  const resolvedId = videoId || idFromUrl;
  if (resolvedId) {
    if (size >= 800) {
      pushUnique(`https://i.ytimg.com/vi/${resolvedId}/maxresdefault.jpg`);
    }
    if (size >= 360) {
      pushUnique(`https://i.ytimg.com/vi/${resolvedId}/sddefault.jpg`);
    }
    pushUnique(`https://i.ytimg.com/vi/${resolvedId}/hqdefault.jpg`);
  }

  pushUnique(url);
  pushUnique("/logo.png");
  return chain;
}
