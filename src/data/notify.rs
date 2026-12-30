// SPDX-License-Identifier: GPL-3.0-only
//! Notifications: a message that your Discord notification settings say should notify (worked out
//! in discord/state.rs, as Discord's apps do) becomes a phone notification, one per channel with
//! its latest lines; reading the channel here or on another device takes it away. Discord has no
//! push service for third-party apps, so CordCtrl keeps its own Gateway connection open in the
//! background for this (an XDG autostart entry with --background while "Keep running in the
//! background" is on); NtfyCtrl can't help, as nothing can push Discord messages to ntfy.

use std::cell::RefCell;
use std::collections::HashMap;

use cordcore::discord::markdown;
use cordcore::discord::model::Message;
use cordcore::discord::snowflake::Id;
use cordcore::discord::state::{NamesIn, Notify, Store};
use gtk::gio;
use gtk::prelude::*;

use crate::i18n::{f, t};

thread_local! {
    /// The lines shown per channel's notification.
    static LINES: RefCell<HashMap<Id, Vec<String>>> = RefCell::new(HashMap::new());
    /// The newest message in it, for Reply.
    static LAST: RefCell<HashMap<Id, Message>> = RefCell::new(HashMap::new());
    static TOKEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What only CordCtrl's own notifications know: any program can call the "Mark as read" action, and that one goes to
/// Discord. In a file, so that the buttons of notifications from before a restart go on working.
pub fn token_path() -> std::path::PathBuf {
    super::prefs::dir().join("notify-token")
}

fn token() -> String {
    if let Some(t) = TOKEN.with(|t| t.borrow().clone()) {
        return t;
    }
    let kept = std::fs::read_to_string(token_path()).ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let token = kept.unwrap_or_else(|| {
        let new: String = rand::random::<[u8; 32]>().iter().map(|b| format!("{b:02x}")).collect();
        // (Not written: it's good until CordCtrl ends.)
        let _ = super::guard::write_private(&token_path(), new.as_bytes());
        new
    });
    TOKEN.with(|t| t.replace(Some(token.clone())));
    token
}

/// Signed out: the buttons of what was shown until now do nothing any more.
pub fn forget_token() {
    TOKEN.with(|t| t.replace(None));
    let _ = std::fs::remove_file(token_path());
}

fn button(channel: Id) -> String {
    format!("{channel}|{}", token())
}

/// The channel of a "Mark as read" button, when it's one of CordCtrl's own.
pub fn from_button(value: &str) -> Option<Id> {
    let (channel, given) = value.split_once('|')?;
    let own = token();
    let same = given.len() == own.len() && given.bytes().zip(own.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    channel.parse().ok().filter(|_| same)
}

/// Whether CordCtrl stays running with its window closed.
pub fn background_wanted() -> bool {
    let p = super::prefs::load();
    p.background && p.notifications && super::account::signed_in()
}

fn autostart_path() -> std::path::PathBuf {
    gtk::glib::user_config_dir().join("autostart").join(format!("{}.desktop", crate::APP_ID))
}

/// Puts the autostart entry in place while background mode is on, and removes it otherwise.
/// Test instances never touch it.
pub fn sync_autostart() {
    // Test instances only with CORDCTRL_TEST_AUTOSTART (and a temporary HOME).
    if crate::test_mode() && crate::test_env("CORDCTRL_TEST_AUTOSTART").is_none() {
        return;
    }
    let p = autostart_path();
    if background_wanted() {
        let exe = crate::exe_path();
        let body = format!("[Desktop Entry]\nType=Application\nName=CordCtrl\nComment=Discord notifications\nExec={exe} --background\nIcon={}\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n", crate::APP_ID);
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, body);
    } else {
        let _ = std::fs::remove_file(&p);
    }
}

fn app() -> Option<gio::Application> {
    gio::Application::default()
}

fn id_for(channel: Id) -> String {
    format!("channel-{channel}")
}

fn icon_for(url: &str) -> Option<gio::Icon> {
    let p = super::images::disk_path(url);
    if p.exists() {
        // (The phone's own shell reads this file: never one the app itself wouldn't open.)
        if !crate::picsize::file_opens(&p, crate::picsize::SENT) {
            return None;
        }
        return Some(gio::FileIcon::new(&gio::File::for_path(p)).upcast());
    }
    // Next time it's there.
    super::images::load(url, |_| {});
    None
}

/// Shows (or updates) the notification for a message.
pub fn message(store: &Store, m: &Message, kind: &Notify, ep: &cordcore::discord::Endpoints) {
    let prefs = super::prefs::load();
    if !prefs.notifications || *kind == Notify::No {
        return;
    }
    let Some(app) = app() else { return };
    let ch = store.channels.get(&m.channel_id);
    let guild = m.guild_id.or_else(|| ch.and_then(|c| c.guild_id));
    let author = store.display_name(guild, m.author.id);
    let private = guild.is_none();
    let group = ch.is_some_and(|c| c.kind == 3);
    let title = match guild {
        Some(g) => {
            let gname = store.guilds.get(&g).map(|g| g.name.clone()).unwrap_or_default();
            format!("#{} · {gname}", store.channel_name(m.channel_id))
        }
        None if group => store.channel_name(m.channel_id),
        None => author.clone(),
    };
    let hide = !prefs.notification_text || (super::lock::enabled() && !super::lock::is_open());
    let mut text = markdown::plain(&markdown::parse(&m.content), &NamesIn { store, guild });
    if text.trim().is_empty() {
        text = if !m.attachments.is_empty() {
            t("sent a file").to_string()
        } else if !m.sticker_items.is_empty() {
            t("sent a sticker").to_string()
        } else if !m.embeds.is_empty() {
            t("sent an embed").to_string()
        } else if m.kind == 3 {
            t("started a call").to_string()
        } else {
            t("sent a message").to_string()
        };
    }
    let text: String = text.chars().take(300).collect();
    let line = if private && !group { text } else { format!("{author}: {text}") };
    let body = if hide {
        if *kind == Notify::Mention { t("New mention").to_string() } else { t("New message").to_string() }
    } else {
        LINES.with(|l| {
            let mut l = l.borrow_mut();
            let list = l.entry(m.channel_id).or_default();
            list.push(line);
            if list.len() > 4 {
                list.remove(0);
            }
            list.join("\n")
        })
    };
    let n = gio::Notification::new(if hide { "CordCtrl" } else { &title });
    n.set_body(Some(&body));
    n.set_priority(if *kind == Notify::Mention || private { gio::NotificationPriority::High } else { gio::NotificationPriority::Normal });
    n.set_category(Some("im.received"));
    if !hide {
        let url = cordcore::discord::api::avatar_url(ep, &m.author, 128);
        if let Some(icon) = icon_for(&url) {
            n.set_icon(&icon);
        }
    }
    n.set_default_action_and_target_value("app.open", Some(&format!("channel/{}/{}", m.channel_id, m.id).to_variant()));
    if store.can_send(m.channel_id) {
        LAST.with(|l| l.borrow_mut().insert(m.channel_id, m.clone()));
        n.add_button_with_target_value(t("Reply"), "app.open", Some(&format!("reply/{}", m.channel_id).to_variant()));
    }
    n.add_button_with_target_value(t("Mark as read"), "app.mark-read", Some(&button(m.channel_id).to_variant()));
    app.send_notification(Some(&id_for(m.channel_id)), &n);
}

/// The message a tap on Reply answers.
pub fn last(channel: Id) -> Option<Message> {
    LAST.with(|l| l.borrow().get(&channel).cloned())
}

/// Someone is calling you in a DM: CordCtrl can't answer (no voice), but tells you.
pub fn call(store: &Store, channel: Id, ringing: bool) {
    let Some(app) = app() else { return };
    let id = format!("call-{channel}");
    if !ringing || !super::prefs::load().notifications {
        app.withdraw_notification(&id);
        return;
    }
    let who = store.channel_name(channel);
    let n = gio::Notification::new(&f("{a0} is calling", &[("a0", &who)]));
    n.set_body(Some(t("Answer in the Discord app: CordCtrl can't do voice calls.")));
    n.set_priority(gio::NotificationPriority::Urgent);
    n.set_category(Some("call.incoming"));
    n.set_default_action_and_target_value("app.open", Some(&format!("channel/{channel}").to_variant()));
    app.send_notification(Some(&id), &n);
}

/// The channel was read (here or elsewhere): its notification goes.
pub fn withdraw(channel: Id) {
    LAST.with(|l| l.borrow_mut().remove(&channel));
    LINES.with(|l| l.borrow_mut().remove(&channel));
    if let Some(app) = app() {
        app.withdraw_notification(&id_for(channel));
    }
}

/// Every notification CordCtrl posted goes (sign out).
pub fn withdraw_all() {
    LAST.with(|l| l.borrow_mut().clear());
    let ids: Vec<Id> = LINES.with(|l| l.borrow_mut().drain().map(|(k, _)| k).collect());
    for c in ids {
        withdraw(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_buttons_count() {
        forget_token();
        let b = button(42);
        assert_eq!(from_button(&b), Some(42));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(token_path()).unwrap().permissions().mode() & 0o777, 0o600);
        // After a restart still.
        TOKEN.with(|t| t.replace(None));
        assert_eq!(from_button(&b), Some(42));
        // As before this version, without one, a wrong one, half of it.
        for v in ["42", "42|", "|", "", "42|0000000000000000000000000000000000000000000000000000000000000000", &b[..b.len() - 1]] {
            assert_eq!(from_button(v), None, "{v}");
        }
        forget_token();
        assert!(!token_path().exists());
        assert_eq!(from_button(&b), None);
        forget_token();
    }
}
