import { useEffect, useMemo, useState } from "react";
import { getArtworkFallbackChain } from "../lib/artwork";

interface ArtworkImageProps {
  src?: string | null;
  videoId?: string | null;
  size?: number;
  alt: string;
  eager?: boolean;
  className?: string;
  style?: React.CSSProperties;
}

/**
 * DPR-tiered artwork image backed by automatic fallback & YouTube `120x90` placeholder rejection:
 * `lh3`/`yt3` -> `maxresdefault.jpg` (hero) -> `720`/`sddefault.jpg` -> `hqdefault.jpg` -> `/logo.png`.
 */
export function ArtworkImage({
  src,
  videoId,
  size = 240,
  alt,
  eager = false,
  className = "",
  style,
}: ArtworkImageProps) {
  const chain = useMemo(
    () => getArtworkFallbackChain(src, videoId, size),
    [src, videoId, size]
  );
  const [idx, setIdx] = useState(0);

  useEffect(() => {
    setIdx(0);
  }, [src, videoId, size]);

  const current = chain[Math.min(idx, chain.length - 1)] ?? "/logo.png";

  const advance = () => {
    setIdx((prev) => (prev + 1 < chain.length ? prev + 1 : prev));
  };

  return (
    <img
      src={current}
      alt={alt}
      loading={eager ? "eager" : "lazy"}
      fetchPriority={eager ? "high" : undefined}
      decoding="async"
      className={className}
      style={{ imageRendering: "auto", contain: "layout paint", ...style }}
      onLoad={(e) => {
        const img = e.currentTarget;
        // Reject YouTube's gray 120x90 missing-maxresdefault placeholder automatically.
        if (
          size >= 480 &&
          img.naturalWidth === 120 &&
          img.naturalHeight === 90 &&
          idx + 1 < chain.length
        ) {
          advance();
        }
      }}
      onError={advance}
    />
  );
}
