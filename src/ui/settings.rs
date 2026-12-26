// SPDX-License-Identifier: GPL-3.0-only
//! Settings: appearance, notifications and background mode, chat (Enter key, link previews,
//! pictures on mobile data, GIFs, spoilers, clock, compact messages), security (the app lock), the
//! settings backup, and about (with the honest note on Discord's terms).

use adw::prelude::*;

use crate::data::{lock, prefs};
use crate::i18n::t;
use crate::ui::lock::Request;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub fn lock_timeouts() -> Vec<(String, String)> {
    vec![
        ("IMMEDIATELY".into(), t("As soon as you leave the app").into()),
        ("MINUTE_1".into(), t("After 1 minute away").into()),
        ("MINUTES_5".into(), t("After 5 minutes away").into()),
        ("MINUTES_15".into(), t("After 15 minutes away").into()),
        ("HOUR_1".into(), t("After 1 hour away").into()),
        ("RESTART".into(), t("Only when the app restarts").into()),
    ]
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Settings"), &widgets::scroll(&body));
    page.set_tag(Some("settings"));
    fill(win, &body);
    let (w, b) = (win.clone(), body.clone());
    let first = std::cell::Cell::new(true);
    page.connect_showing(move |_| {
        if !first.replace(false) {
            fill(&w, &b);
        }
    });
    win.push(&page);
}

fn fill(win: &Window, body: &gtk::Box) {
    widgets::clear(body);
    let s = prefs::load();

    let g = Group::new(Some(t("Appearance")));
    let themes = vec![("system".to_string(), t("Follow system").to_string()), ("light".into(), t("Light").into()), ("dark".into(), t("Dark").into()), ("black".into(), t("Pure black").into())];
    g.add(&widgets::choice_row(win, t("Theme"), Some("weather-clear-night-symbolic"), themes, s.theme.clone(), |v: String| {
        prefs::update(|p| p.theme = v.clone());
        crate::theme::apply(&v);
    }));
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use the phone's accent colour")), Some("applications-graphics-symbolic"), s.wallpaper_colour, |on| {
        let p = prefs::update(|p| p.wallpaper_colour = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Reduce transparency"), Some(t("Solid bars instead of see-through")), Some("view-reveal-symbolic"), s.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Compact messages"), Some(t("No pictures next to messages")), Some("view-list-symbolic"), s.compact, |on| {
        prefs::update(|p| p.compact = on);
    }));
    body.append(&g.root);

    let g = Group::new(Some(t("Notifications"))).with_footer(t("Which messages notify follows your Discord notification settings (per server, channel and DM, and Do Not Disturb). Discord has no push service for other apps, so CordCtrl keeps its own connection open in the background for this; NtfyCtrl can't carry Discord notifications."));
    g.add(&widgets::switch_row(t("Notifications"), None, Some("preferences-system-notifications-symbolic"), s.notifications, |on| {
        prefs::update(|p| p.notifications = on);
        crate::data::notify::sync_autostart();
    }));
    g.add(&widgets::switch_row(t("Show message text"), Some(t("Hidden while CordCtrl is locked")), Some("view-conceal-symbolic"), s.notification_text, |on| {
        prefs::update(|p| p.notification_text = on);
    }));
    g.add(&widgets::switch_row(t("Run in the background"), Some(t("Starts at login and stays connected for notifications. Off: no notifications while CordCtrl is closed")), Some("system-run-symbolic"), s.background, |on| {
        prefs::update(|p| p.background = on);
        crate::data::notify::sync_autostart();
    }));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Direct message notifications"), None, Some("cordctrl-chat-symbolic"), move || crate::ui::notifsettings::open_guild(&w, None)));
    body.append(&g.root);

    let g = Group::new(Some(t("Chat")));
    g.add(&widgets::switch_row(t("Enter key sends"), Some(t("Otherwise Enter starts a new line")), Some("input-keyboard-symbolic"), s.enter_sends, |on| {
        prefs::update(|p| p.enter_sends = on);
    }));
    g.add(&widgets::switch_row(t("Link previews"), Some(t("Show previews of links under messages")), Some("insert-link-symbolic"), s.embeds, |on| {
        prefs::update(|p| p.embeds = on);
    }));
    let media = vec![("always".to_string(), t("Always").to_string()), ("wifi".into(), t("Not on mobile data").into()), ("tap".into(), t("Only when tapped").into())];
    g.add(&widgets::choice_row(win, t("Load pictures"), Some("image-x-generic-symbolic"), media, s.load_media.clone(), |v: String| {
        prefs::update(|p| p.load_media = v.clone());
    }));
    g.add(&widgets::switch_row(t("Play GIFs automatically"), None, Some("media-playback-start-symbolic"), s.autoplay_gifs, |on| {
        prefs::update(|p| p.autoplay_gifs = on);
    }));
    g.add(&widgets::switch_row(t("Show spoilers"), Some(t("Without tapping them first")), Some("view-reveal-symbolic"), s.reveal_spoilers, |on| {
        prefs::update(|p| p.reveal_spoilers = on);
    }));
    g.add(&widgets::switch_row(t("24-hour clock"), None, Some("preferences-system-time-symbolic"), s.clock_24h, |on| {
        prefs::update(|p| p.clock_24h = on);
    }));
    body.append(&g.root);

    let g = Group::new(Some(t("Links"))).with_footer(t("discord:// links from other apps open here. Web links to discord.com open in your browser, which can hand them on."));
    let is_default = gtk::gio::AppInfo::default_for_uri_scheme("discord").is_some_and(|a| a.id().is_some_and(|i| i.starts_with(crate::APP_ID)));
    let w = win.clone();
    g.add(&widgets::button_row(t("Use as default for Discord links"), Some(if is_default { t("CordCtrl opens them") } else { t("Another app or none opens them") }), Some("insert-link-symbolic"), move || {
        use gtk::gio::prelude::*;
        let id = format!("{}.desktop", crate::APP_ID);
        let ok = gtk::gio::AppInfo::all().into_iter().find(|a| a.id().as_deref() == Some(id.as_str())).is_some_and(|a| a.set_as_default_for_type("x-scheme-handler/discord").is_ok());
        w.toast(if ok { t("CordCtrl now opens Discord links") } else { t("Couldn't change the default app (is CordCtrl installed?)") });
    }));
    body.append(&g.root);

    let g = Group::new(Some(t("Security")));
    let on = lock::enabled();
    let w = win.clone();
    g.add(&widgets::switch_row(t("App lock"), Some(t("Ask for a PIN or fingerprint to open CordCtrl")), Some("system-lock-screen-symbolic"), on, move |v| {
        let w2 = w.clone();
        let done = move || {
            if let Some(s) = w2.nav().find_page("settings") {
                let _ = s;
            }
        };
        if v {
            crate::ui::lock::pin_request(&w, Request::Enable, done);
        } else {
            crate::ui::lock::pin_request(&w, Request::Disable, done);
        }
    }));
    if on {
        let w = win.clone();
        g.add(&widgets::choice_row(win, t("Lock again"), Some("preferences-system-time-symbolic"), lock_timeouts(), s.lock_timeout.clone(), |v: String| {
            prefs::update(|p| p.lock_timeout = v.clone());
        }));
        g.add(&widgets::nav_row(t("Change app PIN"), None, Some("dialog-password-symbolic"), move || crate::ui::lock::pin_request(&w, Request::Change, || {})));
        let w = win.clone();
        g.add(&crate::ui::lock::fingerprint_row(&w));
    }
    body.append(&g.root);

    let g = Group::new(Some(t("Backup"))).with_footer(t("Only CordCtrl's own settings: your Discord account, messages and Discord settings stay on Discord."));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Save settings to a file"), None, Some("document-save-symbolic"), move || backup_save(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Restore settings from a file"), None, Some("document-open-symbolic"), move || backup_restore(&w)));
    body.append(&g.root);

    let g = Group::new(Some(t("About"))).with_footer(t("CordCtrl is not made by Discord. Discord's terms don't allow third-party clients; accounts using them can (rarely) be flagged. CordCtrl behaves like Discord's own web app and never automates anything, but use it at your own risk."));
    g.add(&widgets::row("CordCtrl", Some(&format!("{} {}", t("Version"), env!("CARGO_PKG_VERSION"))), Some("help-about-symbolic")));
    g.add(&widgets::row(t("Voice and video calls"), Some(t("Not in CordCtrl: join voice channels and calls from the Discord app.")), Some("call-start-symbolic")));
    g.add(&widgets::row(t("Licence"), Some("GPL-3.0"), Some("text-x-generic-symbolic")));
    body.append(&g.root);
}

fn backup_save(win: &Window) {
    crate::ui::lock::expect_return();
    let d = gtk::FileDialog::builder().title(t("Save settings to a file")).initial_name("cordctrl-settings.json").modal(true).build();
    let w = win.clone();
    d.save(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let text = prefs::export();
        match file.replace_contents(text.as_bytes(), None, false, gtk::gio::FileCreateFlags::REPLACE_DESTINATION, gtk::gio::Cancellable::NONE) {
            Ok(_) => w.toast(t("Settings saved")),
            Err(e) => w.toast(&e.to_string()),
        }
    });
}

fn backup_restore(win: &Window) {
    crate::ui::lock::expect_return();
    let d = gtk::FileDialog::builder().title(t("Restore settings from a file")).modal(true).build();
    let w = win.clone();
    d.open(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let w = w.clone();
        file.load_contents_async(gtk::gio::Cancellable::NONE, move |r| match r.map_err(anyhow::Error::from).and_then(|(b, _)| prefs::import(&String::from_utf8_lossy(&b))) {
            Ok((p, saved)) => {
                crate::theme::apply(&p.theme);
                crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
                crate::data::notify::sync_autostart();
                if saved {
                    w.toast(t("Settings restored"));
                }
                w.pop();
            }
            Err(e) => w.toast(&e.to_string()),
        });
    });
}
