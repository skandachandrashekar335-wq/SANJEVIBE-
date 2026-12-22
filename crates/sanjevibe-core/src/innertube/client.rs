use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub const ORIGIN_YOUTUBE: &str = "https://www.youtube.com";
pub const ORIGIN_YOUTUBE_MUSIC: &str = "https://music.youtube.com";
pub const API_URL_YOUTUBE_MUSIC: &str = "https://music.youtube.com/youtubei/v1";
pub const USER_AGENT_WEB: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";

#[derive(Debug, Clone)]
pub struct ClientProfile {
    pub client_name: &'static str,
    pub client_version: &'static str,
    pub client_id: &'static str,
    pub user_agent: &'static str,
    pub os_name: Option<&'static str>,
    pub os_version: Option<&'static str>,
    pub device_make: Option<&'static str>,
    pub device_model: Option<&'static str>,
    pub android_sdk_version: Option<&'static str>,
    pub api_origin: &'static str,
    pub api_format_version: &'static str,
    pub client_screen: Option<&'static str>,
    pub platform: Option<&'static str>,
    pub login_supported: bool,
    pub is_embedded: bool,
    pub own_visitor_id: bool,
}

impl ClientProfile {
    pub fn is_native_app(&self) -> bool {
        self.platform.is_some()
    }

    pub fn context_json(
        &self,
        gl: &str,
        hl: &str,
        visitor_data: Option<&str>,
        data_sync_id: Option<&str>,
        embed_video_id: Option<&str>,
    ) -> serde_json::Value {
        let mut client = serde_json::Map::new();
        client.insert("clientName".into(), self.client_name.into());
        client.insert("clientVersion".into(), self.client_version.into());
        client.insert("gl".into(), gl.into());
        client.insert("hl".into(), hl.into());
        if let Some(v) = self.client_screen {
            client.insert("clientScreen".into(), v.into());
            client.insert("utcOffsetMinutes".into(), 0.into());
        }
        if let Some(v) = self.platform {
            client.insert("platform".into(), v.into());
        }
        if let Some(v) = self.os_name {
            client.insert("osName".into(), v.into());
        }
        if let Some(v) = self.os_version {
            client.insert("osVersion".into(), v.into());
        }
        if let Some(v) = self.device_make {
            client.insert("deviceMake".into(), v.into());
        }
        if let Some(v) = self.device_model {
            client.insert("deviceModel".into(), v.into());
        }
        if let Some(v) = self.android_sdk_version {
            client.insert("androidSdkVersion".into(), v.into());
        }
        if let Some(v) = visitor_data {
            client.insert("visitorData".into(), v.into());
        }

        let mut user = serde_json::Map::new();
        user.insert("lockedSafetyMode".into(), false.into());
        if self.login_supported {
            if let Some(sync_id) = data_sync_id {
                user.insert("onBehalfOfUser".into(), sync_id.into());
            }
        }

        let mut root = serde_json::Map::new();
        root.insert("client".into(), serde_json::Value::Object(client));
        root.insert(
            "request".into(),
            serde_json::json!({
                "internalExperimentFlags": [],
                "useSsl": true
            }),
        );
        root.insert("user".into(), serde_json::Value::Object(user));

        if self.is_embedded {
            if let Some(vid) = embed_video_id {
                root.insert(
                    "thirdParty".into(),
                    serde_json::json!({
                        "embedUrl": format!("https://www.youtube.com/watch?v={vid}")
                    }),
                );
            }
        }

        serde_json::Value::Object(root)
    }
}

pub const WEB_REMIX: ClientProfile = ClientProfile {
    client_name: "WEB_REMIX",
    client_version: "1.20260707.12.00",
    client_id: "67",
    user_agent: USER_AGENT_WEB,
    os_name: None,
    os_version: None,
    device_make: None,
    device_model: None,
    android_sdk_version: None,
    api_origin: ORIGIN_YOUTUBE_MUSIC,
    api_format_version: "1",
    client_screen: None,
    platform: None,
    login_supported: true,
    is_embedded: false,
    own_visitor_id: false,
};

pub const WEB: ClientProfile = ClientProfile {
    client_name: "WEB",
    client_version: "2.20260708.00.00",
    client_id: "1",
    user_agent: USER_AGENT_WEB,
    os_name: None,
    os_version: None,
    device_make: None,
    device_model: None,
    android_sdk_version: None,
    api_origin: ORIGIN_YOUTUBE,
    api_format_version: "1",
    client_screen: None,
    platform: None,
    login_supported: false,
    is_embedded: false,
    own_visitor_id: false,
};

pub const VISIONOS: ClientProfile = ClientProfile {
    client_name: "VISIONOS",
    client_version: "1.04",
    client_id: "101",
    user_agent: "com.google.visionos.youtube/1.04(RealityDevice17,1; U; CPU visionOS 26_6_0 like Mac OS X; US)",
    os_name: Some("visionOS"),
    os_version: Some("26.6.0.23O770"),
    device_make: Some("Apple"),
    device_model: Some("RealityDevice17,1"),
    android_sdk_version: None,
    api_origin: ORIGIN_YOUTUBE,
    api_format_version: "2",
    client_screen: Some("WATCH"),
    platform: Some("MOBILE"),
    login_supported: false,
    is_embedded: false,
    own_visitor_id: true,
};

pub const ANDROID_VR: ClientProfile = ClientProfile {
    client_name: "ANDROID_VR",
    client_version: "1.65.10",
    client_id: "28",
    user_agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
    os_name: Some("Android"),
    os_version: Some("12L"),
    device_make: Some("Oculus"),
    device_model: Some("Quest 3"),
    android_sdk_version: Some("32"),
    api_origin: ORIGIN_YOUTUBE_MUSIC,
    api_format_version: "1",
    client_screen: None,
    platform: Some("MOBILE"),
    login_supported: false,
    is_embedded: false,
    own_visitor_id: false,
};

pub const IOS: ClientProfile = ClientProfile {
    client_name: "IOS",
    client_version: "21.03.1",
    client_id: "5",
    user_agent: "com.google.ios.youtube/21.03.1 (iPhone16,2; U; CPU iOS 18_2 like Mac OS X;)",
    os_name: Some("iOS"),
    os_version: Some("18.2.22C152"),
    device_make: Some("Apple"),
    device_model: Some("iPhone16,2"),
    android_sdk_version: None,
    api_origin: ORIGIN_YOUTUBE_MUSIC,
    api_format_version: "1",
    client_screen: None,
    platform: Some("MOBILE"),
    login_supported: false,
    is_embedded: false,
    own_visitor_id: false,
};

pub const TVHTML5_SIMPLY_EMBEDDED_PLAYER: ClientProfile = ClientProfile {
    client_name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
    client_version: "2.0",
    client_id: "85",
    user_agent: "Mozilla/5.0 (PlayStation; PlayStation 4/12.02) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/15.4 Safari/605.1.15",
    os_name: None,
    os_version: None,
    device_make: None,
    device_model: None,
    android_sdk_version: None,
    api_origin: ORIGIN_YOUTUBE_MUSIC,
    api_format_version: "1",
    client_screen: None,
    platform: None,
    login_supported: true,
    is_embedded: true,
    own_visitor_id: false,
};

pub fn parse_cookies(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in raw.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), v.trim().to_string());
            }
        }
    }
    map
}

/// Computes `SAPISIDHASH` header value (`SAPISIDHASH <unix_ts>_<sha1_hex>`) for signed-in InnerTube calls.
pub fn compute_sapisidhash(sapisid: &str, origin: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    compute_sapisidhash_at(sapisid, origin, ts)
}

pub fn compute_sapisidhash_at(sapisid: &str, origin: &str, timestamp_secs: u64) -> String {
    let hex = sapisid_sha1(sapisid, origin, timestamp_secs, None);
    format!("SAPISIDHASH {timestamp_secs}_{hex}")
}

/// Builds the full multi-variant YouTube Music `Authorization` header:
/// `SAPISIDHASH`, `SAPISID1PHASH`, and `SAPISID3PHASH` (incorporating `DATASYNC_ID` when present).
pub fn compute_sapisidhash_header(
    cookie_header: &str,
    origin: &str,
    data_sync_id: Option<&str>,
) -> Option<String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    compute_sapisidhash_header_at(cookie_header, origin, data_sync_id, ts)
}

pub fn compute_sapisidhash_header_at(
    cookie_header: &str,
    origin: &str,
    data_sync_id: Option<&str>,
    timestamp_secs: u64,
) -> Option<String> {
    let map = parse_cookies(cookie_header);
    let sid = map
        .get("SAPISID")
        .or_else(|| map.get("__Secure-3PAPISID"))
        .or_else(|| map.get("__Secure-1PAPISID"))
        .filter(|s| !s.is_empty())?;
    let sid1p = map
        .get("__Secure-1PAPISID")
        .filter(|s| !s.is_empty())
        .unwrap_or(sid);
    let sid3p = map
        .get("__Secure-3PAPISID")
        .filter(|s| !s.is_empty())
        .unwrap_or(sid);

    let sync_id = data_sync_id.map(str::trim).filter(|s| !s.is_empty());
    let mut parts = Vec::with_capacity(3);
    parts.push(format!(
        "SAPISIDHASH {timestamp_secs}_{}",
        sapisid_sha1(sid, origin, timestamp_secs, sync_id)
    ));
    parts.push(format!(
        "SAPISID1PHASH {timestamp_secs}_{}",
        sapisid_sha1(sid1p, origin, timestamp_secs, sync_id)
    ));
    parts.push(format!(
        "SAPISID3PHASH {timestamp_secs}_{}",
        sapisid_sha1(sid3p, origin, timestamp_secs, sync_id)
    ));
    Some(parts.join(" "))
}

fn sapisid_sha1(
    sapisid: &str,
    origin: &str,
    timestamp_secs: u64,
    data_sync_id: Option<&str>,
) -> String {
    let mut hasher = Sha1::new();
    let payload = match data_sync_id {
        Some(sync) if !sync.is_empty() => format!("{sync} {timestamp_secs} {sapisid} {origin}"),
        _ => format!("{timestamp_secs} {sapisid} {origin}"),
    };
    hasher.update(payload.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
