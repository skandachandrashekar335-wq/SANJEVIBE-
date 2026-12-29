// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import type { PlaybackStateEvent } from "./sanjevibe-api";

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
