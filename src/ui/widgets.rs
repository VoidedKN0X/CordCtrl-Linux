// SPDX-License-Identifier: GPL-3.0-only
//! Ctrl building blocks shared by every screen (Ui.kt, Ctrl.kt, Cards.kt): pages with a header,
//! groups of rows with a label and footer, switches, choices, confirmations, empty and error states,
//! chips, progress bars and the server chips.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use cordcore::discord::gateway::ConnState;

use crate::i18n::t;
use crate::ui::window::Window;

thread_local! {
    static WAITING: std::cell::RefCell<Vec<std::rc::Weak<dyn Fn()>>> = const { std::cell::RefCell::new(vec![]) };
    static PRESSED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Sees when a finger or a mouse button goes down on the window and up again, and takes nothing.
pub fn watch_press(win: &impl IsA<gtk::Widget>) {
    use gtk::gdk::EventType::*;
    let c = gtk::EventControllerLegacy::new();
    c.set_propagation_phase(gtk::PropagationPhase::Capture);
    c.connect_event(|_, e| {
        match e.event_type() {
            ButtonPress | TouchBegin => PRESSED.set(Some(std::time::Instant::now())),
            ButtonRelease | TouchEnd | TouchCancel => {
                PRESSED.set(None);
                draw_waiting();
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    win.add_controller(c);
}

/// What waited for the finger, once the click itself is dealt with. That takes a moment: a switch slides over
/// first and only then says that it was tapped, and one that is gone by then says nothing. 300 ms are enough for that.
fn draw_waiting() {
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), || {
        for draw in WAITING.with(|l| l.take()) {
            if let Some(draw) = draw.upgrade() {
                after_press(&draw);
            }
        }
    });
}

/// `draw` as [after_press] runs it.
pub fn gently(draw: Rc<dyn Fn()>) -> Rc<dyn Fn()> {
    Rc::new(move || after_press(&draw))
}

/// A finger is on the window. (One that never went up, as far as the window saw, counts for 15 s.)
pub fn pressed() -> bool {
    PRESSED.get().is_some_and(|t| t.elapsed().as_secs() < 15)
}

/// Runs `draw`, which makes a page's cards anew: now, or as soon as no finger is down. (The button under the finger would go
/// with its card, and that tap did nothing.)
pub fn after_press(draw: &Rc<dyn Fn()>) {
    if !pressed() {
        return draw();
    }
    let draw = Rc::downgrade(draw);
    WAITING.with(|l| {
        let mut l = l.borrow_mut();
        if !l.iter().any(|d| d.ptr_eq(&draw)) {
            l.push(draw);
        }
    });
}

/// Space under a tab's content for the floating tab bar.
pub const BOTTOM_CLEARANCE: i32 = 88;

// ---------------------------------------------------------------- pages

/// A pushed screen: Android's sub top bar (square back button, the title on the left), `content`
/// below (put it in [scroll] yourself when it should scroll). Returns the page and its header (for
/// actions: pack_end).
pub fn page(title: &str, content: &impl IsA<gtk::Widget>) -> (adw::NavigationPage, adw::HeaderBar) {
    let header = back_bar(title);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(content));
    (adw::NavigationPage::builder().title(if title.is_empty() { "CordCtrl" } else { title }).child(&tv).build(), header)
}

/// Smaller letters when the widest word of `l` is wider than `room`.
pub fn word_fits(l: &gtk::Label, room: i32) {
    l.set_attributes(None);
    l.set_wrap_mode(gtk::pango::WrapMode::Word);
    let mut scale = 1.0;
    for _ in 0..3 {
        let word = l.measure(gtk::Orientation::Horizontal, -1).0;
        if word <= room || room <= 0 {
            break;
        }
        scale = f64::max(scale * room as f64 / word as f64 * 0.98, 0.65);
        let small = gtk::pango::AttrList::new();
        small.insert(gtk::pango::AttrFloat::new_scale(scale));
        l.set_attributes(Some(&small));
    }
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
}

/// The name in the tab bar's pill: smaller letters when the bar, with the icons beside it, would be wider than the window.
pub fn tab_fits(bar: &gtk::Box, name: &gtk::Label) {
    let bar = bar.downgrade();
    crate::ui::fit::when_sized(name, move |l, width| {
        let Some(bar) = bar.upgrade() else { return };
        l.set_attributes(None);
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        let wide = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).0;
        word_fits(l, width - 16 - (wide(bar.upcast_ref()) - wide(l.upcast_ref())));
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    });
}

/// The title of a top bar: up to three lines at large text, two else, then "…". A word that alone is wider than the room
/// the buttons leave gets smaller letters first, and breaks only when they'd be too small. `bar`: what stands in the bar.
pub fn title_fits(title: &gtk::Label, bar: &adw::HeaderBar) {
    fn fit(l: &gtk::Label, room: i32) {
        use gtk::pango::{AttrFloat, AttrList, EllipsizeMode, WrapMode};
        l.set_attributes(None);
        if room <= 0 {
            return;
        }
        l.set_lines(if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304) { 3 } else { 2 });
        l.set_ellipsize(EllipsizeMode::None);
        l.set_wrap_mode(WrapMode::Word);
        let mut scale = 1.0;
        for _ in 0..3 {
            let word = l.measure(gtk::Orientation::Horizontal, -1).0;
            if word <= room {
                break;
            }
            scale = f64::max(scale * room as f64 / word as f64 * 0.98, 0.65);
            let small = AttrList::new();
            small.insert(AttrFloat::new_scale(scale));
            l.set_attributes(Some(&small));
        }
        l.set_wrap_mode(WrapMode::WordChar);
        l.set_ellipsize(EllipsizeMode::End);
    }
    // (The bar's own padding, and the gaps between what stands in it.)
    fn beside(l: &gtk::Label, bar: &adw::HeaderBar) -> i32 {
        fn walk(w: &gtk::Widget, title: &gtk::Widget) -> i32 {
            if w == title || !w.is_visible() {
                return 0;
            }
            if w.is::<gtk::Button>() || w.is::<gtk::MenuButton>() {
                return w.measure(gtk::Orientation::Horizontal, -1).1 + 7;
            }
            let (mut sum, mut c) = (0, w.first_child());
            while let Some(x) = c {
                sum += walk(&x, title);
                c = x.next_sibling();
            }
            sum
        }
        walk(bar.upcast_ref(), l.upcast_ref()) + 40
    }
    let b = bar.downgrade();
    let again = move |l: &gtk::Label, width: i32| {
        if let Some(b) = b.upgrade().filter(|_| width > 0) {
            fit(l, width - beside(l, &b));
        }
    };
    let b2 = again.clone();
    crate::ui::fit::when_sized(title, move |l, width| again(l, width));
    title.connect_label_notify(move |l| {
        if l.is_mapped() {
            b2(l, l.root().map_or(0, |r| r.width()));
        }
    });
}

/// The top bar of a pushed screen (CtrlSubTopBar): a 44 square back button with a thin edge, then
/// the title in bold on the left; actions go on the right (pack_end). The back button hides on the
/// first page (nothing to go back to).
pub fn back_bar(title: &str) -> adw::HeaderBar {
    let hb = adw::HeaderBar::builder().show_back_button(false).show_start_title_buttons(false).show_end_title_buttons(false).css_classes(["ctrl-backbar"]).build();
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(t("Back")).css_classes(["square-button"]).valign(gtk::Align::Center).action_name("navigation.pop").build();
    hb.pack_start(&back);
    if !title.is_empty() {
        let tl = gtk::Label::builder().label(title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["back-title"]).valign(gtk::Align::Center).build();
        hb.pack_start(&crate::ui::title_slot::Slot::around(&tl));
        title_fits(&tl, &hb);
    }
    hb.connect_map(move |hb| {
        let page = hb.ancestor(adw::NavigationPage::static_type()).and_downcast::<adw::NavigationPage>();
        let nav = hb.ancestor(adw::NavigationView::static_type()).and_downcast::<adw::NavigationView>();
        let can = match (page, nav) {
            (Some(p), Some(n)) => n.previous_page(&p).is_some(),
            _ => true,
        };
        back.set_visible(can);
    });
    hb
}

/// A light tick through feedbackd, like Android's haptic feedback (switches, the tab bar).
pub fn haptic(event: &'static str) {
    crate::haptic::haptic(crate::app_id(), event);
}

/// A vertical box in a scrolled, width-clamped column (the usual screen body).
pub fn scroll(body: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(720).tightening_threshold(560).child(body).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build()
}

/// A vertical box for a screen body, with the usual bottom padding.
pub fn column() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_margin_bottom(24);
    b
}

/// Mono, upper-case section label in the muted colour.
pub fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text.to_uppercase()).xalign(0.0).css_classes(["ctrl-label"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

// ---------------------------------------------------------------- groups and rows

/// A group of rows: optional label above, a rounded list, optional footer below.
#[derive(Clone)]
pub struct Group {
    pub root: gtk::Box,
    pub list: gtk::ListBox,
    footer: gtk::Label,
}

impl Group {
    pub fn new(title: Option<&str>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let title_l = label(title.unwrap_or(""));
        title_l.add_css_class("group-title");
        title_l.set_visible(title.is_some());
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        list.add_css_class("group-body");
        let footer = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["group-footer"]).visible(false).build();
        root.append(&title_l);
        root.append(&list);
        root.append(&footer);
        root.set_margin_top(if title.is_some() { 0 } else { 14 });
        Self { root, list, footer }
    }
    pub fn with_footer(self, text: &str) -> Self {
        self.set_footer(Some(text));
        self
    }
    pub fn set_footer(&self, text: Option<&str>) {
        self.footer.set_label(text.unwrap_or(""));
        self.footer.set_visible(text.is_some_and(|t| !t.is_empty()));
    }
    /// Adds a row (any widget).
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        self.list.append(w);
    }
}

/// A row's icon in its small rounded tile (GroupRow: 36, corners 12, the raised tone, icon 18).
pub fn row_tile(name: &str) -> gtk::Image {
    let i = gtk::Image::from_icon_name(name);
    i.add_css_class("row-tile");
    i.set_valign(gtk::Align::Center);
    i
}

fn prefix_icon(row: &adw::ActionRow, icon: Option<&str>) {
    if let Some(i) = icon {
        row.add_prefix(&row_tile(i));
    }
}

/// A row with a title and optional subtitle and icon. Not tappable.
pub fn row(title: &str, subtitle: Option<&str>, icon: Option<&str>) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(glib::markup_escape_text(title)).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    r.set_subtitle_lines(4);
    prefix_icon(&r, icon);
    r
}

/// A tappable row with a chevron.
pub fn nav_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A tappable row without a chevron.
pub fn button_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A switch row; `on` gets the new value when you flip it.
pub fn switch_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, active: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(glib::markup_escape_text(title)).active(active).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    if let Some(i) = icon {
        r.add_prefix(&row_tile(i));
    }
    r.connect_active_notify(move |r| {
        // A light tick when flipped, like the system switches (islandToggle); not when the app sets it back.
        if r.widget_name() != "quiet" {
            haptic(if r.is_active() { crate::haptic::ON } else { crate::haptic::OFF });
        }
        on(r.is_active())
    });
    r
}

/// A row showing the current choice; tapping it opens [choose].
pub fn choice_row<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon: Option<&str>, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, l)| l.clone()).unwrap_or_default();
    let r = row(title, Some(&current), icon);
    r.add_suffix(&gtk::Image::from_icon_name("pan-down-symbolic"));
    r.set_activatable(true);
    let state = Rc::new(RefCell::new(selected));
    let on = Rc::new(on);
    let (w, t2) = (win.clone(), title.to_string());
    r.connect_activated(move |row| {
        let (row, state, on, options) = (row.clone(), state.clone(), on.clone(), options.clone());
        let sel = state.borrow().clone();
        choose(&w, &t2, None, options.clone(), Some(sel), move |v| {
            row.set_subtitle(&glib::markup_escape_text(&options.iter().find(|(x, _)| *x == v).map(|(_, l)| l.clone()).unwrap_or_default()));
            state.replace(v.clone());
            on(v);
        });
    });
    r
}

// ---------------------------------------------------------------- dialogs

/// A bottom sheet / dialog listing `options`; the chosen one goes to `on` (ChoiceSheet).
pub fn choose<T: Clone + PartialEq + 'static>(win: &Window, title: &str, body: Option<&str>, options: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) {
    let d = adw::Dialog::builder().title(title).content_width(420).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let on = Rc::new(on);
    let mut group: Option<gtk::CheckButton> = None;
    for (v, l) in options {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&l)).activatable(true).build();
        let check = gtk::CheckButton::new();
        if let Some(g) = &group {
            check.set_group(Some(g));
        } else {
            group = Some(check.clone());
        }
        check.set_active(selected.as_ref() == Some(&v));
        check.set_can_target(false);
        r.add_prefix(&check);
        let (d, on) = (d.clone(), on.clone());
        r.connect_activated(move |_| {
            d.close();
            on(v.clone());
        });
        list.append(&r);
    }
    let body_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body_box.set_margin_start(12);
    body_box.set_margin_end(12);
    body_box.set_margin_bottom(18);
    if let Some(b) = body {
        body_box.append(&gtk::Label::builder().label(b).wrap(true).xalign(0.0).css_classes(["dim-label"]).build());
    }
    body_box.append(&list);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(560).child(&body_box).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

/// The buttons of a question show their whole text, on two lines when it's long in large text.
pub fn whole_buttons(w: &gtk::Widget) {
    if let Some(l) = w.downcast_ref::<gtk::Button>().and_then(|b| b.child()).and_downcast::<gtk::Label>() {
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
        // (The dialog counts with one line: the room for a second one is asked for when its width is known.)
        l.add_tick_callback(|l, _| {
            if l.width() == 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            l.set_height_request(-1); // (what was asked for a longer text)
            l.set_height_request(l.measure(gtk::Orientation::Vertical, l.width()).1);
            gtk::glib::ControlFlow::Break
        });
        return;
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        whole_buttons(&ch);
        c = ch.next_sibling();
    }
}

/// Asks before doing something. `destructive` paints the confirm button red.
pub fn confirm(win: &Window, title: &str, body: Option<&str>, confirm_label: &str, destructive: bool, on: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), body);
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on();
        }
    });
    d.present(Some(win.widget()));
}


// ---------------------------------------------------------------- states

/// A centred message with an icon and optional button (MessageView).
pub fn empty(icon: &str, title: &str, body: Option<&str>) -> adw::StatusPage {
    let s = adw::StatusPage::builder().icon_name(icon).title(title).build();
    if let Some(b) = body {
        s.set_description(Some(&glib::markup_escape_text(b)));
    }
    s.add_css_class("compact");
    s
}

/// The same where what is shown comes with the connection: until that was there once, nothing can be said to be missing.
pub fn empty_once_loaded(c: &crate::client::Client, icon: &str, title: &str, body: Option<&str>) -> adw::StatusPage {
    if c.ready() {
        return empty(icon, title, body);
    }
    if on_its_way(c) {
        return empty(icon, t("Connecting…"), None);
    }
    let why = Some(t("It shows up here once CordCtrl is connected to Discord."));
    if matches!(c.conn(), ConnState::AuthFailed | ConnState::Stopped) {
        return empty("dialog-warning-symbolic", t("Couldn't load this"), why);
    }
    let c = c.clone();
    empty_with_button("dialog-warning-symbolic", t("Couldn't load this"), why, t("Retry"), move || c.connect_now())
}

/// The first load is still running: no try has failed yet, or it is connected and nothing came in yet.
pub fn on_its_way(c: &crate::client::Client) -> bool {
    !c.ready() && !c.failed()
}

pub fn empty_with_button(icon: &str, title: &str, body: Option<&str>, button: &str, on: impl Fn() + 'static) -> adw::StatusPage {
    let s = empty(icon, title, body);
    let b = gtk::Button::builder().label(button).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    b.connect_clicked(move |_| on());
    s.set_child(Some(&b));
    s
}

pub fn loading() -> gtk::Widget {
    let s = adw::Spinner::new();
    s.set_size_request(40, 40);
    s.set_halign(gtk::Align::Center);
    s.set_valign(gtk::Align::Center);
    s.set_vexpand(true);
    s.set_margin_top(40);
    s.set_margin_bottom(40);
    s.upcast()
}

/// "Couldn't load this" with the reason and a Retry button.
pub fn error_view(err: &anyhow::Error, retry: impl Fn() + 'static) -> adw::StatusPage {
    empty_with_button("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(err)), t("Retry"), retry)
}

// ---------------------------------------------------------------- small pieces

/// A wrapped body text label.
pub fn text(s: &str, css: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(s).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).build();
    for c in css {
        l.add_css_class(c);
    }
    l
}

/// A button's icon and words; the words go on below when they're wider than the button (large text).
pub fn words(icon: &str, label: &str) -> gtk::Box {
    let b = gtk::Box::builder().spacing(8).halign(gtk::Align::Center).build();
    b.append(&gtk::Image::from_icon_name(icon));
    // (Without NONE a button that is taller than the name asks for less width than the name needs, and breaks it.)
    b.append(&gtk::Label::builder().label(label).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).justify(gtk::Justification::Center).build());
    b
}

/// The main call to action: accent fill, 52px tall.
pub fn cta(label: &str, icon: Option<&str>, on: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["cta"]).build();
    // An AdwButtonContent without an icon shows GTK's "missing picture" in its place.
    match icon {
        Some(i) => b.set_child(Some(&words(i, label))),
        None => b.set_child(Some(&gtk::Label::builder().label(label).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build())),
    }
    b.connect_clicked(on);
    b
}


/// A row of toggle chips, one per item, exactly one checked (server chips, filter chips).
pub fn chips<T: Clone + PartialEq + 'static>(items: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    b.add_css_class("filter-chips");
    b.set_margin_start(14);
    b.set_margin_end(14);
    b.set_margin_top(4);
    b.set_margin_bottom(6);
    let on = Rc::new(on);
    let mut first: Option<gtk::ToggleButton> = None;
    for (v, l) in items {
        let tb = gtk::ToggleButton::builder().label(l).build();
        if let Some(f) = &first {
            tb.set_group(Some(f));
        } else {
            first = Some(tb.clone());
        }
        tb.set_active(selected.as_ref() == Some(&v));
        let on = on.clone();
        tb.connect_toggled(move |tb| {
            if tb.is_active() {
                on(v.clone());
            }
        });
        b.append(&tb);
    }
    gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&b).build()
}

/// Copies `text` to the clipboard and says so.
pub fn copy(win: &Window, text: &str) {
    win.widget().clipboard().set_text(text);
    win.toast(t("Copied"));
}

/// Opens a web link in the browser.
pub fn open_url(win: &Window, url: &str) {
    crate::ui::lock::expect_return();
    let launcher = gtk::UriLauncher::new(url);
    launcher.launch(Some(win.widget()), gtk::gio::Cancellable::NONE, |_| {});
}

// ---------------------------------------------------------------- Discord pieces

use cordcore::discord::model::User;
use cordcore::discord::snowflake::Id;

/// A user's round picture (initials until it loads), with their status dot when `status` is set.
pub fn avatar(user: &User, size: i32, status: Option<&str>) -> gtk::Widget {
    let ep = crate::client::endpoints();
    let av = adw::Avatar::builder().size(size).text(user.display_name()).show_initials(true).build();
    if crate::data::images::auto_load() || user.avatar.is_none() {
        crate::data::images::set_avatar(&av, &cordcore::discord::api::avatar_url(&ep, user, (size * 2).max(64) as u32));
    }
    let Some(st) = status else { return av.upcast() };
    let o = gtk::Overlay::new();
    o.set_child(Some(&av));
    o.add_overlay(&status_dot(st, size));
    o.set_halign(gtk::Align::Center);
    o.set_valign(gtk::Align::Center);
    o.upcast()
}

/// A status dot to put in front of a row.
pub fn status_tile(status: &str) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.set_size_request(36, 36);
    // Set here, or the dot's own would widen this tile too and push the row's text aside.
    b.set_hexpand(false);
    let d = status_dot(status, 36);
    d.set_halign(gtk::Align::Center);
    d.set_valign(gtk::Align::Center);
    d.set_hexpand(true);
    b.append(&d);
    b.upcast()
}

/// The coloured dot of a status (online green, idle amber, do not disturb red, offline grey).
pub fn status_dot(status: &str, size: i32) -> gtk::Widget {
    let d = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    d.add_css_class("presence");
    d.add_css_class(match status {
        "online" => "online",
        "idle" => "idle",
        "dnd" => "dnd",
        _ => "offline",
    });
    let s = (size / 3).clamp(10, 16);
    d.set_size_request(s, s);
    d.set_halign(gtk::Align::End);
    d.set_valign(gtk::Align::End);
    d.update_property(&[gtk::accessible::Property::Label(&status_name(status))]);
    d.upcast()
}

pub fn status_name(status: &str) -> String {
    match status {
        "online" => t("Online").into(),
        "idle" => t("Idle").into(),
        "dnd" => t("Do Not Disturb").into(),
        "invisible" => t("Invisible").into(),
        _ => t("Offline").into(),
    }
}

/// A server's icon: its picture in a rounded tile, or its initials.
pub fn guild_icon(id: Id, name: &str, icon: Option<&str>, size: i32) -> gtk::Widget {
    let initials: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(3).collect();
    let tile = gtk::Overlay::new();
    tile.add_css_class("guild-icon");
    tile.set_size_request(size, size);
    tile.set_overflow(gtk::Overflow::Hidden);
    tile.set_valign(gtk::Align::Center);
    let l = gtk::Label::builder().label(if initials.is_empty() { "?".to_string() } else { initials }).css_classes(["guild-initials"]).build();
    tile.set_child(Some(&l));
    if let Some(h) = icon {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
        pic.set_size_request(size, size);
        crate::data::images::set_picture(&pic, &cordcore::discord::api::guild_icon_url(&crate::client::endpoints(), id, h, (size * 2).max(64) as u32));
        tile.add_overlay(&pic);
    }
    tile.upcast()
}

/// A red count of mentions (hidden at 0).
pub fn badge(n: u32) -> gtk::Label {
    let l = gtk::Label::builder().label(if n > 99 { "99+".to_string() } else { n.to_string() }).css_classes(["mention-badge"]).valign(gtk::Align::Center).visible(n > 0).build();
    l
}



/// A user's display name in a server (nickname) or DMs.
pub fn name_of(guild: Option<Id>, user: Id) -> String {
    crate::client::Client::current().map(|c| c.store().display_name(guild, user)).unwrap_or_default()
}

/// The focus of what goes would move to the next button of the page, and the page would scroll there.
fn let_go(part: &gtk::Widget) {
    if let Some(root) = part.root().filter(|r| r.focus().is_some_and(|w| w.is_ancestor(part))) {
        root.set_focus(None::<&gtk::Widget>);
    }
}

/// Removes every child of a box.
pub fn clear(b: &gtk::Box) {
    let_go(b.upcast_ref());
    while let Some(c) = b.first_child() {
        b.remove(&c);
        crate::ui::release::removed(&c);
    }
}

/// A bottom sheet (adw::Dialog, a sheet on phones) with a title and `content`.
pub fn sheet(win: &Window, title: &str, content: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let d = adw::Dialog::builder().title(title).content_width(440).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(content).build();
    tv.set_content(Some(&sc));
    // (Its own messages: the window's are behind it.)
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&tv));
    d.set_child(Some(&toasts));
    d.connect_closed(|d| d.add_css_class("gone"));
    // Shown once the caller has filled it in, so it opens at its full height.
    let (d2, w) = (d.clone(), win.widget().clone());
    gtk::glib::idle_add_local_once(move || d2.present(Some(&w)));
    d
}

/// Removes every row of a list.
pub fn clear_list(l: &gtk::ListBox) {
    let_go(l.upcast_ref());
    while let Some(c) = l.first_child() {
        l.remove(&c);
        crate::ui::release::removed(&c);
    }
}
