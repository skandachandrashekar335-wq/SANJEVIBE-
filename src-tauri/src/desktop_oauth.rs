// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Desktop packaged OAuth 2.0 + PKCE (`S256`) loopback bridge (`#[cfg(desktop)]`).
//!
//! Opens the system default browser to Google's OAuth 2.0 endpoint, listens on an ephemeral
//! `127.0.0.1:0` callback port, validates `state`, exchanges `code` + `code_verifier` at
//! `https://oauth2.googleapis.com/token`, and returns the Google `id_token` to JS so
//! Firebase `signInWithCredential` owns a single unified session.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
const CALLBACK_TIMEOUT_SECS: u64 = 120;

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

fn random_base64url(len: usize) -> Result<String, String> {
    let mut buf = vec![0u8; len];
    getrandom::fill(&mut buf).map_err(|e| format!("CSPRNG error: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

fn pkce_challenge_s256(verifier: &str) -> String {
    let hash = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hash)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let max_len = ab.len().max(bb.len());
    let mut diff: u8 = (ab.len() != bb.len()) as u8;
    for i in 0..max_len {
        let x = ab.get(i).copied().unwrap_or(0);
        let y = bb.get(i).copied().unwrap_or(0);
        diff |= x ^ y;
    }
    diff == 0
}

fn parse_callback_query(
    request_line: &str,
) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?;
    if method != "GET" {
        return None;
    }
    let path_and_query = parts.next()?;
    let (path, query) = path_and_query.split_once('?')?;
    if path != "/callback" {
        return None;
    }
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for pair in query.split('&') {
        let mut kv = pair.splitn(2, '=');
        let k = kv.next()?;
        let v = url_decode(kv.next().unwrap_or(""));
        match k {
            "code" => code = Some(v),
            "state" => state = Some(v),
            "error" => error = Some(v),
            _ => {}
        }
    }
    Some((code, state, error))
}

fn is_callback_request_line(request_line: &str) -> bool {
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path_and_query = parts.next().unwrap_or("");
    let path = path_and_query.split('?').next().unwrap_or("");
    method == "GET" && path == "/callback"
}

fn open_system_browser(url: &str) -> Result<(), String> {
    if !url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?") {
        return Err("Refusing to open unexpected OAuth authorization URL.".into());
    }
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(url).status();
    // Avoid `cmd.exe /C start` where unquoted `&` query separators act as shell command chains.
    #[cfg(target_os = "windows")]
    let status = Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .status();
    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open").arg(url).status();

    status
        .map_err(|e| format!("Failed to open system browser: {e}"))
        .and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err(format!("Browser command exited with status {s}"))
            }
        })
}

fn respond_html(stream: &mut std::net::TcpStream, status: &str, heading: &str, body: &str) {
    let html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>SanjeVibe Sign-In</title>\
<style>body{{background:#0B0F14;color:#F4F6F9;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}}\
div{{background:#131922;border:1px solid #272D38;border-radius:12px;padding:28px 32px;max-width:420px;text-align:center}}</style></head>\
<body><div><h2>{heading}</h2><p>{body}</p></div></body></html>"
    );
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

/// Runs Google OAuth 2.0 loopback flow with PKCE (`S256`) and returns the Google `id_token`.
pub async fn run_desktop_google_oauth() -> Result<String, String> {
    let client_id = option_env!("DESKTOP_OAUTH_CLIENT_ID")
        .or_else(|| None)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            "DESKTOP_OAUTH_CLIENT_ID is not configured in this build. Register a Desktop app OAuth 2.0 client in Google Cloud Console and pass DESKTOP_OAUTH_CLIENT_ID at build time."
                .to_string()
        })?
        .trim()
        .to_string();
    let client_secret = option_env!("DESKTOP_OAUTH_CLIENT_SECRET")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed to bind local OAuth loopback port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to inspect loopback port: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let state = random_base64url(24)?;
    let verifier = random_base64url(48)?;
    let challenge = pkce_challenge_s256(&verifier);

    let auth_url = format!(
        "{AUTH_ENDPOINT}?client_id={}&redirect_uri={}&response_type=code&scope={}&state={}&code_challenge={}&code_challenge_method=S256&prompt=select_account",
        url_encode(&client_id),
        url_encode(&redirect_uri),
        url_encode("openid email profile"),
        url_encode(&state),
        url_encode(&challenge),
    );

    open_system_browser(&auth_url)?;

    let expected_state = state.clone();
    let code = tokio::task::spawn_blocking(move || -> Result<String, String> {
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed to set loopback nonblocking: {e}"))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(CALLBACK_TIMEOUT_SECS);
        let mut attempts: u32 = 0;
        const MAX_LOOPBACK_CONNECTIONS: u32 = 25;
        loop {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    attempts += 1;
                    if attempts > MAX_LOOPBACK_CONNECTIONS {
                        return Err("Too many loopback requests during OAuth callback.".into());
                    }
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    if !is_callback_request_line(first_line) {
                        respond_html(
                            &mut stream,
                            "404 Not Found",
                            "Waiting for OAuth callback",
                            "Return to SanjeVibe or finish signing in with Google.",
                        );
                        continue;
                    }
                    let Some((maybe_code, maybe_state, maybe_err)) =
                        parse_callback_query(first_line)
                    else {
                        respond_html(
                            &mut stream,
                            "400 Bad Request",
                            "Invalid callback",
                            "Could not parse Google OAuth response. Please try again.",
                        );
                        return Err("Malformed OAuth callback query.".into());
                    };
                    if let Some(err) = maybe_err {
                        let safe_err: String = err.chars().take(64).collect();
                        respond_html(
                            &mut stream,
                            "200 OK",
                            "Sign-in cancelled",
                            "You can close this tab and return to SanjeVibe.",
                        );
                        return Err(format!("Google sign-in cancelled or failed: {safe_err}"));
                    }
                    if !maybe_state
                        .as_deref()
                        .is_some_and(|s| constant_time_eq(s, &expected_state))
                    {
                        respond_html(
                            &mut stream,
                            "400 Bad Request",
                            "Security check failed",
                            "OAuth state mismatch. Please retry sign-in from SanjeVibe.",
                        );
                        return Err("OAuth state mismatch.".into());
                    }
                    let Some(auth_code) = maybe_code.filter(|s| !s.is_empty()) else {
                        respond_html(
                            &mut stream,
                            "400 Bad Request",
                            "Missing authorization code",
                            "Please retry sign-in from SanjeVibe.",
                        );
                        return Err("OAuth callback missing authorization code.".into());
                    };
                    respond_html(
                        &mut stream,
                        "200 OK",
                        "Signed in to SanjeVibe",
                        "You can close this tab and return to the app.",
                    );
                    return Ok(auth_code);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if std::time::Instant::now() >= deadline {
                        return Err("Google sign-in timed out after 120s.".into());
                    }
                    std::thread::sleep(Duration::from_millis(120));
                }
                Err(e) => return Err(format!("Loopback accept error: {e}")),
            }
        }
    })
    .await
    .map_err(|e| format!("OAuth listener task failed: {e}"))??;

    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let resp = client
        .post(TOKEN_ENDPOINT)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("Token exchange network error: {e}"))?;
    let status = resp.status();
    let parsed: TokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Invalid token response from Google (HTTP {status}): {e}"))?;

    if !status.is_success() || parsed.error.is_some() {
        let err = parsed.error.unwrap_or_else(|| format!("HTTP {status}"));
        let desc: String = parsed
            .error_description
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect();
        return Err(format!("Google token exchange failed: {err} {desc}")
            .trim()
            .to_string());
    }
    parsed
        .id_token
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google token response did not contain an id_token.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_s256() {
        let ch = pkce_challenge_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(ch, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn parses_callback_query_code_and_state() {
        let line = "GET /callback?code=4%2Fabc123&state=xyz789 HTTP/1.1";
        let (code, state, err) = parse_callback_query(line).expect("parse query");
        assert_eq!(code.as_deref(), Some("4/abc123"));
        assert_eq!(state.as_deref(), Some("xyz789"));
        assert!(err.is_none());
        assert!(!is_callback_request_line(
            "POST /callback?code=1&state=2 HTTP/1.1"
        ));
        assert!(!is_callback_request_line("GET /other?x=/callback HTTP/1.1"));
        assert!(is_callback_request_line(
            "GET /callback?code=1&state=2 HTTP/1.1"
        ));
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc", "abcd"));
    }
}
