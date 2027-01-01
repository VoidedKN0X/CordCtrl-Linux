// SPDX-License-Identifier: GPL-3.0-only
//! You: your profile, your status (online, idle, do not disturb, invisible) and custom status,
//! friends, settings, and signing out (Discord revokes the token).

use adw::prelude::*;
use cordcore::discord::proto::CustomStatus;

use crate::client::{Client, Up};
use crate::i18n::t;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

const REPO_URL: &str = "https://github.com/VoidedKN0X/CordCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/CordCtrl-Linux/issues";
const LICENCE_URL: &str = "https://github.com/VoidedKN0X/CordCtrl-Linux/blob/main/LICENSE";
const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";

const STATUSES: [&str; 4] = ["online", "idle", "dnd", "invisible"];

fn status_hint(s: &str) -> &'static str {
    match s {
        "dnd" => t("No notifications, here or anywhere"),
        "invisible" => t("You show as offline, but can use Discord"),
        "idle" => t("Shown as away"),
        _ => t("Shown as online"),
    }
}

/// Choosing your status.
pub fn status(win: &Window) {
    let Some(c) = Client::current() else { return };
    let current = c.store().status.clone();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_bottom(18).build();
    let d = widgets::sheet(win, t("Status"), &list);
    for s in STATUSES {
        let row = adw::ActionRow::builder().title(widgets::status_name(s)).subtitle(status_hint(s)).activatable(true).build();
        row.add_prefix(&widgets::status_tile(s));
        if s == current {
            row.add_suffix(&gtk::Image::from_icon_name("object-select-symbolic"));
        }
        let (d, c, w) = (d.clone(), c.clone(), win.clone());
        row.connect_activated(move |_| {
            let custom = c.store().settings.custom_now(cordcore::discord::snowflake::now_ms()).cloned();
            c.set_status(s, custom, refused(&w));
            d.close();
        });
        list.append(&row);
    }
}

/// Says why a status wasn't taken.
fn refused(win: &Window) -> impl FnOnce(anyhow::Error) + 'static {
    let w = win.clone();
    move |e| w.toast(&crate::ui::util::humanize(&e))
}

/// When an own status goes away by itself.
#[derive(Clone, Copy, PartialEq)]
enum Ends {
    /// As it was set before.
    Kept,
    Never,
    Minutes(i64),
    Midnight,
}

/// The end in seconds since 1970, chosen at `now`; `before`: the one it had.
fn status_end(ends: Ends, now: i64, before: Option<i64>, zone: &gtk::glib::TimeZone) -> Option<i64> {
    match ends {
        Ends::Kept => before,
        Ends::Never => None,
        Ends::Minutes(m) => Some(now + m * 60),
        Ends::Midnight => {
            let d = gtk::glib::DateTime::from_unix_utc(now).and_then(|d| d.to_timezone(zone)?.add_days(1));
            d.and_then(|d| gtk::glib::DateTime::new(zone, d.year(), d.month(), d.day_of_month(), 0, 0, 0.0)).ok().map(|d| d.to_unix())
        }
    }
}

/// Editing your custom status (text, an emoji, how long).
fn custom_status(win: &Window) {
    let Some(c) = Client::current() else { return };
    let cur = c.store().settings.custom_now(cordcore::discord::snowflake::now_ms()).cloned().unwrap_or_default();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(18);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let emoji = gtk::Entry::builder().text(&cur.emoji_name).max_width_chars(3).width_chars(3).placeholder_text("🙂").build();
    crate::ui::hint::fits(&emoji);
    let text = gtk::Entry::builder().text(&cur.text).hexpand(true).placeholder_text(t("What's up?")).max_length(128).build();
    crate::ui::hint::fits(&text);
    line.append(&emoji);
    line.append(&text);
    body.append(&line);
    // One that ends keeps its end until another one is chosen.
    let now = || cordcore::discord::snowflake::now_ms();
    let before = Some(cur.expires_at_ms).filter(|e| *e > now());
    let mut lengths: Vec<(Ends, String)> = vec![(Ends::Never, t("Don't clear").into()), (Ends::Minutes(30), t("30 minutes").into()), (Ends::Minutes(60), t("1 hour").into()), (Ends::Minutes(240), t("4 hours").into()), (Ends::Midnight, t("Today").into())];
    if let Some(e) = before {
        lengths.insert(0, (Ends::Kept, crate::ui::util::message_time(e as i64)));
    }
    let chosen = std::rc::Rc::new(std::cell::Cell::new(lengths[0].0));
    let c2 = chosen.clone();
    body.append(&widgets::chips(lengths, Some(chosen.get()), move |v| c2.set(v)));
    let d = widgets::sheet(win, t("Custom status"), &body);
    d.set_focus(Some(&text));
    let save = widgets::cta(t("Save"), None, {
        let (d, c, w, emoji, text) = (d.clone(), c.clone(), win.clone(), emoji.clone(), text.clone());
        move |_| {
            let expires = match chosen.get() {
                Ends::Kept => before.unwrap_or(0),
                e => status_end(e, now() as i64 / 1000, None, &gtk::glib::TimeZone::local()).map_or(0, |s| s as u64 * 1000),
            };
            let emoji = emoji.text().to_string();
            // (A server's own emoji, set elsewhere, stays when you leave it.)
            let id = if emoji == cur.emoji_name { cur.emoji_id } else { 0 };
            let cs = CustomStatus { text: text.text().to_string(), emoji_id: id, emoji_name: emoji, expires_at_ms: expires };
            let status = c.store().status.clone();
            let keep = if cs.text.is_empty() && cs.emoji_name.is_empty() { None } else { Some(cs) };
            c.set_status(&status, keep, refused(&w));
            d.close();
        }
    });
    body.append(&save);
    let clear = gtk::Button::builder().label(t("Clear status")).css_classes(["flat"]).build();
    let (d2, c2, w) = (d.clone(), c.clone(), win.clone());
    clear.connect_clicked(move |_| {
        let status = c2.store().status.clone();
        c2.set_status(&status, None, refused(&w));
        d2.close();
    });
    body.append(&clear);
}

fn fill(win: &Window, body: &gtk::Box) {
    widgets::clear(body);
    let Some(c) = Client::current() else { return };
    let (me, status, custom) = {
        let st = c.store();
        (st.me.clone(), st.status.clone(), st.settings.custom_now(cordcore::discord::snowflake::now_ms()).cloned())
    };
    let head = gtk::Box::new(gtk::Orientation::Vertical, 8);
    head.add_css_class("you-head");
    head.append(&widgets::avatar(&me, 96, Some(&status)));
    head.append(&gtk::Label::builder().label(me.display_name()).justify(gtk::Justification::Center).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["profile-name"]).build());
    head.append(&gtk::Label::builder().label(me.tag()).justify(gtk::Justification::Center).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["dim-label"]).build());
    body.append(&head);
    let g = Group::new(Some(t("Status")));
    let w = win.clone();
    let row = widgets::nav_row(&widgets::status_name(&status), Some(status_hint(&status)), None, move || self::status(&w));
    row.add_prefix(&widgets::status_tile(&status));
    g.add(&row);
    let w = win.clone();
    let cs_text = custom.as_ref().map(|c| format!("{} {}", c.emoji_name, c.text).trim().to_string()).filter(|s| !s.is_empty());
    g.add(&widgets::nav_row(t("Custom status"), Some(cs_text.as_deref().unwrap_or(t("Set a custom status"))), Some("face-smile-symbolic"), move || custom_status(&w)));
    body.append(&g.root);
    let g = Group::new(None);
    let w = win.clone();
    g.add(&widgets::nav_row(t("Profile"), None, Some("avatar-default-symbolic"), move || crate::ui::profile::open(&w, me.id, None)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Friends"), None, Some("system-users-symbolic"), move || crate::ui::friends::open(&w, t("Friends"))));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Direct message notifications"), None, Some("preferences-system-notifications-symbolic"), move || crate::ui::notifsettings::open_guild(&w, None)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Settings"), None, Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    body.append(&g.root);
    let g = Group::new(None).with_footer(t("Signing out tells Discord to end this sign-in (the token stops working) and removes everything about your account from this phone."));
    let w = win.clone();
    g.add(&widgets::button_row(t("Sign out"), None, Some("system-log-out-symbolic"), move || sign_out(&w)));
    body.append(&g.root);
    about(win, body);
}

/// Reporting a bug, the source code, the licence, and supporting CordCtrl.
fn about(win: &Window, body: &gtk::Box) {
    let g = Group::new(Some(t("About")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Report a bug"), Some(t("Found a problem or have an idea? Open an issue on GitHub")), Some("cordctrl-bug-symbolic"), move || widgets::open_url(&w, ISSUES_URL)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Source code"), Some("github.com/VoidedKN0X/CordCtrl-Linux"), Some("cordctrl-code-symbolic"), move || widgets::open_url(&w, REPO_URL)));
    let w = win.clone();
    let lic = widgets::button_row(t("Licence"), Some(t("GNU General Public License v3.0")), Some("cordctrl-gavel-symbolic"), move || widgets::open_url(&w, LICENCE_URL));
    lic.add_suffix(&gtk::Label::builder().label("GPL-3.0").css_classes(["dim-label"]).build());
    g.add(&lic);
    body.append(&g.root);
    let foot = gtk::Box::new(gtk::Orientation::Vertical, 12);
    foot.set_margin_top(18);
    foot.set_margin_start(20);
    foot.set_margin_end(20);
    let b = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("cordctrl-heart-symbolic").label(t("Support CordCtrl")).build()).css_classes(["cta"]).build();
    crate::ui::fit::button(&b);
    let w = win.clone();
    b.connect_clicked(move |_| widgets::open_url(&w, SPONSOR_URL));
    foot.append(&b);
    foot.append(&gtk::Label::builder().label(t("GOOGLE-FREE · TELEMETRY-FREE · ARM64")).justify(gtk::Justification::Center).wrap(true).css_classes(["footer-badges"]).build());
    foot.append(&gtk::Label::builder().label(crate::i18n::f("CordCtrl {version} · VKNXWorks", &[("version", &env!("CARGO_PKG_VERSION"))])).justify(gtk::Justification::Center).wrap(true).css_classes(["dim-label", "caption"]).build());
    body.append(&foot);
}

pub fn sign_out(win: &Window) {
    let w = win.clone();
    widgets::confirm(win, t("Sign out?"), Some(t("Discord ends this sign-in, and CordCtrl forgets your account on this phone.")), t("Sign out"), true, move || {
        let Some(c) = Client::current() else { return };
        let w = w.clone();
        crate::rt::spawn_local(async move {
            c.sign_out().await;
            w.toast(t("Signed out"));
            w.show_main();
        });
    });
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("You"), &widgets::scroll(&body));
    fill(win, &body);
    if let Some(c) = Client::current() {
        let (w, b) = (win.clone(), body.clone());
        c.subscribe(&body, move |u| {
            if matches!(u, Up::Change(cordcore::discord::state::Change::Settings | cordcore::discord::state::Change::Everything)) {
                fill(&w, &b);
            }
        });
    }
    win.push(&page);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_a_status_goes_away() {
        let zone = gtk::glib::TimeZone::from_identifier(Some("+01:00")).unwrap();
        // 28 March 2026, 20:15.
        let now = 1_774_725_300;
        assert_eq!(status_end(Ends::Never, now, Some(5), &zone), None);
        assert_eq!(status_end(Ends::Kept, now, Some(5), &zone), Some(5));
        assert_eq!(status_end(Ends::Minutes(30), now, Some(5), &zone), Some(now + 1800));
        assert_eq!(status_end(Ends::Midnight, now, None, &zone), Some(now + 3 * 3600 + 45 * 60));
        // At midnight itself: the whole day.
        let night = now + 3 * 3600 + 45 * 60;
        assert_eq!(status_end(Ends::Midnight, night, None, &zone), Some(night + 86400));
    }
}
