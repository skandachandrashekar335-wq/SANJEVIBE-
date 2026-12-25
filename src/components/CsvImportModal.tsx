// SPDX-License-Identifier: GPL-3.0-only
import { CheckCircle2, FileSpreadsheet, Loader2, Upload, X } from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type Song,
} from "../lib/sanjevibe-api";
import { parseSpotifyCsv } from "../lib/v11-helpers";

interface CsvImportModalProps {
  open: boolean;
  onClose: () => void;
  onImported: (playlistId: number, summary: string) => void;
}

export const CsvImportModal = memo(function CsvImportModal({
  open,
  onClose,
  onImported,
}: CsvImportModalProps) {
  const fileRef = useRef<HTMLInputElement | null>(null);
  const [csvText, setCsvText] = useState("");
  const [playlistName, setPlaylistName] = useState("Imported Playlist");
  const [importing, setImporting] = useState(false);
  const [progress, setProgress] = useState({ done: 0, total: 0 });
  const [result, setResult] = useState<{
    matched: number;
    unmatched: string[];
    playlistId?: number;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const [parsedEntries, setParsedEntries] = useState<
    Array<{ title: string; artist: string; album?: string }>
  >([]);

  useEffect(() => {
    if (!csvText.trim()) {
      setParsedEntries([]);
      return;
    }
    if (isTauriRuntime()) {
      let active = true;
      sanjeVibeApi
        .parseSpotifyCsv(csvText)
        .then((rows) => {
          if (active) setParsedEntries(rows);
        })
        .catch(() => {
          if (active) setParsedEntries(parseSpotifyCsv(csvText));
        });
      return () => {
        active = false;
      };
    }
    setParsedEntries(parseSpotifyCsv(csvText));
  }, [csvText]);

  if (!open) return null;

  const handleFile = async (file: File) => {
    const text = await file.text();
    setCsvText(text);
    const stem = file.name.replace(/\.csv$/i, "").trim();
    if (stem) setPlaylistName(stem);
    setResult(null);
    setError(null);
  };

  const handleRunImport = async () => {
    if (parsedEntries.length === 0) {
      setError(
        "No tracks found. Export a CSV with Track Name & Artist Name(s) columns (e.g. Exportify)."
      );
      return;
    }
    if (!isTauriRuntime()) {
      setError("CSV import requires the desktop Tauri runtime.");
      return;
    }

    setImporting(true);
    setError(null);
    setResult(null);
    setProgress({ done: 0, total: parsedEntries.length });

    const matchedSongs: Song[] = [];
    const seenIds = new Set<string>();
    const unmatched: string[] = [];

    try {
      for (let i = 0; i < parsedEntries.length; i++) {
        const entry = parsedEntries[i];
        const query = `${entry.title} ${entry.artist}`;
        try {
          const res = await sanjeVibeApi.search(query, "songs");
          const topItem =
            res.top?.type === "song"
              ? res.top
              : res.items.find((it) => it.type === "song");
          const top = topItem?.type === "song" ? topItem.song : undefined;
          if (top && !seenIds.has(top.id)) {
            seenIds.add(top.id);
            matchedSongs.push(top);
          } else if (!top) {
            unmatched.push(`${entry.title} — ${entry.artist}`);
          }
        } catch {
          unmatched.push(`${entry.title} — ${entry.artist}`);
        }
        setProgress({ done: i + 1, total: parsedEntries.length });
      }

      const name = playlistName.trim() || "Imported Playlist";
      const created = await sanjeVibeApi.createPlaylist(name, matchedSongs);
      setResult({
        matched: matchedSongs.length,
        unmatched,
        playlistId: created.id,
      });
      onImported(
        created.id,
        `Imported ${matchedSongs.length}/${parsedEntries.length} tracks into "${created.name}".`
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setImporting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div
        role="dialog"
        aria-label="Import Spotify or CSV Playlist"
        className="w-full max-w-lg rounded-[12px] border border-[#272D38] bg-[#12151C] p-5 shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-[#272D38] pb-3">
          <div className="flex items-center gap-2.5">
            <FileSpreadsheet className="h-4 w-4 text-[#269FD6]" />
            <h2 className="font-display text-base font-semibold text-[#F1F2F5]">
              Import Spotify / CSV Playlist
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={importing}
            aria-label="Close CSV importer"
            className="rounded p-1 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5] disabled:opacity-40"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="mt-4 space-y-4">
          <p className="text-xs leading-relaxed text-[#9299A6]">
            Upload an Exportify, Spotify, or generic CSV playlist (columns:{" "}
            <code className="text-[#F1F2F5]">Track Name</code>,{" "}
            <code className="text-[#F1F2F5]">Artist Name(s)</code>). SanjeVibe
            resolves each track locally via InnerTube search.
          </p>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={importing}
              onClick={() => fileRef.current?.click()}
              className="inline-flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50 disabled:opacity-50"
            >
              <Upload className="h-3.5 w-3.5 text-[#269FD6]" />
              Choose .csv file
            </button>
            <input
              ref={fileRef}
              type="file"
              accept=".csv,text/csv"
              className="hidden"
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (file) void handleFile(file);
                e.target.value = "";
              }}
            />
            <span className="text-xs tabular-nums text-[#626B79]">
              {parsedEntries.length} unique{" "}
              {parsedEntries.length === 1 ? "track" : "tracks"} detected
            </span>
          </div>

          <div>
            <label className="mb-1 block text-[11px] font-medium text-[#9299A6]">
              Target Playlist Name
            </label>
            <input
              type="text"
              value={playlistName}
              disabled={importing}
              onChange={(e) => setPlaylistName(e.target.value)}
              className="w-full rounded-[5px] border border-[#272D38] bg-[#0C0E13] px-3 py-1.5 text-xs text-[#F1F2F5] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
            />
          </div>

          <div>
            <label className="mb-1 block text-[11px] font-medium text-[#9299A6]">
              Or paste CSV text
            </label>
            <textarea
              rows={4}
              value={csvText}
              disabled={importing}
              onChange={(e) => {
                setCsvText(e.target.value);
                setResult(null);
              }}
              placeholder={'"Track Name","Artist Name(s)","Album Name"\n"Katchi Sera","Sai Abhyankkar","Katchi Sera"'}
              className="w-full rounded-[5px] border border-[#272D38] bg-[#0C0E13] p-2.5 font-mono text-[11px] text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
            />
          </div>

          {importing && (
            <div className="space-y-1.5 rounded-[6px] border border-[#272D38] bg-[#0C0E13] p-3">
              <div className="flex items-center justify-between text-xs text-[#F1F2F5]">
                <span className="inline-flex items-center gap-1.5">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-[#269FD6]" />
                  Matching tracks…
                </span>
                <span className="tabular-nums text-[#9299A6]">
                  {progress.done} / {progress.total}
                </span>
              </div>
              <div className="h-1.5 overflow-hidden rounded-full bg-[#191E28]">
                <div
                  className="h-full bg-[#269FD6] transition-all"
                  style={{
                    width: `${
                      progress.total > 0
                        ? Math.round((progress.done / progress.total) * 100)
                        : 0
                    }%`,
                  }}
                />
              </div>
            </div>
          )}

          {error && (
            <div className="rounded-[6px] border border-[#EF4444]/40 bg-[#1A1014] px-3 py-2 text-xs text-[#FCA5A5]">
              {error}
            </div>
          )}

          {result && (
            <div className="space-y-1.5 rounded-[6px] border border-[#22C55E]/40 bg-[#0C1912] p-3 text-xs">
              <div className="flex items-center gap-2 font-medium text-[#22C55E]">
                <CheckCircle2 className="h-4 w-4" />
                Matched {result.matched} tracks
                {result.unmatched.length > 0
                  ? ` (${result.unmatched.length} unmatched)`
                  : ""}
              </div>
              {result.unmatched.length > 0 && (
                <p className="max-h-20 overflow-y-auto text-[11px] text-[#9299A6]">
                  Skipped: {result.unmatched.slice(0, 8).join("; ")}
                  {result.unmatched.length > 8 ? "…" : ""}
                </p>
              )}
            </div>
          )}

          <div className="flex justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={onClose}
              disabled={importing}
              className="rounded-[5px] border border-[#272D38] bg-[#191E28] px-3.5 py-1.5 text-xs text-[#9299A6] hover:text-[#F1F2F5] disabled:opacity-40"
            >
              Close
            </button>
            <button
              type="button"
              disabled={importing || parsedEntries.length === 0}
              onClick={() => void handleRunImport()}
              className="rounded-[5px] bg-[#269FD6] px-4 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90 disabled:opacity-40"
            >
              {importing ? "Importing…" : `Import ${parsedEntries.length} Tracks`}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
});
