import { Pause, Play, SkipForward, X } from "lucide-react";
import { memo, useEffect, useRef } from "react";
import {
  getLatestTelemetry,
  usePlaybackTelemetry,
} from "../lib/playback-store";
import {
  formatTime,
  isTauriRuntime,
  sanjeVibeApi,
  type Song,
} from "../lib/sanjevibe-api";
import { ArtworkImage } from "./ArtworkImage";

interface VinylDisplayProps {
  track: Song | null;
  artworkUrl: string | null;
  bpm: number | null;
}

export const VinylDisplay = memo(function VinylDisplay({
  track,
  artworkUrl,
  bpm,
}: VinylDisplayProps) {
  const angleRef = useRef(0);
  const discRef = useRef<HTMLDivElement | null>(null);
  const beatRingRef = useRef<HTMLDivElement | null>(null);
  const rmsRingRef = useRef<HTMLDivElement | null>(null);
  const lastTsRef = useRef<number | null>(null);

  // Continuous 60/120fps RAF loop reading latest telemetry directly from external store
  // without restarting RAF or triggering full component re-renders on every RMS packet.
  useEffect(() => {
    let rafId = 0;
    const tick = (ts: number) => {
      const { isPlaying, rmsAmplitude, beatPulse } = getLatestTelemetry();
      if (lastTsRef.current !== null && isPlaying) {
        const dt = Math.min(0.05, (ts - lastTsRef.current) / 1000);
        const speed = 42 + rmsAmplitude * 16;
        angleRef.current = (angleRef.current + speed * dt) % 360;
      }
      if (discRef.current) {
        const scale = 1 + beatPulse * 0.014 + rmsAmplitude * 0.018;
        discRef.current.style.transform = `rotate(${angleRef.current.toFixed(2)}deg) scale(${scale.toFixed(4)})`;
      }
      if (beatRingRef.current) {
        const beatScale = 1.07 + beatPulse * 0.12;
        beatRingRef.current.style.transform = `scale(${beatScale.toFixed(3)})`;
        beatRingRef.current.style.borderColor = `rgba(255, 61, 135, ${(0.14 + beatPulse * 0.55).toFixed(2)})`;
      }
      if (rmsRingRef.current) {
        const ampScale = 1.03 + rmsAmplitude * 0.14;
        rmsRingRef.current.style.transform = `scale(${ampScale.toFixed(3)})`;
        rmsRingRef.current.style.borderColor = `rgba(38, 159, 214, ${(0.2 + rmsAmplitude * 0.65).toFixed(2)})`;
      }
      lastTsRef.current = ts;
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, []);

  const artSrc = artworkUrl || track?.thumbnail || null;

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
      <div className="relative z-10 flex h-[360px] w-[360px] items-center justify-center sm:h-[460px] sm:w-[460px]">
        {/* Neon Rose beat-pulse ring */}
        <div
          ref={beatRingRef}
          className="pointer-events-none absolute inset-0 rounded-full border will-change-transform"
          style={{ borderColor: "rgba(255, 61, 135, 0.14)" }}
        />
        {/* Cerulean RMS amplitude ring */}
        <div
          ref={rmsRingRef}
          className="pointer-events-none absolute inset-3 rounded-full border will-change-transform"
          style={{ borderColor: "rgba(38, 159, 214, 0.2)" }}
        />

        {/* Spinning vinyl platter */}
        <div
          ref={discRef}
          className="relative flex h-[300px] w-[300px] items-center justify-center rounded-full border border-[#272D38] shadow-2xl will-change-transform sm:h-[380px] sm:w-[380px]"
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

          {/* Album art center label (high-DPI crisp 1200px artwork) */}
          <div className="relative h-36 w-36 overflow-hidden rounded-full border-4 border-[#07080B] bg-[#12151C] shadow-lg sm:h-48 sm:w-48">
            <ArtworkImage
              src={artSrc}
              videoId={track?.id}
              size={1200}
              alt={track?.title ?? "SanjeVibe album artwork"}
              className="h-full w-full object-cover"
              style={{ imageRendering: "auto" }}
            />
            {/* Spindle hole */}
            <div className="absolute top-1/2 left-1/2 h-4 w-4 -translate-x-1/2 -translate-y-1/2 rounded-full border border-[#272D38] bg-[#07080B]" />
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

        <VinylTelemetryFooter bpm={bpm} fallbackDuration={track?.duration ?? 0} />
      </div>
    </div>
  );
});

const VinylTelemetryFooter = memo(function VinylTelemetryFooter({
  bpm,
  fallbackDuration,
}: {
  bpm: number | null;
  fallbackDuration: number;
}) {
  const { positionSec, durationSec, rmsAmplitude, isPlaying, isMixing } =
    usePlaybackTelemetry();
  const effectiveDuration = durationSec > 0 ? durationSec : fallbackDuration;
  const progressPct =
    effectiveDuration > 0
      ? Math.min(100, (positionSec / effectiveDuration) * 100)
      : 0;

  return (
    <>
      <div className="mt-5 flex items-center justify-center gap-4 text-xs tabular-nums text-[#626B79]">
        <span>{formatTime(positionSec)}</span>
        <div className="h-1 w-48 overflow-hidden rounded-full bg-[#191E28]">
          <div
            className="h-full bg-[#269FD6] transition-[width] duration-150"
            style={{ width: `${progressPct}%` }}
          />
        </div>
        <span>{formatTime(effectiveDuration)}</span>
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
    </>
  );
});
