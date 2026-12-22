/**
 * Pure, zero-dependency silent ID token refresh helper for Firebase Auth / Firestore calls.
 *
 * Guarantees:
 * - Always obtains an up-to-date ID token before invoking an authenticated operation.
 * - On `401` / `unauthenticated` / `auth/id-token-expired`, performs ONE forced silent token
 *   refresh and retries once with a brief backoff.
 * - Never marks a session expired/revoked on transient network failures, timeouts, 5xx, or 429.
 * - Calls `onRevoked` only when the refresh token itself is definitively revoked
 *   (`invalid_grant`, `auth/user-disabled`, `auth/user-not-found`, `auth/user-token-expired`).
 */

export interface SilentRefreshOptions<T> {
  getIdToken: (forceRefresh: boolean) => Promise<string | null>;
  operation: (idToken: string | null) => Promise<T>;
  onRevoked?: () => void | Promise<void>;
  retryDelayMs?: number;
}

export function isAuthUnauthorizedError(err: unknown): boolean {
  if (!err || typeof err !== "object") {
    return typeof err === "string" && /\b(401|unauthenticated|id-token-expired)\b/i.test(err);
  }
  const e = err as { code?: unknown; status?: unknown; message?: unknown };
  const code = String(e.code ?? "").toLowerCase();
  const status = Number(e.status ?? 0);
  const msg = String(e.message ?? "").toLowerCase();
  return (
    status === 401 ||
    code === "unauthenticated" ||
    code === "auth/id-token-expired" ||
    msg.includes("401") ||
    msg.includes("unauthenticated") ||
    msg.includes("id token expired") ||
    msg.includes("id-token-expired")
  );
}

export function isDefinitiveRevocationError(err: unknown): boolean {
  if (!err || typeof err !== "object") {
    return typeof err === "string" && /\b(invalid_grant|user-disabled|user-not-found|user-token-expired)\b/i.test(err);
  }
  const e = err as { code?: unknown; message?: unknown };
  const code = String(e.code ?? "").toLowerCase();
  const msg = String(e.message ?? "").toLowerCase();
  return (
    code === "auth/user-disabled" ||
    code === "auth/user-not-found" ||
    code === "auth/user-token-expired" ||
    code === "auth/invalid-refresh-token" ||
    msg.includes("invalid_grant") ||
    msg.includes("user-disabled") ||
    msg.includes("user-not-found") ||
    msg.includes("user-token-expired") ||
    msg.includes("token_expired")
  );
}

export function isTransientError(err: unknown): boolean {
  if (!err || typeof err !== "object") return false;
  const e = err as { code?: unknown; status?: unknown; message?: unknown };
  const code = String(e.code ?? "").toLowerCase();
  const status = Number(e.status ?? 0);
  const msg = String(e.message ?? "").toLowerCase();
  return (
    status === 429 ||
    (status >= 500 && status <= 599) ||
    code === "unavailable" ||
    code === "resource-exhausted" ||
    code === "deadline-exceeded" ||
    code === "auth/network-request-failed" ||
    code === "auth/too-many-requests" ||
    msg.includes("network") ||
    msg.includes("timeout") ||
    msg.includes("rate limit")
  );
}

function sleep(ms: number): Promise<void> {
  if (ms <= 0) return Promise.resolve();
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export async function withSilentIdTokenRefresh<T>(
  opts: SilentRefreshOptions<T>
): Promise<T> {
  const delayMs = opts.retryDelayMs ?? 150;
  let token: string | null = null;
  try {
    token = await opts.getIdToken(false);
  } catch (err) {
    if (isDefinitiveRevocationError(err)) {
      await opts.onRevoked?.();
      throw err;
    }
    // Transient token fetch failure — proceed or rethrow without clearing auth
    if (!isTransientError(err)) {
      throw err;
    }
    token = null;
  }

  try {
    return await opts.operation(token);
  } catch (firstErr) {
    if (isDefinitiveRevocationError(firstErr)) {
      await opts.onRevoked?.();
      throw firstErr;
    }
    if (!isAuthUnauthorizedError(firstErr)) {
      throw firstErr;
    }
    await sleep(delayMs);
    let refreshed: string | null = null;
    try {
      refreshed = await opts.getIdToken(true);
    } catch (refreshErr) {
      if (isDefinitiveRevocationError(refreshErr)) {
        await opts.onRevoked?.();
      }
      throw refreshErr;
    }
    return await opts.operation(refreshed);
  }
}
