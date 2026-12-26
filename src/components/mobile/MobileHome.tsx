// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ChevronLeft,
  ChevronRight,
  Compass,
  Heart,
  ListMusic,
  Play,
  RefreshCw,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ArtworkImage } from "../ArtworkImage";
import { useDownloadStore } from "../../lib/downloads-store";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type BrowseItem,
  type BrowseSection,
  type FeaturedSelection,
  type PageRef,
  type PlaylistRecord,
  type Song,
  type TasteProfile,
  type TrackRecord,
} from "../../lib/sanjevibe-api";
import { trackRecordToSong } from "./types";

type HomeFilter = "all" | "playlists" | "liked" | "downloads";

interface MobileHomeProps {
  tracks: TrackRecord[];
  playlists: PlaylistRecord[];
  featuredSelection: FeaturedSelection | null;
  tasteProfile: TasteProfile | null;
  homeSections: BrowseSection[];
  homeLoading: boolean;
  onRefreshHomeTaste: () => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onOpenPage: (page: PageRef) => void;
  onOpenPlaylist: (id: number, title: string) => void;
  onNavigate: (target: "explore" | "liked" | "playlists" | "downloads-storage") => void;
}

export function MobileHome({
  tracks,
  playlists,
  featuredSelection,
  tasteProfile,
  homeSections,
  homeLoading,
  onRefreshHomeTaste,
  onPlaySong,
  onOpenPage,
  onOpenPlaylist,
  onNavigate,
}: MobileHomeProps) {
  const [filter, setFilter] = useState<HomeFilter>("all");
  const { records: downloadRecords } = useDownloadStore();

  const likedTracks = useMemo(() => tracks.filter((t) => t.liked), [tracks]);
  const downloadedSongs = useMemo(
    () => Object.values(downloadRecords).map((d) => d.song),
    [downloadRecords]
  );

  const quickPickSongs = useMemo(() => {
    const out: Song[] = [];
    for (const sec of homeSections) {
      for (const item of sec.items) {
        if (item.type === "song" && !out.some((s) => s.id === item.song.id)) {
          out.push(item.song);
          if (out.length >= 6) return out;
        }
      }
    }
    for (const t of tracks.slice(0, 6)) {
      if (!out.some((s) => s.id === t.song.id)) {
        out.push(trackRecordToSong(t));
        if (out.length >= 6) return out;
      }
    }
    return out;
  }, [homeSections, tracks]);

  const homePages = useMemo(() => {
    const pages: PageRef[] = [];
    for (const sec of homeSections) {
      for (const item of sec.items) {
        if (
          item.type === "page" &&
          !pages.some((p) => p.id === item.page.id && p.kind === item.page.kind)
        ) {
          pages.push(item.page);
          if (pages.length >= 12) return pages;
        }
      }
    }
    return pages;
  }, [homeSections]);

  return (
    <div className="space-y-6 px-4 pb-6 pt-3">
      {/* Filter Chips matching Stitch sanjevibe_mobile_home */}
      <nav
        aria-label="Home filters"
        className="-mx-4 flex items-center gap-2 overflow-x-auto px-4 no-scrollbar"
      >
        {(
          [
            ["all", "All"],
            ["playlists", "Playlists"],
            ["liked", "Liked"],
            ["downloads", "Downloads"],
          ] as Array<[HomeFilter, string]>
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            onClick={() => setFilter(id)}
            className={`min-h-[36px] shrink-0 rounded-full px-4 text-[12px] font-medium transition-colors ${
              filter === id
                ? "bg-[#F4F6F9] font-semibold text-[#0B0F14]"
                : "bg-[#131922] text-[#94A3B8] hover:text-[#F4F6F9]"
            }`}
          >
            {label}
          </button>
        ))}
        <button
          type="button"
          onClick={() => onNavigate("explore")}
          className="inline-flex min-h-[36px] shrink-0 items-center gap-1.5 rounded-full bg-[#131922] px-4 text-[12px] font-medium text-[#3B82F6]"
        >
          <Compass className="h-3.5 w-3.5" />
          Explore
        </button>
      </nav>

      {/* Featured Selection Hero (when All) */}
      {filter === "all" && featuredSelection && (
        <button
          type="button"
          onClick={() => {
            if (featuredSelection.tracks.length > 0) {
              onPlaySong(
                featuredSelection.tracks[0],
                featuredSelection.tracks,
                0
              );
            }
          }}
          className="group relative flex w-full items-center gap-3.5 overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922] p-3 text-left transition-colors active:bg-[#161E29]"
        >
          <div className="relative h-16 w-16 shrink-0 overflow-hidden rounded-[8px] bg-[#161E29]">
            <ArtworkImage
              src={featuredSelection.thumbnail}
              alt={featuredSelection.title}
              className="h-full w-full object-cover"
            />
          </div>
          <div className="min-w-0 flex-1">
            <p className="text-[11px] font-semibold uppercase tracking-wider text-[#3B82F6]">
              {featuredSelection.badge || "Featured Selection"}
            </p>
            <h2 className="truncate text-[15px] font-semibold text-[#F4F6F9]">
              {featuredSelection.title}
            </h2>
            <p className="truncate text-[12px] text-[#94A3B8]">
              {featuredSelection.subtitle}
            </p>
          </div>
          <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-[#3B82F6] text-white">
            <Play className="ml-0.5 h-4 w-4 fill-current" />
          </span>
        </button>
      )}

      {/* Quick Picks 2-column compact tiles */}
      {(filter === "all" || filter === "liked" || filter === "downloads") && (
        <section>
          <div className="mb-3 flex items-center justify-between gap-2">
            <h2 className="text-[18px] font-bold tracking-tight text-[#F4F6F9]">
              {filter === "liked"
                ? "Liked Songs"
                : filter === "downloads"
                  ? "Offline Downloads"
                  : "Quick Picks"}
            </h2>
            <button
              type="button"
              onClick={onRefreshHomeTaste}
              disabled={homeLoading}
              aria-label="Refresh home feed"
              className="flex min-h-[36px] min-w-[36px] items-center justify-center rounded-full text-[#94A3B8] hover:bg-[#131922] hover:text-[#F4F6F9] disabled:opacity-50"
            >
              <RefreshCw
                className={`h-4 w-4 ${homeLoading ? "animate-spin" : ""}`}
              />
            </button>
          </div>

          {filter === "all" && (
            <div className="grid grid-cols-2 gap-2.5">
              <button
                type="button"
                onClick={() => onNavigate("liked")}
                className="flex min-h-[52px] items-center gap-2.5 overflow-hidden rounded-[8px] border border-white/[0.06] bg-[#131922] pr-2 text-left active:bg-[#161E29]"
              >
                <span className="flex h-12 w-12 shrink-0 items-center justify-center bg-[#172538] text-[#3B82F6]">
                  <Heart className="h-5 w-5 fill-current" />
                </span>
                <span className="min-w-0 truncate text-[13px] font-semibold text-[#F4F6F9]">
                  Liked Songs
                </span>
              </button>

              {quickPickSongs.slice(0, 5).map((song) => (
                <button
                  key={song.id}
                  type="button"
                  onClick={() => onPlaySong(song)}
                  className="flex min-h-[52px] min-w-0 items-center gap-2.5 overflow-hidden rounded-[8px] border border-white/[0.06] bg-[#131922] pr-2 text-left active:bg-[#161E29]"
                >
                  <ArtworkImage
                    src={song.thumbnail}
                    videoId={song.id}
                    alt={song.title}
                    className="h-12 w-12 shrink-0 object-cover"
                  />
                  <span className="min-w-0 flex-1 truncate text-[13px] font-semibold leading-[1.4] text-[#F4F6F9]">
                    {song.title}
                  </span>
                </button>
              ))}
              {quickPickSongs.length === 0 && (
                <button
                  type="button"
                  onClick={() => onNavigate("explore")}
                  className="flex min-h-[52px] min-w-0 items-center gap-2.5 overflow-hidden rounded-[8px] border border-white/[0.06] bg-[#131922] pr-2 text-left active:bg-[#161E29]"
                >
                  <span className="flex h-12 w-12 shrink-0 items-center justify-center bg-[#15242B] text-[#3B82F6]">
                    <Compass className="h-5 w-5" />
                  </span>
                  <span className="min-w-0 flex-1 truncate text-[13px] font-semibold leading-[1.4] text-[#F4F6F9]">
                    Explore Music
                  </span>
                </button>
              )}
            </div>
          )}

          {filter === "liked" && (
            <div className="space-y-1.5">
              {likedTracks.length === 0 ? (
                <p className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px] text-[#94A3B8]">
                  No liked songs yet. Tap the heart on any track to save it here.
                </p>
              ) : (
                likedTracks.slice(0, 10).map((t, i) => (
                  <button
                    key={t.song.id}
                    type="button"
                    onClick={() =>
                      onPlaySong(
                        trackRecordToSong(t),
                        likedTracks.map(trackRecordToSong),
                        i
                      )
                    }
                    className="flex w-full items-center gap-3 rounded-[10px] p-2 text-left active:bg-[#131922]"
                  >
                    <ArtworkImage
                      src={t.song.thumbnail}
                      videoId={t.song.id}
                      alt={t.song.title}
                      className="h-12 w-12 shrink-0 rounded-[8px] object-cover"
                    />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
                        {t.song.title}
                      </p>
                      <p className="truncate text-[12px] text-[#94A3B8]">
                        {t.song.artist}
                      </p>
                    </div>
                  </button>
                ))
              )}
            </div>
          )}

          {filter === "downloads" && (
            <div className="space-y-1.5">
              {downloadedSongs.length === 0 ? (
                <p className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px] text-[#94A3B8]">
                  No offline downloads yet. Download any track or playlist for Wi-Fi-off playback.
                </p>
              ) : (
                downloadedSongs.map((s, i) => (
                  <button
                    key={s.id}
                    type="button"
                    onClick={() => onPlaySong(s, downloadedSongs, i)}
                    className="flex w-full items-center gap-3 rounded-[10px] p-2 text-left active:bg-[#131922]"
                  >
                    <ArtworkImage
                      src={s.thumbnail}
                      videoId={s.id}
                      alt={s.title}
                      className="h-12 w-12 shrink-0 rounded-[8px] object-cover"
                    />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
                        {s.title}
                      </p>
                      <p className="truncate text-[12px] text-[#94A3B8]">
                        {s.artist}
                      </p>
                    </div>
                  </button>
                ))
              )}
            </div>
          )}
        </section>
      )}

      {/* Your Mixes & Playlists */}
      {(filter === "all" || filter === "playlists") && (
        <section>
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-[18px] font-bold tracking-tight text-[#F4F6F9]">
              Your Mixes & Playlists
            </h2>
            <button
              type="button"
              onClick={() => onNavigate("playlists")}
              className="text-[12px] font-medium text-[#94A3B8] hover:text-[#F4F6F9]"
            >
              See all
            </button>
          </div>

          <div className="grid grid-cols-2 gap-3">
            {playlists.slice(0, filter === "playlists" ? 20 : 4).map((pl) => (
              <button
                key={pl.id}
                type="button"
                onClick={() => onOpenPlaylist(pl.id, pl.name)}
                className="flex min-w-0 flex-col overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922] p-2.5 text-left active:bg-[#161E29]"
              >
                <div className="mb-2.5 flex aspect-square w-full items-center justify-center overflow-hidden rounded-[8px] bg-[#161E29] text-[#3B82F6]">
                  <ListMusic className="h-9 w-9 opacity-70" />
                </div>
                <p className="w-full truncate text-[14px] font-semibold leading-[1.4] text-[#F4F6F9]">
                  {pl.name}
                </p>
                <p className="w-full truncate text-[12px] leading-[1.4] tabular-nums text-[#94A3B8]">
                  Playlist · {pl.trackIds.length} tracks
                </p>
              </button>
            ))}

            {homePages.slice(0, playlists.length < 4 ? 6 - playlists.length : 4).map((p) => (
              <button
                key={`${p.kind}-${p.id}`}
                type="button"
                onClick={() => onOpenPage(p)}
                className="flex min-w-0 flex-col overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922] p-2.5 text-left active:bg-[#161E29]"
              >
                <div className="mb-2.5 aspect-square w-full overflow-hidden rounded-[8px] bg-[#161E29]">
                  <ArtworkImage
                    src={p.thumbnail}
                    size={544}
                    alt={p.title}
                    className="h-full w-full object-cover"
                  />
                </div>
                <p className="w-full truncate text-[14px] font-semibold leading-[1.4] text-[#F4F6F9]">
                  {p.title}
                </p>
                <p className="w-full truncate text-[12px] leading-[1.4] text-[#94A3B8]">
                  {p.subtitle || p.kind}
                </p>
              </button>
            ))}
          </div>

          {playlists.length === 0 && homePages.length === 0 && !homeLoading && (
            <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px] text-[#94A3B8]">
              {tasteProfile && tasteProfile.recentTracks.length > 0
                ? "Tap Refresh to load personalized recommendations."
                : "Play a song or connect YouTube Music to build your personalized Home feed."}
            </div>
          )}
        </section>
      )}
    </div>
  );
}

interface MobileExploreProps {
  feedRevision?: string;
  sessionValid?: boolean;
  onBack: () => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onOpenPage: (page: PageRef) => void;
}

export function MobileExplore({
  feedRevision = "guest:0",
  sessionValid = false,
  onBack,
  onPlaySong,
  onOpenPage,
}: MobileExploreProps) {
  const [sections, setSections] = useState<BrowseSection[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [retrySeq, setRetrySeq] = useState(0);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setLoading(false);
      return;
    }
    const minEpoch = Number(feedRevision.split(":")[1] ?? 0) || 0;
    let alive = true;
    setLoading(true);
    setError(null);
    void sanjeVibeApi
      .explorePersonalized()
      .then((res) => {
        if (!alive) return;
        if (typeof res.epoch === "number" && res.epoch < minEpoch) return;
        const personalized = res.sections ?? [];
        const fallbackGlobal = res.globalSections ?? [];
        setSections(
          personalized.length > 0 ? personalized : fallbackGlobal
        );
      })
      .catch((e: unknown) => {
        if (alive) setError(e instanceof Error ? e.message : String(e));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [feedRevision, sessionValid, retrySeq]);

  const renderItem = (item: BrowseItem, idx: number) => {
    if (item.type === "song") {
      return (
        <button
          key={item.song.id}
          type="button"
          onClick={() => onPlaySong(item.song)}
          className="flex w-full items-center gap-3 rounded-[10px] p-2 text-left active:bg-[#131922]"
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
          <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
        </button>
      );
    }
    return (
      <button
        key={`${item.page.kind}-${item.page.id}-${idx}`}
        type="button"
        onClick={() => onOpenPage(item.page)}
        className="flex min-w-0 flex-col overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922] p-2.5 text-left active:bg-[#161E29]"
      >
        <div className="mb-2 aspect-square w-full overflow-hidden rounded-[8px] bg-[#161E29]">
          <ArtworkImage
            src={item.page.thumbnail}
            alt={item.page.title}
            className="h-full w-full object-cover"
          />
        </div>
        <p className="w-full truncate text-[13px] font-semibold leading-[1.4] text-[#F4F6F9]">
          {item.page.title}
        </p>
        <p className="w-full truncate text-[12px] leading-[1.4] text-[#94A3B8]">
          {item.page.subtitle || item.page.kind}
        </p>
      </button>
    );
  };

  return (
    <div className="space-y-5 px-4 pb-6 pt-2">
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={onBack}
          aria-label="Back"
          className="flex h-11 w-11 items-center justify-center rounded-full text-[#94A3B8] hover:bg-[#131922] hover:text-[#F4F6F9]"
        >
          <ChevronLeft className="h-5 w-5" />
        </button>
        <h2 className="text-[20px] font-bold tracking-tight text-[#F4F6F9]">
          Explore
        </h2>
      </div>

      {loading && (
        <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px] text-[#94A3B8]">
          Loading personalized Explore feed…
        </div>
      )}
      {error && (
        <div className="space-y-2.5 rounded-[12px] border border-[#EF4444]/40 bg-[#1A1014] p-4 text-[13px] text-[#FCA5A5]">
          <p>{error}</p>
          <button
            type="button"
            onClick={() => setRetrySeq((n) => n + 1)}
            className="rounded-full bg-[#3B82F6] px-4 py-1.5 text-[12px] font-semibold text-white"
          >
            Retry
          </button>
        </div>
      )}
      {!loading && !error && sections.length === 0 && (
        <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px] text-[#94A3B8]">
          Connect YouTube Music or play a few songs to personalize Explore.
        </div>
      )}

      {sections.map((sec) => {
        const songItems = sec.items.filter(
          (i): i is { type: "song"; song: Song } => i.type === "song"
        );
        const pageItems = sec.items.filter(
          (i): i is { type: "page"; page: PageRef } => i.type === "page"
        );
        return (
          <section key={sec.title} className="sv-offscreen-shelf space-y-2.5">
            <h3 className="text-[17px] font-bold text-[#F4F6F9]">{sec.title}</h3>
            {pageItems.length > 0 && (
              <div className="grid grid-cols-2 gap-3">
                {pageItems.slice(0, 6).map((item, idx) => renderItem(item, idx))}
              </div>
            )}
            {songItems.length > 0 && (
              <div className="space-y-1">
                {songItems.slice(0, 8).map((item, idx) => renderItem(item, idx))}
              </div>
            )}
          </section>
        );
      })}
    </div>
  );
}
