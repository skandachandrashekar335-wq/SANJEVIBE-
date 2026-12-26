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

function isAllowedSvthumbHost(url: string): boolean {
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "https:") return false;
    const host = parsed.hostname.toLowerCase();
    return (
      host === "googleusercontent.com" ||
      host.endsWith(".googleusercontent.com") ||
      host === "ggpht.com" ||
      host.endsWith(".ggpht.com") ||
      host === "ytimg.com" ||
      host.endsWith(".ytimg.com")
    );
  } catch {
    return false;
  }
}

function tierForSize(size: number): "bg" | "sm" | "md" | "hero" {
  if (size <= 96) return "bg";
  if (size <= 240) return "sm";
  if (size <= 640) return "md";
  return "hero";
}

/**
 * Builds a platform-safe `svthumb` URL routed through Rust's 25 MB LRU disk cache:
 * - macOS / Linux / iOS: `svthumb://localhost/img?...`
 * - Windows WebView2 / Android WebView: `http://svthumb.localhost/img?...`
 */
export function buildSvthumbUrl(
  url: string | null | undefined,
  videoId?: string | null,
  size = 544
): string | null {
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) {
    return null;
  }
  const cleanUrl = url?.trim() || "";
  const safeUrl = cleanUrl && isAllowedSvthumbHost(cleanUrl) ? cleanUrl : "";
  const cleanVid =
    videoId && /^[A-Za-z0-9_-]+$/.test(videoId.trim()) ? videoId.trim() : "";
  if (!safeUrl && !cleanVid) return null;

  const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
  const useHttpHost = /Windows|Android/i.test(ua);
  const origin = useHttpHost
    ? "http://svthumb.localhost"
    : "svthumb://localhost";
  const params = new URLSearchParams({ t: tierForSize(size) });
  if (safeUrl) params.set("u", safeUrl);
  if (cleanVid) params.set("v", cleanVid);
  return `${origin}/img?${params.toString()}`;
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

  pushUnique(buildSvthumbUrl(url, videoId, size));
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
