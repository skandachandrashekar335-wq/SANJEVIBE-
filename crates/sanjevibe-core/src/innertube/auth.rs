use crate::innertube::client::parse_cookies;
use crate::models::LocalAuthState;

/// Extracts `SAPISID` (or `__Secure-3PAPISID`) from a raw browser cookie header string.
pub fn extract_sapisid(cookie_header: &str) -> Option<String> {
    let map = parse_cookies(cookie_header);
    map.get("SAPISID")
        .or_else(|| map.get("__Secure-3PAPISID"))
        .cloned()
        .filter(|s| !s.is_empty())
}

/// Validates and normalizes an optional local Google sign-in token bundle.
/// All authentication stays strictly on-device; zero tracking or third-party relays.
pub fn normalize_auth_state(mut state: LocalAuthState) -> LocalAuthState {
    if let Some(ref cookie) = state.cookie {
        let trimmed = cookie.trim().to_string();
        state.cookie = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }
    if state.cookie.is_none() {
        state.data_sync_id = None;
        state.account_name = None;
    }
    state
}
