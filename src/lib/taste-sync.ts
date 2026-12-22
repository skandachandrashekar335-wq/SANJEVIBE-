// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import type { TastePreferences } from "./sanjevibe-api";

export interface TimestampedTastePrefs {
  prefs: TastePreferences;
  updatedAt: string;
}

/**
 * Bidirectional non-destructive merge of local and remote `TastePreferences`:
 * - Unions preferred languages (lowercased, deduplicated, preserving order).
 * - Keeps the newer side's `eraPreference`, `lockAutoplayLanguage`, and `autoFollowSessionLanguage`
 *   so pulling from Firestore never clobbers newer local edits.
 */
export function mergeTastePreferences(
  local: TastePreferences,
  remote: TastePreferences | null,
  localUpdatedAt: string | null,
  remoteUpdatedAt: string | null
): TastePreferences {
  if (!remote) return local;

  const localMs = localUpdatedAt ? Date.parse(localUpdatedAt) : 0;
  const remoteMs = remoteUpdatedAt ? Date.parse(remoteUpdatedAt) : 0;
  const localValid = Number.isFinite(localMs) && localMs > 0;
  const remoteValid = Number.isFinite(remoteMs) && remoteMs > 0;
  const preferRemote = remoteValid && (!localValid || remoteMs > localMs);
  const winner = preferRemote ? remote : local;

  // Prefer the newer side's language list when timestamps differ so removing a language on one
  // device doesn't get resurrected by the older device; union only when timestamps are missing/equal.
  let mergedLanguages: string[];
  if (localValid && remoteValid && localMs !== remoteMs) {
    mergedLanguages = Array.from(
      new Set(winner.preferredLanguages.map((l) => l.trim().toLowerCase()).filter(Boolean))
    );
  } else {
    const langSet = new Set<string>();
    mergedLanguages = [];
    for (const raw of [...local.preferredLanguages, ...remote.preferredLanguages]) {
      const clean = raw.trim().toLowerCase();
      if (clean && !langSet.has(clean)) {
        langSet.add(clean);
        mergedLanguages.push(clean);
      }
    }
  }

  return {
    preferredLanguages: mergedLanguages,
    eraPreference: winner.eraPreference,
    lockAutoplayLanguage: winner.lockAutoplayLanguage,
    autoFollowSessionLanguage: winner.autoFollowSessionLanguage,
  };
}
