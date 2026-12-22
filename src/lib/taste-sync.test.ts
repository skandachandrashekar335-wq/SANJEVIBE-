import assert from "node:assert/strict";
import test from "node:test";
import { mergeTastePreferences } from "./taste-sync.ts";

test("two-way taste preference merge keeps newer language list and era without resurrecting removed languages", () => {
  const local = {
    preferredLanguages: ["tamil"],
    eraPreference: "modern" as const,
    lockAutoplayLanguage: true,
    autoFollowSessionLanguage: true,
  };
  const remote = {
    preferredLanguages: ["english", "tamil"],
    eraPreference: "classic" as const,
    lockAutoplayLanguage: false,
    autoFollowSessionLanguage: true,
  };

  // Local is newer -> keeps Tamil-only + Modern + lock=true (doesn't resurrect removed English)
  const mergedLocalNewer = mergeTastePreferences(
    local,
    remote,
    "2026-12-22T12:00:00Z",
    "2026-12-22T10:00:00Z"
  );
  assert.deepEqual(mergedLocalNewer.preferredLanguages, ["tamil"]);
  assert.equal(mergedLocalNewer.eraPreference, "modern");
  assert.equal(mergedLocalNewer.lockAutoplayLanguage, true);

  // Remote is newer -> accepts remote preferences cleanly
  const mergedRemoteNewer = mergeTastePreferences(
    local,
    remote,
    "2026-12-22T09:00:00Z",
    "2026-12-22T12:30:00Z"
  );
  assert.deepEqual(mergedRemoteNewer.preferredLanguages, ["english", "tamil"]);
  assert.equal(mergedRemoteNewer.eraPreference, "classic");

  // Missing timestamps -> unions safely
  const mergedNoTs = mergeTastePreferences(local, remote, null, null);
  assert.deepEqual(mergedNoTs.preferredLanguages, ["tamil", "english"]);
});
