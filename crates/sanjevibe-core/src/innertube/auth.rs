use crate::innertube::client::parse_cookies;
use crate::models::LocalAuthState;
use serde_json::Value;

#[cfg(all(not(test), not(target_os = "android")))]
const KEYRING_SERVICE: &str = "com.sanjevibe.app";
#[cfg(all(not(test), not(target_os = "android")))]
const KEYRING_ACCOUNT: &str = "ytmusic-innertube-auth";

#[cfg(all(not(test), not(target_os = "android")))]
static KEYCHAIN_DISABLED_FOR_TESTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(all(not(test), not(target_os = "android")))]
static TEST_KEYCHAIN_SLOT: std::sync::Mutex<Option<LocalAuthState>> = std::sync::Mutex::new(None);

/// Redirects OS Keychain calls to an in-memory slot during loopback integration tests so tests
/// never read, overwrite, or block on the host machine's real credential store while still
/// enforcing zero plaintext disk fallback.
pub fn set_keychain_disabled_for_tests(disabled: bool) {
    #[cfg(all(not(test), not(target_os = "android")))]
    {
        KEYCHAIN_DISABLED_FOR_TESTS.store(disabled, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut slot) = TEST_KEYCHAIN_SLOT.lock() {
            *slot = None;
        }
    }
    #[cfg(any(test, target_os = "android"))]
    let _ = disabled;
}

/// Extracts `SAPISID` (or `__Secure-3PAPISID` / `__Secure-1PAPISID`) from a raw cookie header.
pub fn extract_sapisid(cookie_header: &str) -> Option<String> {
    let map = parse_cookies(cookie_header);
    map.get("SAPISID")
        .or_else(|| map.get("__Secure-3PAPISID"))
        .or_else(|| map.get("__Secure-1PAPISID"))
        .cloned()
        .filter(|s| !s.is_empty())
}

const MAX_COOKIE_INPUT_BYTES: usize = 256 * 1024;
const MAX_TAKEOUT_JSON_BYTES: usize = 25 * 1024 * 1024;
const MAX_TAKEOUT_SONGS: usize = 5_000;

fn is_google_or_youtube_domain(raw_domain: &str) -> bool {
    let clean = raw_domain
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    clean == "youtube.com"
        || clean.ends_with(".youtube.com")
        || clean == "google.com"
        || clean.ends_with(".google.com")
}

/// Parses either a raw HTTP `Cookie` header (`SID=...; SAPISID=...`) OR a Netscape `cookies.txt`
/// export into a normalized `name=value; ...` cookie header strictly for Google / YouTube Music
/// domains. Never logs cookie values.
pub fn parse_ytmusic_cookie_input(raw: &str) -> std::result::Result<String, String> {
    if raw.len() > MAX_COOKIE_INPUT_BYTES {
        return Err("Session input exceeds 256 KiB safety limit.".into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            "Please paste a YouTube Music Cookie header or Netscape cookies.txt content.".into(),
        );
    }
    let looks_netscape = trimmed.lines().any(|line| {
        let l = line.trim();
        !l.is_empty()
            && (!l.starts_with('#') || l.starts_with("#HttpOnly_"))
            && l.split('\t').count() >= 7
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
            if !is_google_or_youtube_domain(&domain) {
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
        // Strip optional leading "Cookie:" prefix copied from DevTools headers and deduplicate
        // (later pairs win so `music.youtube.com` overrides `www.google.com`).
        let raw_header = trimmed
            .strip_prefix("Cookie:")
            .or_else(|| trimmed.strip_prefix("cookie:"))
            .unwrap_or(trimmed)
            .trim()
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ");
        let mut pairs: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for part in raw_header.split(';') {
            if let Some((k, v)) = part.split_once('=') {
                let name = k.trim();
                let val = v.trim();
                if !name.is_empty() && !val.is_empty() {
                    pairs.insert(name.to_string(), val.to_string());
                }
            }
        }
        pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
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

/// Auth-relevant cookie keys that may be rotated via `Set-Cookie` (e.g. `__Secure-1PSIDTS`).
const ROTATABLE_AUTH_COOKIES: &[&str] = &[
    "__Secure-1PSIDTS",
    "__Secure-3PSIDTS",
    "__Secure-1PAPISID",
    "__Secure-3PAPISID",
    "__Secure-1PSID",
    "__Secure-3PSID",
    "SAPISID",
    "APISID",
    "SID",
    "HSID",
    "SSID",
    "LOGIN_INFO",
    "SIDCC",
    "__Secure-1PSIDCC",
    "__Secure-3PSIDCC",
];

/// Merges `Set-Cookie` response headers into an existing `Cookie` header, updating only
/// auth-relevant keys with non-empty, non-expired values. Returns `Some(merged)` only if
/// at least one cookie value actually changed. Never logs cookie values.
pub fn merge_set_cookie_headers(
    existing_cookie: &str,
    set_cookie_headers: &[String],
) -> Option<String> {
    if set_cookie_headers.is_empty() {
        return None;
    }
    let mut map: std::collections::BTreeMap<String, String> =
        parse_cookies(existing_cookie).into_iter().collect();
    let mut changed = false;

    for raw in set_cookie_headers {
        let lower = raw.to_ascii_lowercase();
        if lower.contains("max-age=0") || lower.contains("max-age=-") {
            continue;
        }
        let Some(first_part) = raw.split(';').next() else {
            continue;
        };
        let Some((name, val)) = first_part.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let val = val.trim();
        if val.is_empty() || val.eq_ignore_ascii_case("deleted") {
            continue;
        }
        if !ROTATABLE_AUTH_COOKIES.contains(&name) {
            continue;
        }
        if map.get(name).map(String::as_str) != Some(val) {
            map.insert(name.to_string(), val.to_string());
            changed = true;
        }
    }

    if !changed {
        return None;
    }
    Some(
        map.into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

/// Derives a non-secret, deterministic cache partition key for SQLite/memory Home caches.
/// Returns `"guest"` when signed out, or `"acct_<12-hex>"` derived from SHA-1 so cookies
/// are never stored inside SQLite cache keys and accounts never bleed into each other.
pub fn account_scope_key(state: &LocalAuthState) -> String {
    use sha1::{Digest, Sha1};
    let Some(ref cookie) = state.cookie else {
        return "guest".to_string();
    };
    let Some(sapisid) = extract_sapisid(cookie) else {
        return "guest".to_string();
    };
    let auth_user = state.auth_user.as_deref().unwrap_or("0").trim();
    let page_id = state.page_id.as_deref().unwrap_or("").trim();
    let mut hasher = Sha1::new();
    hasher.update(auth_user.as_bytes());
    hasher.update(b":");
    hasher.update(page_id.as_bytes());
    hasher.update(b":");
    hasher.update(sapisid.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(12);
    for byte in &digest[..6] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    format!("acct_{hex}")
}

/// Persists `LocalAuthState` in an app-private `0600` file for platforms without a desktop
/// `keyring` daemon (e.g., Android app sandbox). Uses same-directory temp file + `sync_all()` +
/// cross-platform atomic replace (with Windows overwrite/sharing-violation handling).
/// Never logs secret values.
pub fn save_auth_to_private_file(
    app_dir: &std::path::Path,
    state: &LocalAuthState,
) -> std::result::Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(app_dir)
        .map_err(|e| format!("Failed to create app-private auth directory: {e}"))?;
    let path = app_dir.join(".ytmusic_session.json");
    let json = serde_json::to_string(state).map_err(|e| format!("Auth serialize failed: {e}"))?;
    let tmp = app_dir.join(".ytmusic_session.json.tmp");
    {
        #[cfg(unix)]
        let mut f = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)
                .map_err(|e| format!("Auth temp file create failed: {e}"))?
        };
        #[cfg(not(unix))]
        let mut f = std::fs::File::create(&tmp)
            .map_err(|e| format!("Auth temp file create failed: {e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("Auth write failed: {e}"))?;
        let _ = f.sync_all();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    if let Err(first_err) = std::fs::rename(&tmp, &path) {
        // Windows `rename` can fail if destination exists or is momentarily held by AV/indexer.
        #[cfg(windows)]
        {
            let mut last_err = first_err;
            for attempt in 0..3 {
                let _ = std::fs::remove_file(&path);
                match std::fs::rename(&tmp, &path) {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        last_err = e;
                        std::thread::sleep(std::time::Duration::from_millis(25 * (attempt + 1)));
                    }
                }
            }
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Auth commit failed: {last_err}"));
        }
        #[cfg(not(windows))]
        {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Auth commit failed: {first_err}"));
        }
    }
    Ok(())
}

/// Loads `LocalAuthState` from the app-private file if present. Degrades cleanly on errors.
pub fn load_auth_from_private_file(app_dir: &std::path::Path) -> Option<LocalAuthState> {
    let path = app_dir.join(".ytmusic_session.json");
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<LocalAuthState>(&raw).ok()
}

/// Removes the app-private session file on sign-out.
pub fn clear_auth_from_private_file(app_dir: &std::path::Path) {
    let _ = std::fs::remove_file(app_dir.join(".ytmusic_session.json"));
    let _ = std::fs::remove_file(app_dir.join(".ytmusic_session.json.tmp"));
}

/// Parses Google Takeout `watch-history.json` (YouTube / YouTube Music) into deduplicated `Song`
/// records so users can seed real listening history locally in one tap.
pub fn parse_takeout_watch_history(
    raw_json: &str,
) -> std::result::Result<Vec<crate::models::Song>, String> {
    if raw_json.len() > MAX_TAKEOUT_JSON_BYTES {
        return Err("Takeout watch-history.json exceeds 25 MiB safety limit.".into());
    }
    let arr: Vec<Value> = serde_json::from_str(raw_json)
        .map_err(|e| format!("Invalid Takeout watch-history.json: {e}"))?;
    let mut seen = std::collections::HashSet::new();
    let mut songs = Vec::new();
    for item in arr {
        if songs.len() >= MAX_TAKEOUT_SONGS {
            break;
        }
        let url = item
            .get("titleUrl")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let Some(vid) = extract_video_id_from_url(url) else {
            continue;
        };
        if !seen.insert(vid.clone()) {
            continue;
        }
        let raw_title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        let title = raw_title
            .strip_prefix("Watched ")
            .or_else(|| raw_title.strip_prefix("Listened to "))
            .unwrap_or(raw_title)
            .trim();
        if title.is_empty() || title == "a video that has been removed" {
            continue;
        }
        let artist = item
            .get("subtitles")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|o| o.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Artist")
            .trim()
            .strip_suffix(" - Topic")
            .unwrap_or_else(|| {
                item.get("subtitles")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|o| o.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown Artist")
                    .trim()
            })
            .to_string();
        songs.push(crate::models::Song {
            id: vid,
            title: title.to_string(),
            artist,
            thumbnail: None,
            duration: 0,
        });
    }
    Ok(songs)
}

fn extract_video_id_from_url(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let valid_host = host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be";
    if !valid_host {
        return None;
    }
    for (k, v) in parsed.query_pairs() {
        if k == "v" {
            let clean = v.trim();
            if !clean.is_empty()
                && clean.len() <= 20
                && clean
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// Persists `LocalAuthState` into the OS keychain (`macOS Keychain` / `Windows Credential Manager`
/// / Secret Service). Returns `Ok(())` on success or a descriptive error message on failure.
#[cfg(all(not(test), not(target_os = "android")))]
pub fn save_auth_to_keychain(state: &LocalAuthState) -> std::result::Result<(), String> {
    if KEYCHAIN_DISABLED_FOR_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
        if let Ok(mut slot) = TEST_KEYCHAIN_SLOT.lock() {
            *slot = Some(state.clone());
        }
        return Ok(());
    }
    let json =
        serde_json::to_string(state).map_err(|e| format!("Keychain serialize failed: {e}"))?;
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| format!("Keychain entry error: {e}"))?;
    entry
        .set_password(&json)
        .map_err(|e| format!("Keychain write failed: {e}"))
}

#[cfg(any(test, target_os = "android"))]
pub fn save_auth_to_keychain(_state: &LocalAuthState) -> std::result::Result<(), String> {
    Err(if cfg!(target_os = "android") {
        "Android uses app-private 0600 session storage.".to_string()
    } else {
        "Keychain disabled during unit tests".to_string()
    })
}

/// Loads `LocalAuthState` from the OS keychain if available.
#[cfg(all(not(test), not(target_os = "android")))]
pub fn load_auth_from_keychain() -> std::result::Result<Option<LocalAuthState>, String> {
    if KEYCHAIN_DISABLED_FOR_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
        return Ok(TEST_KEYCHAIN_SLOT.lock().ok().and_then(|s| s.clone()));
    }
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
    if KEYCHAIN_DISABLED_FOR_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
        if let Ok(mut slot) = TEST_KEYCHAIN_SLOT.lock() {
            *slot = None;
        }
        return;
    }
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
    // Check responseContext `logged_in` tracking param across ALL services (don't stop on first "0")
    if let Some(params) = json
        .pointer("/responseContext/serviceTrackingParams")
        .and_then(|v| v.as_array())
    {
        for svc in params {
            if let Some(kv) = svc.get("params").and_then(|p| p.as_array()) {
                for pair in kv {
                    if pair.get("key").and_then(|k| k.as_str()) == Some("logged_in")
                        && pair.get("value").and_then(|v| v.as_str()) == Some("1")
                    {
                        return true;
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

/// True when an InnerTube response carries YouTube's explicit logged-out canary (e.g. a
/// `messageRenderer` saying "Sign in to see your history"). Used as a negative gate for
/// authenticated-only endpoints: responses without the canary are parsed as-is, so a signed-in
/// payload that merely omits `logged_in` tracking params is never silently dropped.
pub fn is_innertube_response_logged_out(json: &Value) -> bool {
    contains_logged_out_message(json)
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

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn netscape_cookie_domain_and_takeout_host_reject_spoofed_domains() {
        assert!(is_google_or_youtube_domain(".music.youtube.com"));
        assert!(is_google_or_youtube_domain("youtube.com"));
        assert!(is_google_or_youtube_domain(".google.com"));
        assert!(!is_google_or_youtube_domain("evil-youtube.com"));
        assert!(!is_google_or_youtube_domain("youtube.com.evil.example"));
        assert!(!is_google_or_youtube_domain("notgoogle.com"));

        assert_eq!(
            extract_video_id_from_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_video_id_from_url("https://evil-youtube.com/watch?v=dQw4w9WgXcQ"),
            None
        );
        assert_eq!(
            extract_video_id_from_url("https://evil.example/?next=youtube.com&v=abc123"),
            None
        );
        assert_eq!(
            extract_video_id_from_url("javascript:youtube.com/?v=abc123"),
            None
        );
    }

    #[test]
    fn cookie_input_and_takeout_enforce_size_limits() {
        let huge_cookie = "A".repeat(MAX_COOKIE_INPUT_BYTES + 1);
        assert!(parse_ytmusic_cookie_input(&huge_cookie).is_err());

        let netscape = "\
#HttpOnly_.evil-youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tevilval
#HttpOnly_.music.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tgoodval
";
        let header = parse_ytmusic_cookie_input(netscape).expect("valid netscape");
        assert!(header.contains("SAPISID=goodval"));
        assert!(!header.contains("evilval"));
    }

    #[cfg(unix)]
    #[test]
    fn private_auth_file_uses_0600_mode() {
        use std::os::unix::fs::PermissionsExt;
        let td = tempfile::tempdir().unwrap();
        let st = LocalAuthState {
            cookie: Some("SAPISID=test; SID=test".into()),
            ..Default::default()
        };
        save_auth_to_private_file(td.path(), &st).unwrap();
        let mode = std::fs::metadata(td.path().join(".ytmusic_session.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        clear_auth_from_private_file(td.path());
    }
}
