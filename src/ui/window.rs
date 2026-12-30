// SPDX-License-Identifier: GPL-3.0-only
//! The one window: a navigation stack (tabs at the bottom, pushed screens on top), toasts, and the
//! app lock watching when you leave and come back. Closing it keeps CordCtrl running in the
//! background (for notifications) while that's on.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::client::Client;
use crate::data::{account, lock};

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    /// The last message shown.
    said: RefCell<Option<(String, adw::Toast)>>,
    tabs: RefCell<Option<adw::ViewStack>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// Tells the client whether you look at the app (a channel on screen is then read).
pub fn report_state(w: &adw::ApplicationWindow) {
    if let Some(c) = Client::current() {
        // Behind the lock nothing is read.
        c.window_state(w.is_visible(), w.is_active() && !crate::ui::cover::shown(w));
    }
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder().application(app).title("CordCtrl").default_width(400).default_height(800).width_request(360).height_request(120).build();
        crate::ui::cover::install(&win, &toasts);
        crate::ui::widgets::watch_press(&win);
        win.connect_close_request(|w| {
            if crate::data::notify::background_wanted() {
                w.set_visible(false);
                crate::ui::lock::on_background();
                report_state(w);
                gtk::glib::Propagation::Stop
            } else {
                if let Some(a) = w.application() {
                    a.quit();
                }
                gtk::glib::Propagation::Proceed
            }
        });
        win.connect_is_active_notify(|w| {
            if w.is_active() {
                account::try_now();
                crate::ui::lock::on_foreground();
            } else {
                crate::ui::lock::on_background();
            }
            report_state(w);
        });
        win.connect_visible_notify(report_state);
        // Typing in a question goes on when the window gets lower or is turned (calm.rs).
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        crate::ui::release::watch(&win, &nav);
        crate::ui::touchtext::install(&win);
        let this = Self(Rc::new(Inner { win, nav, toasts, said: RefCell::default(), tabs: RefCell::new(None) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        // Locked before it's on the screen again, not once it is.
        crate::ui::lock::before_showing();
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    /// Messages sit above the floating tab bar while the tabs show, and in a chat above the field where you write, not on it.
    fn lift_toasts(&self) {
        if self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home" || t.starts_with("chat-")) {
            self.0.toasts.add_css_class("above-bar");
        } else {
            self.0.toasts.remove_css_class("above-bar");
        }
    }
    pub fn toast(&self, t: &str) {
        self.say(t, false);
    }
    /// `page`: on the page, whatever is open over it.
    fn say(&self, t: &str, page: bool) {
        // A long text wraps (a toast wider than the phone would stick out of the window).
        let toast = adw::Toast::new("");
        // Fewer characters a line when the text is large, or the message is measured wider than the screen,
        // too low for its lines, and the first and last line are cut off.
        let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
        // (But as many as its longest word has, up to 19: a word stays whole where there is room.)
        let chars = t.split_whitespace().map(|w| w.chars().count() as i32).max().unwrap_or(0).min(19).max(chars);
        let label = gtk::Label::builder().label(t).wrap(t.chars().count() > chars as usize).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).justify(gtk::Justification::Center).build();
        toast.set_custom_title(Some(&label));
        toast.set_timeout(4);
        self.lift_toasts();
        // The same message again: once, or they wait for each other for as long as there are.
        if let Some((_, old)) = self.0.said.replace(Some((t.to_string(), toast.clone()))).filter(|(s, _)| s == t) {
            old.dismiss();
        }
        // While a sheet is open: on the sheet, which lies over the page.
        let sheet = self.0.win.visible_dialog().filter(|_| !page).filter(|d| !d.has_css_class("gone"));
        match sheet.and_then(|d| Some((d.child().and_downcast::<adw::ToastOverlay>()?, d))) {
            Some((over, d)) => {
                over.add_toast(toast);
                // The sheet closes at the same moment ("Saved"): the message goes on, on the page.
                let (w, text, at) = (self.clone(), t.to_string(), std::time::Instant::now());
                d.connect_closed(move |_| {
                    if at.elapsed().as_millis() < 2000 {
                        w.say(&text, true);
                    }
                });
            }
            None => self.0.toasts.add_toast(toast),
        }
    }
    pub fn set_tabs(&self, s: Option<adw::ViewStack>) {
        self.0.tabs.replace(s);
    }
    /// Shows a main tab ("servers", "dms", "mentions"), closing pushed screens.
    pub fn select_tab(&self, name: &str) {
        self.0.nav.pop_to_tag("home");
        if let Some(s) = self.0.tabs.borrow().as_ref() {
            s.set_visible_child_name(name);
        }
    }

    /// The first screen: the lock screen when the app lock is on, then sign-in or the tabs.
    pub fn start(&self) {
        self.connect();
        crate::data::notify::sync_autostart();
        // Long runs and large text (CORDCTRL_TEST_SOAK, CORDCTRL_TEST_FONT / CTRL_FONT_SCALE), with the mock's ids.
        #[cfg(feature = "testhooks")]
        {
            let (g, general, forum, alex, dm) = ("2000000000000000001", "3000000000000000001", "3000000000000000004", "1000000000000000002", "4000000000000000001");
            let targets: Vec<String> = vec![
                "servers".into(), format!("guild/{g}"), "dms".into(), format!("channel/{general}"), "mentions".into(), format!("members/{general}"), format!("pins/{general}"),
                format!("channel/{dm}"), format!("search/{general}"), format!("profile/{alex}/{g}"), format!("notify/{g}"), format!("threads/{forum}"), format!("channel/3000000000000000002"),
                format!("emoji/{general}"), format!("commands/{general}"), "you".into(), "status".into(), "friends".into(), "settings".into(), format!("new-post/{forum}"),
            ];
            let mut steps: Vec<crate::ui::soak::Step> = vec![];
            for t in targets {
                let w = self.clone();
                let name: &'static str = Box::leak(t.split('/').next().unwrap_or("").to_string().into_boxed_str());
                steps.push((name, Rc::new(move || crate::ui::open_target(&w, &t))));
            }
            crate::ui::soak::start(&self.0.win, "CORDCTRL_TEST_SOAK", "CORDCTRL_TEST_FONT", steps);
        }
        if lock::enabled() && !lock::is_open() {
            self.0.nav.replace(&[blank()]);
            crate::ui::lock::lock_screen(self);
            return;
        }
        self.show_main();
    }

    /// Connects when you're signed in. While the keyring doesn't answer that isn't known: then this
    /// happens as soon as it does.
    fn connect(&self) {
        if Client::current().is_some() {
            return;
        }
        let read = account::read(|| {
            if let Some(w) = Window::current() {
                w.connect();
                crate::data::notify::sync_autostart();
                if !lock::enabled() || lock::is_open() {
                    w.show_main();
                }
            }
        });
        if read && let Some(token) = account::token() {
            Client::start(&token);
        }
    }

    /// After the lock screen: the tabs again.
    pub fn unlocked(&self) {
        // With the lock on the token only becomes readable now: connect if that hasn't happened yet.
        self.connect();
        // A token saved before the lock sealed tokens is sealed now that the lock's key is there.
        if lock::enabled() {
            std::thread::spawn(|| {
                let _ = account::rewrap(false);
            });
        }
        // Pages that were open stay as they were.
        if self.0.nav.find_page("home").is_none() {
            self.show_main();
        }
    }

    /// The tabs when signed in, the welcome screen otherwise.
    pub fn show_main(&self) {
        self.set_tabs(None);
        if Client::current().is_some() {
            self.0.nav.replace(&[crate::ui::home::page(self)]);
        } else if account::silent() {
            self.0.nav.replace(&[crate::ui::signin::waiting()]);
        } else {
            self.0.nav.replace(&[crate::ui::signin::welcome(self)]);
        }
        tell_unreadable(self.widget());
        let me = self.clone();
        crate::saved::on_failure(move || {
            let now = me.widget().is_visible() && !(crate::data::lock::enabled() && !crate::data::lock::is_open());
            if now {
                me.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        crate::saved::later();
        if let Some(p) = crate::test_env("CORDCTRL_PAGE") {
            let w = self.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
                for target in p.split(';') {
                    crate::ui::open_target(&w, target);
                }
            });
        }
    }
}

fn blank() -> adw::NavigationPage {
    adw::NavigationPage::builder().title("CordCtrl").child(&gtk::Box::new(gtk::Orientation::Vertical, 0)).build()
}

/// Says once what of the app's own files couldn't be read.
pub fn tell_unreadable(win: &impl IsA<gtk::Widget>) {
    // Behind the app lock the note stays where it is: unlocking calls this again.
    if win.as_ref().downcast_ref::<adw::ApplicationWindow>().is_some_and(crate::ui::cover::shown) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::prefs::path(), crate::i18n::t("Settings: some are back to what they were at the start. Check them.")),
        (crate::data::lock::lost_file(), crate::i18n::t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again, and sign in again where the app asks for it.")),
    ]);
}
