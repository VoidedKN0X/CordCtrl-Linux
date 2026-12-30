// SPDX-License-Identifier: GPL-3.0-only
//! Servers, Messages (DMs) and Mentions on the floating tab bar, with the top bar: the CordCtrl
//! wordmark, the connection state while it isn't connected, and your picture with your status
//! (You).

use adw::prelude::*;
use cordcore::discord::gateway::ConnState;
use cordcore::discord::state::Change;

use crate::client::{Client, Up};
use crate::i18n::{f, t};
use crate::ui::widgets;
use crate::ui::window::Window;

/// Your picture with your status, top right on every main screen; opens You.
pub fn avatar_button(win: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().tooltip_text(t("You")).css_classes(["avatar-button", "flat"]).valign(gtk::Align::Center).build();
    // (Read aloud as its first letter otherwise.)
    b.update_property(&[gtk::accessible::Property::Label(t("You"))]);
    let fill = {
        let b = b.clone();
        move || {
            let Some(c) = Client::current() else { return };
            let (me, status) = {
                let st = c.store();
                (st.me.clone(), st.status.clone())
            };
            b.set_child(Some(&widgets::avatar(&me, 36, Some(&status))));
        }
    };
    fill();
    if let Some(c) = Client::current() {
        let fill = fill.clone();
        c.subscribe(&b, move |u| {
            if matches!(u, Up::Change(Change::Settings | Change::Everything | Change::User(_))) {
                fill();
            }
        });
    }
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::you::open(&w));
    b.upcast()
}

/// "Connecting…" next to the wordmark while the Gateway isn't connected.
fn conn_label() -> gtk::Label {
    let l = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["conn-state"]).visible(false).build();
    let update = {
        let l = l.clone();
        move || {
            let Some(c) = Client::current() else { return };
            let (text, show) = match c.conn() {
                ConnState::Connected => (String::new(), false),
                ConnState::Connecting => (t("Connecting…").to_string(), true),
                ConnState::Waiting(s) => (f("Offline - retrying in {a0} s", &[("a0", &s)]), true),
                ConnState::AuthFailed => (t("Signed out").to_string(), true),
                ConnState::Stopped => (t("Disconnected").to_string(), true),
            };
            l.set_label(&text);
            l.set_visible(show);
        }
    };
    update();
    if let Some(c) = Client::current() {
        c.subscribe(&l, move |u| {
            if matches!(u, Up::Conn) {
                update();
            }
        });
    }
    l
}

/// A header with the CordCtrl wordmark, the connection state and You.
pub fn top_bar(win: &Window, extra: Option<gtk::Widget>) -> adw::HeaderBar {
    let h = adw::HeaderBar::builder().css_classes(["tab-top"]).build();
    h.set_show_title(false);
    let mark = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    mark.set_margin_start(4);
    mark.append(&gtk::Image::builder().icon_name("cordctrl-logo-symbolic").pixel_size(22).css_classes(["wordmark-logo"]).build());
    mark.append(&gtk::Label::builder().label("CordCtrl").css_classes(["ctrl-wordmark"]).build());
    mark.append(&conn_label());
    h.pack_start(&mark);
    h.pack_end(&avatar_button(win));
    if let Some(e) = extra {
        h.pack_end(&e);
    }
    h
}

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, centred, in the see-through
/// bar tone with a thin edge and a soft shadow. The selected tab is a soft pill of a deeper accent tone
/// with its icon and name; the others show just their icon (with a count of mentions). A light tick
/// on change.
fn tab_bar(stack: &adw::ViewStack, tabs: &[(&'static str, &'static str, &'static str)]) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    let mut parts: Vec<(&'static str, gtk::Button, gtk::Label)> = vec![];
    for (name, title, icon_name) in tabs {
        let img = gtk::Image::builder().icon_name(*icon_name).pixel_size(20).build();
        // Shortens (…) before the floating bar gets wider than the screen (large text, long translations).
        let label = gtk::Label::builder().label(*title).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ctrl-tab-label"]).build();
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.set_halign(gtk::Align::Center);
        let io = gtk::Overlay::new();
        io.set_child(Some(&img));
        let count = gtk::Label::builder().css_classes(["tab-badge"]).halign(gtk::Align::End).valign(gtk::Align::Start).visible(false).can_target(false).build();
        io.add_overlay(&count);
        inner.append(&io);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, n) = (stack.clone(), *name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                widgets::haptic(crate::haptic::TOUCH);
            } else if let Some(page) = st.visible_child() {
                // The tab you are on: back to the top of its list.
                to_top(&page);
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        widgets::tab_fits(&bar, &label);
        parts.push((name, b, label));
        // Mentions waiting, on the Servers and Messages tabs.
        if let Some(c) = Client::current() {
            let which = *name;
            let set = {
                let count = count.clone();
                move || {
                    let Some(c) = Client::current() else { return };
                    let st = c.store();
                    let n: u32 = match which {
                        "servers" => st.guilds.keys().map(|g| st.guild_unread(*g).1).sum(),
                        "dms" => st.private_unread(),
                        _ => 0,
                    };
                    count.set_label(&if n > 99 { "99+".to_string() } else { n.to_string() });
                    count.set_visible(n > 0);
                }
            };
            set();
            c.subscribe(&count, move |u| {
                if matches!(u, Up::Change(Change::Unread(_) | Change::Everything | Change::Settings)) {
                    set();
                }
            });
        }
    }
    let update = move |st: &adw::ViewStack| {
        let cur = st.visible_child_name();
        for (name, b, label) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
            label.set_visible(sel);
            b.set_has_tooltip(!sel);
        }
    };
    update(stack);
    stack.connect_visible_child_name_notify(update);
    bar
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    stack.set_vhomogeneous(false);
    let tabs: [(&'static str, &'static str, &'static str); 3] = [
        ("servers", t("Servers"), "cordctrl-servers-symbolic"),
        ("dms", t("Messages"), "cordctrl-chat-symbolic"),
        ("mentions", t("Mentions"), "cordctrl-at-symbolic"),
    ];
    let mut headers = vec![];
    for (name, title, icon) in tabs.iter().copied() {
        let (content, extra): (gtk::Widget, Option<gtk::Widget>) = match name {
            "servers" => (crate::ui::servers::tab(win), None),
            "dms" => crate::ui::dms::tab(win),
            _ => crate::ui::inbox::tab(win),
        };
        let h = top_bar(win, extra);
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&h);
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(h);
    }
    let bar = tab_bar(&stack, &tabs);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    // The page scrolls on under the bar, blurred (blurbar.rs, like Android's blur behind CtrlBottomBar).
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    bar_blur.set_halign(gtk::Align::Center);
    bar_blur.set_valign(gtk::Align::End);
    overlay.add_overlay(&bar_blur);
    crate::ui::room::bar(win.widget(), &bar_blur);
    // CORDCTRL_TEST_FRAMES=<s> (test builds): measures scrolling under the bar.
    #[cfg(feature = "testhooks")]
    crate::ui::frametest::schedule(&stack, "CORDCTRL_TEST_FRAMES");
    // Tablets and foldables: the tabs move to the header, the floating bar goes.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar, "visible", Some(&false.to_value()));
    for h in &headers {
        let top = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).visible(false).build();
        h.set_title_widget(Some(&top));
        h.set_show_title(true);
        wide.add_setter(&top, "visible", Some(&true.to_value()));
    }
    win.widget().add_breakpoint(wide);
    win.set_tabs(Some(stack.clone()));
    let last = crate::data::prefs::load().last_tab;
    stack.set_visible_child_name(if ["servers", "dms", "mentions"].contains(&last.as_str()) { &last } else { "servers" });
    stack.connect_visible_child_name_notify(|st| {
        if let Some(n) = st.visible_child_name() {
            crate::data::prefs::update(|p| p.last_tab = n.to_string());
        }
    });
    // For checking screens on a device: CORDCTRL_TAB=servers|dms|mentions.
    if let Some(t) = crate::test_env("CORDCTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    adw::NavigationPage::builder().title("CordCtrl").tag("home").child(&overlay).build()
}

/// Scrolls the tab's main list back to its top (a tap on the tab that is already open): the first
/// scrolled list on screen under `page` that isn't at its top. Animated over a quarter of a second;
/// at once when animations are off or the way is long. At the top already: nothing happens.
fn to_top(page: &gtk::Widget) {
    use adw::prelude::*;
    let mut queue = std::collections::VecDeque::from([page.clone()]);
    while let Some(w) = queue.pop_front() {
        if !w.is_mapped() {
            continue;
        }
        if let Some(sc) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let adj = sc.vadjustment();
            let from = adj.value();
            if from > adj.lower() {
                let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations()) && from - adj.lower() < 20.0 * adj.page_size().max(1.0);
                if animate {
                    let (a2, to) = (adj.clone(), adj.lower());
                    let target = adw::CallbackAnimationTarget::new(move |v| a2.set_value(v));
                    adw::TimedAnimation::builder().widget(sc).value_from(from).value_to(to).duration(250).easing(adw::Easing::EaseOutCubic).target(&target).build().play();
                } else {
                    adj.set_value(adj.lower());
                }
                return;
            }
        }
        let mut c = w.first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            queue.push_back(x);
        }
    }
}
