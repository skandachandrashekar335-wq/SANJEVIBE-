use crate::innertube::client::parse_cookies;
use crate::models::LocalAuthState;
use serde_json::Value;

#[cfg(all(not(test), not(target_os = "android")))]
const KEYRING_SERVICE: &str = "com.sanjevibe.app";
#[cfg(all(not(test), not(target_os = "android")))]
const KEYRING_ACCOUNT: &str = "ytmusic-innertube-auth";

/// Extracts `SAPISID` (or `__Secure-3PAPISID` / `__Secure-1PAPISID`) from a raw cookie header.
pub fn extract_sapisid(cookie_header: &str) -> Option<String> {
    let map = parse_cookies(cookie_header);
    map.get("SAPISID")
        .or_else(|| map.get("__Secure-3PAPISID"))
        .or_else(|| map.get("__Secure-1PAPISID"))
        .cloned()
        .filter(|s| !s.is_empty())
}

/// Parses either a raw HTTP `Cookie` header (`SID=...; SAPISID=...`) OR a Netscape `cookies.txt`
/// export into a normalized `name=value; ...` cookie header strictly for Google / YouTube Music
/// domains. Never logs cookie values.
pub fn parse_ytmusic_cookie_input(raw: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Please paste a YouTube Music Cookie header or Netscape cookies.txt content.".into());
    }
    let looks_netscape = trimmed.lines().any(|line| {
        let l = line.trim();
        !l.is_empty() && !l.starts_with('#') && l.split('\t').count() >= 7
    });

    let header = if looks_netscape {
        let mut pairs: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for line in trimmed.lines() {
            let l = line.trim();
            if l.is_empty() || (l.starts_with('#') && !l.starts_with("#HttpOnly_")) {
                continue;
            }
            let clean = l.strip_prefix("#HttpOnly_").unwrap_or(l);
            let cols: Vec<&str> = clean.split('\t').collect();
            if cols.len() < 7 {
                continue;
            }
            let domain = cols[0].to_lowercase();
            if !domain.contains("youtube.com") && !domain.contains("google.com") {
                continue;
            }
            let name = cols[5].trim();
            let val = cols[6].trim();
            if !name.is_empty() && !val.is_empty() {
                pairs.insert(name.to_string(), val.to_string());
            }
        }
        pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    } else {
        // Strip optional leading "Cookie:" prefix copied from DevTools headers
        trimmed
            .strip_prefix("Cookie:")
            .or_else(|| trimmed.strip_prefix("cookie:"))
            .unwrap_or(trimmed)
            .trim()
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ")
    };

    if extract_sapisid(&header).is_none() {
        return Err(
            "No SAPISID, __Secure-1PAPISID, or __Secure-3PAPISID cookie found. Make sure you are signed in on music.youtube.com and copy the full Cookie header or Netscape cookies.txt."
                .into(),
        );
    }
    Ok(header)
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
        state.auth_user = None;
        state.page_id = None;
    } else if state
        .auth_user
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        state.auth_user = Some("0".to_string());
    }
    state
}

/// Returns sorted, unique cookie key names only (never values) for safe diagnostics.
pub fn cookie_key_names(cookie_header: &str) -> Vec<String> {
    let mut names: Vec<String> = parse_cookies(cookie_header).into_keys().collect();
    names.sort();
    names
}

/// Persists `LocalAuthState` into the OS keychain (`macOS Keychain` / `Windows Credential Manager`
/// / Secret Service). Returns `Ok(())` on success or a descriptive error message on failure.
#[cfg(all(not(test), not(target_os = "android")))]
pub fn save_auth_to_keychain(state: &LocalAuthState) -> std::result::Result<(), String> {
    let json = serde_json::to_string(state).map_err(|e| format!("Keychain serialize failed: {e}"))?;
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| format!("Keychain entry error: {e}"))?;
    entry
        .set_password(&json)
        .map_err(|e| format!("Keychain write failed: {e}"))
}

#[cfg(any(test, target_os = "android"))]
pub fn save_auth_to_keychain(_state: &LocalAuthState) -> std::result::Result<(), String> {
    Err(if cfg!(target_os = "android") {
        "Android Keystore bridge is planned for v1.1.0; session cookies are not saved in plaintext."
            .to_string()
    } else {
        "Keychain disabled during unit tests".to_string()
    })
}

/// Loads `LocalAuthState` from the OS keychain if available.
#[cfg(all(not(test), not(target_os = "android")))]
pub fn load_auth_from_keychain() -> std::result::Result<Option<LocalAuthState>, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| format!("Keychain entry error: {e}"))?;
    match entry.get_password() {
        Ok(raw) => serde_json::from_str::<LocalAuthState>(&raw)
            .map(Some)
            .map_err(|e| format!("Keychain payload parse failed: {e}")),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Keychain read failed: {e}")),
    }
}

#[cfg(any(test, target_os = "android"))]
pub fn load_auth_from_keychain() -> std::result::Result<Option<LocalAuthState>, String> {
    Ok(None)
}

/// Deletes `LocalAuthState` from the OS keychain.
#[cfg(all(not(test), not(target_os = "android")))]
pub fn clear_auth_from_keychain() {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT) {
        let _ = entry.delete_credential();
    }
}

#[cfg(any(test, target_os = "android"))]
pub fn clear_auth_from_keychain() {}

/// Session canary inspector: YouTube Music returns HTTP 200 even for expired/invalid cookies,
/// rendering a logged-out `messageRenderer` ("Sign in") instead of signed-in account metadata.
pub fn is_innertube_response_signed_in(json: &Value) -> bool {
    // Explicit account menu / signed-in header signals
    if json.pointer("/actions/0/openPopupAction/popup/multiPageMenuRenderer/header/activeAccountHeaderRenderer").is_some() {
        return true;
    }
    if find_key_exists(json, "activeAccountHeaderRenderer") {
        return true;
    }
    if find_key_exists(json, "accountItem") {
        return true;
    }
    // Check responseContext `LOGGED_IN` tracking param when present
    if let Some(params) = json
        .pointer("/responseContext/serviceTrackingParams")
        .and_then(|v| v.as_array())
    {
        for svc in params {
            if let Some(kv) = svc.get("params").and_then(|p| p.as_array()) {
                for pair in kv {
                    if pair.get("key").and_then(|k| k.as_str()) == Some("logged_in") {
                        return pair.get("value").and_then(|v| v.as_str()) == Some("1");
                    }
                }
            }
        }
    }
    // Logged-out messageRenderer canary (e.g. "Sign in to see your library/history")
    if contains_logged_out_message(json) {
        return false;
    }
    false
}

fn find_key_exists(val: &Value, target: &str) -> bool {
    match val {
        Value::Object(map) => {
            if map.contains_key(target) {
                return true;
            }
            map.values().any(|v| find_key_exists(v, target))
        }
        Value::Array(arr) => arr.iter().any(|v| find_key_exists(v, target)),
        _ => false,
    }
}

fn contains_logged_out_message(val: &Value) -> bool {
    match val {
        Value::Object(map) => {
            if let Some(msg) = map.get("messageRenderer") {
                let text = msg.to_string().to_lowercase();
                if text.contains("sign in") || text.contains("logged out") {
                    return true;
                }
            }
            map.values().any(contains_logged_out_message)
        }
        Value::Array(arr) => arr.iter().any(contains_logged_out_message),
        _ => false,
    }
}
