import { useEffect, useState } from "react";
import type {
  PlaybackPhase,
  PlaybackStateEvent,
  PlaybackTelemetryEvent,
} from "./sanjevibe-api";

export interface PlaybackTelemetry {
  generation: number;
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
  positionSec: 0,
  durationSec: 0,
  rmsAmplitude: 0,
  beatPulse: 0,
  isPlaying: false,
  isMixing: false,
  bufferRatio: 0,
  phase: "idle",
};

/**
 * High-frequency telemetry store kept outside root React state so 10-15 Hz RMS,
 * beat-pulse, buffer ratio, and scrubber updates never re-render Sidebar, SearchBrowseView, or MixerPanel.
 * Guards against stale out-of-order generation events during rapid track switching.
 */
export function publishPlaybackTelemetry(
  state: PlaybackStateEvent | PlaybackTelemetryEvent
): void {
  const incomingGen = state.generation ?? 0;
  if (incomingGen > 0 && incomingGen < latest.generation) {
    return;
  }
  latest = {
    generation: Math.max(latest.generation, incomingGen),
    positionSec: state.positionSec,
    durationSec: state.durationSec,
    rmsAmplitude: state.rmsAmplitude,
    beatPulse: state.beatPulse,
    isPlaying: state.isPlaying,
    isMixing: state.isMixing,
    bufferRatio: state.bufferRatio ?? latest.bufferRatio,
    phase: state.phase ?? latest.phase,
  };
  for (const fn of listeners) {
    fn(latest);
  }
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
