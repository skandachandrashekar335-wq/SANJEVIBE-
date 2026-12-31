// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ArrowDownCircle,
  ArrowDown,
  ArrowUp,
  ChevronDown,
  Disc3,
  Heart,
  ListMusic,
  Loader2,
  Pause,
  Play,
  Repeat,
  Repeat1,
  RotateCcw,
  Shuffle,
  SkipBack,
  SkipForward,
  SlidersHorizontal,
  Sparkles,
  ThumbsDown,
  X,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { ArtworkImage } from "../ArtworkImage";
import { deriveTransportUiState } from "../../lib/playback-change";
import { usePlaybackTelemetry } from "../../lib/playback-store";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type LyricLine,
  type PlaybackStateEvent,
  type Song,
} from "../../lib/sanjevibe-api";
import { formatTime } from "./types";

interface MobileNowPlayingProps {
  playback: PlaybackStateEvent;
  isLiked: boolean;
  errorDismissed?: boolean;
  onNotify?: (message: string) => void;
  onClose: () => void;
  onTogglePlay: () => void;
  onRetryPlayback?: () => void;
  onDismissPlaybackError?: () => void;
  onNext: () => void;
  onPrevious: () => void;
  onSeek: (sec: number) => void;
  onToggleLike: (song: Song) => void;
  onToggleShuffle: () => void;
  onCycleRepeat: () => void;
  onOpenQueue: () => void;
  onOpenVinyl: () => void;
  onOpenMixer: () => void;
}

const TAP_DEDUP_MS = 150;

export function MobileNowPlaying({
  playback,
  isLiked,
  errorDismissed = false,
  onNotify,
  onClose,
  onTogglePlay,
  onRetryPlayback,
  onDismissPlaybackError,
  onNext,
  onPrevious,
  onSeek,
  onToggleLike,
  onToggleShuffle,
  onCycleRepeat,
  onOpenQueue,
  onOpenVinyl,
  onOpenMixer,
}: MobileNowPlayingProps) {
  const telemetry = usePlaybackTelemetry();
  const ui = deriveTransportUiState(playback, telemetry);
  const track = playback.track;
  const [showLyrics, setShowLyrics] = useState(false);
  const [lyrics, setLyrics] = useState<LyricLine[]>([]);
  const [seekDrag, setSeekDrag] = useState<number | null>(null);
  const seekDragRef = useRef<number | null>(null);
  const pointer = useRef<number | null>(null);
  const suppressNextChange = useRef(false);
  const lastTapRef = useRef<{ key: string; at: number }>({ key: "", at: 0 });

  const runDeduped = useCallback((key: string, fn: () => void) => {
    const now = performance.now();
    if (lastTapRef.current.key === key && now - lastTapRef.current.at < TAP_DEDUP_MS) {
      return;
    }
    lastTapRef.current = { key, at: now };
    fn();
  }, []);

  // Clear stale lyrics & active drag state whenever the track changes.
  useEffect(() => {
    setLyrics([]);
    pointer.current = null;
    setSeekDrag(null);
    seekDragRef.current = null;
  }, [track?.id]);

  useEffect(() => {
    if (!track || !showLyrics || !isTauriRuntime()) return;
    let alive = true;
    void sanjeVibeApi
      .fetchLyrics(track)
      .then((lines) => {
        if (alive) setLyrics(lines);
      })
      .catch(() => {
        if (alive) setLyrics([]);
      });
    return () => {
      alive = false;
    };
  }, [track?.id, showLyrics]);

  const commitSeek = useCallback(() => {
    const val = seekDragRef.current;
    if (val === null) return;
    seekDragRef.current = null;
    setSeekDrag(null);
    onSeek(val);
  }, [onSeek]);

  const dur = ui.durationSec;
  const pos = seekDrag !== null ? Math.min(dur > 0 ? dur : 0, Math.max(0, seekDrag)) : ui.positionSec;
  const previewSeek = (el: HTMLInputElement, clientX: number) => {
    const rect = el.getBoundingClientRect();
    if (!rect.width) return;
    const value = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width)) * dur;
    seekDragRef.current = value;
    setSeekDrag(value);
  };
  const cancelSeek = () => {
    pointer.current = null;
    seekDragRef.current = null;
    setSeekDrag(null);
  };
  useEffect(() => {
    const reset = () => { if (document.hidden) cancelSeek(); };
    document.addEventListener("visibilitychange", reset);
    return () => document.removeEventListener("visibilitychange", reset);
  }, []);
  const showErrorBanner = Boolean(playback.error) && !errorDismissed;

  const handlePrimaryTransport = useCallback(() => {
    if (ui.isFailed && onRetryPlayback) {
      runDeduped("retry", onRetryPlayback);
      return;
    }
    runDeduped("play", onTogglePlay);
  }, [ui.isFailed, onRetryPlayback, onTogglePlay, runDeduped]);

  return (
    <div className="fixed inset-0 z-50 flex flex-col bg-[#0B0F14] px-5 pb-[calc(20px+env(safe-area-inset-bottom,0px))] pt-[calc(12px+env(safe-area-inset-top,0px))]">
      {/* Top Bar */}
      <div className="flex items-center justify-between">
        <button
          type="button"
          onClick={onClose}
          aria-label="Minimize player"
          className="flex h-11 w-11 items-center justify-center rounded-full text-[#94A3B8] hover:text-[#F4F6F9]"
        >
          <ChevronDown className="h-6 w-6" />
        </button>
        <div className="text-center">
          <p className="text-[11px] font-semibold uppercase tracking-wider text-[#8896AA]">
            Now Playing
          </p>
          {ui.statusLabel ? (
            <p
              className={`text-[11px] font-medium ${
                ui.isFailed ? "text-[#FCA5A5]" : "text-[#3B82F6]"
              }`}
            >
              {ui.statusLabel}
            </p>
          ) : playback.bpm ? (
            <p className="text-[11px] tabular-nums text-[#3B82F6]">
              {Math.round(playback.bpm)} BPM
            </p>
          ) : null}
        </div>
        <button
          type="button"
          onClick={onOpenVinyl}
          aria-label="Vinyl Mode"
          className="flex h-11 w-11 items-center justify-center rounded-full text-[#94A3B8] hover:text-[#3B82F6]"
        >
          <Disc3 className="h-5 w-5" />
        </button>
      </div>

      {/* Inline error / retry / dismiss banner (visible above z-50 overlay) */}
      {showErrorBanner && (
        <div className="mt-3 flex items-center gap-2 rounded-[10px] border border-[#EF4444]/40 bg-[#1A1014] px-3 py-2 text-[12px] text-[#FCA5A5]">
          <span className="min-w-0 flex-1 truncate">
            {playback.error}
          </span>
          {onRetryPlayback && (
            <button
              type="button"
              onClick={() => runDeduped("retry-banner", onRetryPlayback)}
              className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[#EF4444]/20 px-2.5 py-1 text-[11px] font-semibold text-[#FECACA]"
            >
              <RotateCcw className="h-3 w-3" />
              Retry
            </button>
          )}
          {onDismissPlaybackError && (
            <button
              type="button"
              onClick={onDismissPlaybackError}
              aria-label="Dismiss error"
              className="shrink-0 p-1 text-[#FCA5A5]/80 hover:text-[#FECACA]"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      )}

      {/* Artwork / Lyrics */}
      <div className="my-5 flex min-h-0 flex-1 items-center justify-center overflow-hidden">
        {showLyrics ? (
          <div className="h-full w-full space-y-3 overflow-y-auto rounded-[16px] border border-white/[0.06] bg-[#131922] p-4 text-left">
            {lyrics.length === 0 ? (
              <p className="py-12 text-center text-[13px] text-[#94A3B8]">
                No synced lyrics found for this track.
              </p>
            ) : (
              lyrics.map((line) => (
                <p
                  key={line.id}
                  className="text-[16px] font-medium leading-relaxed text-[#F4F6F9]"
                >
                  {line.text}
                  {line.romanized && (
                    <span className="mt-0.5 block text-[12px] text-[#94A3B8]">
                      {line.romanized}
                    </span>
                  )}
                </p>
              ))
            )}
          </div>
        ) : (
          <div className="relative flex w-full items-center justify-center">
            {/* 64px ambient blurred backdrop (~16 KB decoded vs ~15 MB for a 4K blur) */}
            <ArtworkImage
              src={playback.artworkUrl ?? track?.thumbnail}
              videoId={track?.id}
              alt=""
              size={64}
              className="pointer-events-none absolute h-[280px] w-[280px] scale-110 rounded-full object-cover opacity-35 blur-xl"
            />
            <div className="relative aspect-square w-full max-w-[330px] overflow-hidden rounded-[16px] border border-white/[0.08] bg-[#131922] shadow-2xl">
              <ArtworkImage
                src={playback.artworkUrl ?? track?.thumbnail}
                videoId={track?.id}
                alt={track?.title ?? "Album art"}
                size={1000}
                eager
                className="h-full w-full object-cover"
              />
            </div>
          </div>
        )}
      </div>

      {/* Title, Artist & Like */}
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[20px] font-bold tracking-tight text-[#F4F6F9]">
            {track?.title ?? "Nothing playing"}
          </h2>
          <p className="truncate text-[14px] text-[#94A3B8]">
            {track?.artist ?? "Select a track"}
          </p>
        </div>
        {track && (
          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              aria-label="Download track"
              onClick={() => {
                onNotify?.(`Downloading "${track.title}" offline…`);
                void sanjeVibeApi
                  .downloadTrack(track)
                  .then(() => onNotify?.(`Saved "${track.title}" offline.`))
                  .catch((e: unknown) =>
                    onNotify?.(
                      e instanceof Error ? e.message : "Download failed."
                    )
                  );
              }}
              className="flex h-11 w-11 items-center justify-center rounded-full text-[#94A3B8]"
            >
              <ArrowDownCircle className="h-5 w-5" />
            </button>
            <button
              type="button"
              aria-label="More like this"
              onClick={() =>
                void sanjeVibeApi
                  .moreLikeThis(track)
                  .then(() => onNotify?.(`Will recommend more like "${track.title}".`))
                  .catch((e: unknown) =>
                    onNotify?.(
                      e instanceof Error ? e.message : "Could not update taste."
                    )
                  )
              }
              className="flex h-10 w-10 items-center justify-center rounded-full text-[#94A3B8] hover:text-[#22C55E]"
            >
              <Sparkles className="h-4 w-4" />
            </button>
            <button
              type="button"
              aria-label="Not interested"
              onClick={() =>
                void sanjeVibeApi
                  .setDisliked(track, true)
                  .then(() => onNotify?.(`Excluded "${track.title}" from recommendations.`))
                  .catch((e: unknown) =>
                    onNotify?.(
                      e instanceof Error ? e.message : "Could not update preference."
                    )
                  )
              }
              className="flex h-10 w-10 items-center justify-center rounded-full text-[#94A3B8] hover:text-[#EF4444]"
            >
              <ThumbsDown className="h-4 w-4" />
            </button>
            <button
              type="button"
              aria-label={isLiked ? "Unlike" : "Like"}
              onClick={() => onToggleLike(track)}
              className={`flex h-11 w-11 items-center justify-center rounded-full ${
                isLiked ? "text-[#3B82F6]" : "text-[#94A3B8]"
              }`}
            >
              <Heart className={`h-5 w-5 ${isLiked ? "fill-current" : ""}`} />
            </button>
          </div>
        )}
      </div>

      {/* Scrubber */}
      <div className="mt-5">
        <input
          type="range"
          min={0}
          max={Math.max(1, dur)}
          step={0.1}
          value={pos}
          disabled={!(dur > 0)}
          onPointerDown={(e) => {
            if (!e.isPrimary || e.button !== 0) return;
            e.preventDefault();
            e.currentTarget.setPointerCapture(e.pointerId);
            pointer.current = e.pointerId;
            previewSeek(e.currentTarget, e.clientX);
          }}
          onPointerMove={(e) => {
            if (pointer.current === e.pointerId) previewSeek(e.currentTarget, e.clientX);
          }}
          onPointerUp={(e) => {
            if (pointer.current !== e.pointerId) return;
            previewSeek(e.currentTarget, e.clientX);
            suppressNextChange.current = true;
            commitSeek();
            pointer.current = null;
          }}
          onPointerCancel={cancelSeek}
          onLostPointerCapture={(e) => {
            if (pointer.current === e.pointerId) cancelSeek();
          }}
          onChange={(e) => {
            if (suppressNextChange.current) {
              suppressNextChange.current = false;
              return;
            }
            if (pointer.current === null && seekDragRef.current === null) {
              onSeek(Number(e.currentTarget.value));
            }
          }}
          onBlur={cancelSeek}
          className="sv-slider sv-mobile-seek w-full"
          style={{ background: "linear-gradient(to right, #269fd6 " + (dur > 0 ? 100 * pos / dur : 0) + "%, #202633 0) center / 100% 4px no-repeat" }}
          aria-label="Seek position"
        />
        <div className="mt-1.5 flex justify-between text-[12px] tabular-nums text-[#8896AA]">
          <span>{formatTime(pos)}</span>
          <span>{formatTime(dur)}</span>
        </div>
      </div>

      {/* Transport Controls */}
      <div className="mt-4 flex items-center justify-between">
        <button
          type="button"
          onClick={onToggleShuffle}
          aria-label="Shuffle"
          className={`flex h-11 w-11 items-center justify-center rounded-full ${
            playback.shuffleEnabled ? "text-[#3B82F6]" : "text-[#94A3B8]"
          }`}
        >
          <Shuffle className="h-5 w-5" />
        </button>
        <button
          type="button"
          onClick={() => runDeduped("prev", onPrevious)}
          aria-label="Previous"
          className="flex h-12 w-12 items-center justify-center rounded-full text-[#F4F6F9]"
        >
          <SkipBack className="h-7 w-7 fill-current" />
        </button>
        <button
          type="button"
          onClick={handlePrimaryTransport}
          aria-label={
            ui.isFailed
              ? "Retry playback"
              : ui.isBusy
              ? ui.statusLabel ?? "Loading"
              : ui.displayPlaying
              ? "Pause"
              : "Play"
          }
          className={`flex h-16 w-16 items-center justify-center rounded-full shadow-lg active:scale-95 ${
            ui.isFailed
              ? "bg-[#EF4444] text-[#F4F6F9]"
              : "bg-[#F4F6F9] text-[#0B0F14]"
          }`}
        >
          {ui.isFailed ? (
            <RotateCcw className="h-7 w-7" />
          ) : ui.isBusy ? (
            <Loader2 className="h-7 w-7 animate-spin" />
          ) : ui.displayPlaying ? (
            <Pause className="h-7 w-7 fill-current" />
          ) : (
            <Play className="ml-1 h-7 w-7 fill-current" />
          )}
        </button>
        <button
          type="button"
          onClick={() => runDeduped("next", onNext)}
          aria-label="Next"
          className="flex h-12 w-12 items-center justify-center rounded-full text-[#F4F6F9]"
        >
          <SkipForward className="h-7 w-7 fill-current" />
        </button>
        <button
          type="button"
          onClick={onCycleRepeat}
          aria-label="Repeat"
          className={`flex h-11 w-11 items-center justify-center rounded-full ${
            playback.repeatMode !== "off" ? "text-[#3B82F6]" : "text-[#94A3B8]"
          }`}
        >
          {playback.repeatMode === "one" ? (
            <Repeat1 className="h-5 w-5" />
          ) : (
            <Repeat className="h-5 w-5" />
          )}
        </button>
      </div>

      {/* Bottom Utility Row */}
      <div className="mt-5 flex items-center justify-between border-t border-white/[0.06] pt-3">
        <button
          type="button"
          onClick={() => setShowLyrics((v) => !v)}
          className={`min-h-[40px] rounded-full px-4 text-[12px] font-semibold ${
            showLyrics
              ? "bg-[#3B82F6]/20 text-[#3B82F6]"
              : "bg-[#131922] text-[#94A3B8]"
          }`}
        >
          Lyrics
        </button>
        <button
          type="button"
          onClick={onOpenMixer}
          className="inline-flex min-h-[40px] items-center gap-1.5 rounded-full bg-[#131922] px-4 text-[12px] font-semibold text-[#94A3B8]"
        >
          <SlidersHorizontal className="h-3.5 w-3.5" />
          Mixer
        </button>
        <button
          type="button"
          onClick={onOpenQueue}
          className="inline-flex min-h-[40px] items-center gap-1.5 rounded-full bg-[#131922] px-4 text-[12px] font-semibold text-[#94A3B8]"
        >
          <ListMusic className="h-3.5 w-3.5" />
          Queue
        </button>
      </div>
    </div>
  );
}

interface MobileQueueSheetProps {
  playback: PlaybackStateEvent;
  onClose: () => void;
  onToggleAutoplay: () => void;
  onClearManualQueue: () => void;
  onRemoveManualQueueAt: (index: number) => void;
  onMoveManualQueue: (from: number, to: number) => void;
  onRemoveUpNextAt: (index: number) => void;
  onPlayQueueIndex: (index: number) => void;
}

export function MobileQueueSheet({
  playback,
  onClose,
  onToggleAutoplay,
  onClearManualQueue,
  onRemoveManualQueueAt,
  onMoveManualQueue,
  onRemoveUpNextAt,
  onPlayQueueIndex,
}: MobileQueueSheetProps) {
  const upNext = playback.queue.slice(playback.queueIndex + 1);

  return (
    <div className="fixed inset-0 z-50 flex flex-col bg-[#0B0F14] px-4 pb-[calc(16px+env(safe-area-inset-bottom,0px))] pt-[calc(12px+env(safe-area-inset-top,0px))]">
      <div className="mb-4 flex items-center justify-between">
        <h2 className="text-[20px] font-bold text-[#F4F6F9]">Up Next Queue</h2>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close queue"
          className="flex h-11 w-11 items-center justify-center rounded-full bg-[#131922] text-[#94A3B8]"
        >
          <X className="h-5 w-5" />
        </button>
      </div>

      <div className="min-h-0 flex-1 space-y-5 overflow-y-auto">
        {playback.track && (
          <section>
            <h3 className="mb-2 text-[12px] font-semibold uppercase tracking-wider text-[#8896AA]">
              Now Playing
            </h3>
            <div className="flex items-center gap-3 rounded-[12px] border border-[#3B82F6]/30 bg-[#131922] p-2.5">
              <ArtworkImage
                src={playback.artworkUrl ?? playback.track.thumbnail}
                videoId={playback.track.id}
                alt={playback.track.title}
                className="h-12 w-12 shrink-0 rounded-[8px] object-cover"
              />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[14px] font-semibold text-[#3B82F6]">
                  {playback.track.title}
                </p>
                <p className="truncate text-[12px] text-[#94A3B8]">
                  {playback.track.artist}
                </p>
              </div>
            </div>
          </section>
        )}

        {/* AutoPlay toggle */}
        <button
          type="button"
          onClick={onToggleAutoplay}
          className="flex w-full items-center justify-between rounded-[12px] border border-white/[0.06] bg-[#131922] px-4 py-3 text-left"
        >
          <div>
            <p className="text-[14px] font-semibold text-[#F4F6F9]">
              AutoPlay Similar Songs
            </p>
            <p className="text-[12px] text-[#94A3B8]">
              Keep playing similar tracks when queue ends
            </p>
          </div>
          <span
            className={`h-6 w-11 shrink-0 rounded-full p-0.5 transition-colors ${
              playback.autoplaySimilarSongs ? "bg-[#3B82F6]" : "bg-[#202633]"
            }`}
          >
            <span
              className={`block h-5 w-5 rounded-full bg-white transition-transform ${
                playback.autoplaySimilarSongs ? "translate-x-5" : "translate-x-0"
              }`}
            />
          </span>
        </button>

        {/* Manual Priority Queue */}
        {playback.manualQueue.length > 0 && (
          <section className="space-y-2">
            <div className="flex items-center justify-between">
              <h3 className="text-[13px] font-semibold text-[#F4F6F9]">
                Next in Queue ({playback.manualQueue.length})
              </h3>
              <button
                type="button"
                onClick={onClearManualQueue}
                className="text-[12px] font-medium text-[#3B82F6]"
              >
                Clear
              </button>
            </div>
            {playback.manualQueue.map((song, i) => (
              <div
                key={`${song.id}-m-${i}`}
                className="flex items-center gap-2 rounded-[10px] bg-[#131922] p-2"
              >
                <ArtworkImage
                  src={song.thumbnail}
                  videoId={song.id}
                  alt={song.title}
                  className="h-10 w-10 shrink-0 rounded-[6px] object-cover"
                />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[13px] font-medium text-[#F4F6F9]">
                    {song.title}
                  </p>
                  <p className="truncate text-[11px] text-[#94A3B8]">
                    {song.artist}
                  </p>
                </div>
                <button
                  type="button"
                  disabled={i === 0}
                  onClick={() => onMoveManualQueue(i, i - 1)}
                  aria-label="Move up"
                  className="p-1.5 text-[#94A3B8] disabled:opacity-30"
                >
                  <ArrowUp className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  disabled={i === playback.manualQueue.length - 1}
                  onClick={() => onMoveManualQueue(i, i + 1)}
                  aria-label="Move down"
                  className="p-1.5 text-[#94A3B8] disabled:opacity-30"
                >
                  <ArrowDown className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  onClick={() => onRemoveManualQueueAt(i)}
                  aria-label="Remove"
                  className="p-1.5 text-[#8896AA]"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            ))}
          </section>
        )}

        {/* Up Next Context / AutoPlay Mix */}
        <section className="space-y-2">
          <div className="space-y-0.5">
            <h3 className="truncate text-[13px] font-semibold text-[#F4F6F9]">
              {playback.mixTitle ?? `Next Up (${upNext.length})`}
            </h3>
            {playback.mixSubtitle && (
              <p className="truncate text-[11px] text-[#94A3B8]">
                {playback.mixSubtitle}
                {playback.mixSourceLabel ? ` · ${playback.mixSourceLabel}` : ""}
              </p>
            )}
          </div>
          {upNext.length === 0 ? (
            <p className="text-[13px] text-[#94A3B8]">
              {playback.autoplayFinding
                ? "Finding similar tracks…"
                : "Queue is empty."}
            </p>
          ) : (
            upNext.map((song, i) => {
              const ctxIdx = playback.queueIndex + 1 + i;
              return (
                <div
                  key={`${song.id}-u-${i}`}
                  className="flex items-center gap-2 rounded-[10px] p-1.5 active:bg-[#131922]"
                >
                  <button
                    type="button"
                    onClick={() => onPlayQueueIndex(ctxIdx)}
                    className="flex min-w-0 flex-1 items-center gap-3 text-left"
                  >
                    <ArtworkImage
                      src={song.thumbnail}
                      videoId={song.id}
                      alt={song.title}
                      className="h-11 w-11 shrink-0 rounded-[8px] object-cover"
                    />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[13px] font-medium text-[#F4F6F9]">
                        {song.title}
                      </p>
                      <p className="truncate text-[12px] text-[#94A3B8]">
                        {song.artist}
                      </p>
                    </div>
                  </button>
                  <button
                    type="button"
                    onClick={() => onRemoveUpNextAt(ctxIdx)}
                    aria-label="Remove from queue"
                    className="p-2 text-[#8896AA]"
                  >
                    <X className="h-4 w-4" />
                  </button>
                </div>
              );
            })
          )}
        </section>
      </div>
    </div>
  );
}

interface MobileVinylSheetProps {
  playback: PlaybackStateEvent;
  onClose: () => void;
  onTogglePlay: () => void;
}

export function MobileVinylSheet({
  playback,
  onClose,
  onTogglePlay,
}: MobileVinylSheetProps) {
  const telemetry = usePlaybackTelemetry();
  const ui = deriveTransportUiState(playback, telemetry);
  const track = playback.track;
  const scale = 1 + Math.min(0.05, telemetry.beatPulse * 0.045);
  const lastTapRef = useRef(0);

  const handleTap = () => {
    const now = performance.now();
    if (now - lastTapRef.current < TAP_DEDUP_MS) return;
    lastTapRef.current = now;
    onTogglePlay();
  };

  return (
    <div className="fixed inset-0 z-50 flex flex-col items-center justify-between bg-[#07080B] px-6 pb-[calc(28px+env(safe-area-inset-bottom,0px))] pt-[calc(14px+env(safe-area-inset-top,0px))]">
      <div className="flex w-full items-center justify-between">
        <span className="text-[12px] font-semibold uppercase tracking-widest text-[#8896AA]">
          Vinyl Mode
        </span>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close vinyl mode"
          className="flex h-11 w-11 items-center justify-center rounded-full bg-[#131922] text-[#F4F6F9]"
        >
          <X className="h-5 w-5" />
        </button>
      </div>

      {/* Spinning vinyl disc */}
      <button
        type="button"
        onClick={handleTap}
        aria-label={
          ui.isFailed
            ? "Playback failed"
            : ui.isBusy
            ? ui.statusLabel ?? "Loading"
            : ui.displayPlaying
            ? "Pause"
            : "Play"
        }
        style={{ transform: `scale(${scale})` }}
        className="relative flex aspect-square w-[78vw] max-w-[320px] items-center justify-center rounded-full border border-white/[0.12] bg-[radial-gradient(circle_at_center,#1b222c_0%,#0b0f14_48%,#131922_52%,#07080b_70%,#192334_100%)] shadow-2xl transition-transform duration-100"
      >
        <div
          className={`flex h-full w-full items-center justify-center rounded-full ${
            ui.displayPlaying ? "animate-[spin_10s_linear_infinite]" : ""
          }`}
        >
          <div className="h-[44%] w-[44%] overflow-hidden rounded-full border-4 border-[#0B0F14] bg-[#161E29]">
            <ArtworkImage
              src={playback.artworkUrl ?? track?.thumbnail}
              videoId={track?.id}
              alt={track?.title ?? "Vinyl label"}
              size={360}
              className="h-full w-full object-cover"
            />
          </div>
          <span className="absolute h-4 w-4 rounded-full border border-white/20 bg-[#07080B]" />
        </div>
      </button>

      <div className="w-full text-center">
        <h2 className="truncate text-[22px] font-bold tracking-tight text-[#F4F6F9]">
          {track?.title ?? "Nothing playing"}
        </h2>
        <p className="mt-1 truncate text-[14px] text-[#94A3B8]">
          {track?.artist ?? "Tap Play to start"}
        </p>
        {ui.statusLabel ? (
          <p
            className={`mt-2 text-[12px] font-medium ${
              ui.isFailed ? "text-[#FCA5A5]" : "text-[#3B82F6]"
            }`}
          >
            {ui.statusLabel}
          </p>
        ) : playback.bpm ? (
          <p className="mt-2 text-[12px] font-mono tabular-nums text-[#3B82F6]">
            {Math.round(playback.bpm)} BPM
          </p>
        ) : null}
      </div>
    </div>
  );
}
