// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings: a JSON file in ~/.config/cordctrl (cordctrl-test for test instances).
//! Nothing secret is in here: the Discord token is only in the keyring.

use std::cell::RefCell;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// "system", "light", "dark" or "black".
    pub theme: String,
    /// The tones come from the phone's accent colour instead of CordCtrl's stone.
    pub wallpaper_colour: bool,
    /// Solid panels instead of glass.
    pub reduce_transparency: bool,
    /// App lock: "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,

    // Notifications
    /// Notifications on this phone (your Discord settings decide which messages notify).
    pub notifications: bool,
    /// Show who wrote what in notifications (off: "New message").
    pub notification_text: bool,
    /// Keep the connection in the background (started at login) for notifications.
    pub background: bool,

    // Chat
    /// The Enter key sends (otherwise it starts a new line; the send button sends).
    pub enter_sends: bool,
    /// Link previews (embeds) under messages.
    pub embeds: bool,
    /// "always", "wifi" (not on metered connections) or "tap": when pictures and previews load.
    pub load_media: String,
    /// GIFs and animated stickers play by themselves.
    pub autoplay_gifs: bool,
    /// Spoilers show right away (otherwise tap to reveal).
    pub reveal_spoilers: bool,
    /// 24-hour times.
    pub clock_24h: bool,
    /// Smaller message layout: no avatars, names inline.
    pub compact: bool,

    // What sign-in learned (not secret)
    /// The browser view's user agent, sent as the web client's (Discord saw it at sign-in).
    pub user_agent: String,
    /// The web client's build number and when it was last checked (Unix seconds).
    pub build_number: u32,
    pub build_checked: i64,
    /// The tab shown last.
    pub last_tab: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
            lock_timeout: "IMMEDIATELY".into(),
            notifications: true,
            notification_text: true,
            background: true,
            enter_sends: false,
            embeds: true,
            load_media: "always".into(),
            autoplay_gifs: true,
            reveal_spoilers: false,
            clock_24h: true,
            compact: false,
            user_agent: String::new(),
            build_number: 0,
            build_checked: 0,
            last_tab: "servers".into(),
        }
    }
}

impl Prefs {
    /// Seconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }
}

pub fn dir() -> PathBuf {
    gtk::glib::user_config_dir().join(if crate::test_mode() { "cordctrl-test" } else { "cordctrl" })
}

pub fn cache_dir() -> PathBuf {
    gtk::glib::user_cache_dir().join(if crate::test_mode() { "cordctrl-test" } else { "cordctrl" })
}

fn path() -> PathBuf {
    dir().join("settings.json")
}

thread_local! {
    static CACHE: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

pub fn load() -> Prefs {
    if let Some(p) = CACHE.try_with(|c| c.borrow().clone()).ok().flatten() {
        return p;
    }
    let p: Prefs = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let _ = CACHE.try_with(|c| c.replace(Some(p.clone())));
    p
}

pub fn save(p: &Prefs) {
    let path = path();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_vec_pretty(p) {
        let tmp = path.with_extension("json.tmp");
        if crate::data::write_private(&tmp, &j).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    let _ = CACHE.try_with(|c| c.replace(Some(p.clone())));
}

pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    let mut p = load();
    f(&mut p);
    save(&p);
    p
}

/// Settings backup: the settings as JSON (without what sign-in learned).
pub fn export() -> String {
    let mut p = load();
    p.user_agent.clear();
    p.build_number = 0;
    p.build_checked = 0;
    serde_json::to_string_pretty(&serde_json::json!({ "app": "CordCtrl", "version": 1, "settings": p })).unwrap_or_default()
}

/// Restores a settings backup; returns the settings now in use.
pub fn import(json: &str) -> anyhow::Result<Prefs> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    if v.get("app").and_then(|a| a.as_str()) != Some("CordCtrl") {
        anyhow::bail!("{}", crate::i18n::t("This isn't a CordCtrl settings backup."));
    }
    let mut p: Prefs = serde_json::from_value(v.get("settings").cloned().unwrap_or_default())?;
    let cur = load();
    p.user_agent = cur.user_agent;
    p.build_number = cur.build_number;
    p.build_checked = cur.build_checked;
    save(&p);
    Ok(p)
}
