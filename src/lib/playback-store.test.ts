// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import test from "node:test";
import {
  deriveTransportUiState,
  isCoarsePlaybackChanged,
} from "./playback-change.ts";
import {
  getPlaybackTelemetry,
  publishPlaybackTelemetry,
  resetPlaybackTelemetry,
  subscribeTelemetry,
} from "./playback-store.ts";
import type { PlaybackStateEvent, PlaybackTelemetryEvent } from "./sanjevibe-api";

function makeEvent(
  overrides: Partial<PlaybackTelemetryEvent> = {}
): PlaybackTelemetryEvent {
  return {
    generation: 0,
    seq: 0,
    coreEpoch: "epoch-a",
    positionSec: 0,
    durationSec: 180,
    rmsAmplitude: 0,
    beatPulse: 0,
    isPlaying: false,
    isMixing: false,
    bufferRatio: 0,
    phase: "idle",
    ...overrides,
  };
}

function makePlayback(
  overrides: Partial<PlaybackStateEvent> = {}
): PlaybackStateEvent {
  return {
    track: {
      id: "t1",
      title: "Song 1",
      artist: "Artist 1",
      thumbnail: null,
      duration: 210,
    },
    artworkUrl: null,
    isPlaying: false,
    isLoading: false,
    isMixing: false,
    positionSec: 0,
    durationSec: 0,
    bpm: null,
    beatConfidence: 0,
    rmsAmplitude: 0,
    beatPulse: 0,
    volume: 1,
    audioMode: "standard",
    automixEnabled: true,
    repeatMode: "off",
    shuffleEnabled: false,
    autoplaySimilarSongs: true,
    activePresetId: null,
    hasPreviousNormalProfile: false,
    queue: [],
    queueIndex: 0,
    manualQueue: [],
    autoplayFinding: false,
    error: null,
    ...overrides,
  };
}

test("resetPlaybackTelemetry clears stale values and sets duration/phase", () => {
  publishPlaybackTelemetry(
    makeEvent({
      generation: 3,
      seq: 7,
      coreEpoch: "epoch-reset",
      positionSec: 42,
      durationSec: 240,
      rmsAmplitude: 0.65,
      beatPulse: 0.9,
      isPlaying: true,
      isMixing: true,
      bufferRatio: 0.88,
      phase: "playing",
    })
  );

  resetPlaybackTelemetry(195, "resolving");
  const snap = getPlaybackTelemetry();
  assert.equal(snap.positionSec, 0);
  assert.equal(snap.durationSec, 195);
  assert.equal(snap.rmsAmplitude, 0);
  assert.equal(snap.beatPulse, 0);
  assert.equal(snap.isPlaying, false);
  assert.equal(snap.isMixing, false);
  assert.equal(snap.bufferRatio, 0);
  assert.equal(snap.phase, "resolving");
  assert.equal(snap.seq, 7);
  assert.equal(snap.generation, 3);

  // Older same-gen telemetry tick must be rejected after reset without generation.
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-reset",
      generation: 3,
      seq: 2,
      positionSec: 88,
      isPlaying: true,
      phase: "playing",
    })
  );
  assert.equal(getPlaybackTelemetry().positionSec, 0);

  resetPlaybackTelemetry(150, "buffering", 4);
  const withGen = getPlaybackTelemetry();
  assert.equal(withGen.generation, 4);
  assert.equal(withGen.durationSec, 150);
  assert.equal(withGen.phase, "buffering");
});

test("rejects generation === 0 bypass once a positive generation is seen", () => {
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-gen-bypass",
      generation: 5,
      seq: 2,
      positionSec: 30,
      isPlaying: true,
      phase: "playing",
    })
  );

  // Stale event with generation 0 (or omitted generation) must be rejected.
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-gen-bypass",
      generation: 0,
      seq: 99,
      positionSec: 0,
      isPlaying: false,
      phase: "idle",
    })
  );
  const after = getPlaybackTelemetry();
  assert.equal(after.generation, 5);
  assert.equal(after.seq, 2);
  assert.equal(after.positionSec, 30);
  assert.equal(after.isPlaying, true);
  assert.equal(after.phase, "playing");
});

test("enforces same-generation seq ordering", () => {
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-seq",
      generation: 10,
      seq: 5,
      positionSec: 15,
      isPlaying: true,
      phase: "playing",
    })
  );

  // Out-of-order older seq inside same generation must be ignored.
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-seq",
      generation: 10,
      seq: 3,
      positionSec: 9,
      isPlaying: false,
      phase: "paused",
    })
  );
  assert.equal(getPlaybackTelemetry().seq, 5);
  assert.equal(getPlaybackTelemetry().positionSec, 15);
  assert.equal(getPlaybackTelemetry().isPlaying, true);

  // Newer seq inside same generation is accepted.
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-seq",
      generation: 10,
      seq: 6,
      positionSec: 16,
      isPlaying: false,
      phase: "paused",
    })
  );
  assert.equal(getPlaybackTelemetry().seq, 6);
  assert.equal(getPlaybackTelemetry().positionSec, 16);
  assert.equal(getPlaybackTelemetry().phase, "paused");
});

test("cross-generation transition resets omitted optional fields", () => {
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-cross",
      generation: 20,
      seq: 8,
      bufferRatio: 0.92,
      phase: "playing",
      isPlaying: true,
    })
  );

  publishPlaybackTelemetry({
    coreEpoch: "epoch-cross",
    generation: 21,
    positionSec: 0,
    durationSec: 200,
    rmsAmplitude: 0,
    beatPulse: 0,
    isPlaying: false,
    isMixing: false,
  } as PlaybackStateEvent);

  const snap = getPlaybackTelemetry();
  assert.equal(snap.generation, 21);
  assert.equal(snap.seq, 0);
  assert.equal(snap.bufferRatio, 0);
  assert.equal(snap.phase, "idle");
});

test("coreEpoch change resets generation, seq, and optional fields", () => {
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "core-1",
      generation: 50,
      seq: 100,
      positionSec: 80,
      bufferRatio: 0.75,
      phase: "playing",
      isPlaying: true,
    })
  );

  publishPlaybackTelemetry({
    coreEpoch: "core-2",
    generation: 1,
    seq: 1,
    positionSec: 2,
    durationSec: 120,
    rmsAmplitude: 0.1,
    beatPulse: 0,
    isPlaying: false,
    isMixing: false,
  } as PlaybackStateEvent);

  const snap = getPlaybackTelemetry();
  assert.equal(snap.coreEpoch, "core-2");
  assert.equal(snap.generation, 1);
  assert.equal(snap.seq, 1);
  assert.equal(snap.positionSec, 2);
  assert.equal(snap.bufferRatio, 0);
  assert.equal(snap.phase, "idle");
});

test("skips notifying subscribers when incoming telemetry is unchanged", () => {
  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-noop",
      generation: 60,
      seq: 1,
      positionSec: 12,
      durationSec: 180,
      bufferRatio: 0.5,
      phase: "playing",
      isPlaying: true,
    })
  );

  let calls = 0;
  const unsub = subscribeTelemetry(() => {
    calls += 1;
  });
  assert.equal(calls, 1); // initial push

  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-noop",
      generation: 60,
      seq: 1,
      positionSec: 12,
      durationSec: 180,
      bufferRatio: 0.5,
      phase: "playing",
      isPlaying: true,
    })
  );
  assert.equal(calls, 1);

  publishPlaybackTelemetry(
    makeEvent({
      coreEpoch: "epoch-noop",
      generation: 60,
      seq: 2,
      positionSec: 13,
      durationSec: 180,
      bufferRatio: 0.5,
      phase: "playing",
      isPlaying: true,
    })
  );
  assert.equal(calls, 2);
  unsub();
});

test("deriveTransportUiState never reports playing during resolving/buffering/failed", () => {
  const stalePlayingTel = makeEvent({
    generation: 1,
    seq: 9,
    isPlaying: true,
    phase: "playing",
    positionSec: 55,
    durationSec: 200,
  });

  const resolving = deriveTransportUiState(
    makePlayback({
      generation: 2,
      isLoading: true,
      isPlaying: false,
      phase: "resolving",
      durationSec: 0,
    }),
    stalePlayingTel
  );
  assert.equal(resolving.isBusy, true);
  assert.equal(resolving.displayPlaying, false);
  assert.equal(resolving.statusLabel, "Loading track…");
  assert.equal(resolving.positionSec, 0);
  // Falls back to track.duration when telemetry is stale and playback.durationSec is 0
  assert.equal(resolving.durationSec, 210);

  const buffering = deriveTransportUiState(
    makePlayback({
      generation: 1,
      seq: 10,
      isPlaying: false,
      isLoading: false,
      phase: "buffering",
      durationSec: 190,
    }),
    stalePlayingTel
  );
  assert.equal(buffering.isBusy, true);
  assert.equal(buffering.displayPlaying, false);
  assert.equal(buffering.statusLabel, "Buffering…");

  const failed = deriveTransportUiState(
    makePlayback({
      generation: 1,
      seq: 1,
      isPlaying: false,
      isLoading: false,
      phase: "failed",
      error: "Stream unavailable",
    }),
    stalePlayingTel
  );
  assert.equal(failed.isFailed, true);
  assert.equal(failed.isBusy, false);
  assert.equal(failed.displayPlaying, false);
  assert.equal(failed.statusLabel, "Playback failed");
});

test("deriveTransportUiState applies unified duration fallback and freshness", () => {
  const fromTel = deriveTransportUiState(
    makePlayback({ generation: 2, seq: 1, durationSec: 180, isPlaying: false, phase: "paused" }),
    makeEvent({ generation: 2, seq: 5, durationSec: 185, isPlaying: true, phase: "playing", positionSec: 22 })
  );
  assert.equal(fromTel.durationSec, 185);
  assert.equal(fromTel.displayPlaying, true);
  assert.equal(fromTel.positionSec, 22);

  const fromPb = deriveTransportUiState(
    makePlayback({ generation: 2, seq: 1, durationSec: 180, isPlaying: true, phase: "playing" }),
    makeEvent({ generation: 2, seq: 1, durationSec: 0, isPlaying: true, phase: "playing", positionSec: 10 })
  );
  assert.equal(fromPb.durationSec, 180);

  const fromTrack = deriveTransportUiState(
    makePlayback({ generation: 2, seq: 1, durationSec: 0, isPlaying: true, phase: "playing" }),
    makeEvent({ generation: 2, seq: 1, durationSec: 0, isPlaying: true, phase: "playing", positionSec: 10 })
  );
  assert.equal(fromTrack.durationSec, 210);

  // isCoarsePlaybackChanged ignores pure seq ticks so root App does not re-render.
  const base = makePlayback({ generation: 2, seq: 1 });
  assert.equal(isCoarsePlaybackChanged(base, { ...base, seq: 2 }), false);

  // Stale same-gen telemetry (telSeq < pbSeq) must never override newer playback snapshot.
  const staleSameGen = deriveTransportUiState(
    makePlayback({ generation: 2, seq: 10, durationSec: 200, positionSec: 50, bufferRatio: 0.9, isPlaying: true, phase: "playing" }),
    makeEvent({ generation: 2, seq: 3, durationSec: 120, positionSec: 10, bufferRatio: 0.1, isPlaying: false, phase: "paused" })
  );
  assert.equal(staleSameGen.positionSec, 50);
  assert.equal(staleSameGen.durationSec, 200);
  assert.equal(staleSameGen.bufferRatio, 0.9);
  assert.equal(staleSameGen.displayPlaying, true);
});
