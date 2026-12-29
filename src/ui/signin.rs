// SPDX-License-Identifier: GPL-3.0-only
//! Signing in. Two ways, both Discord's own:
//! - **Discord's login page** in a browser view (WebKitGTK, its own user agent, cookies in memory
//!   only): you type your e-mail and password there, and Discord handles CAPTCHAs, two-factor codes
//!   and new-location checks itself. Once it opens the app, CordCtrl reads the token the page keeps
//!   and closes the view.
//! - **A QR code**, as the login page and the desktop app offer: scan it with the Discord app on
//!   another phone and confirm there (Discord's remote auth).
//! The token goes straight into the keyring; CordCtrl never sees your password.

#[cfg(feature = "webview")]
use std::cell::Cell;
#[cfg(feature = "webview")]
use std::rc::Rc;

use adw::prelude::*;
#[cfg(feature = "webview")]
use webkit6::prelude::*;

use crate::client::Client;
use crate::data::{account, prefs};
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// The browser view's own user agent (Discord sees it at sign-in; CordCtrl then uses the same).
pub fn browser_user_agent() -> Option<String> {
    #[cfg(feature = "webview")]
    {
        let s = webkit6::Settings::new();
        return s.user_agent().map(|u| u.to_string()).filter(|u| !u.is_empty());
    }
    #[allow(unreachable_code)]
    None
}

/// The first screen without an account.
pub fn welcome(win: &Window) -> adw::NavigationPage {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.set_margin_top(40);
    body.set_margin_bottom(24);
    let logo = gtk::Image::builder().icon_name("cordctrl-logo-symbolic").pixel_size(56).css_classes(["welcome-logo"]).halign(gtk::Align::Center).build();
    body.append(&logo);
    body.append(&gtk::Label::builder().label("CordCtrl").css_classes(["welcome-title"]).build());
    body.append(&gtk::Label::builder().label(t("Discord, native on your phone")).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).build());
    if account::gone() {
        body.append(&gtk::Label::builder().label(t("This sign-in can't be read any more. Sign in again.")).wrap(true).justify(gtk::Justification::Center).margin_start(20).margin_end(20).css_classes(["error"]).build());
    }
    let w = win.clone();
    let cta = widgets::cta(t("Sign in with Discord"), Some("web-browser-symbolic"), move |_| browser(&w));
    cta.set_margin_start(20);
    cta.set_margin_end(20);
    body.append(&cta);
    let w = win.clone();
    let qr_b = gtk::Button::builder().css_classes(["pill"]).margin_start(20).margin_end(20).build();
    qr_b.set_child(Some(&adw::ButtonContent::builder().icon_name("cordctrl-qr-symbolic").label(t("Sign in with a QR code")).can_shrink(true).build()));
    qr_b.connect_clicked(move |_| qr(&w));
    body.append(&qr_b);
    let g = Group::new(None).with_footer(t("CordCtrl never sees your password: you sign in on Discord's own page, or by scanning a code with the Discord app on another phone. The sign-in is kept in this phone's keyring and ended on Discord when you sign out.\n\nCordCtrl is not made by Discord. Discord's terms don't allow third-party clients; accounts using them can (rarely) be flagged. CordCtrl behaves like Discord's own web app, but use it at your own risk."));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Settings"), None, Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    body.append(&g.root);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::builder().show_title(false).css_classes(["tab-top"]).build());
    tv.set_content(Some(&widgets::scroll(&body)));
    adw::NavigationPage::builder().title("CordCtrl").tag("home").child(&tv).build()
}

pub fn open(win: &Window) {
    win.show_main();
}

/// The keyring doesn't answer, so whether you're signed in isn't known: never the welcome screen.
pub fn waiting() -> adw::NavigationPage {
    let p = adw::StatusPage::builder().icon_name("system-lock-screen-symbolic").title(t("Your sign-in can't be read now")).description(t("This phone's keyring isn't answering, and it keeps your sign-in. You're not signed out: CordCtrl goes on by itself when the keyring answers.")).build();
    let b = gtk::Button::builder().label(t("Try again")).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    b.connect_clicked(|_| account::try_now());
    p.set_child(Some(&b));
    let tv = adw::ToolbarView::new();
    tv.set_content(Some(&p));
    adw::NavigationPage::builder().title("CordCtrl").tag("home").child(&tv).build()
}

/// After a sign-in: keep the token, connect, show the tabs.
fn finish(win: &Window, token: &str, user_agent: Option<String>) {
    if let Some(ua) = user_agent {
        prefs::update(|p| p.user_agent = ua);
    }
    if !account::save(token) {
        win.toast(t("Couldn't open the keyring to keep your sign-in safe."));
        return;
    }
    Client::start(token);
    crate::data::notify::sync_autostart();
    win.show_main();
    win.toast(t("Signed in"));
}

#[cfg(feature = "webview")]
fn login_url() -> String {
    format!("{}/login", crate::client::endpoints().web)
}

#[cfg(not(feature = "webview"))]
pub fn browser(win: &Window) {
    win.toast(t("This build has no browser view: sign in with a QR code instead"));
}

/// Reads the token Discord's web app keeps (in its localStorage, through a fresh frame, since
/// the app hides its own window.localStorage).
#[cfg(feature = "webview")]
const READ_TOKEN: &str = "(function(){try{var f=document.createElement('iframe');f.style.display='none';document.body.appendChild(f);var v=f.contentWindow.localStorage.getItem('token');f.remove();if(!v)return '';try{return JSON.parse(v)}catch(e){return v}}catch(e){return ''}})()";

/// An https page of Discord itself (discord.com, discordapp.com and their subdomains).
#[cfg_attr(not(feature = "webview"), allow(dead_code))]
fn discord_page(uri: &str) -> bool {
    // A test instance signs in at its local stand-in.
    if crate::test_env("CORDCTRL_MOCK").is_some_and(|base| uri.starts_with(&base)) {
        return true;
    }
    let Ok(u) = url::Url::parse(uri) else { return false };
    let host = u.host_str().unwrap_or("").to_lowercase();
    u.scheme() == "https" && ["discord.com", "discordapp.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_token_is_only_read_on_discords_pages() {
        for u in ["https://discord.com/channels/@me", "https://discord.com/app", "https://ptb.discord.com/login", "https://discordapp.com/app"] {
            assert!(super::discord_page(u), "{u}");
        }
        for u in ["http://discord.com/app", "https://discord.com.evil.example/app", "https://evildiscord.com/channels/@me", "https://example.org/app", "about:blank", ""] {
            assert!(!super::discord_page(u), "{u}");
        }
    }
}

/// Discord's login page in a browser view.
#[cfg(feature = "webview")]
pub fn browser(win: &Window) {
    let session = webkit6::NetworkSession::new_ephemeral();
    let settings = webkit6::Settings::new();
    settings.set_enable_developer_extras(false);
    // For trying others on a device: CORDCTRL_SIGNIN_UA (test instances only).
    if let Some(ua) = crate::test_env("CORDCTRL_SIGNIN_UA") {
        settings.set_user_agent(Some(&ua));
    }
    let view = webkit6::WebView::builder().network_session(&session).settings(&settings).vexpand(true).hexpand(true).build();
    let status = gtk::Label::builder().label(t("Loading Discord's sign-in page…")).xalign(0.0).wrap(true).css_classes(["dim-label", "caption"]).margin_start(20).margin_end(20).margin_bottom(6).build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&status);
    root.append(&view);
    let (page, _) = widgets::page(t("Sign in with Discord"), &root);
    let done = Rc::new(Cell::new(false));
    let trying = Rc::new(Cell::new(false));
    let try_token: Rc<dyn Fn(&webkit6::WebView)> = {
        let (w, done, trying, settings) = (win.clone(), done.clone(), trying.clone(), settings.clone());
        Rc::new(move |v: &webkit6::WebView| {
            if done.get() || trying.replace(true) {
                return;
            }
            // The page may store the token a moment after it opens the app: try for 20 seconds.
            let (w, done, trying, settings, v) = (w.clone(), done.clone(), trying.clone(), settings.clone(), v.clone());
            let tries = Rc::new(Cell::new(0));
            gtk::glib::timeout_add_local(std::time::Duration::from_millis(700), move || {
                if done.get() || v.parent().is_none() {
                    trying.set(false);
                    return gtk::glib::ControlFlow::Break;
                }
                tries.set(tries.get() + 1);
                if tries.get() > 30 {
                    trying.set(false);
                    return gtk::glib::ControlFlow::Break;
                }
                let (w, done, settings) = (w.clone(), done.clone(), settings.clone());
                v.evaluate_javascript(READ_TOKEN, None, None, gtk::gio::Cancellable::NONE, move |r| {
                    let Ok(val) = r else { return };
                    let token = val.to_str().to_string();
                    if token.len() > 20 && !token.contains(' ') && !done.replace(true) {
                        let ua = settings.user_agent().map(|u| u.to_string());
                        w.pop();
                        finish(&w, &token, ua);
                    }
                });
                gtk::glib::ControlFlow::Continue
            });
        })
    };
    {
        let (st, tt) = (status.clone(), try_token.clone());
        view.connect_uri_notify(move |v| {
            let uri = v.uri().map(|u| u.to_string()).unwrap_or_default();
            let parsed = url::Url::parse(&uri).ok();
            let path = parsed.as_ref().map(|u| u.path().to_string()).unwrap_or_default();
            st.set_label(parsed.as_ref().and_then(|u| u.host_str()).unwrap_or(""));
            // Only on Discord's own pages: the token is never read from another site's page that
            // happens to have such a path.
            if discord_page(&uri) && (path.starts_with("/channels") || path.starts_with("/app")) {
                tt(v);
            }
        });
    }
    {
        let st = status.clone();
        view.connect_load_changed(move |v, ev| {
            if ev == webkit6::LoadEvent::Finished {
                let host = v.uri().and_then(|u| url::Url::parse(&u).ok()).and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
                st.set_label(&host);
            }
        });
    }
    view.connect_load_failed(move |_, _, _, e| {
        status.set_label(&e.to_string());
        false
    });
    // Links Discord's page opens in new windows (terms, help) go to the browser.
    let w = win.clone();
    view.connect_decide_policy(move |_, decision, kind| {
        if kind == webkit6::PolicyDecisionType::NewWindowAction {
            if let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() {
                if let Some(uri) = nav.navigation_action().and_then(|a| a.request()).and_then(|r| r.uri()) {
                    widgets::open_url(&w, &uri);
                }
            }
            decision.ignore();
            return true;
        }
        // A link you tap that leads off Discord (help pages, an advert) opens in the browser, not in
        // here. What the page loads by itself (the captcha's frames) is left alone.
        if kind == webkit6::PolicyDecisionType::NavigationAction {
            if let Some(action) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|n| n.navigation_action()) {
                let uri = action.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
                if action.navigation_type() == webkit6::NavigationType::LinkClicked && uri.starts_with("http") && !discord_page(&uri) {
                    widgets::open_url(&w, &uri);
                    decision.ignore();
                    return true;
                }
            }
        }
        false
    });
    view.load_uri(&login_url());
    win.push(&page);
}

/// Draws a QR code for `text` (black on white, with the quiet zone).
fn qr_widget(text: &str) -> gtk::DrawingArea {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok();
    let area = gtk::DrawingArea::builder().content_width(264).content_height(264).halign(gtk::Align::Center).css_classes(["qr"]).build();
    area.set_draw_func(move |_, cr, w, h| {
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().ok();
        let Some(code) = &code else { return };
        let n = code.size();
        let quiet = 3;
        let cell = (w.min(h) as f64 / (n + 2 * quiet) as f64).floor().max(1.0);
        let off_x = (w as f64 - cell * n as f64) / 2.0;
        let off_y = (h as f64 - cell * n as f64) / 2.0;
        cr.set_source_rgb(0.0, 0.0, 0.0);
        for y in 0..n {
            for x in 0..n {
                if code.get_module(x, y) {
                    cr.rectangle(off_x + x as f64 * cell, off_y + y as f64 * cell, cell, cell);
                }
            }
        }
        cr.fill().ok();
    });
    area
}

/// QR sign-in.
pub fn qr(win: &Window) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    body.append(&widgets::text(t("Open Discord on a phone where you're signed in, go to Settings, then Scan QR Code, and scan this code. Then confirm the sign-in there."), &[]));
    let area = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&area);
    let (page, _) = widgets::page(t("Sign in with a QR code"), &widgets::scroll(&body));
    win.push(&page);
    start_qr(win, &area, &page);
}

fn start_qr(win: &Window, area: &gtk::Box, page: &adw::NavigationPage) {
    widgets::clear(area);
    area.append(&widgets::loading());
    area.append(&widgets::text(t("Making a code…"), &["dim-label"]));
    let rest = crate::client::anonymous_rest();
    let rx = {
        let _g = crate::rt::rt().enter();
        cordcore::discord::remote_auth::start(rest)
    };
    let (w, area, page) = (win.clone(), area.clone(), page.clone());
    crate::rt::spawn_local(async move {
        use cordcore::discord::remote_auth::Step;
        while let Ok(step) = rx.recv().await {
            // Left the page: stop.
            if page.parent().is_none() {
                return;
            }
            widgets::clear(&area);
            match step {
                Step::Qr(url) => {
                    area.append(&qr_widget(&url));
                    area.append(&widgets::text(t("The code works for about two minutes."), &["dim-label", "caption"]));
                }
                Step::Scanned { id, username, avatar } => {
                    let u = cordcore::discord::model::User { id: id.parse().unwrap_or(0), username: username.clone(), avatar, ..Default::default() };
                    area.append(&widgets::avatar(&u, 80, None));
                    area.append(&gtk::Label::builder().label(&username).justify(gtk::Justification::Center).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["profile-name"]).build());
                    area.append(&widgets::text(t("Confirm the sign-in on your other phone."), &["dim-label"]));
                }
                Step::Token(token) => {
                    w.pop();
                    finish(&w, &token, browser_user_agent());
                    return;
                }
                Step::Cancelled | Step::Failed(_) => {
                    let msg = match &step {
                        Step::Failed(e) => f("The code stopped working: {a0}", &[("a0", &stopped_because(e))]),
                        _ => t("The sign-in was cancelled on the other phone.").to_string(),
                    };
                    area.append(&widgets::text(&msg, &["dim-label"]));
                    let again = gtk::Button::builder().label(t("New code")).css_classes(["pill"]).halign(gtk::Align::Center).build();
                    let (w2, a2, p2) = (w.clone(), area.clone(), page.clone());
                    again.connect_clicked(move |_| start_qr(&w2, &a2, &p2));
                    area.append(&again);
                    return;
                }
            }
        }
    });
}

/// Why the sign-in code stopped: what remote_auth.rs says itself, or the system's error in plain words.
fn stopped_because(e: &str) -> String {
    ["the code expired", "the connection closed", "the server's fingerprint doesn't match this device's key"]
        .into_iter()
        .find(|k| *k == e)
        .map(|k| t(k).to_string())
        .unwrap_or_else(|| crate::plain::cause(e))
}
