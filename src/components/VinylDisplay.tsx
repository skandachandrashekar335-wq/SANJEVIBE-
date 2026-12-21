import { Pause, Play, SkipForward, X } from "lucide-react";
import { useEffect, useRef } from "react";
import {
  formatTime,
  isTauriRuntime,
  sanjeVibeApi,
  songArtwork,
  type PlaybackStateEvent,
} from "../lib/sanjevibe-api";

interface VinylDisplayProps {
  playback: PlaybackStateEvent;
}

export function VinylDisplay({ playback }: VinylDisplayProps) {
  const {
    track,
    artworkUrl,
    isPlaying,
    isMixing,
    bpm,
    rmsAmplitude,
    beatPulse,
    positionSec,
    durationSec,
  } = playback;

  const angleRef = useRef(0);
  const discRef = useRef<HTMLDivElement | null>(null);
  const lastTsRef = useRef<number | null>(null);

  useEffect(() => {
    let rafId = 0;
    const tick = (ts: number) => {
      if (lastTsRef.current !== null && isPlaying) {
        const dt = Math.min(0.05, (ts - lastTsRef.current) / 1000);
        // 33.3 RPM base vinyl spin speed (~200 deg/s), slightly responsive to RMS
        const speed = 42 + rmsAmplitude * 16;
        angleRef.current = (angleRef.current + speed * dt) % 360;
        if (discRef.current) {
          const scale = 1 + beatPulse * 0.014 + rmsAmplitude * 0.018;
          discRef.current.style.transform = `rotate(${angleRef.current.toFixed(2)}deg) scale(${scale.toFixed(4)})`;
        }
      }
      lastTsRef.current = ts;
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [isPlaying, beatPulse, rmsAmplitude]);

  const art = artworkUrl || (track ? songArtwork(track, 600) : "");
  const ampScale = 1.03 + rmsAmplitude * 0.14;
  const beatScale = 1.07 + beatPulse * 0.12;
  const progressPct =
    durationSec > 0 ? Math.min(100, (positionSec / durationSec) * 100) : 0;

  return (
    <div className="relative flex h-screen w-screen flex-col items-center justify-center overflow-hidden bg-[#07080B] px-8 text-[#F1F2F5] select-none">
      {/* Subtle tinted radial wash */}
      <div
        className="pointer-events-none absolute inset-0 opacity-35"
        style={{
          background:
            "radial-gradient(circle at 50% 45%, rgba(38,159,214,0.14) 0%, rgba(7,8,11,0) 60%)",
        }}
      />

      {/* Minimal top-right close */}
      <button
        type="button"
        onClick={() => {
          if (isTauriRuntime()) {
            void sanjeVibeApi.closeExternalDisplay();
          } else {
            window.close();
          }
        }}
        aria-label="Close Vinyl Display"
        className="absolute top-6 right-6 z-20 rounded-full border border-[#272D38] bg-[#12151C]/80 p-2 text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#F1F2F5]"
      >
        <X className="h-4 w-4" />
      </button>

      {/* Center vinyl & reactive rings */}
      <div className="relative z-10 flex h-[340px] w-[340px] items-center justify-center sm:h-[420px] sm:w-[420px]">
        {/* Neon Rose beat-pulse ring */}
        <div
          className="pointer-events-none absolute inset-0 rounded-full border transition-transform duration-75"
          style={{
            borderColor: `rgba(255, 61, 135, ${(0.14 + beatPulse * 0.55).toFixed(2)})`,
            transform: `scale(${beatScale.toFixed(3)})`,
          }}
        />
        {/* Cerulean RMS amplitude ring */}
        <div
          className="pointer-events-none absolute inset-3 rounded-full border transition-transform duration-75"
          style={{
            borderColor: `rgba(38, 159, 214, ${(0.2 + rmsAmplitude * 0.65).toFixed(2)})`,
            transform: `scale(${ampScale.toFixed(3)})`,
          }}
        />

        {/* Spinning vinyl platter */}
        <div
          ref={discRef}
          className="relative flex h-[280px] w-[280px] items-center justify-center rounded-full border border-[#272D38] shadow-2xl sm:h-[340px] sm:w-[340px]"
          style={{
            background:
              "repeating-radial-gradient(circle at center, #0e1016 0px, #0e1016 2px, #161a24 3px, #0b0d12 5px)",
          }}
        >
          {/* Specular groove highlight */}
          <div
            className="pointer-events-none absolute inset-0 rounded-full opacity-25"
            style={{
              background:
                "conic-gradient(from 40deg, transparent 0deg, rgba(255,255,255,0.22) 28deg, transparent 62deg, transparent 180deg, rgba(38,159,214,0.2) 215deg, transparent 255deg)",
            }}
          />

          {/* Album art center label */}
          <div className="relative h-28 w-28 overflow-hidden rounded-full border-4 border-[#07080B] bg-[#12151C] sm:h-36 sm:w-36">
            {art ? (
              <img
                src={art}
                alt={track?.title ?? "Album artwork"}
                className="h-full w-full object-cover"
              />
            ) : (
              <div className="flex h-full w-full items-center justify-center text-xs font-medium text-[#626B79]">
                SANJEVIBE
              </div>
            )}
            {/* Spindle hole */}
            <div className="absolute top-1/2 left-1/2 h-3.5 w-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border border-[#272D38] bg-[#07080B]" />
          </div>
        </div>
      </div>

      {/* Editorial track details */}
      <div className="relative z-10 mt-10 max-w-xl text-center">
        <h1 className="font-editorial text-4xl leading-tight tracking-tight text-[#F1F2F5] sm:text-5xl">
          {track ? track.title : "Ready for Playback"}
        </h1>
        <p className="mt-2 text-base font-medium text-[#9299A6]">
          {track ? track.artist : "Start a song on the main SanjeVibe window"}
        </p>

        {/* Live metadata line */}
        <div className="mt-5 flex items-center justify-center gap-4 text-xs tabular-nums text-[#626B79]">
          <span>{formatTime(positionSec)}</span>
          <div className="h-1 w-48 overflow-hidden rounded-full bg-[#191E28]">
            <div
              className="h-full bg-[#269FD6] transition-[width] duration-150"
              style={{ width: `${progressPct}%` }}
            />
          </div>
          <span>{formatTime(durationSec)}</span>
        </div>

        <div className="mt-4 flex flex-wrap items-center justify-center gap-3 text-xs tabular-nums">
          {bpm !== null && bpm > 0 && (
            <span className="rounded-full border border-[#272D38] bg-[#12151C] px-3 py-1 text-[#9299A6]">
              {bpm.toFixed(1)} BPM
            </span>
          )}
          {isMixing && (
            <span className="rounded-full border border-[#FF3D87]/40 bg-[#FF3D87]/10 px-3 py-1 font-medium text-[#FF3D87]">
              AutoMix Blending
            </span>
          )}
          <span className="rounded-full border border-[#272D38] bg-[#12151C] px-3 py-1 text-[#626B79]">
            RMS {Math.round(rmsAmplitude * 100)}%
          </span>
        </div>

        {/* Minimal controls */}
        <div className="mt-6 flex items-center justify-center gap-3">
          <button
            type="button"
            onClick={() => {
              if (isTauriRuntime()) void sanjeVibeApi.togglePlayPause();
            }}
            className="flex items-center gap-2 rounded-full bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] transition-colors hover:bg-[#3AB2E8]"
          >
            {isPlaying ? (
              <>
                <Pause className="h-3.5 w-3.5 fill-current" />
                Playing
              </>
            ) : (
              <>
                <Play className="h-3.5 w-3.5 fill-current" />
                Paused
              </>
            )}
          </button>
          <button
            type="button"
            onClick={() => {
              if (isTauriRuntime()) void sanjeVibeApi.nextTrack();
            }}
            className="flex items-center gap-1.5 rounded-full border border-[#272D38] bg-[#12151C] px-4 py-2 text-xs font-medium text-[#F1F2F5] transition-colors hover:bg-[#191E28]"
          >
            <SkipForward className="h-3.5 w-3.5" />
            Next Track
          </button>
        </div>
      </div>
    </div>
  );
}
