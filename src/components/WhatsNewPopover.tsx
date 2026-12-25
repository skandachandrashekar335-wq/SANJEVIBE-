// SPDX-License-Identifier: GPL-3.0-only
import { Bell, ExternalLink, Loader2, RefreshCw, X } from "lucide-react";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { isTauriRuntime, sanjeVibeApi } from "../lib/sanjevibe-api";
import { parseGithubReleases, type ReleaseSummary } from "../lib/v11-helpers";

const RELEASES_URL =
  "https://api.github.com/repos/skandachandrashekar335-wq/SANJEVIBE-/releases?per_page=5";

interface WhatsNewPopoverProps {
  currentVersion: string;
}

export const WhatsNewPopover = memo(function WhatsNewPopover({
  currentVersion,
}: WhatsNewPopoverProps) {
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [releases, setReleases] = useState<ReleaseSummary[]>([]);
  const [fetchedOnce, setFetchedOnce] = useState(false);
  const containerRef = useRef<HTMLDivElement | null>(null);

  const loadReleases = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await fetch(RELEASES_URL, {
        headers: { Accept: "application/vnd.github+json" },
      });
      if (!res.ok) {
        throw new Error(`GitHub returned HTTP ${res.status}`);
      }
      const data: unknown = await res.json();
      setReleases(
        isTauriRuntime()
          ? await sanjeVibeApi.parseGithubReleases(data)
          : parseGithubReleases(data)
      );
      setFetchedOnce(true);
    } catch (e) {
      setError(
        e instanceof Error
          ? e.message
          : "Unable to reach GitHub Releases (offline?)."
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (open && !fetchedOnce && !loading) {
      void loadReleases();
    }
  }, [open, fetchedOnce, loading, loadReleases]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: MouseEvent) => {
      if (
        containerRef.current &&
        !containerRef.current.contains(e.target as Node)
      ) {
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    return () => window.removeEventListener("mousedown", onPointerDown);
  }, [open]);

  const latestTag = releases[0]?.tag?.replace(/^v/, "") ?? "";
  const hasNewer = Boolean(latestTag && latestTag !== currentVersion);

  return (
    <div ref={containerRef} className="relative">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-label="What's New"
        title="What's New (GitHub Releases)"
        className={`relative flex h-8 w-8 items-center justify-center rounded-[5px] border transition-colors ${
          open
            ? "border-[#269FD6]/50 bg-[#202633] text-[#269FD6]"
            : "border-[#272D38] bg-[#12151C] text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
        }`}
      >
        <Bell className="h-4 w-4" />
        {hasNewer && (
          <span className="absolute top-1.5 right-1.5 h-1.5 w-1.5 rounded-full bg-[#269FD6]" />
        )}
      </button>

      {open && (
        <div
          role="dialog"
          aria-label="What's New"
          className="absolute right-0 top-10 z-50 w-80 rounded-[10px] border border-[#272D38] bg-[#12151C] shadow-2xl sm:w-96"
        >
          <div className="flex items-center justify-between border-b border-[#272D38] px-4 py-3">
            <div>
              <h3 className="font-display text-sm font-semibold text-[#F1F2F5]">
                What&apos;s New
              </h3>
              <p className="text-[11px] text-[#626B79]">
                Running v{currentVersion} · Public GitHub Releases
              </p>
            </div>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => void loadReleases()}
                disabled={loading}
                aria-label="Refresh releases"
                className="rounded p-1 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5] disabled:opacity-40"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`}
                />
              </button>
              <button
                type="button"
                onClick={() => setOpen(false)}
                aria-label="Close What's New"
                className="rounded p-1 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>

          <div className="max-h-80 overflow-y-auto p-3">
            {loading && releases.length === 0 ? (
              <div className="flex items-center gap-2 py-6 text-xs text-[#9299A6]">
                <Loader2 className="h-4 w-4 animate-spin text-[#269FD6]" />
                Checking GitHub Releases…
              </div>
            ) : error ? (
              <div className="space-y-2 rounded-[6px] border border-[#272D38] bg-[#0C0E13] p-3 text-xs text-[#9299A6]">
                <p className="text-[#FCA5A5]">{error}</p>
                <p>
                  Offline mode active — release notes load on demand when
                  online.
                </p>
              </div>
            ) : releases.length === 0 ? (
              <p className="py-4 text-center text-xs text-[#626B79]">
                No public releases found yet.
              </p>
            ) : (
              <div className="space-y-2.5">
                {releases.map((rel) => (
                  <div
                    key={rel.tag}
                    className="rounded-[8px] border border-[#272D38] bg-[#0C0E13] p-3"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <span className="rounded bg-[#269FD6]/15 px-1.5 py-0.5 font-mono text-[11px] font-medium text-[#269FD6]">
                          {rel.tag}
                        </span>
                        <span className="truncate text-xs font-semibold text-[#F1F2F5]">
                          {rel.name}
                        </span>
                      </div>
                      <span className="shrink-0 text-[10.5px] tabular-nums text-[#626B79]">
                        {rel.publishedAt}
                      </span>
                    </div>

                    {rel.highlights.length > 0 && (
                      <ul className="mt-2 space-y-1 text-[11.5px] text-[#9299A6]">
                        {rel.highlights.map((h, i) => (
                          <li key={i} className="truncate">
                            • {h}
                          </li>
                        ))}
                      </ul>
                    )}

                    <div className="mt-2.5 flex items-center justify-between border-t border-[#272D38]/70 pt-2 text-[11px]">
                      <span className="text-[#626B79]">
                        {rel.assetCount}{" "}
                        {rel.assetCount === 1 ? "asset" : "assets"}
                      </span>
                      <a
                        href={rel.url}
                        target="_blank"
                        rel="noreferrer"
                        className="inline-flex items-center gap-1 font-medium text-[#269FD6] hover:underline"
                      >
                        View Release
                        <ExternalLink className="h-3 w-3" />
                      </a>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
});
