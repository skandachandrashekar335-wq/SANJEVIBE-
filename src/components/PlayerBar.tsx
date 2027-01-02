import {
  Check,
  Disc3,
  Download,
  Heart,
  Infinity as InfinityIcon,
  ListEnd,
  Loader2,
  Mic2,
  Pause,
  Play,
  Repeat,
  Repeat1,
  RotateCcw,
  Shuffle,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
} from "lucide-react";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { useDownloadEntry } from "../lib/downloads-store";
import { deriveTransportUiState } from "../lib/playback-change";
import { usePlaybackTelemetry } from "../lib/playback-store";
import {
  formatTime,
  type PlaybackStateEvent,
  type PlaybackTelemetryEvent,
  type RepeatMode,
  type Song,
} from "../lib/sanjevibe-api";

const EMPTY_TELEMETRY: PlaybackTelemetryEvent = {
  generation: 0,
  seq: 0,
  phase: "idle",
  positionSec: 0,
  durationSec: 0,
  bufferRatio: 0,
  rmsAmplitude: 0,
  beatPulse: 0,
  isPlaying: false,
  isMixing: false,
};
import { ArtworkImage } from "./ArtworkImage";

const PlayerTopProgressBar = memo(function PlayerTopProgressBar({
  playback,
  seekDrag,
}: {
  playback: PlaybackStateEvent;
  seekDrag: number | null;
}) {
  const telemetry = usePlaybackTelemetry();
  const ui = deriveTransportUiState(playback, telemetry);
  const maxDur = ui.durationSec > 0 ? ui.durationSec : 1;
  const displayPos = seekDrag !== null ? seekDrag : ui.positionSec;
  const pct = Math.min(100, Math.max(0, (displayPos / maxDur) * 100));
  return (
    <div className="pointer-events-none absolute top-0 right-0 left-0 h-[2px] bg-[#191E28]">
      <div
        className="h-full bg-[#269FD6] transition-[width] duration-150"
        style={{ width: `${pct}%` }}
      />
    </div>
  );
});

const PlayerScrubber = memo(function PlayerScrubber({
  playback,
  seekDrag,
  onSeekChange,
  onCommitSeek,
}: {
  playback: PlaybackStateEvent;
  seekDrag: number | null;
  onSeekChange: (val: number) => void;
  onCommitSeek: () => void;
}) {
  const telemetry = usePlaybackTelemetry();
  const ui = deriveTransportUiState(playback, telemetry);
  const maxDur = ui.durationSec > 0 ? ui.durationSec : 1;
  const displayPos = seekDrag !== null ? seekDrag : ui.positionSec;

  return (
    <div className="flex w-full items-center gap-2.5 text-[11px] tabular-nums text-[#626B79]">
      <span className="w-9 text-right">{formatTime(displayPos)}</span>
      <input
        type="range"
        min={0}
        max={maxDur}
        step={0.1}
        value={Math.min(displayPos, maxDur)}
        onChange={(e) => onSeekChange(Number(e.target.value))}
        onPointerUp={onCommitSeek}
        onMouseUp={onCommitSeek}
        onTouchEnd={onCommitSeek}
        onKeyUp={onCommitSeek}
        onBlur={onCommitSeek}
        aria-label="Seek position"
        className="sv-slider h-1 flex-1"
      />
      <span className="w-9">{formatTime(ui.durationSec)}</span>
    </div>
  );
});

interface PlayerBarProps {
  playback: PlaybackStateEvent;
  isLiked: boolean;
  lyricsOpen: boolean;
  queueOpen: boolean;
  onTogglePlay: () => void;
  onRetryPlayback?: () => void;
  onNext: () => void;
  onPrevious: () => void;
  onSeek: (sec: number) => void;
  onVolumeChange: (vol: number) => void;
  onToggleLike: () => void;
  onToggleDownload: (song: Song) => void;
  onToggleShuffle: () => void;
  onCycleRepeat: (next: RepeatMode) => void;
  onToggleAutoplay: () => void;
  onToggleLyrics: () => void;
  onToggleQueue: () => void;
  onOpenExternalDisplay: () => void;
}

const TAP_DEDUP_MS = 150;
const VOLUME_THROTTLE_MS = 40;

export const PlayerBar = memo(function PlayerBar({
  playback,
  isLiked,
  lyricsOpen,
  queueOpen,
  onTogglePlay,
  onRetryPlayback,
  onNext,
  onPrevious,
  onSeek,
  onVolumeChange,
  onToggleLike,
  onToggleDownload,
  onToggleShuffle,
  onCycleRepeat,
  onToggleAutoplay,
  onToggleLyrics,
  onToggleQueue,
  onOpenExternalDisplay,
}: PlayerBarProps) {
  const dl = useDownloadEntry(playback.track?.id);
  const ui = deriveTransportUiState(playback, EMPTY_TELEMETRY);
  const repeatMode = playback.repeatMode ?? "off";
  const shuffleOn = Boolean(playback.shuffleEnabled);
  const autoplayOn = playback.autoplaySimilarSongs ?? true;
  const nextRepeat: RepeatMode =
    repeatMode === "off" ? "all" : repeatMode === "all" ? "one" : "off";
  const { track, volume } = playback;

  // Local seek drag state so scrubbing updates both progress bars without 12.5 Hz telemetry re-renders.
  const [seekDrag, setSeekDrag] = useState<number | null>(null);
  const seekDragRef = useRef<number | null>(null);
  useEffect(() => {
    setSeekDrag(null);
    seekDragRef.current = null;
  }, [track?.id]);

  const handleSeekChange = useCallback((val: number) => {
    seekDragRef.current = val;
    setSeekDrag(val);
  }, []);

  const commitSeek = useCallback(() => {
    const val = seekDragRef.current;
    if (val === null) return;
    seekDragRef.current = null;
    setSeekDrag(null);
    onSeek(val);
  }, [onSeek]);

  // Local volume drag state throttled to ~40 ms with trailing flush.
  const [volDrag, setVolDrag] = useState<number | null>(null);
  const volTimerRef = useRef<number | null>(null);
  const volPendingRef = useRef<number | null>(null);
  const volLastSentRef = useRef(0);
  const onVolumeChangeRef = useRef(onVolumeChange);
  onVolumeChangeRef.current = onVolumeChange;

  const flushVolume = useCallback(() => {
    if (volTimerRef.current !== null) {
      window.clearTimeout(volTimerRef.current);
      volTimerRef.current = null;
    }
    if (volPendingRef.current !== null) {
      const val = volPendingRef.current;
      volPendingRef.current = null;
      volLastSentRef.current = performance.now();
      onVolumeChangeRef.current(val);
    }
  }, []);

  const handleVolumeSlider = useCallback(
    (nextVol: number) => {
      setVolDrag(nextVol);
      volPendingRef.current = nextVol;
      const elapsed = performance.now() - volLastSentRef.current;
      if (elapsed >= VOLUME_THROTTLE_MS) {
        flushVolume();
      } else if (volTimerRef.current === null) {
        volTimerRef.current = window.setTimeout(
          flushVolume,
          VOLUME_THROTTLE_MS - elapsed
        );
      }
    },
    [flushVolume]
  );

  const finishVolumeDrag = useCallback(() => {
    flushVolume();
    setVolDrag(null);
  }, [flushVolume]);

  useEffect(() => {
    return () => {
      flushVolume();
    };
  }, [flushVolume]);

  const displayVolume = volDrag !== null ? volDrag : volume;

  // Light tap deduplication so rapid double-taps do not self-cancel transport actions.
  const lastTapRef = useRef<{ key: string; at: number }>({ key: "", at: 0 });
  const runDeduped = useCallback((key: string, fn: () => void) => {
    const now = performance.now();
    if (lastTapRef.current.key === key && now - lastTapRef.current.at < TAP_DEDUP_MS) {
      return;
    }
    lastTapRef.current = { key, at: now };
    fn();
  }, []);

  const handlePrimaryTransport = useCallback(() => {
    if (ui.isFailed && onRetryPlayback) {
      runDeduped("retry", onRetryPlayback);
      return;
    }
    runDeduped("play", onTogglePlay);
  }, [ui.isFailed, onRetryPlayback, onTogglePlay, runDeduped]);

  return (
    <footer className="relative flex h-20 shrink-0 items-center justify-between gap-4 border-t border-[#272D38] bg-[#0C0E13] px-5">
      {/* Subtle hairline top progress indicator */}
      <PlayerTopProgressBar playback={playback} seekDrag={seekDrag} />

      {/* Track metadata */}
      <div className="flex min-w-0 flex-1 items-center gap-3">
        <div className="h-12 w-12 shrink-0 overflow-hidden rounded-[4px] border border-[#272D38] bg-[#12151C]">
          {track ? (
            <ArtworkImage
              src={track.thumbnail}
              videoId={track.id}
              size={120}
              alt={track.title}
              className="h-full w-full object-cover"
            />
          ) : (
            <img
              src="/logo.png"
              alt="SanjeVibe"
              className="h-full w-full object-cover opacity-85"
            />
          )}
        </div>

        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="truncate text-[13.5px] font-medium text-[#F1F2F5]">
              {track ? track.title : "Nothing playing"}
            </span>
            {ui.isMixing && (
              <span className="rounded bg-[#FF3D87]/15 px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-[#FF3D87]">
                Mix
              </span>
            )}
            {playback.autoplayFinding && (
              <span className="shrink-0 rounded bg-[#269FD6]/15 px-1.5 py-0.5 text-[10px] font-semibold text-[#269FD6]">
                Finding similar track…
              </span>
            )}
            {!ui.isMixing && ui.statusLabel && (
              <span
                className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-semibold ${
                  ui.isFailed
                    ? "bg-[#EF4444]/15 text-[#FCA5A5]"
                    : "bg-[#269FD6]/15 text-[#269FD6]"
                }`}
              >
                {ui.statusLabel}
              </span>
            )}
          </div>
          <div className="flex items-center gap-2 truncate text-[12px] text-[#9299A6]">
            <span className="truncate">
              {track ? track.artist : "Select a track from Search or Library"}
            </span>
            {playback.bpm !== null && playback.bpm > 0 && (
              <span className="hidden text-[11px] tabular-nums text-[#626B79] md:inline">
                {playback.bpm.toFixed(0)} BPM
              </span>
            )}
          </div>
        </div>

        {track && (
          <div className="ml-1 flex shrink-0 items-center gap-0.5">
            <button
              type="button"
              onClick={onToggleLike}
              aria-label={isLiked ? "Unlike track" : "Like track"}
              className="rounded-[5px] p-1.5 text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#F1F2F5]"
            >
              <Heart
                className={`h-4 w-4 ${
                  isLiked ? "fill-[#FF3D87] text-[#FF3D87]" : ""
                }`}
              />
            </button>
            <button
              type="button"
              onClick={() => onToggleDownload(track)}
              title={
                dl?.status === "completed"
                  ? "Saved offline (click to remove)"
                  : dl?.status === "downloading" || dl?.status === "queued"
                  ? "Downloading for offline playback..."
                  : "Download for offline playback"
              }
              aria-label={
                dl?.status === "completed"
                  ? "Remove offline download"
                  : "Download track offline"
              }
              className={`rounded-[5px] p-1.5 transition-colors hover:bg-[#191E28] ${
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
      </div>

      {/* Transport & Scrubber */}
      <div className="flex w-full max-w-[480px] flex-col items-center gap-1.5">
        <div className="flex items-center gap-3.5">
          <button
            type="button"
            onClick={onToggleShuffle}
            title={shuffleOn ? "Shuffle: On" : "Shuffle: Off"}
            aria-label="Toggle shuffle"
            className={`rounded-full p-1.5 transition-colors ${
              shuffleOn
                ? "text-[#269FD6]"
                : "text-[#626B79] hover:text-[#F1F2F5]"
            }`}
          >
            <Shuffle className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => runDeduped("prev", onPrevious)}
            aria-label="Previous track"
            className="rounded-full p-1.5 text-[#9299A6] transition-colors hover:text-[#F1F2F5]"
          >
            <SkipBack className="h-4 w-4" />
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
            className={`flex h-9 w-9 items-center justify-center rounded-full text-[#07080B] transition-colors ${
              ui.isFailed
                ? "bg-[#EF4444] hover:bg-[#F87171]"
                : "bg-[#269FD6] hover:bg-[#3AB2E8]"
            }`}
          >
            {ui.isFailed ? (
              <RotateCcw className="h-4 w-4" />
            ) : ui.isBusy ? (
              <span className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-[#07080B] border-t-transparent" />
            ) : ui.displayPlaying ? (
              <Pause className="h-4 w-4 fill-current" />
            ) : (
              <Play className="ml-0.5 h-4 w-4 fill-current" />
            )}
          </button>
          <button
            type="button"
            onClick={() => runDeduped("next", onNext)}
            aria-label="Next track"
            className="rounded-full p-1.5 text-[#9299A6] transition-colors hover:text-[#F1F2F5]"
          >
            <SkipForward className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => onCycleRepeat(nextRepeat)}
            title={`Repeat: ${repeatMode}`}
            aria-label={`Cycle repeat mode (${repeatMode})`}
            className={`rounded-full p-1.5 transition-colors ${
              repeatMode !== "off"
                ? "text-[#269FD6]"
                : "text-[#626B79] hover:text-[#F1F2F5]"
            }`}
          >
            {repeatMode === "one" ? (
              <Repeat1 className="h-3.5 w-3.5" />
            ) : (
              <Repeat className="h-3.5 w-3.5" />
            )}
          </button>
        </div>

        <PlayerScrubber
          playback={playback}
          seekDrag={seekDrag}
          onSeekChange={handleSeekChange}
          onCommitSeek={commitSeek}
        />
      </div>

      {/* Output & utility controls */}
      <div className="hidden flex-1 items-center justify-end gap-1.5 sm:flex">
        <button
          type="button"
          onClick={onToggleAutoplay}
          title={
            autoplayOn
              ? "AutoPlay Similar Songs: On"
              : "AutoPlay Similar Songs: Off"
          }
          aria-pressed={autoplayOn}
          aria-label="Toggle AutoPlay similar songs"
          className={`inline-flex shrink-0 items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
            autoplayOn
              ? "border-[#269FD6]/50 bg-[#269FD6]/15 text-[#269FD6]"
              : "border-[#272D38] bg-[#12151C] text-[#626B79] hover:bg-[#191E28] hover:text-[#F1F2F5]"
          }`}
        >
          <InfinityIcon className="h-3.5 w-3.5" />
          <span>AutoPlay</span>
        </button>

        <button
          type="button"
          onClick={onToggleLyrics}
          title="Lyrics"
          aria-label="Toggle lyrics"
          className={`rounded-[5px] p-1.5 transition-colors ${
            lyricsOpen
              ? "bg-[#202633] text-[#269FD6]"
              : "text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
          }`}
        >
          <Mic2 className="h-4 w-4" />
        </button>

        <button
          type="button"
          onClick={onToggleQueue}
          title="Queue"
          aria-label="Toggle queue"
          className={`rounded-[5px] p-1.5 transition-colors ${
            queueOpen
              ? "bg-[#202633] text-[#269FD6]"
              : "text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
          }`}
        >
          <ListEnd className="h-4 w-4" />
        </button>

        <button
          type="button"
          onClick={onOpenExternalDisplay}
          title="External Display Vinyl Mode"
          aria-label="Open external display vinyl mode"
          className="rounded-[5px] p-1.5 text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#269FD6]"
        >
          <Disc3 className="h-4 w-4" />
        </button>

        <div className="ml-1 flex items-center gap-2">
          <button
            type="button"
            onClick={() => onVolumeChange(displayVolume > 0 ? 0 : 0.85)}
            aria-label={displayVolume === 0 ? "Unmute" : "Mute"}
            className="text-[#9299A6] hover:text-[#F1F2F5]"
          >
            {displayVolume === 0 ? (
              <VolumeX className="h-4 w-4" />
            ) : (
              <Volume2 className="h-4 w-4" />
            )}
          </button>
          <input
            type="range"
            min={0}
            max={1.25}
            step={0.01}
            value={displayVolume}
            onChange={(e) => handleVolumeSlider(Number(e.target.value))}
            onPointerUp={finishVolumeDrag}
            onMouseUp={finishVolumeDrag}
            onTouchEnd={finishVolumeDrag}
            onKeyUp={finishVolumeDrag}
            onBlur={finishVolumeDrag}
            aria-label="Master volume"
            className="sv-slider w-20"
          />
          {Math.abs(displayVolume - 1) > 0.01 && (
            <button
              type="button"
              onClick={() => onVolumeChange(1)}
              title="Reset master volume to 100%"
              aria-label="Reset master volume"
              className="rounded p-1 text-[#626B79] transition-colors hover:bg-[#191E28] hover:text-[#269FD6]"
            >
              <RotateCcw className="h-3 w-3" />
            </button>
          )}
        </div>
      </div>
    </footer>
  );
});
