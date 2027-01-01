// SPDX-License-Identifier: GPL-3.0-only
//! Errors and times in plain words, the same everywhere.

use cordcore::discord::rest::ApiError;
use gtk::glib;

use crate::i18n::{f, p, t};

/// The failure `err` in plain words (no addresses: they're long and carry signatures).
pub fn humanize(err: &anyhow::Error) -> String {
    for cause in err.chain() {
        if let Some(a) = cause.downcast_ref::<ApiError>() {
            return match a {
                ApiError::Unauthorized => t("Discord signed you out. Sign in again.").into(),
                ApiError::Captcha => t("Discord wanted a CAPTCHA solved first.").into(),
                ApiError::RateLimited => t("Discord asks to slow down: try again in a moment.").into(),
                ApiError::SentOn(host) => f("The server sent this change on to another address ({host}), so it wasn't carried out.", &[("host", host)]),
                ApiError::Network(_) => t("Can't reach Discord - check your connection").into(),
                ApiError::NoAnswer => t("Not known if it was done: no answer. Check before you repeat it.").into(),
                ApiError::Decode(_) => t("Discord sent something unexpected").into(),
                ApiError::Http { status, code, message } => match (*status, *code) {
                    (_, 50013) => t("You don't have permission to do that here.").into(),
                    (_, 50007) => t("This person doesn't accept messages from you.").into(),
                    (_, 10008) => t("That message is gone.").into(),
                    (_, 10003) => t("That channel is gone.").into(),
                    (_, 40005) | (413, _) => t("That file is too big for Discord.").into(),
                    (_, 20016) | (_, 20028) => t("Slow mode is on: wait a little before sending again.").into(),
                    (403, _) => t("You don't have permission to do that here.").into(),
                    (404, _) => t("Not found.").into(),
                    (s, _) if s >= 500 => t("Discord is having trouble: try again later.").into(),
                    _ if !message.is_empty() => message.clone(),
                    _ => f("Discord answered {a0}", &[("a0", status)]),
                },
            };
        }
    }
    let s = err.to_string();
    if s.is_empty() { t("Something went wrong").into() } else { crate::plain::cause(&s) }
}

/// A local time from Unix milliseconds.
pub fn local(ms: i64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(ms / 1000).ok()
}

fn clock(d: &glib::DateTime, seconds: bool) -> String {
    let fmt = match (crate::data::prefs::load().clock_24h, seconds) {
        (true, false) => "%H:%M",
        (true, true) => "%H:%M:%S",
        (false, false) => "%l:%M %p",
        (false, true) => "%l:%M:%S %p",
    };
    d.format(fmt).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn same_day(a: &glib::DateTime, b: &glib::DateTime) -> bool {
    a.year() == b.year() && a.day_of_year() == b.day_of_year()
}

/// A message's time: "14:05", "Yesterday 14:05" or "3/12/26 14:05".
pub fn message_time(ms: i64) -> String {
    let Some(d) = local(ms) else { return String::new() };
    let Ok(now) = glib::DateTime::now_local() else { return clock(&d, false) };
    if same_day(&d, &now) {
        return clock(&d, false);
    }
    if let Ok(y) = now.add_days(-1) {
        if same_day(&d, &y) {
            return f("Yesterday {a0}", &[("a0", &clock(&d, false))]);
        }
    }
    format!("{} {}", crate::i18n::format_date(&d, "%x"), clock(&d, false))
}

/// The day line between messages: "Today", "Yesterday", "Monday 3 March 2026".
pub fn day_label(ms: i64) -> String {
    let Some(d) = local(ms) else { return String::new() };
    let Ok(now) = glib::DateTime::now_local() else { return String::new() };
    if same_day(&d, &now) {
        return t("Today").into();
    }
    if now.add_days(-1).is_ok_and(|y| same_day(&d, &y)) {
        return t("Yesterday").into();
    }
    crate::i18n::format_date(&d, "%A %e %B %Y").replace("  ", " ")
}

/// A <t:…> timestamp in its style (t T d D f F R).
pub fn timestamp(secs: i64, style: char) -> String {
    let Some(d) = local(secs * 1000) else { return String::new() };
    let date_long = || crate::i18n::format_date(&d, "%e %B %Y").trim().to_string();
    match style {
        't' => clock(&d, false),
        'T' => clock(&d, true),
        'd' => crate::i18n::format_date(&d, "%x"),
        'D' => date_long(),
        'F' => format!("{} {} {}", crate::i18n::format_date(&d, "%A"), date_long(), clock(&d, false)),
        'R' => relative(secs * 1000),
        _ => format!("{} {}", date_long(), clock(&d, false)),
    }
}

/// "in 3 hours", "5 minutes ago".
pub fn relative(ms: i64) -> String {
    let now = glib::real_time() / 1000;
    let diff = (ms - now) / 1000;
    let a = diff.abs();
    let (n, unit) = if a < 60 {
        (a, 0)
    } else if a < 3600 {
        (a / 60, 1)
    } else if a < 86_400 {
        (a / 3600, 2)
    } else if a < 30 * 86_400 {
        (a / 86_400, 3)
    } else if a < 365 * 86_400 {
        (a / (30 * 86_400), 4)
    } else {
        (a / (365 * 86_400), 5)
    };
    let future = diff > 0;
    match (unit, future) {
        (0, true) => p("in {n} second", "in {n} seconds", n, &[]),
        (0, false) => p("{n} second ago", "{n} seconds ago", n, &[]),
        (1, true) => p("in {n} minute", "in {n} minutes", n, &[]),
        (1, false) => p("{n} minute ago", "{n} minutes ago", n, &[]),
        (2, true) => p("in {n} hour", "in {n} hours", n, &[]),
        (2, false) => p("{n} hour ago", "{n} hours ago", n, &[]),
        (3, true) => p("in {n} day", "in {n} days", n, &[]),
        (3, false) => p("{n} day ago", "{n} days ago", n, &[]),
        (4, true) => p("in {n} month", "in {n} months", n, &[]),
        (4, false) => p("{n} month ago", "{n} months ago", n, &[]),
        (_, true) => p("in {n} year", "in {n} years", n, &[]),
        (_, false) => p("{n} year ago", "{n} years ago", n, &[]),
    }
}

/// A file size: "820 KB", "3.1 MB".
pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        let s = format!("{:.1} MB", bytes as f64 / 1_048_576.0);
        if crate::i18n::language() == "en" { s } else { s.replace('.', ",") }
    }
}

/// #RRGGBB for a Discord colour number.
pub fn hex(c: u32) -> String {
    format!("#{:06X}", c & 0xFFFFFF)
}

/// A text view knows how tall its text is only once it has its width, and what it stands in doesn't ask again: after the
/// screen was turned, the last lines of a text were gone or had a gap below them. So it asks when its width changes.
pub fn follows_width(view: &gtk::TextView) {
    use gtk::prelude::*;
    let Some(a) = view.hadjustment() else { return };
    let (width, view) = (std::cell::Cell::new(0.0), view.downgrade());
    a.connect_page_size_notify(move |a| {
        let before = width.replace(a.page_size());
        if let (Some(v), true) = (view.upgrade(), before > 0.0 && before != a.page_size()) {
            // (After this layout.)
            v.add_tick_callback(|v, _| {
                v.queue_resize();
                gtk::glib::ControlFlow::Break
            });
        }
    });
}

/// Size steps ([adw::Breakpoint]) for a page that leave the focus where it is: add them to the bin, and put the overlay
/// where the page would be. A BreakpointBin hides what stands in it for a moment at every step, and a text field loses the
/// focus then: the on-screen keyboard closed as soon as it opened. So the bin stands empty behind the page and only
/// measures. The page can get as small as `width` x `height`, whatever it asks for: the steps have to make it fit.
pub fn steps(page: &impl gtk::prelude::IsA<gtk::Widget>, width: i32, height: i32) -> (gtk::Overlay, adw::BreakpointBin) {
    use gtk::prelude::*;
    let bin = adw::BreakpointBin::builder().width_request(width).height_request(height).child(&gtk::Box::default()).build();
    let over = gtk::Overlay::builder().child(&bin).build();
    over.add_overlay(page);
    (over, bin)
}

/// A text view without a scroller of its own only knows its own lines: while you type past the edge, its page stays where it
/// is and you no longer see what you write. So after each change you make, the page follows the line with the cursor, if that
/// is out of sight or under the floating tab bar.
pub fn follows_cursor(view: &gtk::TextView) {
    use gtk::prelude::*;
    let (view, asked) = (view.downgrade(), std::rc::Rc::new(std::cell::Cell::new(false)));
    let Some(buffer) = view.upgrade().map(|v| v.buffer()) else { return };
    // (Typing, Enter, deleting and pasting; not a text the app puts in.)
    buffer.connect_end_user_action(move |_| {
        let Some(v) = view.upgrade().filter(|v| v.has_focus() && !asked.replace(true)) else { return };
        // The text, and with it the page, gets its new height in the frames after this.
        let (asked, height, frames) = (asked.clone(), std::cell::Cell::new(-1.0), std::cell::Cell::new(0));
        v.add_tick_callback(move |v, _| {
            frames.set(frames.get() + 1);
            let page = v.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
            let upper = page.as_ref().map_or(0.0, |p| p.vadjustment().upper());
            if frames.get() < 3 || (height.replace(upper) != upper && frames.get() < 12) {
                return gtk::glib::ControlFlow::Continue;
            }
            asked.set(false);
            if let Some(page) = page {
                line_in_sight(v, &page);
            }
            gtk::glib::ControlFlow::Break
        });
    });
}

fn line_in_sight(v: &gtk::TextView, page: &gtk::ScrolledWindow) {
    use gtk::prelude::*;
    let line = v.cursor_locations(None).0;
    let (x, y) = v.buffer_to_window_coords(gtk::TextWindowType::Widget, line.x(), line.y());
    let at = |w: &gtk::Widget, x: i32, y: i32| v.compute_point(w, &gtk::graphene::Point::new(x as f32, y as f32));
    let Some(top) = at(page.upcast_ref(), x, y).map(|p| f64::from(p.y())) else { return };
    let (a, bottom) = (page.vadjustment(), top + f64::from(line.height()));
    let room = a.page_size();
    // The tab bar lies over the middle of the end of the page.
    let covered = || {
        let root = v.root()?.upcast::<gtk::Widget>();
        let p = at(&root, v.width() / 2, y + line.height() / 2)?;
        let on = root.pick(f64::from(p.x()), f64::from(p.y()), gtk::PickFlags::INSENSITIVE)?;
        Some(on != *v.upcast_ref::<gtk::Widget>() && !on.is_ancestor(v) && !v.is_ancestor(&on))
    };
    let by = if top < 0.0 {
        top - 8.0
    } else if bottom > room {
        bottom + 8.0 - room
    } else if top > room / 2.0 && covered().unwrap_or(false) {
        (bottom + 96.0 - room).clamp(0.0, top)
    } else {
        return;
    };
    a.set_value(a.value() + by);
}
