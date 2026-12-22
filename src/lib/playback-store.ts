import { useEffect, useState } from "react";
import type { PlaybackStateEvent } from "./sanjevibe-api";

export interface PlaybackTelemetry {
  positionSec: number;
  durationSec: number;
  rmsAmplitude: number;
  beatPulse: number;
  isPlaying: boolean;
  isMixing: boolean;
}

type Listener = (t: PlaybackTelemetry) => void;

const listeners = new Set<Listener>();
let latest: PlaybackTelemetry = {
  positionSec: 0,
  durationSec: 0,
  rmsAmplitude: 0,
  beatPulse: 0,
  isPlaying: false,
  isMixing: false,
};

/**
 * High-frequency telemetry store kept outside root React state so 15-30 Hz RMS,
 * beat-pulse, and scrubber updates never re-render Sidebar, SearchBrowseView, or MixerPanel.
 */
export function publishPlaybackTelemetry(state: PlaybackStateEvent): void {
  latest = {
    positionSec: state.positionSec,
    durationSec: state.durationSec,
    rmsAmplitude: state.rmsAmplitude,
    beatPulse: state.beatPulse,
    isPlaying: state.isPlaying,
    isMixing: state.isMixing,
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
