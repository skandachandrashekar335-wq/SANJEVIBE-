// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import type {
  PlaybackPhase,
  PlaybackStateEvent,
  PlaybackTelemetryEvent,
} from "./sanjevibe-api";

export interface TransportUiState {
  phase: PlaybackPhase;
  isBusy: boolean;
  isFailed: boolean;
  displayPlaying: boolean;
  isMixing: boolean;
  positionSec: number;
  durationSec: number;
  bufferRatio: number;
  statusLabel: string | null;
}

const BUSY_PHASES: ReadonlySet<PlaybackPhase> = new Set([
  "resolving",
  "connecting",
  "buffering",
  "recovering",
  "seeking",
]);

function phaseStatusLabel(phase: PlaybackPhase, isLoading: boolean): string | null {
  switch (phase) {
    case "resolving":
      return "Loading track…";
    case "connecting":
      return "Connecting…";
    case "buffering":
      return "Buffering…";
    case "recovering":
      return "Reconnecting…";
    case "seeking":
      return "Seeking…";
    case "transitioning":
      return "Mixing…";
    case "failed":
      return "Playback failed";
    default:
      return isLoading ? "Loading…" : null;
  }
}

export function deriveTransportUiState(
  playback: PlaybackStateEvent,
  telemetry: PlaybackTelemetryEvent
): TransportUiState {
  const pbGen = playback.generation ?? 0;
  const telGen = telemetry.generation ?? 0;
  const pbSeq = playback.seq ?? 0;
  const telSeq = telemetry.seq ?? 0;
  const telStaleGen =
    telGen < pbGen || (telGen === pbGen && telSeq < pbSeq);
  const telemetryIsFresher =
    telGen > pbGen || (telGen === pbGen && telSeq > pbSeq);

  const pbPhase: PlaybackPhase =
    playback.phase ?? (playback.error ? "failed" : playback.isLoading ? "resolving" : playback.isPlaying ? "playing" : "idle");
  const telPhase: PlaybackPhase = telemetry.phase ?? "idle";
  const phase: PlaybackPhase = telemetryIsFresher ? telPhase : pbPhase;

  const isFailed = phase === "failed" || Boolean(playback.error);
  const isBusy = !isFailed && (BUSY_PHASES.has(phase) || Boolean(playback.isLoading));
  const fresherPlaying = telemetryIsFresher
    ? telemetry.isPlaying
    : playback.isPlaying;
  const displayPlaying = !isBusy && !isFailed && Boolean(fresherPlaying);

  const telDuration = telStaleGen ? 0 : telemetry.durationSec;
  const durationSec =
    telDuration > 0
      ? telDuration
      : playback.durationSec > 0
        ? playback.durationSec
        : (playback.track?.duration ?? 0);

  const rawPos = telStaleGen ? playback.positionSec : telemetry.positionSec;
  const positionSec =
    Number.isFinite(rawPos) && rawPos >= 0
      ? durationSec > 0
        ? Math.min(durationSec, rawPos)
        : rawPos
      : 0;

  const isMixing =
    !isFailed &&
    (telemetryIsFresher
      ? telemetry.isMixing
      : telStaleGen
        ? playback.isMixing
        : playback.isMixing);

  const bufferRatio = telStaleGen
    ? (playback.bufferRatio ?? 0)
    : (telemetry.bufferRatio ?? playback.bufferRatio ?? 0);

  const statusLabel = isFailed
    ? "Playback failed"
    : phaseStatusLabel(phase, Boolean(playback.isLoading));

  return {
    phase,
    isBusy,
    isFailed,
    displayPlaying,
    isMixing,
    positionSec,
    durationSec,
    bufferRatio,
    statusLabel,
  };
}

export function isCoarsePlaybackChanged(
  prev: PlaybackStateEvent,
  next: PlaybackStateEvent
): boolean {
  return (
    prev.track?.id !== next.track?.id ||
    prev.artworkUrl !== next.artworkUrl ||
    prev.isPlaying !== next.isPlaying ||
    prev.isLoading !== next.isLoading ||
    prev.isMixing !== next.isMixing ||
    Math.round(prev.durationSec * 10) !== Math.round(next.durationSec * 10) ||
    (prev.bpm === null) !== (next.bpm === null) ||
    Math.round((prev.bpm ?? 0) * 10) !== Math.round((next.bpm ?? 0) * 10) ||
    Math.round(prev.beatConfidence * 100) !== Math.round(next.beatConfidence * 100) ||
    Math.round(prev.volume * 100) !== Math.round(next.volume * 100) ||
    prev.audioMode !== next.audioMode ||
    prev.automixEnabled !== next.automixEnabled ||
    prev.repeatMode !== next.repeatMode ||
    prev.shuffleEnabled !== next.shuffleEnabled ||
    prev.autoplaySimilarSongs !== next.autoplaySimilarSongs ||
    prev.activePresetId !== next.activePresetId ||
    prev.hasPreviousNormalProfile !== next.hasPreviousNormalProfile ||
    prev.queue.length !== next.queue.length ||
    prev.queueIndex !== next.queueIndex ||
    prev.queue.some((song, i) => song.id !== next.queue[i]?.id) ||
    prev.mixTitle !== next.mixTitle ||
    prev.mixSubtitle !== next.mixSubtitle ||
    prev.mixSourceLabel !== next.mixSourceLabel ||
    prev.manualQueue.length !== next.manualQueue.length ||
    prev.manualQueue.some((s, i) => s.id !== next.manualQueue[i]?.id) ||
    prev.autoplayFinding !== next.autoplayFinding ||
    prev.phase !== next.phase ||
    prev.generation !== next.generation ||
    prev.error !== next.error
  );
}
