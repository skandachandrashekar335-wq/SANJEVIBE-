// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ArrowDownCircle,
  ChevronLeft,
  ListPlus,
  Play,
  Shuffle,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ArtworkImage } from "../ArtworkImage";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type BrowsePage,
  type PageRef,
  type PlaylistRecord,
  type Song,
  type TrackRecord,
} from "../../lib/sanjevibe-api";
import { formatTime, trackRecordToSong } from "./types";

interface MobilePlaylistDetailProps {
  playlistId: number;
  playlists: PlaylistRecord[];
  tracks: TrackRecord[];
  onBack: () => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onAddToQueue: (song: Song) => void;
  onRefreshLibrary: () => void;
}

export function MobilePlaylistDetail({
  playlistId,
  playlists,
  tracks,
  onBack,
  onPlaySong,
  onAddToQueue,
  onRefreshLibrary,
}: MobilePlaylistDetailProps) {
  const playlist = playlists.find((p) => p.id === playlistId);
  const items = useMemo(() => {
    if (!playlist) return [];
    const byId = new Map(tracks.map((t) => [t.song.id, t]));
    return playlist.trackIds
      .map((id) => byId.get(id))
      .filter((t): t is TrackRecord => Boolean(t));
  }, [playlist, tracks]);

  const songs = useMemo(() => items.map(trackRecordToSong), [items]);
  const [downloading, setDownloading] = useState(false);

  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={onBack}
          aria-label="Back"
          className="flex h-11 w-11 items-center justify-center rounded-full text-[#94A3B8]"
        >
          <ChevronLeft className="h-5 w-5" />
        </button>
        <h2 className="truncate text-[18px] font-bold text-[#F4F6F9]">
          {playlist?.name ?? "Playlist"}
        </h2>
      </div>

      <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <p className="text-[20px] font-bold text-[#F4F6F9]">
          {playlist?.name ?? "Playlist"}
        </p>
        <p className="mt-0.5 text-[12px] tabular-nums text-[#94A3B8]">
          {songs.length} tracks
        </p>
        {songs.length > 0 && (
          <div className="mt-4 flex items-center gap-2">
            <button
              type="button"
              onClick={() => onPlaySong(songs[0], songs, 0)}
              className="inline-flex min-h-[42px] flex-1 items-center justify-center gap-2 rounded-full bg-[#3B82F6] text-[13px] font-semibold text-white"
            >
              <Play className="h-4 w-4 fill-current" />
              Play
            </button>
            <button
              type="button"
              onClick={() => {
                const i = Math.floor(Math.random() * songs.length);
                onPlaySong(songs[i], songs, i);
              }}
              aria-label="Shuffle"
              className="flex h-[42px] w-[42px] items-center justify-center rounded-full border border-white/[0.1] bg-[#161E29] text-[#F4F6F9]"
            >
              <Shuffle className="h-4 w-4" />
            </button>
            <button
              type="button"
              disabled={downloading || !isTauriRuntime()}
              aria-label="Download playlist"
              onClick={() => {
                setDownloading(true);
                void sanjeVibeApi
                  .downloadCollection(songs)
                  .finally(() => setDownloading(false));
              }}
              className="flex h-[42px] w-[42px] items-center justify-center rounded-full border border-white/[0.1] bg-[#161E29] text-[#F4F6F9] disabled:opacity-50"
            >
              <ArrowDownCircle className="h-4 w-4" />
            </button>
          </div>
        )}
      </div>

      <div className="space-y-1">
        {items.map((t, i) => (
          <div
            key={`${t.song.id}-${i}`}
            className="flex items-center gap-2 rounded-[10px] p-1.5 active:bg-[#131922]"
          >
            <button
              type="button"
              onClick={() => onPlaySong(songs[i], songs, i)}
              className="flex min-w-0 flex-1 items-center gap-3 text-left"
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
                <p className="truncate text-[12px] text-[#94A3B8]">{t.song.artist}</p>
              </div>
              <span className="text-[12px] tabular-nums text-[#8896AA]">
                {formatTime(t.song.duration)}
              </span>
            </button>
            <button
              type="button"
              aria-label="Add to queue"
              onClick={() => onAddToQueue(songs[i])}
              className="flex h-9 w-8 items-center justify-center text-[#94A3B8]"
            >
              <ListPlus className="h-4 w-4" />
            </button>
            {playlist && (
              <button
                type="button"
                aria-label="Remove from playlist"
                onClick={() => {
                  if (!isTauriRuntime()) return;
                  void sanjeVibeApi
                    .removeFromPlaylist(playlist.id, t.song.id)
                    .then(() => onRefreshLibrary());
                }}
                className="flex h-9 w-8 items-center justify-center text-[#8896AA] hover:text-[#EF4444]"
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        ))}
        {items.length === 0 && (
          <p className="py-8 text-center text-[13px] text-[#94A3B8]">
            This playlist has no tracks yet.
          </p>
        )}
      </div>
    </div>
  );
}

interface MobilePageDetailProps {
  pageRef: PageRef;
  onBack: () => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onAddToQueue: (song: Song) => void;
  onOpenPage: (page: PageRef) => void;
}

export function MobilePageDetail({
  pageRef,
  onBack,
  onPlaySong,
  onAddToQueue,
  onOpenPage,
}: MobilePageDetailProps) {
  const [data, setData] = useState<BrowsePage | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setLoading(false);
      return;
    }
    let alive = true;
    setLoading(true);
    setError(null);
    void sanjeVibeApi
      .browsePage(pageRef.kind, pageRef.id, pageRef.params ?? undefined)
      .then((res) => {
        if (alive) setData(res);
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
  }, [pageRef]);

  const allSongs = useMemo(() => {
    const out: Song[] = [];
    for (const sec of data?.sections ?? []) {
      for (const item of sec.items) {
        if (item.type === "song") out.push(item.song);
      }
    }
    return out;
  }, [data]);

  const title = data?.header?.title || pageRef.title;
  const subtitle = data?.header?.subtitle || pageRef.subtitle || pageRef.kind;
  const thumb = data?.header?.thumbnail || pageRef.thumbnail;

  return (
    <div className="space-y-5 px-4 pb-6 pt-2">
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={onBack}
          aria-label="Back"
          className="flex h-11 w-11 items-center justify-center rounded-full text-[#94A3B8]"
        >
          <ChevronLeft className="h-5 w-5" />
        </button>
        <span className="text-[12px] font-medium uppercase tracking-wider text-[#94A3B8]">
          {pageRef.kind}
        </span>
      </div>

      {/* Header hero matching Album / Artist / Playlist detail */}
      <div className="flex flex-col items-center text-center">
        <div
          className={`mb-4 h-44 w-44 overflow-hidden bg-[#161E29] ${
            pageRef.kind === "artist" ? "rounded-full" : "rounded-[12px]"
          }`}
        >
          <ArtworkImage
            src={thumb}
            alt={title}
            className="h-full w-full object-cover"
          />
        </div>
        <h2 className="text-[22px] font-bold tracking-tight text-[#F4F6F9]">
          {title}
        </h2>
        <p className="mt-1 text-[13px] text-[#94A3B8]">{subtitle}</p>
        {allSongs.length > 0 && (
          <div className="mt-4 flex w-full gap-2.5">
            <button
              type="button"
              onClick={() => onPlaySong(allSongs[0], allSongs, 0)}
              className="inline-flex min-h-[42px] flex-1 items-center justify-center gap-2 rounded-full bg-[#3B82F6] text-[13px] font-semibold text-white"
            >
              <Play className="h-4 w-4 fill-current" />
              Play
            </button>
            <button
              type="button"
              onClick={() => {
                const i = Math.floor(Math.random() * allSongs.length);
                onPlaySong(allSongs[i], allSongs, i);
              }}
              className="inline-flex min-h-[42px] items-center justify-center gap-2 rounded-full border border-white/[0.1] bg-[#161E29] px-5 text-[13px] font-semibold text-[#F4F6F9]"
            >
              <Shuffle className="h-4 w-4" />
              Shuffle
            </button>
            <button
              type="button"
              aria-label="Download all"
              onClick={() => void sanjeVibeApi.downloadCollection(allSongs)}
              className="flex h-[42px] w-[42px] items-center justify-center rounded-full border border-white/[0.1] bg-[#161E29] text-[#F4F6F9]"
            >
              <ArrowDownCircle className="h-4 w-4" />
            </button>
          </div>
        )}
      </div>

      {loading && (
        <p className="py-4 text-center text-[13px] text-[#94A3B8]">
          Loading…
        </p>
      )}
      {error && (
        <div className="rounded-[12px] border border-[#EF4444]/40 bg-[#1A1014] p-3 text-[13px] text-[#FCA5A5]">
          {error}
        </div>
      )}

      {(data?.sections ?? []).map((sec, sIdx) => {
        const songItems = sec.items.filter(
          (i): i is { type: "song"; song: Song } => i.type === "song"
        );
        const pageItems = sec.items.filter(
          (i): i is { type: "page"; page: PageRef } => i.type === "page"
        );
        return (
          <section key={`${sec.title}-${sIdx}`} className="space-y-2">
            {sec.title && (
              <h3 className="text-[16px] font-bold text-[#F4F6F9]">
                {sec.title}
              </h3>
            )}
            {songItems.map((item, i) => (
              <div
                key={`${item.song.id}-${i}`}
                className="flex items-center gap-2 rounded-[10px] p-1.5 active:bg-[#131922]"
              >
                <button
                  type="button"
                  onClick={() =>
                    onPlaySong(
                      item.song,
                      allSongs,
                      Math.max(0, allSongs.indexOf(item.song))
                    )
                  }
                  className="flex min-w-0 flex-1 items-center gap-3 text-left"
                >
                  <span className="w-5 shrink-0 text-center text-[12px] tabular-nums text-[#8896AA]">
                    {i + 1}
                  </span>
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
                      {item.song.title}
                    </p>
                    <p className="truncate text-[12px] text-[#94A3B8]">
                      {item.song.artist}
                    </p>
                  </div>
                  <span className="text-[12px] tabular-nums text-[#8896AA]">
                    {formatTime(item.song.duration)}
                  </span>
                </button>
                <button
                  type="button"
                  aria-label="Add to queue"
                  onClick={() => onAddToQueue(item.song)}
                  className="flex h-9 w-8 items-center justify-center text-[#94A3B8]"
                >
                  <ListPlus className="h-4 w-4" />
                </button>
              </div>
            ))}
            {pageItems.length > 0 && (
              <div className="grid grid-cols-2 gap-3 pt-1">
                {pageItems.map((item, i) => (
                  <button
                    key={`${item.page.id}-${i}`}
                    type="button"
                    onClick={() => onOpenPage(item.page)}
                    className="flex min-w-0 flex-col overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922] p-2.5 text-left"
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
                ))}
              </div>
            )}
          </section>
        );
      })}
    </div>
  );
}
