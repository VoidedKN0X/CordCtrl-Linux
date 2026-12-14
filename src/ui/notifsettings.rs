// SPDX-License-Identifier: GPL-3.0-only
//! Your Discord notification settings, changed on Discord itself (so they hold everywhere): for a
//! server (all messages, only mentions, nothing; mute for a while; @everyone and role mentions)
//! and for a channel or DM (its own level, or the server's; mute).

use adw::prelude::*;
use cordcore::discord::snowflake::Id;
use serde_json::{Value, json};

use crate::client::Client;
use crate::i18n::t;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

fn levels(with_default: bool) -> Vec<(u8, String)> {
    let mut v = vec![(0, t("All messages").to_string()), (1, t("Only @mentions").to_string()), (2, t("Nothing").to_string())];
    if with_default {
        v.push((3, t("Use the server's setting").to_string()));
    }
    v
}

/// Mute lengths in minutes (0: until turned back on).
fn mute_lengths() -> Vec<(i64, String)> {
    vec![(15, t("For 15 minutes").into()), (60, t("For 1 hour").into()), (180, t("For 3 hours").into()), (480, t("For 8 hours").into()), (1440, t("For 24 hours").into()), (0, t("Until I turn it back on").into())]
}

fn mute_config(minutes: i64) -> Value {
    if minutes == 0 {
        return json!({ "selected_time_window": -1, "end_time": Value::Null });
    }
    let end = gtk::glib::DateTime::now_utc().ok().and_then(|d| d.add_minutes(minutes as i32).ok()).and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string());
    json!({ "selected_time_window": minutes * 60, "end_time": end })
}

fn save(win: &Window, guild: Option<Id>, body: Value) {
    let Some(c) = Client::current() else { return };
    let w = win.clone();
    crate::rt::spawn_local(async move {
        match c.call(move |r| async move { r.guild_settings(guild, body).await }).await {
            Ok(s) => {
                let v = serde_json::to_value(&s).unwrap_or_default();
                let ch = c.store_mut().apply("USER_GUILD_SETTINGS_UPDATE", &v);
                for x in ch {
                    c.emit(crate::client::Up::Change(x));
                }
            }
            Err(e) => w.toast(&crate::ui::util::humanize(&e)),
        }
    });
}

/// A server's settings (None: your DM settings).
pub fn open_guild(win: &Window, guild: Option<Id>) {
    let Some(c) = Client::current() else { return };
    let (s, name, default_level) = {
        let st = c.store();
        (st.guild_settings.get(&guild).cloned().unwrap_or_default(), guild.and_then(|g| st.guilds.get(&g).map(|x| x.name.clone())).unwrap_or_else(|| t("Direct messages").to_string()), guild.and_then(|g| st.guilds.get(&g).map(|x| x.default_notifications)).unwrap_or(0))
    };
    let body = widgets::column();
    if let Some(g) = guild {
        let level = if s.message_notifications == 3 { default_level } else { s.message_notifications };
        let grp = Group::new(Some(t("Notify me about"))).with_footer(t("CordCtrl follows these Discord settings for its notifications. Do Not Disturb silences everything."));
        let w = win.clone();
        grp.add(&widgets::choice_row(win, t("Messages"), Some("preferences-system-notifications-symbolic"), levels(false), level, move |v| save(&w, Some(g), json!({ "message_notifications": v }))));
        let w = win.clone();
        grp.add(&widgets::switch_row(t("Suppress @everyone and @here"), None, Some("cordctrl-at-symbolic"), s.suppress_everyone, move |on| save(&w, Some(g), json!({ "suppress_everyone": on }))));
        let w = win.clone();
        grp.add(&widgets::switch_row(t("Suppress all role @mentions"), None, Some("system-users-symbolic"), s.suppress_roles, move |on| save(&w, Some(g), json!({ "suppress_roles": on }))));
        let w = win.clone();
        grp.add(&widgets::switch_row(t("Mute new events"), None, Some("x-office-calendar-symbolic"), s.mute_scheduled_events, move |on| save(&w, Some(g), json!({ "mute_scheduled_events": on }))));
        body.append(&grp.root);
    }
    let muted = cordcore::discord::state::mute_active(s.muted, &s.mute_config, gtk::glib::real_time() / 1000);
    let mg = Group::new(Some(t("Mute"))).with_footer(t("Muted: no notifications and no unread marks, except when you're mentioned."));
    let until = s.mute_config.as_ref().and_then(|m| m.end_time.as_deref()).and_then(cordcore::discord::model::parse_time_ms).filter(|_| muted);
    let sub = match (muted, until) {
        (true, Some(u)) => Some(crate::i18n::f("Muted until {a0}", &[("a0", &crate::ui::util::message_time(u))])),
        (true, None) => Some(t("Muted").to_string()),
        _ => None,
    };
    let w = win.clone();
    let title = if guild.is_some() { t("Mute server") } else { t("Mute all DMs") };
    mg.add(&widgets::button_row(if muted { t("Unmute") } else { title }, sub.as_deref(), Some("audio-volume-muted-symbolic"), move || {
        if muted {
            save(&w, guild, json!({ "muted": false, "mute_config": Value::Null }));
            w.pop();
        } else {
            let w2 = w.clone();
            widgets::choose(&w, title, None, mute_lengths(), None, move |m| {
                save(&w2, guild, json!({ "muted": true, "mute_config": mute_config(m) }));
                w2.pop();
            });
        }
    }));
    body.append(&mg.root);
    let (page, _) = widgets::page(&name, &widgets::scroll(&body));
    win.push(&page);
}

/// A channel's (or DM's) own settings.
pub fn open_channel(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let (guild, name, ov, private) = {
        let st = c.store();
        let ch = st.channels.get(&channel);
        let g = ch.and_then(|x| x.guild_id);
        let ov = st.guild_settings.get(&g).and_then(|s| s.channel_overrides.iter().find(|o| o.channel_id == channel).cloned()).unwrap_or(cordcore::discord::model::ChannelOverride { channel_id: channel, message_notifications: 3, ..Default::default() });
        (g, st.channel_name(channel), ov, ch.is_some_and(|x| x.is_private()))
    };
    let body = widgets::column();
    let key = channel.to_string();
    if !private {
        let grp = Group::new(Some(t("Notify me about")));
        let (w, k) = (win.clone(), key.clone());
        grp.add(&widgets::choice_row(win, t("Messages"), Some("preferences-system-notifications-symbolic"), levels(true), ov.message_notifications, move |v| save(&w, guild, json!({ "channel_overrides": { k.clone(): { "message_notifications": v } } }))));
        body.append(&grp.root);
    }
    let muted = cordcore::discord::state::mute_active(ov.muted, &ov.mute_config, gtk::glib::real_time() / 1000);
    let mg = Group::new(Some(t("Mute"))).with_footer(t("Muted: no notifications and no unread marks, except when you're mentioned."));
    let (w, k) = (win.clone(), key.clone());
    let title = if private { t("Mute conversation") } else { t("Mute channel") };
    mg.add(&widgets::button_row(if muted { t("Unmute") } else { title }, if muted { Some(t("Muted")) } else { None }, Some("audio-volume-muted-symbolic"), move || {
        if muted {
            save(&w, guild, json!({ "channel_overrides": { k.clone(): { "muted": false, "mute_config": Value::Null } } }));
            w.pop();
        } else {
            let (w2, k2) = (w.clone(), k.clone());
            widgets::choose(&w, title, None, mute_lengths(), None, move |m| {
                save(&w2, guild, json!({ "channel_overrides": { k2.clone(): { "muted": true, "mute_config": mute_config(m) } } }));
                w2.pop();
            });
        }
    }));
    body.append(&mg.root);
    if let Some(g) = guild {
        let sg = Group::new(None);
        let w = win.clone();
        sg.add(&widgets::nav_row(t("Server notification settings"), None, Some("cordctrl-servers-symbolic"), move || open_guild(&w, Some(g))));
        body.append(&sg.root);
    }
    let (page, _) = widgets::page(&if private { name } else { format!("#{name}") }, &widgets::scroll(&body));
    win.push(&page);
}
