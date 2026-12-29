// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Canonical authentication error classification & silent token refresh policy.
//!
//! Guarantees:
//! - Only definitive revocation errors (`invalid_grant`, `user-disabled`, `user-not-found`,
//!   `user-token-expired`, `invalid-refresh-token`) clear cloud auth state.
//! - `permission-denied` / HTTP `403` is NEVER treated as revocation or session expiry.
//! - Transient `429`, `5xx`, network, and timeout failures never clear local auth or trigger
//!   Home banners.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthErrorClass {
    Unauthorized,
    DefinitiveRevocation,
    Transient,
    PermissionDenied,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefreshDecision {
    RetryWithForcedRefresh,
    RevokeSession,
    RethrowWithoutClearing,
}

/// Classifies an arbitrary Firebase / InnerTube / HTTP error into a safe handling bucket.
pub fn classify_auth_error(
    status: Option<u16>,
    code: Option<&str>,
    message: Option<&str>,
) -> AuthErrorClass {
    let code_l = code.unwrap_or_default().trim().to_lowercase();
    let msg_l = message.unwrap_or_default().trim().to_lowercase();

    // Never treat permission-denied / Firestore rule denial as unauthenticated or revoked.
    if code_l == "permission-denied" || msg_l.contains("insufficient permissions") {
        return AuthErrorClass::PermissionDenied;
    }

    if matches!(
        code_l.as_str(),
        "auth/user-disabled"
            | "auth/user-not-found"
            | "auth/user-token-expired"
            | "auth/invalid-refresh-token"
    ) || msg_l.contains("invalid_grant")
        || msg_l.contains("user-disabled")
        || msg_l.contains("user-not-found")
        || msg_l.contains("user-token-expired")
        || msg_l.contains("token_expired")
    {
        return AuthErrorClass::DefinitiveRevocation;
    }

    if status == Some(401)
        || code_l == "unauthenticated"
        || code_l == "auth/id-token-expired"
        || msg_l.contains("unauthenticated")
        || msg_l.contains("id token expired")
        || msg_l.contains("id-token-expired")
        || msg_l.contains("status 401")
    {
        return AuthErrorClass::Unauthorized;
    }

    if status == Some(429)
        || status.is_some_and(|s| (500..=599).contains(&s))
        || matches!(
            code_l.as_str(),
            "unavailable"
                | "resource-exhausted"
                | "deadline-exceeded"
                | "auth/network-request-failed"
                | "auth/too-many-requests"
        )
        || msg_l.contains("network")
        || msg_l.contains("timeout")
        || msg_l.contains("rate limit")
    {
        return AuthErrorClass::Transient;
    }

    AuthErrorClass::Other
}

/// Decides what the silent token-refresh coordinator should do on a failed call.
pub fn decide_refresh_action(
    status: Option<u16>,
    code: Option<&str>,
    message: Option<&str>,
    already_retried: bool,
) -> RefreshDecision {
    match classify_auth_error(status, code, message) {
        AuthErrorClass::DefinitiveRevocation => RefreshDecision::RevokeSession,
        AuthErrorClass::Unauthorized if !already_retried => RefreshDecision::RetryWithForcedRefresh,
        _ => RefreshDecision::RethrowWithoutClearing,
    }
}

/// Exponential backoff policy for silent background cookie/token refresh attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryBackoffPolicy {
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
    pub max_attempts: u32,
}

impl Default for RetryBackoffPolicy {
    fn default() -> Self {
        Self {
            base_delay_ms: 150,
            max_delay_ms: 60_000,
            max_attempts: 5,
        }
    }
}

impl RetryBackoffPolicy {
    /// Returns the retry delay in milliseconds for 0-indexed `attempt`, capped at `max_delay_ms`.
    pub fn delay_for_attempt(&self, attempt: u32) -> u64 {
        let shift = attempt.min(20);
        let mult = 1_u64.checked_shl(shift).unwrap_or(u64::MAX);
        self.base_delay_ms
            .saturating_mul(mult)
            .min(self.max_delay_ms)
    }

    /// Whether another silent retry is permitted after `failures` consecutive failures.
    pub fn should_retry(&self, failures: u32) -> bool {
        failures < self.max_attempts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_denied_is_never_unauthorized_or_revoked() {
        assert_eq!(
            classify_auth_error(
                Some(403),
                Some("permission-denied"),
                Some("Missing or insufficient permissions")
            ),
            AuthErrorClass::PermissionDenied
        );
        assert_eq!(
            decide_refresh_action(Some(403), Some("permission-denied"), None, false),
            RefreshDecision::RethrowWithoutClearing
        );
    }

    #[test]
    fn unauthorized_retries_once_and_only_revocation_clears_session() {
        assert_eq!(
            decide_refresh_action(
                Some(401),
                Some("unauthenticated"),
                Some("Request failed with status 401"),
                false
            ),
            RefreshDecision::RetryWithForcedRefresh
        );
        assert_eq!(
            decide_refresh_action(Some(401), Some("unauthenticated"), None, true),
            RefreshDecision::RethrowWithoutClearing
        );
        assert_eq!(
            decide_refresh_action(
                None,
                None,
                Some("invalid_grant: refresh token revoked"),
                false
            ),
            RefreshDecision::RevokeSession
        );
        assert_eq!(
            decide_refresh_action(
                Some(429),
                Some("resource-exhausted"),
                Some("rate limit"),
                false
            ),
            RefreshDecision::RethrowWithoutClearing
        );
    }

    #[test]
    fn backoff_policy_doubles_and_caps_cleanly() {
        let p = RetryBackoffPolicy::default();
        assert_eq!(p.delay_for_attempt(0), 150);
        assert_eq!(p.delay_for_attempt(1), 300);
        assert_eq!(p.delay_for_attempt(2), 600);
        assert_eq!(p.delay_for_attempt(20), 60_000);
        assert!(p.should_retry(4));
        assert!(!p.should_retry(5));
    }
}
