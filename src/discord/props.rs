// SPDX-License-Identifier: GPL-3.0-only
//! The client properties ("super properties") the web client sends with the Gateway identify and,
//! base64-encoded, as X-Super-Properties on every request. CordCtrl signs in through Discord's
//! web page in WebKitGTK, so it describes itself exactly as that page would: the browser's own user
//! agent (Safari's engine on Linux), its version, the system language and the web client's current
//! build number.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine;
use serde_json::{Value, json};

/// WebKitGTK's user agent on an aarch64 phone, when the browser view can't tell us its own.
pub const FALLBACK_UA: &str = "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

/// A recent web client build, used until the current one is known.
pub const FALLBACK_BUILD: u32 = 470_000;

pub struct ClientInfo {
    pub user_agent: String,
    pub browser: String,
    pub browser_version: String,
    pub os: String,
    pub system_locale: String,
    build: AtomicU32,
    launch_id: String,
    launch_signature: String,
    heartbeat: Mutex<(String, u64)>,
}

/// A random UUID (version 4).
pub fn uuid() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// A launch signature as the web client makes one: a random UUID with the client-mod detection
/// bits all zero (no mods).
fn launch_signature() -> String {
    let bits: u128 = 0b00000000100000000001000000010000000010000001000000001000000000000010000010000001000000000100000000000001000000000000100000000000;
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let v = u128::from_be_bytes(b) & !bits;
    let h = format!("{v:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// The browser and its version as the web client reads them from the user agent.
pub fn browser_of(ua: &str) -> (String, String) {
    let after = |key: &str| ua.split(key).nth(1).map(|r| r.split([' ', ';', ')']).next().unwrap_or("").to_string());
    if let Some(v) = after("Firefox/") {
        return ("Firefox".into(), v);
    }
    if let Some(v) = after("Edg/") {
        return ("Edge".into(), v);
    }
    if let Some(v) = after("Chrome/") {
        return ("Chrome".into(), v);
    }
    if ua.contains("Safari/") {
        return ("Safari".into(), after("Version/").unwrap_or_default());
    }
    ("Unknown".into(), String::new())
}

fn os_of(ua: &str) -> &'static str {
    if ua.contains("Android") {
        "Android"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Mac OS X") {
        "Mac OS X"
    } else {
        "Linux"
    }
}

impl ClientInfo {
    pub fn new(user_agent: &str, system_locale: &str, build: u32) -> Self {
        let ua = if user_agent.is_empty() { FALLBACK_UA } else { user_agent };
        let (browser, browser_version) = browser_of(ua);
        Self {
            user_agent: ua.to_string(),
            browser,
            browser_version,
            os: os_of(ua).to_string(),
            system_locale: system_locale.to_string(),
            build: AtomicU32::new(build),
            launch_id: uuid(),
            launch_signature: launch_signature(),
            heartbeat: Mutex::new((uuid(), super::snowflake::now_ms())),
        }
    }

    pub fn build_number(&self) -> u32 {
        self.build.load(Ordering::Relaxed)
    }

    pub fn set_build_number(&self, n: u32) {
        if n > 0 {
            self.build.store(n, Ordering::Relaxed);
        }
    }

    /// The analytics heartbeat session, renewed every 30 minutes like the web client's.
    fn heartbeat_session(&self) -> String {
        let mut h = self.heartbeat.lock().unwrap_or_else(|e| e.into_inner());
        let now = super::snowflake::now_ms();
        if now.saturating_sub(h.1) > 30 * 60 * 1000 {
            *h = (uuid(), now);
        }
        h.0.clone()
    }

    /// The properties object, in the web client's field order.
    pub fn properties(&self) -> Value {
        json!({
            "os": self.os,
            "browser": self.browser,
            "device": "",
            "system_locale": self.system_locale,
            "has_client_mods": false,
            "browser_user_agent": self.user_agent,
            "browser_version": self.browser_version,
            "os_version": "",
            "referrer": "",
            "referring_domain": "",
            "referrer_current": "",
            "referring_domain_current": "",
            "release_channel": "stable",
            "client_build_number": self.build_number(),
            "client_event_source": Value::Null,
            "client_launch_id": self.launch_id,
            "launch_signature": self.launch_signature,
            "client_heartbeat_session_id": self.heartbeat_session(),
            "client_app_state": "focused",
        })
    }

    /// The X-Super-Properties header value.
    pub fn header(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(self.properties().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkit_is_safari_on_linux() {
        let c = ClientInfo::new(FALLBACK_UA, "nl", 1234);
        assert_eq!((c.browser.as_str(), c.browser_version.as_str(), c.os.as_str()), ("Safari", "18.0", "Linux"));
        let p = c.properties();
        assert_eq!(p["client_build_number"], 1234);
        assert_eq!(p["has_client_mods"], false);
        let h = base64::engine::general_purpose::STANDARD.decode(c.header()).unwrap();
        let back: Value = serde_json::from_slice(&h).unwrap();
        assert_eq!(back["browser_user_agent"], FALLBACK_UA);
    }

    #[test]
    fn launch_signature_has_no_mod_bits() {
        let bits: u128 = 0b00000000100000000001000000010000000010000001000000001000000000000010000010000001000000000100000000000001000000000000100000000000;
        for _ in 0..50 {
            let s = launch_signature().replace('-', "");
            let v = u128::from_str_radix(&s, 16).unwrap();
            assert_eq!(v & bits, 0);
        }
    }
}
