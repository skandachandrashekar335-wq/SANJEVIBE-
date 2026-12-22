// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ChevronRight,
  History,
  ListEnd,
  ListPlus,
  MoreHorizontal,
  Search,
  X,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { ArtworkImage } from "../ArtworkImage";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type BrowseItem,
  type PageRef,
  type SearchFilter,
  type Song,
} from "../../lib/sanjevibe-api";
import { formatTime } from "./types";

const RECENT_KEY = "sanjevibe.mobile.recentSearches.v1";

function loadRecent(): string[] {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed.slice(0, 8) : [];
  } catch {
    return [];
  }
}

function saveRecent(list: string[]) {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, 8)));
  } catch {
    // ignore storage errors
  }
}

const CATEGORIES: Array<{ label: string; sub: string; tint: string; query: string }> = [
  { label: "Hindi", sub: "Bollywood & Indie", tint: "#172538", query: "hindi hits" },
  { label: "Tamil", sub: "Kollywood & Beats", tint: "#15242B", query: "tamil hits" },
  { label: "Retro", sub: "Timeless classics", tint: "#192334", query: "90s retro classics" },
  { label: "Indie", sub: "Acoustic & fresh", tint: "#162130", query: "indie acoustic" },
  { label: "Lo-Fi", sub: "Late night beats", tint: "#171E2A", query: "lofi chill beats" },
  { label: "Instrumental", sub: "Focus & ambient", tint: "#1B222C", query: "instrumental focus" },
];

interface MobileSearchProps {
  initialQuery?: string;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onPlayNext: (song: Song) => void;
  onAddToQueue: (song: Song) => void;
  onOpenPage: (page: PageRef) => void;
}

export function MobileSearch({
  initialQuery = "",
  onPlaySong,
  onPlayNext,
  onAddToQueue,
  onOpenPage,
}: MobileSearchProps) {
  const [query, setQuery] = useState(initialQuery);
  const [filter, setFilter] = useState<SearchFilter>("all");
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [results, setResults] = useState<BrowseItem[]>([]);
  const [topItem, setTopItem] = useState<BrowseItem | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recent, setRecent] = useState<string[]>(loadRecent);
  const [menuSongId, setMenuSongId] = useState<string | null>(null);

  const runSearch = useCallback(
    async (q: string, f: SearchFilter) => {
      const trimmed = q.trim();
      if (!trimmed) return;
      setSuggestions([]);
      setLoading(true);
      setError(null);
      setRecent((prev) => {
        const next = [trimmed, ...prev.filter((x) => x.toLowerCase() !== trimmed.toLowerCase())].slice(0, 8);
        saveRecent(next);
        return next;
      });
      if (!isTauriRuntime()) {
        setLoading(false);
        return;
      }
      try {
        const res = await sanjeVibeApi.search(trimmed, f);
        setTopItem(res.top);
        setResults(res.items);
      } catch (e: unknown) {
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        setLoading(false);
      }
    },
    []
  );

  useEffect(() => {
    if (initialQuery.trim()) {
      setQuery(initialQuery);
      void runSearch(initialQuery, "all");
    }
  }, [initialQuery, runSearch]);

  useEffect(() => {
    const trimmed = query.trim();
    if (!trimmed || !isTauriRuntime()) {
      setSuggestions([]);
      return;
    }
    const timer = window.setTimeout(() => {
      void sanjeVibeApi
        .searchSuggestions(trimmed)
        .then((s) => setSuggestions(s.slice(0, 6)))
        .catch(() => setSuggestions([]));
    }, 220);
    return () => window.clearTimeout(timer);
  }, [query]);

  const songResults = results
    .filter((i): i is { type: "song"; song: Song } => i.type === "song")
    .map((i) => i.song);

  return (
    <div className="space-y-5 px-4 pb-6 pt-3">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void runSearch(query, filter);
        }}
        role="search"
        className="relative"
      >
        <Search className="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-[#94A3B8]" />
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search songs, artists, albums…"
          className="min-h-[44px] w-full rounded-[12px] border border-white/[0.08] bg-[#131922] pl-10 pr-10 text-[14px] text-[#F4F6F9] placeholder-[#8896AA] focus:border-[#3B82F6] focus:outline-none"
        />
        {query && (
          <button
            type="button"
            aria-label="Clear search"
            onClick={() => {
              setQuery("");
              setResults([]);
              setTopItem(null);
              setSuggestions([]);
            }}
            className="absolute right-1.5 top-1/2 flex h-9 w-9 -translate-y-1/2 items-center justify-center rounded-full text-[#94A3B8]"
          >
            <X className="h-4 w-4" />
          </button>
        )}
      </form>

      {/* Live suggestions */}
      {suggestions.length > 0 && (
        <div className="overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922]">
          {suggestions.map((s) => (
            <button
              key={s}
              type="button"
              onClick={() => {
                setQuery(s);
                void runSearch(s, filter);
              }}
              className="flex min-h-[44px] w-full items-center gap-3 border-b border-white/[0.04] px-3.5 text-left text-[13px] text-[#F4F6F9] last:border-b-0 active:bg-[#161E29]"
            >
              <Search className="h-3.5 w-3.5 shrink-0 text-[#8896AA]" />
              <span className="truncate">{s}</span>
            </button>
          ))}
        </div>
      )}

      {/* Search filter pills when results exist */}
      {(results.length > 0 || topItem) && (
        <div className="-mx-4 flex items-center gap-2 overflow-x-auto px-4 no-scrollbar">
          {(["all", "songs", "albums", "artists", "playlists"] as SearchFilter[]).map(
            (f) => (
              <button
                key={f}
                type="button"
                onClick={() => {
                  setFilter(f);
                  void runSearch(query, f);
                }}
                className={`min-h-[34px] shrink-0 rounded-full px-3.5 text-[12px] font-medium capitalize ${
                  filter === f
                    ? "bg-[#3B82F6] text-white"
                    : "bg-[#131922] text-[#94A3B8]"
                }`}
              >
                {f}
              </button>
            )
          )}
        </div>
      )}

      {loading && (
        <p className="py-4 text-center text-[13px] text-[#94A3B8]">
          Searching…
        </p>
      )}
      {error && (
        <div className="rounded-[12px] border border-[#EF4444]/40 bg-[#1A1014] p-3 text-[13px] text-[#FCA5A5]">
          {error}
        </div>
      )}

      {/* Top Result */}
      {topItem && (
        <section className="space-y-2.5">
          <h2 className="text-[16px] font-bold text-[#F4F6F9]">Top Result</h2>
          {topItem.type === "song" ? (
            <button
              type="button"
              onClick={() => onPlaySong(topItem.song, [topItem.song, ...songResults], 0)}
              className="flex w-full items-center gap-3.5 rounded-[12px] border border-white/[0.06] bg-[#131922] p-3 text-left active:bg-[#161E29]"
            >
              <ArtworkImage
                src={topItem.song.thumbnail}
                videoId={topItem.song.id}
                alt={topItem.song.title}
                className="h-14 w-14 shrink-0 rounded-[8px] object-cover"
              />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[15px] font-semibold text-[#F4F6F9]">
                  {topItem.song.title}
                </p>
                <p className="truncate text-[12px] text-[#94A3B8]">
                  {topItem.song.artist}
                </p>
              </div>
              <span className="text-[12px] tabular-nums text-[#8896AA]">
                {formatTime(topItem.song.duration)}
              </span>
            </button>
          ) : (
            <button
              type="button"
              onClick={() => onOpenPage(topItem.page)}
              className="flex w-full items-center gap-3.5 rounded-[12px] border border-white/[0.06] bg-[#131922] p-3 text-left active:bg-[#161E29]"
            >
              <ArtworkImage
                src={topItem.page.thumbnail}
                alt={topItem.page.title}
                className="h-14 w-14 shrink-0 rounded-[8px] object-cover"
              />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[15px] font-semibold text-[#F4F6F9]">
                  {topItem.page.title}
                </p>
                <p className="truncate text-[12px] text-[#94A3B8]">
                  {topItem.page.subtitle || topItem.page.kind}
                </p>
              </div>
              <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
            </button>
          )}
        </section>
      )}

      {/* Results list */}
      {results.length > 0 && (
        <section className="space-y-2">
          <div className="flex items-center justify-between">
            <h2 className="text-[16px] font-bold text-[#F4F6F9]">Results</h2>
            <span className="text-[12px] tabular-nums text-[#8896AA]">
              {results.length} matches
            </span>
          </div>
          <div className="space-y-1">
            {results.map((item, idx) =>
              item.type === "song" ? (
                <div key={`${item.song.id}-${idx}`} className="relative">
                  <div className="flex items-center gap-3 rounded-[10px] p-1.5 active:bg-[#131922]">
                    <button
                      type="button"
                      onClick={() =>
                        onPlaySong(
                          item.song,
                          songResults,
                          Math.max(0, songResults.indexOf(item.song))
                        )
                      }
                      className="flex min-w-0 flex-1 items-center gap-3 text-left"
                    >
                      <ArtworkImage
                        src={item.song.thumbnail}
                        videoId={item.song.id}
                        alt={item.song.title}
                        className="h-12 w-12 shrink-0 rounded-[8px] object-cover"
                      />
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
                          {item.song.title}
                        </p>
                        <p className="truncate text-[12px] text-[#94A3B8]">
                          {item.song.artist}
                        </p>
                      </div>
                      <span className="shrink-0 text-[12px] tabular-nums text-[#8896AA]">
                        {formatTime(item.song.duration)}
                      </span>
                    </button>
                    <button
                      type="button"
                      aria-label="Track options"
                      onClick={() =>
                        setMenuSongId(menuSongId === item.song.id ? null : item.song.id)
                      }
                      className="flex h-10 w-9 shrink-0 items-center justify-center rounded-full text-[#94A3B8]"
                    >
                      <MoreHorizontal className="h-4 w-4" />
                    </button>
                  </div>
                  {menuSongId === item.song.id && (
                    <div className="mt-1 flex gap-2 rounded-[10px] border border-white/[0.08] bg-[#161E29] p-2">
                      <button
                        type="button"
                        onClick={() => {
                          onPlayNext(item.song);
                          setMenuSongId(null);
                        }}
                        className="inline-flex min-h-[38px] flex-1 items-center justify-center gap-1.5 rounded-[8px] bg-[#1D2736] text-[12px] font-medium text-[#F4F6F9]"
                      >
                        <ListEnd className="h-3.5 w-3.5" />
                        Play Next
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          onAddToQueue(item.song);
                          setMenuSongId(null);
                        }}
                        className="inline-flex min-h-[38px] flex-1 items-center justify-center gap-1.5 rounded-[8px] bg-[#1D2736] text-[12px] font-medium text-[#F4F6F9]"
                      >
                        <ListPlus className="h-3.5 w-3.5" />
                        Add to Queue
                      </button>
                    </div>
                  )}
                </div>
              ) : (
                <button
                  key={`${item.page.kind}-${item.page.id}-${idx}`}
                  type="button"
                  onClick={() => onOpenPage(item.page)}
                  className="flex w-full items-center gap-3 rounded-[10px] p-1.5 text-left active:bg-[#131922]"
                >
                  <ArtworkImage
                    src={item.page.thumbnail}
                    alt={item.page.title}
                    className="h-12 w-12 shrink-0 rounded-[8px] object-cover"
                  />
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
                      {item.page.title}
                    </p>
                    <p className="truncate text-[12px] text-[#94A3B8]">
                      {item.page.subtitle || item.page.kind}
                    </p>
                  </div>
                  <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
                </button>
              )
            )}
          </div>
        </section>
      )}

      {/* Recent Searches */}
      {results.length === 0 && !topItem && recent.length > 0 && (
        <section className="space-y-2">
          <h2 className="text-[16px] font-bold text-[#F4F6F9]">
            Recent Searches
          </h2>
          <div className="space-y-1">
            {recent.map((r) => (
              <div
                key={r}
                className="flex items-center justify-between rounded-[10px] px-2 active:bg-[#131922]"
              >
                <button
                  type="button"
                  onClick={() => {
                    setQuery(r);
                    void runSearch(r, filter);
                  }}
                  className="flex min-h-[44px] min-w-0 flex-1 items-center gap-3 text-left text-[14px] text-[#F4F6F9]"
                >
                  <History className="h-4 w-4 shrink-0 text-[#8896AA]" />
                  <span className="truncate">{r}</span>
                </button>
                <button
                  type="button"
                  aria-label="Remove search"
                  onClick={() => {
                    setRecent((prev) => {
                      const next = prev.filter((x) => x !== r);
                      saveRecent(next);
                      return next;
                    });
                  }}
                  className="flex h-10 w-10 items-center justify-center text-[#8896AA]"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            ))}
          </div>
        </section>
      )}

      {/* Browse Categories */}
      {results.length === 0 && !topItem && (
        <section className="space-y-3">
          <h2 className="text-[16px] font-bold text-[#F4F6F9]">
            Browse Categories
          </h2>
          <div className="grid grid-cols-2 gap-2.5">
            {CATEGORIES.map((c) => (
              <button
                key={c.label}
                type="button"
                onClick={() => {
                  setQuery(c.query);
                  void runSearch(c.query, "all");
                }}
                style={{ backgroundColor: c.tint }}
                className="flex min-h-[76px] min-w-0 flex-col justify-between overflow-hidden rounded-[12px] border border-white/[0.06] p-3 text-left active:opacity-85"
              >
                <p className="w-full truncate text-[15px] font-bold leading-[1.4] text-[#F4F6F9]">{c.label}</p>
                <p className="w-full truncate text-[12px] leading-[1.4] text-[#94A3B8]">{c.sub}</p>
              </button>
            ))}
          </div>
        </section>
      )}
    </div>
  );
}
