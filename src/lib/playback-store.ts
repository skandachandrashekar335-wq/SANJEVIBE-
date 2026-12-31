import { useEffect, useState } from "react";
import type {
  PlaybackPhase,
  PlaybackStateEvent,
  PlaybackTelemetryEvent,
} from "./sanjevibe-api";

export interface PlaybackTelemetry {
  generation: number;
  seq: number;
  coreEpoch: string;
  positionSec: number;
  durationSec: number;
  rmsAmplitude: number;
  beatPulse: number;
  isPlaying: boolean;
  isMixing: boolean;
  bufferRatio: number;
  phase: PlaybackPhase;
}

type Listener = (t: PlaybackTelemetry) => void;

const listeners = new Set<Listener>();
let latest: PlaybackTelemetry = {
  generation: 0,
  seq: 0,
  coreEpoch: "",
  positionSec: 0,
  durationSec: 0,
  rmsAmplitude: 0,
  beatPulse: 0,
  isPlaying: false,
  isMixing: false,
  bufferRatio: 0,
  phase: "idle",
};

function isTelemetryEqual(a: PlaybackTelemetry, b: PlaybackTelemetry): boolean {
  return (
    a.generation === b.generation &&
    a.seq === b.seq &&
    a.coreEpoch === b.coreEpoch &&
    a.positionSec === b.positionSec &&
    a.durationSec === b.durationSec &&
    a.rmsAmplitude === b.rmsAmplitude &&
    a.beatPulse === b.beatPulse &&
    a.isPlaying === b.isPlaying &&
    a.isMixing === b.isMixing &&
    a.bufferRatio === b.bufferRatio &&
    a.phase === b.phase
  );
}

function notifyListeners(): void {
  for (const fn of listeners) {
    fn(latest);
  }
}

/**
 * High-frequency telemetry store kept outside root React state so 10-15 Hz RMS,
 * beat-pulse, buffer ratio, and scrubber updates never re-render Sidebar, SearchBrowseView, or MixerPanel.
 * Guards against stale out-of-order generation/seq events and handles coreEpoch restarts cleanly.
 */
export function publishPlaybackTelemetry(
  state: PlaybackStateEvent | PlaybackTelemetryEvent
): void {
  const incomingEpoch = state.coreEpoch ?? "";
  const incomingGen = state.generation ?? 0;
  const incomingSeq = state.seq ?? 0;
  const epochChanged =
    Boolean(incomingEpoch) &&
    Boolean(latest.coreEpoch) &&
    incomingEpoch !== latest.coreEpoch;

  if (!epochChanged) {
    // Once a positive generation is seen, reject any lower generation (including 0).
    if (latest.generation > 0 && incomingGen < latest.generation) {
      return;
    }
    // Within the same generation, reject out-of-order sequence numbers.
    if (
      incomingGen === latest.generation &&
      incomingSeq > 0 &&
      latest.seq > 0 &&
      incomingSeq < latest.seq
    ) {
      return;
    }
  }

  const isNewGeneration = epochChanged || incomingGen > latest.generation;
  const next: PlaybackTelemetry = {
    generation: epochChanged
      ? incomingGen
      : Math.max(latest.generation, incomingGen),
    seq: isNewGeneration
      ? incomingSeq
      : incomingSeq > 0
        ? Math.max(latest.seq, incomingSeq)
        : latest.seq,
    coreEpoch: incomingEpoch || (epochChanged ? "" : latest.coreEpoch),
    positionSec: state.positionSec,
    durationSec: state.durationSec,
    rmsAmplitude: state.rmsAmplitude,
    beatPulse: state.beatPulse,
    isPlaying: state.isPlaying,
    isMixing: state.isMixing,
    bufferRatio: isNewGeneration
      ? (state.bufferRatio ?? 0)
      : (state.bufferRatio ?? latest.bufferRatio),
    phase: isNewGeneration
      ? (state.phase ?? "idle")
      : (state.phase ?? latest.phase),
  };

  if (isTelemetryEqual(latest, next)) {
    return;
  }

  latest = next;
  notifyListeners();
}

/**
 * Optimistically resets telemetry on track switches so UI never flashes stale
 * positions, beat pulses, or playing flags from the previous song.
 */
export function resetPlaybackTelemetry(
  durationSec: number,
  phase: PlaybackPhase = "resolving",
  generation?: number
): void {
  const nextGen = generation ?? latest.generation;
  const next: PlaybackTelemetry = {
    generation: nextGen,
    seq: generation === undefined || generation === latest.generation ? latest.seq : 0,
    coreEpoch: latest.coreEpoch,
    positionSec: 0,
    durationSec: Number.isFinite(durationSec) && durationSec > 0 ? durationSec : 0,
    rmsAmplitude: 0,
    beatPulse: 0,
    isPlaying: false,
    isMixing: false,
    bufferRatio: 0,
    phase,
  };
  if (isTelemetryEqual(latest, next)) {
    return;
  }
  latest = next;
  notifyListeners();
}

export function getPlaybackTelemetry(): PlaybackTelemetry {
  return latest;
}

export function getLatestTelemetry(): PlaybackTelemetry {
  return latest;
}

export function subscribeTelemetry(listener: Listener): () => void {
  listeners.add(listener);
  listener(latest);
  return () => {
    listeners.delete(listener);
  };
}

export function usePlaybackTelemetry(): PlaybackTelemetry {
  const [snap, setSnap] = useState<PlaybackTelemetry>(latest);
  useEffect(() => subscribeTelemetry(setSnap), []);
  return snap;
}
