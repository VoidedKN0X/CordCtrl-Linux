// SPDX-License-Identifier: GPL-3.0-only
// The shared blurbar.rs is identical in every Ctrl app; not every app uses all of it.
pub mod calm;
pub mod inview;
pub mod room;
pub mod fit;
pub mod unreadable;
#[allow(dead_code)]
pub mod blurbar;
pub mod release;
#[cfg(feature = "testhooks")]
pub mod soak;
#[cfg(feature = "testhooks")]
pub mod frametest;
pub mod actions;
pub mod captcha;
pub mod chat;
pub mod commands;
pub mod composer;
pub mod dms;
pub mod emoji;
pub mod forum;
pub mod friends;
pub mod guild;
pub mod home;
pub mod inbox;
pub mod cover;
pub mod covered;
pub mod quiet;
pub mod lock;
pub mod members;
pub mod message;
pub mod notifsettings;
pub mod pins;
pub mod profile;
pub mod richtext;
pub mod search;
pub mod servers;
pub mod settings;
pub mod signin;
pub mod touchtext;
pub mod util;
pub mod title_slot;
pub mod viewer;
pub mod hint;
pub mod widgets;
pub mod window;
pub mod you;

use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::t;
use window::Window;

fn id(s: &str) -> Option<Id> {
    s.parse().ok()
}

/// Opens what a notification, desktop action, link or CORDCTRL_PAGE points at: a tab ("servers",
/// "dms", "mentions"), "guild/<id>", "channel/<id>[/<message>]", "reply/<channel>", "members/<channel>",
/// "pins/<channel>", "search/<channel>", "profile/<user>[/<guild>]", "notify/<guild>",
/// "notify-channel/<channel>", "threads/<channel>", "new-post/<forum>", "emoji/<channel>",
/// "actions/<channel>/<message>", "viewer/<channel>/<message>", "commands/<channel>", "you",
/// "status", "friends", "settings", "app-lock", "signin", "signin-web", "signin-qr".
pub fn open_target(win: &Window, target: &str) {
    if lock::opens_later(target) {
        return;
    }
    if let Some(l) = target.strip_prefix("link/") {
        return open_link(win, l);
    }
    let parts: Vec<&str> = target.split('/').collect();
    let a1 = parts.get(1).and_then(|s| id(s));
    let a2 = parts.get(2).and_then(|s| id(s));
    match parts[0] {
        "servers" | "dms" | "mentions" => win.select_tab(parts[0]),
        "signin" => signin::open(win),
        "signin-web" => signin::browser(win),
        "signin-qr" => signin::qr(win),
        "settings" => settings::open(win),
        "app-lock" => lock::pin_request(win, lock::Request::Enable, || {}),
        _ if Client::current().is_none() => win.toast(t("Sign in first")),
        "guild" => {
            if let Some(g) = a1 {
                guild::open(win, g);
            }
        }
        "channel" => {
            if let Some(c) = a1 {
                chat::open_at(win, c, a2);
            }
        }
        // Reply on a notification.
        "reply" => {
            if let Some(c) = a1 {
                let m = crate::data::notify::last(c);
                chat::open_at(win, c, None);
                chat::write(c, m.as_ref());
            }
        }
        "members" => {
            if let Some(c) = a1 {
                members::open(win, c);
            }
        }
        "pins" => {
            if let Some(c) = a1 {
                pins::open(win, c);
            }
        }
        "search" => {
            if let Some(c) = a1 {
                search::open(win, c);
            }
        }
        "profile" => {
            if let Some(u) = a1 {
                profile::open(win, u, a2);
            }
        }
        "notify" => notifsettings::open_guild(win, a1),
        "notify-channel" => {
            if let Some(c) = a1 {
                notifsettings::open_channel(win, c);
            }
        }
        "threads" => {
            if let Some(c) = a1 {
                forum::open_threads(win, c);
            }
        }
        "new-post" => {
            if let Some(c) = a1 {
                forum::new_post(win, c);
            }
        }
        "emoji" => {
            if let Some(c) = a1 {
                emoji::pick(win, c, std::rc::Rc::new(|_| {}));
            }
        }
        "actions" => {
            if let (Some(c), Some(m)) = (a1, a2) {
                actions::open(win, c, m);
            }
        }
        "viewer" => {
            if let (Some(c), Some(m)) = (a1, a2) {
                viewer::open_message(win, c, m);
            }
        }
        "commands" => {
            if let Some(c) = a1 {
                commands::open(win, c);
            }
        }
        "you" => you::open(win),
        "status" => you::status(win),
        "friends" => friends::open(win, crate::i18n::t("Friends")),
        _ => {}
    }
}

/// Opens a Discord link (discord.com/channels/…, discord:// links); others go to the browser.
pub fn open_link(win: &Window, link: &str) {
    if lock::opens_later(&format!("link/{link}")) {
        return;
    }
    let path = link
        .strip_prefix("https://discord.com")
        .or_else(|| link.strip_prefix("https://ptb.discord.com"))
        .or_else(|| link.strip_prefix("https://canary.discord.com"))
        .or_else(|| link.strip_prefix("https://discordapp.com"))
        .or_else(|| link.strip_prefix("discord://-"))
        .or_else(|| link.strip_prefix("discord://"));
    if let Some(p) = path {
        let parts: Vec<&str> = p.trim_start_matches('/').split('/').collect();
        if parts.first() == Some(&"channels") {
            if let Some(c) = parts.get(2).and_then(|s| id(s)) {
                open_target(win, &format!("channel/{c}{}", parts.get(3).map(|m| format!("/{m}")).unwrap_or_default()));
                return;
            }
            if let Some(g) = parts.get(1).and_then(|s| id(s)) {
                open_target(win, &format!("guild/{g}"));
                return;
            }
        }
        if parts.first() == Some(&"users") {
            if let Some(u) = parts.get(1).and_then(|s| id(s)) {
                open_target(win, &format!("profile/{u}"));
                return;
            }
        }
    }
    if link.starts_with("http://") || link.starts_with("https://") {
        widgets::open_url(win, link);
    }
}
