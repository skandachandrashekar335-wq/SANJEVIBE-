// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ArrowDownCircle,
  ChevronLeft,
  ChevronRight,
  Heart,
  ListMusic,
  Play,
  Plus,
  Shuffle,
  Trash2,
} from "lucide-react";
import { useMemo, useState } from "react";
import { ArtworkImage } from "../ArtworkImage";
import { useDownloadStore } from "../../lib/downloads-store";
import type { PlaylistRecord, Song, TrackRecord } from "../../lib/sanjevibe-api";
import { formatBytes, formatTime, trackRecordToSong } from "./types";

interface MobileLibraryProps {
  tracks: TrackRecord[];
  playlists: PlaylistRecord[];
  onOpenLiked: () => void;
  onOpenPlaylists: () => void;
  onOpenDownloads: () => void;
  onOpenPlaylist: (id: number, title: string) => void;
  onCreatePlaylist: (name: string) => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
}

export function MobileLibrary({
  tracks,
  playlists,
  onOpenLiked,
  onOpenPlaylists,
  onOpenDownloads,
  onOpenPlaylist,
  onCreatePlaylist,
  onPlaySong,
}: MobileLibraryProps) {
  const { records: downloadRecords } = useDownloadStore();
  const [filterText, setFilterText] = useState("");
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState("");

  const likedCount = useMemo(() => tracks.filter((t) => t.liked).length, [tracks]);
  const completedDownloads = useMemo(
    () => Object.values(downloadRecords),
    [downloadRecords]
  );
  const totalDownloadBytes = useMemo(
    () => completedDownloads.reduce((acc, d) => acc + (d.byteSize || 0), 0),
    [completedDownloads]
  );

  const filteredPlaylists = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    if (!q) return playlists;
    return playlists.filter((p) => p.name.toLowerCase().includes(q));
  }, [playlists, filterText]);

  const recentTracks = useMemo(() => tracks.slice(0, 6), [tracks]);

  return (
    <div className="space-y-4 px-4 pb-6 pt-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-[22px] font-bold tracking-tight text-[#F4F6F9]">
          Your Library
        </h2>
        <button
          type="button"
          onClick={() => setCreating((v) => !v)}
          className="inline-flex min-h-[38px] items-center gap-1.5 rounded-full bg-[#131922] px-3.5 text-[12px] font-semibold text-[#F4F6F9] active:bg-[#161E29]"
        >
          <Plus className="h-4 w-4 text-[#3B82F6]" />
          New
        </button>
      </div>

      {creating && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const n = newName.trim();
            if (!n) return;
            onCreatePlaylist(n);
            setNewName("");
            setCreating(false);
          }}
          className="flex gap-2 rounded-[12px] border border-white/[0.08] bg-[#131922] p-2.5"
        >
          <input
            type="text"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            placeholder="Playlist name"
            autoFocus
            className="min-h-[40px] min-w-0 flex-1 rounded-[8px] bg-[#0B0F14] px-3 text-[13px] text-[#F4F6F9] placeholder-[#8896AA] focus:outline-none focus:ring-1 focus:ring-[#3B82F6]"
          />
          <button
            type="submit"
            className="min-h-[40px] rounded-[8px] bg-[#3B82F6] px-4 text-[13px] font-semibold text-white"
          >
            Create
          </button>
        </form>
      )}

      <input
        type="search"
        value={filterText}
        onChange={(e) => setFilterText(e.target.value)}
        placeholder="Filter playlists…"
        className="min-h-[40px] w-full rounded-[10px] border border-white/[0.06] bg-[#131922] px-3.5 text-[13px] text-[#F4F6F9] placeholder-[#8896AA] focus:border-[#3B82F6] focus:outline-none"
      />

      <div className="space-y-1.5">
        {/* Pinned: Liked Songs */}
        <button
          type="button"
          onClick={onOpenLiked}
          className="flex w-full items-center gap-3.5 rounded-[12px] p-2 text-left active:bg-[#131922]"
        >
          <span className="flex h-14 w-14 shrink-0 items-center justify-center rounded-[10px] bg-[#172538] text-[#3B82F6]">
            <Heart className="h-6 w-6 fill-current" />
          </span>
          <div className="min-w-0 flex-1">
            <p className="truncate text-[15px] font-semibold text-[#F4F6F9]">
              Liked Songs
            </p>
            <p className="truncate text-[12px] tabular-nums text-[#94A3B8]">
              Playlist · {likedCount} tracks
            </p>
          </div>
          <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
        </button>

        {/* Pinned: Offline Downloads */}
        <button
          type="button"
          onClick={onOpenDownloads}
          className="flex w-full items-center gap-3.5 rounded-[12px] p-2 text-left active:bg-[#131922]"
        >
          <span className="flex h-14 w-14 shrink-0 items-center justify-center rounded-[10px] bg-[#15242B] text-[#22C55E]">
            <ArrowDownCircle className="h-6 w-6" />
          </span>
          <div className="min-w-0 flex-1">
            <p className="truncate text-[15px] font-semibold text-[#F4F6F9]">
              Offline Downloads
            </p>
            <p className="truncate text-[12px] tabular-nums text-[#94A3B8]">
              {completedDownloads.length} tracks · {formatBytes(totalDownloadBytes)}
            </p>
          </div>
          <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
        </button>

        {/* Playlists summary link */}
        <div className="flex items-center justify-between pt-3">
          <h3 className="text-[15px] font-bold text-[#F4F6F9]">Playlists</h3>
          <button
            type="button"
            onClick={onOpenPlaylists}
            className="text-[12px] font-medium text-[#3B82F6]"
          >
            Manage ({playlists.length})
          </button>
        </div>

        {filteredPlaylists.map((pl) => (
          <button
            key={pl.id}
            type="button"
            onClick={() => onOpenPlaylist(pl.id, pl.name)}
            className="flex w-full items-center gap-3.5 rounded-[12px] p-2 text-left active:bg-[#131922]"
          >
            <span className="flex h-14 w-14 shrink-0 items-center justify-center rounded-[10px] bg-[#161E29] text-[#94A3B8]">
              <ListMusic className="h-6 w-6" />
            </span>
            <div className="min-w-0 flex-1">
              <p className="truncate text-[15px] font-semibold text-[#F4F6F9]">
                {pl.name}
              </p>
              <p className="truncate text-[12px] tabular-nums text-[#94A3B8]">
                Playlist · {pl.trackIds.length} tracks
              </p>
            </div>
            <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
          </button>
        ))}

        {recentTracks.length > 0 && (
          <div className="pt-4">
            <h3 className="mb-2 text-[15px] font-bold text-[#F4F6F9]">
              Recently Indexed
            </h3>
            {recentTracks.map((t, i) => (
              <button
                key={t.song.id}
                type="button"
                onClick={() =>
                  onPlaySong(
                    trackRecordToSong(t),
                    recentTracks.map(trackRecordToSong),
                    i
                  )
                }
                className="flex w-full items-center gap-3 rounded-[10px] p-2 text-left active:bg-[#131922]"
              >
                <ArtworkImage
                  src={t.song.thumbnail}
                  videoId={t.song.id}
                  alt={t.song.title}
                  className="h-11 w-11 shrink-0 rounded-[8px] object-cover"
                />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[14px] font-medium text-[#F4F6F9]">
                    {t.song.title}
                  </p>
                  <p className="truncate text-[12px] text-[#94A3B8]">
                    {t.song.artist}
                  </p>
                </div>
                <span className="text-[12px] tabular-nums text-[#8896AA]">
                  {formatTime(t.song.duration)}
                </span>
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

interface MobileLikedSongsProps {
  tracks: TrackRecord[];
  onBack: () => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onToggleLike: (song: Song) => void;
}

export function MobileLikedSongs({
  tracks,
  onBack,
  onPlaySong,
  onToggleLike,
}: MobileLikedSongsProps) {
  const liked = useMemo(() => tracks.filter((t) => t.liked), [tracks]);
  const songs = useMemo(() => liked.map(trackRecordToSong), [liked]);
  const totalSec = useMemo(
    () => liked.reduce((acc, t) => acc + (t.song.duration || 0), 0),
    [liked]
  );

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
        <h2 className="text-[20px] font-bold text-[#F4F6F9]">Liked Songs</h2>
      </div>

      <div className="rounded-[12px] border border-white/[0.06] bg-gradient-to-br from-[#172538] to-[#131922] p-4">
        <p className="text-[22px] font-bold tabular-nums text-[#F4F6F9]">
          {liked.length} Liked Songs
        </p>
        <p className="mt-0.5 text-[12px] tabular-nums text-[#94A3B8]">
          {Math.floor(totalSec / 3600)} hr {Math.floor((totalSec % 3600) / 60)} min
        </p>
        {songs.length > 0 && (
          <div className="mt-4 flex gap-2.5">
            <button
              type="button"
              onClick={() => onPlaySong(songs[0], songs, 0)}
              className="inline-flex min-h-[42px] flex-1 items-center justify-center gap-2 rounded-full bg-[#3B82F6] text-[13px] font-semibold text-white"
            >
              <Play className="h-4 w-4 fill-current" />
              Play All
            </button>
            <button
              type="button"
              onClick={() => {
                const idx = Math.floor(Math.random() * songs.length);
                onPlaySong(songs[idx], songs, idx);
              }}
              className="inline-flex min-h-[42px] items-center justify-center gap-2 rounded-full border border-white/[0.1] bg-[#161E29] px-5 text-[13px] font-semibold text-[#F4F6F9]"
            >
              <Shuffle className="h-4 w-4" />
              Shuffle
            </button>
          </div>
        )}
      </div>

      <div className="space-y-1">
        {liked.map((t, i) => (
          <div
            key={t.song.id}
            className="flex items-center gap-3 rounded-[10px] p-1.5 active:bg-[#131922]"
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
              aria-label="Unlike"
              onClick={() => onToggleLike(songs[i])}
              className="flex h-10 w-9 items-center justify-center text-[#3B82F6]"
            >
              <Heart className="h-4 w-4 fill-current" />
            </button>
          </div>
        ))}
        {liked.length === 0 && (
          <p className="py-8 text-center text-[13px] text-[#94A3B8]">
            No liked songs yet.
          </p>
        )}
      </div>
    </div>
  );
}

interface MobilePlaylistsProps {
  playlists: PlaylistRecord[];
  onBack: () => void;
  onOpenPlaylist: (id: number, title: string) => void;
  onCreatePlaylist: (name: string) => void;
  onDeletePlaylist: (id: number) => void;
}

export function MobilePlaylists({
  playlists,
  onBack,
  onOpenPlaylist,
  onCreatePlaylist,
  onDeletePlaylist,
}: MobilePlaylistsProps) {
  const [name, setName] = useState("");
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
        <h2 className="text-[20px] font-bold text-[#F4F6F9]">Playlists</h2>
      </div>

      <form
        onSubmit={(e) => {
          e.preventDefault();
          const trimmed = name.trim();
          if (!trimmed) return;
          onCreatePlaylist(trimmed);
          setName("");
        }}
        className="flex gap-2"
      >
        <input
          type="text"
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="New playlist name"
          className="min-h-[42px] min-w-0 flex-1 rounded-[10px] border border-white/[0.08] bg-[#131922] px-3.5 text-[13px] text-[#F4F6F9] placeholder-[#8896AA] focus:border-[#3B82F6] focus:outline-none"
        />
        <button
          type="submit"
          className="min-h-[42px] rounded-[10px] bg-[#3B82F6] px-4 text-[13px] font-semibold text-white"
        >
          Create
        </button>
      </form>

      <div className="grid grid-cols-2 gap-3">
        {playlists.map((pl) => (
          <div
            key={pl.id}
            className="flex min-w-0 flex-col overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922] p-2.5"
          >
            <button
              type="button"
              onClick={() => onOpenPlaylist(pl.id, pl.name)}
              className="w-full min-w-0 text-left"
            >
              <div className="mb-2 flex aspect-square w-full items-center justify-center rounded-[8px] bg-[#161E29] text-[#3B82F6]">
                <ListMusic className="h-9 w-9 opacity-75" />
              </div>
              <p className="w-full truncate text-[14px] font-semibold leading-[1.4] text-[#F4F6F9]">
                {pl.name}
              </p>
              <p className="w-full truncate text-[12px] leading-[1.4] tabular-nums text-[#94A3B8]">
                {pl.trackIds.length} tracks
              </p>
            </button>
            <button
              type="button"
              aria-label={`Delete ${pl.name}`}
              onClick={() => onDeletePlaylist(pl.id)}
              className="mt-2 inline-flex min-h-[32px] items-center justify-center gap-1 rounded-[6px] bg-[#1D2430] text-[11px] text-[#94A3B8] hover:text-[#EF4444]"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Delete
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
