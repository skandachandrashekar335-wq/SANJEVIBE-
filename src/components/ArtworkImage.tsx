import { useEffect, useMemo, useState } from "react";
import { getArtworkFallbackChain } from "../lib/artwork";

interface ArtworkImageProps {
  src?: string | null;
  videoId?: string | null;
  size?: number;
  alt: string;
  className?: string;
  style?: React.CSSProperties;
}

/**
 * High-resolution artwork image with automatic fallback chain:
 * `lh3`/`yt3` upsized -> `maxresdefault.jpg` -> `sddefault.jpg` -> `hqdefault.jpg` -> original -> `/logo.png`.
 */
export function ArtworkImage({
  src,
  videoId,
  size = 240,
  alt,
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

  return (
    <img
      src={current}
      alt={alt}
      loading="lazy"
      decoding="async"
      className={className}
      style={{ imageRendering: "auto", ...style }}
      onError={() => {
        setIdx((prev) => (prev + 1 < chain.length ? prev + 1 : prev));
      }}
    />
  );
}
