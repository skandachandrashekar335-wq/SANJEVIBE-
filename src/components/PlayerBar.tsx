import {
  Disc3,
  Heart,
  ListEnd,
  Mic2,
  Pause,
  Play,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
} from "lucide-react";
import {
  formatTime,
  songArtwork,
  type PlaybackStateEvent,
} from "../lib/sanjevibe-api";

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
  onToggleLyrics: () => void;
  onToggleQueue: () => void;
  onOpenExternalDisplay: () => void;
}

export function PlayerBar({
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
  onToggleLyrics,
  onToggleQueue,
  onOpenExternalDisplay,
}: PlayerBarProps) {
  const { track, isPlaying, isLoading, isMixing, positionSec, durationSec, volume } =
    playback;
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
            <img
              src={songArtwork(track, 120)}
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
          <button
            type="button"
            onClick={onToggleLike}
            aria-label={isLiked ? "Unlike track" : "Like track"}
            className="ml-1 shrink-0 rounded-[5px] p-1.5 text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#F1F2F5]"
          >
            <Heart
              className={`h-4 w-4 ${
                isLiked ? "fill-[#FF3D87] text-[#FF3D87]" : ""
              }`}
            />
          </button>
        )}
      </div>

      {/* Transport & Scrubber */}
      <div className="flex w-full max-w-[460px] flex-col items-center gap-1.5">
        <div className="flex items-center gap-4">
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
      <div className="hidden flex-1 items-center justify-end gap-2 sm:flex">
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
        </div>
      </div>
    </footer>
  );
}
