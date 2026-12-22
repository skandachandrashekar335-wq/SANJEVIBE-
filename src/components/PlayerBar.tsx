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
import { memo } from "react";
import { useDownloadEntry } from "../lib/downloads-store";
import { usePlaybackTelemetry } from "../lib/playback-store";
import {
  formatTime,
  type PlaybackStateEvent,
  type RepeatMode,
  type Song,
} from "../lib/sanjevibe-api";
import { ArtworkImage } from "./ArtworkImage";

interface PlayerBarProps {
  playback: PlaybackStateEvent;
  isLiked: boolean;
  lyricsOpen: boolean;
  queueOpen: boolean;
  onTogglePlay: () => void;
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

export const PlayerBar = memo(function PlayerBar({
  playback,
  isLiked,
  lyricsOpen,
  queueOpen,
  onTogglePlay,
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
  const telemetry = usePlaybackTelemetry();
  const dl = useDownloadEntry(playback.track?.id);
  const repeatMode = playback.repeatMode ?? "off";
  const shuffleOn = Boolean(playback.shuffleEnabled);
  const autoplayOn = playback.autoplaySimilarSongs ?? true;
  const nextRepeat: RepeatMode =
    repeatMode === "off" ? "all" : repeatMode === "all" ? "one" : "off";
  const { track, isLoading, volume } = playback;
  const isPlaying = telemetry.isPlaying || playback.isPlaying;
  const isMixing = telemetry.isMixing || playback.isMixing;
  const durationSec =
    telemetry.durationSec > 0 ? telemetry.durationSec : playback.durationSec;
  const positionSec = telemetry.positionSec;
  const maxDur = durationSec > 0 ? durationSec : 1;
  const pct = Math.min(100, Math.max(0, (positionSec / maxDur) * 100));

  return (
    <footer className="relative flex h-20 shrink-0 items-center justify-between gap-4 border-t border-[#272D38] bg-[#0C0E13] px-5">
      {/* Subtle hairline top progress indicator */}
      <div className="pointer-events-none absolute top-0 right-0 left-0 h-[2px] bg-[#191E28]">
        <div
          className="h-full bg-[#269FD6] transition-[width] duration-150"
          style={{ width: `${pct}%` }}
        />
      </div>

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
            {isMixing && (
              <span className="rounded bg-[#FF3D87]/15 px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-[#FF3D87]">
                Mix
              </span>
            )}
            {playback.autoplayFinding && (
              <span className="shrink-0 rounded bg-[#269FD6]/15 px-1.5 py-0.5 text-[10px] font-semibold text-[#269FD6]">
                Finding similar track…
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
            onClick={onPrevious}
            aria-label="Previous track"
            className="rounded-full p-1.5 text-[#9299A6] transition-colors hover:text-[#F1F2F5]"
          >
            <SkipBack className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={onTogglePlay}
            aria-label={isPlaying ? "Pause" : "Play"}
            className="flex h-9 w-9 items-center justify-center rounded-full bg-[#269FD6] text-[#07080B] transition-colors hover:bg-[#3AB2E8]"
          >
            {isLoading ? (
              <span className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-[#07080B] border-t-transparent" />
            ) : isPlaying ? (
              <Pause className="h-4 w-4 fill-current" />
            ) : (
              <Play className="ml-0.5 h-4 w-4 fill-current" />
            )}
          </button>
          <button
            type="button"
            onClick={onNext}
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

        <div className="flex w-full items-center gap-2.5 text-[11px] tabular-nums text-[#626B79]">
          <span className="w-9 text-right">{formatTime(positionSec)}</span>
          <input
            type="range"
            min={0}
            max={maxDur}
            step={0.1}
            value={Math.min(positionSec, maxDur)}
            onChange={(e) => onSeek(Number(e.target.value))}
            aria-label="Seek position"
            className="sv-slider h-1 flex-1"
          />
          <span className="w-9">{formatTime(durationSec)}</span>
        </div>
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
            onClick={() => onVolumeChange(volume > 0 ? 0 : 0.85)}
            aria-label={volume === 0 ? "Unmute" : "Mute"}
            className="text-[#9299A6] hover:text-[#F1F2F5]"
          >
            {volume === 0 ? (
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
            value={volume}
            onChange={(e) => onVolumeChange(Number(e.target.value))}
            aria-label="Master volume"
            className="sv-slider w-20"
          />
          {Math.abs(volume - 1) > 0.01 && (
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
