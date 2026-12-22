import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { withSilentIdTokenRefresh } from "./auth-refresh.ts";

test("withSilentIdTokenRefresh returns result without forcing refresh when valid", async () => {
  const forceCalls: boolean[] = [];
  const result = await withSilentIdTokenRefresh({
    getIdToken: async (force) => {
      forceCalls.push(force);
      return force ? "fresh-token" : "cached-token";
    },
    operation: async (token) => `ok:${token}`,
    retryDelayMs: 0,
  });
  assert.equal(result, "ok:cached-token");
  assert.deepEqual(forceCalls, [false]);
});

test("withSilentIdTokenRefresh forces one silent refresh and retries on 401", async () => {
  const forceCalls: boolean[] = [];
  let attempts = 0;
  let revoked = false;
  const result = await withSilentIdTokenRefresh({
    getIdToken: async (force) => {
      forceCalls.push(force);
      return force ? "fresh-token" : "expired-token";
    },
    operation: async (token) => {
      attempts += 1;
      if (attempts === 1) {
        const err = Object.assign(new Error("Request failed with status 401"), {
          status: 401,
          code: "unauthenticated",
        });
        throw err;
      }
      return `retried:${token}`;
    },
    onRevoked: () => {
      revoked = true;
    },
    retryDelayMs: 0,
  });
  assert.equal(result, "retried:fresh-token");
  assert.deepEqual(forceCalls, [false, true]);
  assert.equal(attempts, 2);
  assert.equal(revoked, false);
});

test("withSilentIdTokenRefresh does not clear auth on transient network or 429 errors", async () => {
  let revoked = false;
  await assert.rejects(
    () =>
      withSilentIdTokenRefresh({
        getIdToken: async () => "cached-token",
        operation: async () => {
          throw Object.assign(new Error("rate limit exceeded"), {
            status: 429,
            code: "resource-exhausted",
          });
        },
        onRevoked: () => {
          revoked = true;
        },
        retryDelayMs: 0,
      }),
    /rate limit/
  );
  assert.equal(revoked, false);
});

test("withSilentIdTokenRefresh calls onRevoked only on definitive invalid_grant revocation", async () => {
  let revoked = false;
  await assert.rejects(
    () =>
      withSilentIdTokenRefresh({
        getIdToken: async (force) => {
          if (force) {
            throw new Error("invalid_grant: refresh token revoked");
          }
          return "stale-token";
        },
        operation: async () => {
          throw Object.assign(new Error("unauthenticated"), { status: 401 });
        },
        onRevoked: () => {
          revoked = true;
        },
        retryDelayMs: 0,
      }),
    /invalid_grant/
  );
  assert.equal(revoked, true);
});

test("withSilentIdTokenRefresh does not treat permission-denied as unauthenticated or revoked", async () => {
  const forceCalls: boolean[] = [];
  let revoked = false;
  await assert.rejects(
    () =>
      withSilentIdTokenRefresh({
        getIdToken: async (force) => {
          forceCalls.push(force);
          return "valid-token";
        },
        operation: async () => {
          throw Object.assign(new Error("Missing or insufficient permissions"), {
            status: 403,
            code: "permission-denied",
          });
        },
        onRevoked: () => {
          revoked = true;
        },
        retryDelayMs: 0,
      }),
    /insufficient permissions/
  );
  assert.deepEqual(forceCalls, [false]);
  assert.equal(revoked, false);
});

test("Home and mobile components contain zero session-expiry or reconnect pills", () => {
  const root = path.resolve(import.meta.dirname, "..", "..");
  const searchBrowse = fs.readFileSync(
    path.join(root, "src/components/SearchBrowseView.tsx"),
    "utf8"
  );
  assert.equal(searchBrowse.includes("Session expired · Reconnect"), false);
  assert.equal(searchBrowse.includes("Auth issue · Reconnect"), false);
  assert.equal(
    searchBrowse.includes("Reconnect YouTube Music Taste Sync"),
    false
  );

  const mobileDir = path.join(root, "src/components/mobile");
  for (const file of fs.readdirSync(mobileDir)) {
    if (!file.endsWith(".tsx")) continue;
    const content = fs.readFileSync(path.join(mobileDir, file), "utf8");
    assert.equal(
      content.includes("Session expired"),
      false,
      `${file} should not show Session expired badge`
    );
    assert.equal(
      content.includes("Reconnect YouTube Music"),
      false,
      `${file} should not show Reconnect badge`
    );
  }
});
