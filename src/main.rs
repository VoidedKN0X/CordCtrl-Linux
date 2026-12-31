// SPDX-License-Identifier: GPL-3.0-only
//! CordCtrl for Linux phones: a native Discord client on GTK4/libadwaita.
//!
//!   cordctrl                    open the app
//!   cordctrl --background       start without a window (at login: notifications)
//!   cordctrl --page=<target>    open a screen (dms, mentions, you, settings, channel/<id>…)
//!   cordctrl discord://…        a Discord link (also https://discord.com/channels/…)

/// A test or debug hook from the environment (`<APP>_TAB`, …): only in builds with the
/// `testhooks` feature; release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var($name);
        #[cfg(not(feature = "testhooks"))]
        let v: Result<String, std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

mod plain;
mod client;
mod data;
mod haptic;
mod i18n;
mod intact;
mod picsize;
mod rt;
mod saved;
mod theme;
mod ui;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::gio;

/// Started with --background: no window until asked for one.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

pub const APP_ID: &str = "com.vknxworks.CordCtrl";
pub const RES: &str = "/com/vknxworks/CordCtrl";

/// CORDCTRL_TEST=1: a separate instance for testing, with its own app ID, keyring items and
/// folders (cordctrl-test). It never touches the CordCtrl you use or your Discord sign-in.
pub fn test_mode() -> bool {
    if !cfg!(feature = "testhooks") {
        return false;
    }
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| crate::hook!("CORDCTRL_TEST").ok().map(std::ffi::OsString::from).is_some())
}

/// The application ID (also the keyring items' "application" attribute).
pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.CordCtrl.Test" } else { APP_ID }
}

/// This program's path for desktop entries (autostart): the installed ~/.local/bin/cordctrl when it
/// is there, otherwise the running file, never with the " (deleted)" that /proc/self/exe shows while
/// an update replaces it.
pub fn exe_path() -> String {
    let installed = gtk::glib::home_dir().join(".local/bin/cordctrl");
    let cur = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let cur = cur.strip_suffix(" (deleted)").unwrap_or(&cur).to_string();
    if installed.is_file() && (cur.is_empty() || !std::path::Path::new(&cur).is_file() || cur.ends_with("/.local/bin/cordctrl")) {
        return installed.to_string_lossy().to_string();
    }
    if cur.is_empty() { "cordctrl".to_string() } else { cur }
}

/// A test setting from the environment (only read by test instances, only in builds with the
/// `testhooks` feature).
#[inline(always)]
pub fn test_env(name: &str) -> Option<String> {
    if !cfg!(feature = "testhooks") || !test_mode() {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Films play in software here. The phone's video chip stands still for good when a film of some sizes jumps, also to
/// start over, and GTK's player lets nobody choose. (A choice that is there already counts.)
fn films_in_software() {
    const NAME: &str = "GST_PLUGIN_FEATURE_RANK";
    const NONE: &str = "v4l2h264dec:NONE,v4l2h265dec:NONE,v4l2vp9dec:NONE";
    let there = std::env::var(NAME).unwrap_or_default();
    if !there.contains("v4l2") {
        // SAFETY: called first in main, when there is no other thread yet.
        unsafe { std::env::set_var(NAME, if there.is_empty() { NONE.into() } else { format!("{there},{NONE}") }) };
    }
}

fn main() -> gtk::glib::ExitCode {
    films_in_software();
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // "Forgot PIN?": what it started is finished before anything shows.
    data::reset::finish();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    gio::resources_register_include!("cordctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: CordCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() && data::lock::is_open() {
                ui::lock::lock_now();
            }
        });
        let p = data::prefs::load();
        // For checking screens on a device: CORDCTRL_THEME=light|dark|black overrides the setting.
        let theme = test_env("CORDCTRL_THEME").unwrap_or(p.theme.clone());
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path(&format!("{RES}/icons"));
        }
        theme::init(RES, &theme, p.wallpaper_colour, p.reduce_transparency);
        #[cfg(feature = "testhooks")]
        ui::soak::font("CORDCTRL_TEST_FONT");
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        // A tapped notification or a desktop action: "channel/<id>", "dms", "mentions"…
        let open = gio::SimpleAction::new("open", Some(gtk::glib::VariantTy::STRING));
        let a = app.clone();
        open.connect_activate(move |_, v| {
            if let Some(target) = v.and_then(|v| v.str().map(str::to_owned)) {
                activate(&a, true);
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, &target);
                }
            }
        });
        app.add_action(&open);
        // "Mark as read" on a notification (only CordCtrl's own ones: they carry its token).
        let read = gio::SimpleAction::new("mark-read", Some(gtk::glib::VariantTy::STRING));
        read.connect_activate(move |_, v| {
            if let Some(id) = v.and_then(|v| v.str().and_then(data::notify::from_button)) {
                if let Some(c) = client::Client::current() {
                    c.ack(id, true);
                }
            }
        });
        app.add_action(&read);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        activate(app, !background && !BACKGROUND.swap(false, Ordering::SeqCst));
        for a in args.iter().skip(1) {
            if let Some(target) = a.strip_prefix("--page=") {
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, target);
                }
            } else if !a.starts_with("--") {
                if let Some(w) = ui::window::Window::current() {
                    ui::open_link(&w, a);
                }
            }
        }
        0.into()
    });
    app.connect_activate(|app| activate(app, !BACKGROUND.swap(false, Ordering::SeqCst)));
    app.connect_open(|app, files, _| {
        activate(app, true);
        let Some(w) = ui::window::Window::current() else { return };
        for f in files {
            ui::open_link(&w, &f.uri());
        }
    });
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--background") {
        args.remove(i);
        BACKGROUND.store(true, Ordering::SeqCst);
    }
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, show: bool) {
    // Started at login (--background) while background mode is off (a stale entry): nothing to do.
    if !show && ui::window::Window::current().is_none() && !data::notify::background_wanted() {
        // And the stale entry goes.
        data::notify::sync_autostart();
        return;
    }
    if let Some(w) = ui::window::Window::current() {
        if show {
            w.present();
        }
        return;
    }
    let win = ui::window::Window::new(app);
    // Stays alive with the window closed while background mode is on (notifications).
    std::mem::forget(app.hold());
    win.start();
    if show {
        win.present();
    }
    // For checking on a device: CORDCTRL_TEST_CLOSE=<s> closes the window (background mode),
    // CORDCTRL_TEST_QUIT=<s> takes its notifications away and quits.
    if let Some(s) = test_env("CORDCTRL_TEST_CLOSE").and_then(|v| v.parse::<u32>().ok()) {
        gtk::glib::timeout_add_seconds_local_once(s, || {
            if let Some(w) = ui::window::Window::current() {
                w.widget().close();
            }
        });
    }
    if let Some(s) = test_env("CORDCTRL_TEST_QUIT").and_then(|v| v.parse::<u32>().ok()) {
        let a = app.clone();
        gtk::glib::timeout_add_seconds_local_once(s, move || {
            data::notify::withdraw_all();
            a.quit();
        });
    }
    let a = app.clone();
    gtk::glib::timeout_add_seconds_local(30, move || {
        let visible = ui::window::Window::current().is_some_and(|w| w.widget().is_visible());
        if !visible && !data::notify::background_wanted() {
            a.quit();
            return gtk::glib::ControlFlow::Break;
        }
        gtk::glib::ControlFlow::Continue
    });
}
