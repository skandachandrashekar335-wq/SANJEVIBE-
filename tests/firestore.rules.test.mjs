// SPDX-License-Identifier: GPL-3.0-only
// Synthetic Firestore security rules verification against an isolated demo emulator project.
// Never connects to production Firebase or real user accounts.

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test, { after, before, beforeEach } from "node:test";
import {
  assertFails,
  assertSucceeds,
  initializeTestEnvironment,
} from "@firebase/rules-unit-testing";
import { deleteDoc, doc, getDoc, setDoc } from "firebase/firestore";

let testEnv;

function validProfilePayload(overrides = {}) {
  return {
    version: 1,
    updatedAt: "2026-12-27T00:00:00.000Z",
    trackCount: 2,
    likedCount: 1,
    playlistCount: 1,
    presetCount: 0,
    backupJson: JSON.stringify({
      version: 1,
      exported: "2026-12-27T00:00:00.000Z",
      tracks: [],
      playlists: [],
      mixerPresets: [],
      studioPresets: [],
    }),
    ...overrides,
  };
}

before(async () => {
  const rules = fs.readFileSync(path.resolve("firestore.rules"), "utf8");
  testEnv = await initializeTestEnvironment({
    projectId: "demo-sanjevibe",
    firestore: {
      rules,
      host: "127.0.0.1",
      port: 8080,
    },
  });
});

beforeEach(async () => {
  await testEnv.clearFirestore();
});

after(async () => {
  if (testEnv) await testEnv.cleanup();
});

test("rejects guest (unauthenticated) read, create, and delete", async () => {
  const guestDb = testEnv.unauthenticatedContext().firestore();
  const ref = doc(guestDb, "users", "userA", "taste", "profile");
  await assertFails(getDoc(ref));
  await assertFails(setDoc(ref, validProfilePayload()));
  await assertFails(deleteDoc(ref));
});

test("allows owner read, create, update, preference sync, and delete on profile doc", async () => {
  const dbA = testEnv.authenticatedContext("userA").firestore();
  const refA = doc(dbA, "users", "userA", "taste", "profile");
  await assertSucceeds(setDoc(refA, validProfilePayload()));
  const snap = await assertSucceeds(getDoc(refA));
  assert.equal(snap.exists(), true);

  await assertSucceeds(
    setDoc(
      refA,
      validProfilePayload({
        tastePreferencesJson: JSON.stringify({
          preferredLanguages: ["tamil", "english"],
          eraPreference: "modern",
          lockAutoplayLanguage: true,
          autoFollowSessionLanguage: true,
        }),
      })
    )
  );
  await assertSucceeds(deleteDoc(refA));
});

test("blocks cross-account read, write, and delete between User A and User B", async () => {
  const dbA = testEnv.authenticatedContext("userA").firestore();
  const dbB = testEnv.authenticatedContext("userB").firestore();
  const refA = doc(dbA, "users", "userA", "taste", "profile");
  await assertSucceeds(setDoc(refA, validProfilePayload()));

  const refAAsB = doc(dbB, "users", "userA", "taste", "profile");
  await assertFails(getDoc(refAAsB));
  await assertFails(setDoc(refAAsB, validProfilePayload({ trackCount: 99 })));
  await assertFails(deleteDoc(refAAsB));
});

test("rejects invalid document paths and unexpected docIds", async () => {
  const dbA = testEnv.authenticatedContext("userA").firestore();
  await assertFails(
    setDoc(doc(dbA, "users", "userA", "taste", "other"), validProfilePayload())
  );
  await assertFails(
    setDoc(doc(dbA, "users", "userA", "secrets", "profile"), validProfilePayload())
  );
  await assertFails(setDoc(doc(dbA, "public", "item"), { hello: "world" }));
});

test("rejects invalid field types, missing fields, and unexpected extra fields", async () => {
  const dbA = testEnv.authenticatedContext("userA").firestore();
  const refA = doc(dbA, "users", "userA", "taste", "profile");

  await assertFails(setDoc(refA, validProfilePayload({ version: "1" })));
  await assertFails(setDoc(refA, validProfilePayload({ trackCount: -1 })));
  await assertFails(setDoc(refA, validProfilePayload({ trackCount: 50001 })));
  await assertFails(setDoc(refA, validProfilePayload({ extraField: "nope" })));
  const missingBackup = validProfilePayload();
  delete missingBackup.backupJson;
  await assertFails(setDoc(refA, missingBackup));
});

test("rejects oversized backupJson and tastePreferencesJson documents", async () => {
  const dbA = testEnv.authenticatedContext("userA").firestore();
  const refA = doc(dbA, "users", "userA", "taste", "profile");

  await assertFails(
    setDoc(refA, validProfilePayload({ backupJson: "x".repeat(950001) }))
  );
  await assertFails(
    setDoc(
      refA,
      validProfilePayload({ tastePreferencesJson: "x".repeat(16385) })
    )
  );
});
