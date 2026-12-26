// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import test from "node:test";
import { isCoarsePlaybackChanged } from "./playback-change.ts";
import type { PlaybackStateEvent } from "./sanjevibe-api";

const current = {
  queue: [{ id: "now" }, { id: "one" }, { id: "two" }],
  queueIndex: 0,
  manualQueue: [],
  durationSec: 200,
  beatConfidence: 0.8,
  volume: 0.5,
  mixSourceLabel: "Building mix...",
} as unknown as PlaybackStateEvent;

test("same-length reranking refreshes upcoming songs without changing the current song", () => {
  const [now, one, two] = current.queue;
  assert.equal(isCoarsePlaybackChanged(current, { ...current, queue: [now, two, one] }), true);
  assert.equal(isCoarsePlaybackChanged(current, structuredClone(current)), false);
});

test("late Mix status updates render even when no new songs are available", () => {
  assert.equal(isCoarsePlaybackChanged(current, {
    ...current, mixSourceLabel: "No new recommendations",
  }), true);
  assert.equal(isCoarsePlaybackChanged(current, { ...current, positionSec: 12 }), false);
});
