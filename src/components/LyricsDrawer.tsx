import { Check, Download, Languages, Loader2, Search, X } from "lucide-react";
import { memo, useEffect, useState } from "react";
import { useDownloadEntry } from "../lib/downloads-store";
import { usePlaybackTelemetry } from "../lib/playback-store";
import {
  sanjeVibeApi,
  type LyricLine,
  type Song,
} from "../lib/sanjevibe-api";
import { ArtworkImage } from "./ArtworkImage";

interface LyricsDrawerProps {
  song: Song | null;
  onSeek: (sec: number) => void;
  onToggleDownload: (song: Song) => void;
  onClose: () => void;
}

export const LyricsDrawer = memo(function LyricsDrawer({
  song,
  onSeek,
  onToggleDownload,
  onClose,
}: LyricsDrawerProps) {
  const { positionSec } = usePlaybackTelemetry();
  const dl = useDownloadEntry(song?.id);
  const [lines, setLines] = useState<LyricLine[]>([]);
  const [loading, setLoading] = useState(false);
  const [romanized, setRomanized] = useState(true);
  const [manualMode, setManualMode] = useState(false);
  const [manualTitle, setManualTitle] = useState("");
  const [manualArtist, setManualArtist] = useState("");

  useEffect(() => {
    if (!song) {
      setLines([]);
      return;
    }
    let cancelled = false;
    setManualTitle(song.title);
    setManualArtist(song.artist);
    setManualMode(false);
    setLoading(true);
    sanjeVibeApi
      .fetchLyrics(song)
      .then((res) => {
        if (!cancelled) setLines(res);
      })
      .catch(() => {
        if (!cancelled) setLines([]);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [song?.id]);

  const hasRomanized = lines.some((l) => l.romanized !== null);

  let activeIdx = -1;
  for (let i = 0; i < lines.length; i++) {
    const t = lines[i].timeSec;
    if (t !== null && t <= positionSec + 0.2) {
      activeIdx = i;
    }
  }

  return (
    <aside className="flex h-full w-80 shrink-0 flex-col border-l border-[#272D38] bg-[#0C0E13] lg:w-96">
      {/* Header */}
      <div className="flex h-16 shrink-0 items-center justify-between border-b border-[#272D38] px-4">
        <div className="flex items-center gap-2">
          <h2 className="font-display text-sm font-semibold text-[#F1F2F5]">
            Lyrics
          </h2>
          {lines.length > 0 && (
            <span className="rounded bg-[#191E28] px-1.5 py-0.5 text-[10px] font-medium text-[#269FD6]">
              {lines.some((l) => l.timeSec !== null) ? "Synced" : "Plain"}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1">
          {hasRomanized && (
            <button
              type="button"
              onClick={() => setRomanized((v) => !v)}
              title="Toggle transliteration"
              className={`rounded-[5px] p-1.5 transition-colors ${
                romanized
                  ? "bg-[#202633] text-[#269FD6]"
                  : "text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
              }`}
            >
              <Languages className="h-4 w-4" />
            </button>
          )}
          <button
            type="button"
            onClick={() => setManualMode((v) => !v)}
            title="Search lyrics manually"
            className={`rounded-[5px] p-1.5 transition-colors ${
              manualMode
                ? "bg-[#202633] text-[#269FD6]"
                : "text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
            }`}
          >
            <Search className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close lyrics"
            className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Compact editorial track header */}
      {song && (
        <div className="flex items-center gap-3 border-b border-[#272D38] bg-[#12151C] px-4 py-3">
          <ArtworkImage
            src={song.thumbnail}
            videoId={song.id}
            size={160}
            alt={song.title}
            className="h-11 w-11 shrink-0 rounded-[4px] border border-[#272D38] object-cover"
          />
          <div className="min-w-0 flex-1">
            <div className="font-editorial truncate text-lg leading-tight text-[#F1F2F5]">
              {song.title}
            </div>
            <div className="truncate text-xs text-[#9299A6]">{song.artist}</div>
          </div>
          <button
            type="button"
            onClick={() => onToggleDownload(song)}
            title={
              dl?.status === "completed"
                ? "Offline Ready (click to remove)"
                : dl?.status === "downloading" || dl?.status === "queued"
                ? "Downloading..."
                : "Download offline"
            }
            aria-label={
              dl?.status === "completed"
                ? "Remove offline download"
                : "Download offline"
            }
            className={`shrink-0 rounded-[5px] p-1.5 transition-colors hover:bg-[#191E28] ${
              dl?.status === "completed"
                ? "text-[#22C55E]"
                : dl?.status === "downloading" || dl?.status === "queued"
                ? "text-[#269FD6]"
                : "text-[#9299A6] hover:text-[#F1F2F5]"
            }`}
          >
            {dl?.status === "completed" ? (
              <Check className="h-4 w-4" />
            ) : dl?.status === "downloading" || dl?.status === "queued" ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <Download className="h-4 w-4" />
            )}
          </button>
        </div>
      )}

      {/* Manual search panel */}
      {manualMode && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            setLoading(true);
            sanjeVibeApi
              .searchLyricsManual(
                manualTitle,
                manualArtist,
                song?.duration ?? 0
              )
              .then(setLines)
              .catch(() => setLines([]))
              .finally(() => {
                setLoading(false);
                setManualMode(false);
              });
          }}
          className="space-y-2 border-b border-[#272D38] bg-[#12151C] p-3.5"
        >
          <input
            type="text"
            value={manualTitle}
            onChange={(e) => setManualTitle(e.target.value)}
            placeholder="Track title"
            className="w-full rounded-[5px] border border-[#272D38] bg-[#07080B] px-2.5 py-1.5 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
          />
          <input
            type="text"
            value={manualArtist}
            onChange={(e) => setManualArtist(e.target.value)}
            placeholder="Artist"
            className="w-full rounded-[5px] border border-[#272D38] bg-[#07080B] px-2.5 py-1.5 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
          />
          <div className="flex gap-2">
            <button
              type="button"
              onClick={() => setManualMode(false)}
              className="flex-1 rounded-[5px] border border-[#272D38] py-1.5 text-xs font-medium text-[#9299A6] hover:text-[#F1F2F5]"
            >
              Cancel
            </button>
            <button
              type="submit"
              className="flex-1 rounded-[5px] bg-[#269FD6] py-1.5 text-xs font-semibold text-[#07080B] hover:bg-[#3AB2E8]"
            >
              Find Lyrics
            </button>
          </div>
        </form>
      )}

      {/* Lyrics body */}
      <div className="flex-1 space-y-3.5 overflow-y-auto px-5 py-5">
        {!song ? (
          <p className="text-sm text-[#626B79]">
            Play a track to load word-synced lyrics via LyricsPlus and LRCLIB.
          </p>
        ) : loading ? (
          <div className="space-y-3">
            <p className="text-xs text-[#9299A6]">Loading lyrics...</p>
            {[0, 1, 2, 3, 4].map((i) => (
              <div
                key={i}
                className="h-4 animate-pulse rounded bg-[#191E28]"
                style={{ width: `${65 + (i % 3) * 12}%` }}
              />
            ))}
          </div>
        ) : lines.length === 0 ? (
          <div className="rounded-[8px] border border-[#272D38] bg-[#12151C] p-4">
            <h3 className="text-sm font-medium text-[#F1F2F5]">
              Lyrics unavailable
            </h3>
            <p className="mt-1 text-xs text-[#9299A6]">
              No synced or plain lyrics matched this track automatically.
            </p>
            <button
              type="button"
              onClick={() => setManualMode(true)}
              className="mt-3 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-xs font-medium text-[#F1F2F5] hover:bg-[#202633]"
            >
              Search Lyrics Manually
            </button>
          </div>
        ) : (
          lines.map((line, idx) => {
            const isActive = idx === activeIdx;
            const displayText =
              romanized && line.romanized ? line.romanized : line.text;
            return (
              <button
                key={line.id}
                type="button"
                onClick={() => {
                  if (line.timeSec !== null) onSeek(line.timeSec);
                }}
                className={`block w-full text-left transition-colors ${
                  isActive
                    ? "border-l-2 border-[#269FD6] pl-3 text-[16px] font-semibold text-[#F1F2F5]"
                    : line.timeSec === null
                    ? "text-[14px] text-[#F1F2F5]/90"
                    : "pl-3 text-[14.5px] font-medium text-[#626B79] hover:text-[#9299A6]"
                }`}
              >
                {line.words.length > 0 && !(romanized && line.romanized) ? (
                  <span>
                    {line.words.map((w, wi) => {
                      const wordLit =
                        positionSec >= w.timeSec &&
                        positionSec <= w.timeSec + w.durationSec + 0.15;
                      return (
                        <span
                          key={wi}
                          className={
                            wordLit
                              ? "text-[#269FD6]"
                              : isActive
                              ? "text-[#F1F2F5]"
                              : ""
                          }
                        >
                          {w.text}
                        </span>
                      );
                    })}
                  </span>
                ) : (
                  displayText || "..."
                )}
              </button>
            );
          })
        )}
      </div>
    </aside>
  );
});
