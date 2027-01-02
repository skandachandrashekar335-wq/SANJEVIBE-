// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Account-scoped feed cache keys, TTL staleness checks, and monotonic Home epoch guards.
//!
//! Ensures guest responses never overwrite authenticated feeds and stale async responses
//! from an earlier login/logout cycle are discarded cleanly.

pub const DEFAULT_FEED_CACHE_TTL_MS: u64 = 5 * 60 * 1000;

/// Builds an isolated feed cache key scoped to feed mode, account scope, and session state.
pub fn feed_cache_key(mode: &str, account_scope: Option<&str>, session_valid: bool) -> String {
    let scope = account_scope
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("guest");
    let auth_tag = if session_valid { "yt" } else { "local" };
    format!("{mode}:{scope}:{auth_tag}")
}

/// Returns `true` when a cached feed entry fetched at `fetched_at_ms` is still fresh at `now_ms`.
pub fn is_cache_fresh(fetched_at_ms: u64, now_ms: u64, ttl_ms: u64) -> bool {
    if now_ms < fetched_at_ms {
        return false;
    }
    now_ms.saturating_sub(fetched_at_ms) < ttl_ms
}

/// Monotonic epoch guard preventing out-of-order Home responses from clobbering newer state.
#[derive(Debug, Clone, Default)]
pub struct FeedEpochGuard {
    latest_epoch: u64,
    active_scope: String,
}

impl FeedEpochGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issues the next strictly increasing epoch for an outgoing feed request.
    pub fn begin_request(&mut self, scope: &str) -> u64 {
        self.latest_epoch = self.latest_epoch.saturating_add(1);
        self.active_scope = scope.trim().to_string();
        self.latest_epoch
    }

    /// Returns `true` only if `incoming_epoch` matches or supersedes the latest known epoch
    /// and (when provided) belongs to the active account scope.
    pub fn should_apply(&mut self, incoming_epoch: u64, incoming_scope: Option<&str>) -> bool {
        if incoming_epoch < self.latest_epoch {
            return false;
        }
        if let Some(scope) = incoming_scope.map(str::trim).filter(|s| !s.is_empty()) {
            if !self.active_scope.is_empty()
                && incoming_epoch == self.latest_epoch
                && scope != self.active_scope
            {
                return false;
            }
            self.active_scope = scope.to_string();
        }
        self.latest_epoch = incoming_epoch;
        true
    }

    pub fn current_epoch(&self) -> u64 {
        self.latest_epoch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_isolate_accounts_and_auth_states() {
        let guest = feed_cache_key("home", None, false);
        let acct_a = feed_cache_key("home", Some("hash_a"), true);
        let acct_b = feed_cache_key("home", Some("hash_b"), true);
        let explore_a = feed_cache_key("explore", Some("hash_a"), true);
        assert_eq!(guest, "home:guest:local");
        assert_ne!(guest, acct_a);
        assert_ne!(acct_a, acct_b);
        assert_ne!(acct_a, explore_a);
    }

    #[test]
    fn ttl_and_epoch_guard_reject_stale_responses() {
        assert!(is_cache_fresh(1_000, 1_500, 1_000));
        assert!(!is_cache_fresh(1_000, 2_000, 1_000));
        assert!(!is_cache_fresh(2_000, 1_000, 1_000));

        let mut guard = FeedEpochGuard::new();
        let e1 = guard.begin_request("guest");
        let e2 = guard.begin_request("acct_a");
        assert!(!guard.should_apply(e1, Some("guest")));
        assert!(guard.should_apply(e2, Some("acct_a")));
        assert!(!guard.should_apply(e2, Some("guest")));
        assert!(guard.should_apply(e2 + 1, Some("acct_b")));
        assert_eq!(guard.current_epoch(), e2 + 1);
    }
}
