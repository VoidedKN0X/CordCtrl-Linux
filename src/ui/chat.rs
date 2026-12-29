// SPDX-License-Identifier: GPL-3.0-only
//! A channel, DM or thread: its messages (older ones load as you scroll up), day lines and a "new"
//! line where your unread messages start, who's typing, and the composer. Opens at the latest
//! messages, or around one message (from a reply, a mention, a pin or a search), with a button
//! back to the present. Reading here marks the channel read on Discord.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use cordcore::discord::api::Around;
use cordcore::discord::model::{Message, channel_type};
use cordcore::discord::snowflake::Id;
use cordcore::discord::state::{Change, MsgChange};

use crate::client::{Client, Up};
use crate::i18n::{f, p, t};
use crate::ui::composer::Composer;
use crate::ui::widgets;
use crate::ui::window::Window;

pub struct Chat {
    win: Window,
    channel: Id,
    guild: Option<Id>,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    /// Message rows by ID, in list order.
    rows: RefCell<Vec<(Id, gtk::ListBoxRow)>>,
    pending: RefCell<HashMap<String, gtk::ListBoxRow>>,
    loading_older: Cell<bool>,
    /// The first messages are on screen (older ones may load now).
    settled: Cell<i64>,
    stick: Cell<bool>,
    anchor: Cell<Option<(f64, f64)>>,
    /// Where unread messages started when the channel was opened.
    new_after: Cell<Option<Id>>,
    pub composer: Option<Rc<Composer>>,
    typing: gtk::Label,
    jump: gtk::Button,
    stack: gtk::Stack,
}

thread_local! {
    static OPEN: RefCell<HashMap<Id, Weak<Chat>>> = RefCell::new(HashMap::new());
    /// Age-restricted channels confirmed in this session.
    static NSFW_OK: RefCell<Vec<Id>> = const { RefCell::new(Vec::new()) };
}

fn chat_for(channel: Id) -> Option<Rc<Chat>> {
    OPEN.with(|o| o.borrow().get(&channel).and_then(|w| w.upgrade()))
}

/// Reply to a message in its open chat.
pub fn reply(channel: Id, m: &Message) {
    if let Some(c) = chat_for(channel).and_then(|c| c.composer.clone()) {
        c.reply(m);
    }
}

/// Ready to write in an open chat, from Reply on a notification: in a server or a group chat as a
/// reply to `m`; between two people just an answer. Behind the lock the keyboard stays with the PIN.
pub fn write(channel: Id, m: Option<&Message>) {
    let Some(c) = chat_for(channel).and_then(|c| c.composer.clone()) else { return };
    let two = Client::current().is_some_and(|cl| cl.store().channels.get(&channel).is_some_and(|ch| ch.kind == 1));
    if let Some(m) = m.filter(|_| !two) {
        c.reply(m);
    }
    if !crate::data::lock::enabled() || crate::data::lock::is_open() {
        // (A page just opened gives up the focus first: release::watch.)
        gtk::glib::idle_add_local_once(move || c.focus());
    }
}

/// Edit your message in its open chat.
pub fn edit(channel: Id, m: &Message) {
    if let Some(c) = chat_for(channel).and_then(|c| c.composer.clone()) {
        c.edit(m);
    }
}

/// A message being sent was added (shown greyed out).
pub fn pending_added(channel: Id, nonce: &str) {
    if let Some(chat) = chat_for(channel) {
        chat.add_pending(nonce);
    }
}

/// Sending failed: the message stays, marked, to retry or delete.
pub fn pending_failed(channel: Id, nonce: &str) {
    if let Some(chat) = chat_for(channel) {
        if let Some(r) = chat.pending.borrow_mut().remove(nonce) {
            chat.list.remove(&r);
        }
        chat.add_pending(nonce);
    }
}

/// A long press on a message that didn't go: retry or delete.
pub fn pending_menu(win: &Window, channel: Id, nonce: String) {
    let Some(c) = Client::current() else { return };
    // (Not while it is still on its way: it would go out twice.)
    let Some(maybe) = c.store().unsent.get(&nonce).map(|u| u.maybe) else { return };
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_bottom(18).build();
    let d = widgets::sheet(win, if maybe { t("Maybe sent") } else { t("Message not sent") }, &list);
    let (d2, n2, c2) = (d.clone(), nonce.clone(), c.clone());
    list.append(&widgets::button_row(t("Try again"), None, Some("view-refresh-symbolic"), move || {
        d2.close();
        let Some(out) = c2.store_mut().unsent.remove(&n2) else { return };
        c2.store_mut().remove_pending(channel, &n2);
        if let Some(chat) = chat_for(channel) {
            if let Some(r) = chat.pending.borrow_mut().remove(&n2) {
                chat.list.remove(&r);
            }
        }
        // As it was, with its reply and files; what is being typed now stays where it is.
        crate::ui::composer::post(channel, std::sync::Arc::unwrap_or_clone(out));
    }));
    let (d2, n2) = (d.clone(), nonce.clone());
    list.append(&widgets::button_row(t("Delete"), None, Some("user-trash-symbolic"), move || {
        d2.close();
        c.store_mut().remove_pending(channel, &n2);
        if let Some(chat) = chat_for(channel) {
            if let Some(r) = chat.pending.borrow_mut().remove(&n2) {
                chat.list.remove(&r);
            }
        }
    }));
}

fn day_of(ms: u64) -> (i32, i32) {
    crate::ui::util::local(ms as i64).map(|d| (d.year(), d.day_of_year())).unwrap_or((0, 0))
}

fn separator(text: &str, class: &str) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    b.add_css_class(class);
    b.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    b.append(&gtk::Label::builder().label(text).build());
    b.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    gtk::ListBoxRow::builder().activatable(false).selectable(false).child(&b).build()
}

fn row(child: &gtk::Widget) -> gtk::ListBoxRow {
    gtk::ListBoxRow::builder().activatable(false).selectable(false).child(child).build()
}

impl Chat {
    fn messages(&self) -> Vec<Message> {
        Client::current().and_then(|c| c.store().messages.get(&self.channel).map(|cm| cm.list.iter().filter(|m| m.id != 0).cloned().collect())).unwrap_or_default()
    }

    /// The nonces of ours that aren't on Discord yet; [`Self::messages`] leaves those out.
    fn waiting(&self) -> Vec<String> {
        Client::current().and_then(|c| c.store().messages.get(&self.channel).map(|cm| cm.list.iter().filter(|m| m.id == 0).filter_map(|m| m.nonce_str()).collect())).unwrap_or_default()
    }

    /// The widgets for `msgs`, following `prev` (separators and grouping).
    fn rows_for<'a>(&self, msgs: &'a [Message], mut prev: Option<&'a Message>) -> Vec<(Id, gtk::ListBoxRow)> {
        let me = Client::current().map(|c| c.me()).unwrap_or(0);
        let mut out = vec![];
        let new_after = self.new_after.get();
        for m in msgs {
            let mut grouped = prev.is_some_and(|p| crate::ui::message::groups_with(p, m));
            if prev.is_none_or(|p| day_of(p.time_ms()) != day_of(m.time_ms())) {
                out.push((0, separator(&crate::ui::util::day_label(m.time_ms() as i64), "day-line")));
                grouped = false;
            }
            if let Some(n) = new_after {
                if m.id > n && prev.is_some_and(|p| p.id <= n) && m.author.id != me {
                    out.push((1, separator(t("New"), "new-line")));
                    grouped = false;
                }
            }
            let w = crate::ui::message::build(&self.win, self.guild, m, grouped, None);
            out.push((m.id, row(&w)));
            prev = Some(m);
        }
        out
    }

    fn render_all(&self) {
        self.settled.set(gtk::glib::monotonic_time() + 1_500_000);
        let before = self.last_message();
        widgets::clear_list(&self.list);
        self.rows.borrow_mut().clear();
        self.pending.borrow_mut().clear();
        let msgs = self.messages();
        let rows = self.rows_for(&msgs, None);
        for (_, r) in &rows {
            if let Some(w) = r.child() {
                crate::ui::richtext::keep_width(before.as_ref(), &w);
            }
            self.list.append(r);
        }
        self.rows.replace(rows);
        // Messages still being sent stay at the bottom.
        for n in self.waiting() {
            self.add_pending(&n);
        }
        let at_latest = Client::current().is_some_and(|c| c.store().messages.get(&self.channel).is_some_and(|cm| cm.at_latest));
        self.jump.set_visible(!at_latest);
        if msgs.is_empty() {
            let st = Client::current().map(|c| c.store().channel_name(self.channel)).unwrap_or_default();
            let e = widgets::empty("cordctrl-chat-symbolic", &f("This is the start of {a0}", &[("a0", &st)]), None);
            self.list.append(&row(&e.upcast()));
        }
    }

    fn last_message(&self) -> Option<gtk::Widget> {
        self.rows.borrow().iter().rev().find_map(|(id, r)| (*id > 1).then(|| r.child()).flatten())
    }

    /// A message that comes under the others takes its text's width from the one above, or it was drawn without its text
    /// while the conversation was shorter than the screen.
    fn know_height(&self, new: &gtk::Widget) {
        crate::ui::richtext::keep_width(self.last_message().as_ref(), new);
    }

    fn add_pending(&self, nonce: &str) {
        let Some(c) = Client::current() else { return };
        let m = c.store().messages.get(&self.channel).and_then(|cm| cm.list.iter().find(|m| m.id == 0 && m.nonce_str().as_deref() == Some(nonce)).cloned());
        let Some(m) = m else { return };
        let failed = c.store().unsent.get(nonce).cloned();
        let w = crate::ui::message::build(&self.win, self.guild, &m, false, failed.as_deref());
        self.know_height(&w);
        let r = row(&w);
        self.list.append(&r);
        self.pending.borrow_mut().insert(nonce.to_string(), r);
        self.stick.set(true);
        self.scroll_bottom_soon();
    }

    fn rebuild_row(&self, id: Id) {
        let msgs = self.messages();
        let Some(i) = msgs.iter().position(|m| m.id == id) else { return };
        let prev = if i > 0 { msgs.get(i - 1) } else { None };
        let grouped = prev.is_some_and(|p| crate::ui::message::groups_with(p, &msgs[i]) && day_of(p.time_ms()) == day_of(msgs[i].time_ms()));
        if let Some((_, r)) = self.rows.borrow().iter().find(|(x, _)| *x == id) {
            let new = crate::ui::message::build(&self.win, self.guild, &msgs[i], grouped, None);
            crate::ui::richtext::keep_width(r.child().as_ref(), &new);
            r.set_child(Some(&new));
        }
    }

    fn on_new(&self, id: Id) {
        let msgs = self.messages();
        let Some(m) = msgs.iter().find(|m| m.id == id).cloned() else { return };
        if let Some(n) = m.nonce_str() {
            if let Some(r) = self.pending.borrow_mut().remove(&n) {
                self.list.remove(&r);
            }
        }
        if self.rows.borrow().iter().any(|(x, _)| *x == id) {
            return;
        }
        // Not the newest (it arrived out of order): draw everything again.
        if msgs.last().map(|l| l.id) != Some(id) {
            self.render_all();
            return;
        }
        let prev = msgs.iter().rev().nth(1);
        let new_rows = self.rows_for(std::slice::from_ref(&m), prev);
        // The "start of channel" placeholder goes.
        if self.rows.borrow().is_empty() {
            widgets::clear_list(&self.list);
        }
        // New rows go above messages still being sent.
        let pending_count = self.pending.borrow().len() as i32;
        let total = {
            let mut n = 0;
            let mut ch = self.list.first_child();
            while let Some(c) = ch {
                n += 1;
                ch = c.next_sibling();
            }
            n
        };
        let mut pos = total - pending_count;
        for (_, r) in &new_rows {
            if let Some(w) = r.child() {
                self.know_height(&w);
            }
            self.list.insert(r, pos);
            pos += 1;
        }
        self.rows.borrow_mut().extend(new_rows);
        let mine = Client::current().is_some_and(|c| c.me() == m.author.id);
        if self.stick.get() || mine {
            self.scroll_bottom_soon();
        }
    }

    fn scroll_bottom_soon(&self) {
        let adj = self.scroller.vadjustment();
        gtk::glib::idle_add_local_once(move || adj.set_value(adj.upper() - adj.page_size()));
    }

    /// Loads older messages above the first one.
    fn load_older(self: &Rc<Self>) {
        let Some(c) = Client::current() else { return };
        let (more, first) = {
            let st = c.store();
            let cm = st.messages.get(&self.channel);
            (cm.is_some_and(|cm| cm.more_before), cm.and_then(|cm| cm.list.iter().find(|m| m.id != 0).map(|m| m.id)))
        };
        let Some(first) = first else { return };
        if !more || self.loading_older.replace(true) {
            return;
        }
        let ch = self.channel;
        let me = self.clone();
        crate::rt::spawn_local(async move {
            let r = c.call(move |r| async move { r.messages(ch, Around::Before(first), 50).await }).await;
            match r {
                Ok(list) => {
                    let adj = me.scroller.vadjustment();
                    me.anchor.set(Some((adj.upper(), adj.value())));
                    if list.is_empty() {
                        if let Some(cm) = c.store_mut().messages.get_mut(&ch) {
                            cm.more_before = false;
                        }
                        me.loading_older.set(false);
                        return;
                    }
                    let older: Vec<Message> = {
                        let mut l = list.clone();
                        l.sort_by_key(|m| m.id);
                        l
                    };
                    c.store_mut().add_messages(ch, list, false, true, 50);
                    me.prepend(&older);
                }
                Err(e) => me.win.toast(&crate::ui::util::humanize(&e)),
            }
            me.loading_older.set(false);
        });
    }

    fn prepend(&self, older: &[Message]) {
        if older.is_empty() {
            return;
        }
        let msgs = self.messages();
        // One of ours was among them: its row goes too.
        let waiting = self.waiting();
        self.pending.borrow_mut().retain(|n, r| {
            let there = waiting.contains(n);
            if !there {
                self.list.remove(r);
            }
            there
        });
        let Some(first_old) = self.rows.borrow().iter().find(|(id, _)| *id > 1).map(|(id, _)| *id) else {
            self.render_all();
            return;
        };
        let batch: Vec<Message> = msgs.iter().filter(|m| m.id < first_old).cloned().collect();
        let mut new_rows = self.rows_for(&batch, None);
        // The day line above the old first message is only needed on a new day.
        let same_day = batch.last().is_some_and(|l| msgs.iter().find(|m| m.id == first_old).is_some_and(|f| day_of(f.time_ms()) == day_of(l.time_ms())));
        if same_day {
            let first_row = self.rows.borrow().first().map(|(id, r)| (*id, r.clone()));
            if let Some((0, r)) = first_row {
                self.list.remove(&r);
                self.rows.borrow_mut().remove(0);
            }
        }
        for (i, (_, r)) in new_rows.iter().enumerate() {
            self.list.insert(r, i as i32);
        }
        let mut rows = std::mem::take(&mut new_rows);
        rows.extend(self.rows.take());
        self.rows.replace(rows);
        self.rebuild_row(first_old);
    }

    /// Scrolls to message `id` and highlights it.
    fn show_message(&self, id: Id) {
        let r = self.rows.borrow().iter().find(|(x, _)| *x == id).map(|(_, r)| r.clone());
        let Some(r) = r else { return };
        r.add_css_class("highlight");
        let (sc, list) = (self.scroller.clone(), self.list.clone());
        self.stick.set(false);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            if let Some(p) = r.compute_point(&list, &gtk::graphene::Point::new(0.0, 0.0)) {
                let adj = sc.vadjustment();
                adj.set_value((p.y() as f64 - adj.page_size() / 3.0).max(0.0));
            }
            let r2 = r.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(2500), move || r2.remove_css_class("highlight"));
        });
    }

    /// Loads the messages (latest, or around one) and shows them.
    fn load(self: &Rc<Self>, around: Option<Id>) {
        let Some(c) = Client::current() else { return };
        let have = {
            let st = c.store();
            let cm = st.messages.get(&self.channel);
            match around {
                None => cm.is_some_and(|cm| cm.at_latest && !cm.list.is_empty()),
                Some(id) => cm.is_some_and(|cm| cm.list.iter().any(|m| m.id == id)),
            }
        };
        if have {
            self.render_all();
            self.stack.set_visible_child_name("list");
            match around {
                Some(id) => self.show_message(id),
                None => {
                    self.stick.set(true);
                    self.scroll_bottom_soon();
                    c.ack(self.channel, false);
                }
            }
            return;
        }
        self.stack.set_visible_child_name("loading");
        let ch = self.channel;
        let me = self.clone();
        crate::rt::spawn_local(async move {
            let at = match around {
                Some(id) => Around::Around(id),
                None => Around::Latest,
            };
            let r = c.call(move |r| async move { r.messages(ch, at, 50).await }).await;
            match r {
                Ok(list) => {
                    let latest = around.is_none() || list.first().map(|m| m.id) == c.store().channels.get(&ch).and_then(|x| x.last_message_id);
                    c.store_mut().add_messages(ch, list, latest, false, 50);
                    me.render_all();
                    me.stack.set_visible_child_name("list");
                    match around {
                        Some(id) => me.show_message(id),
                        None => {
                            me.stick.set(true);
                            me.scroll_bottom_soon();
                        }
                    }
                    if latest {
                        c.ack(ch, false);
                    }
                }
                Err(e) => {
                    let m2 = me.clone();
                    let err = widgets::error_view(&e, move || m2.load(around));
                    if let Some(old) = me.stack.child_by_name("error") {
                        me.stack.remove(&old);
                    }
                    me.stack.add_named(&err, Some("error"));
                    me.stack.set_visible_child_name("error");
                }
            }
        });
    }

    fn update_typing(&self) {
        let Some(c) = Client::current() else { return };
        let names: Vec<String> = {
            let st = c.store();
            st.typing_in(self.channel).into_iter().map(|u| st.display_name(self.guild, u)).collect()
        };
        let text = match names.len() {
            0 => String::new(),
            1 => f("{a0} is typing…", &[("a0", &names[0])]),
            2 => f("{a0} and {a1} are typing…", &[("a0", &names[0]), ("a1", &names[1])]),
            3 => f("{a0}, {a1} and {a2} are typing…", &[("a0", &names[0]), ("a1", &names[1]), ("a2", &names[2])]),
            _ => t("Several people are typing…").to_string(),
        };
        self.typing.set_label(&text);
        self.typing.set_visible(!text.is_empty());
    }
}

/// The header's title: #name or the person (with their status), and the topic.
fn title_widget(win: &Window, channel: Id) -> gtk::Widget {
    let Some(c) = Client::current() else { return gtk::Box::new(gtk::Orientation::Horizontal, 0).upcast() };
    let st = c.store();
    let ch = st.channels.get(&channel).cloned().unwrap_or_default();
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    if ch.kind == channel_type::DM {
        if let Some(u) = ch.recipient_ids.first().and_then(|u| st.user(*u)) {
            b.append(&widgets::avatar(u, 30, Some(&st.status_of(u.id))));
        }
    } else if !ch.is_private() {
        b.append(&gtk::Image::builder().icon_name(crate::ui::guild::channel_icon(&ch)).pixel_size(18).build());
    }
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.set_valign(gtk::Align::Center);
    col.append(&gtk::Label::builder().label(st.channel_name(channel)).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["chat-title"]).build());
    let sub = match (&ch.topic, ch.kind) {
        (Some(tp), _) if !tp.is_empty() => Some(crate::ui::richtext::plain(tp, ch.guild_id)),
        (_, channel_type::DM) => ch.recipient_ids.first().map(|u| widgets::status_name(&st.status_of(*u))),
        (_, channel_type::GROUP_DM) => Some(p("{n} member", "{n} members", ch.recipient_ids.len() as i64 + 1, &[])),
        _ => None,
    };
    if let Some(s) = sub {
        col.append(&gtk::Label::builder().label(s).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["chat-subtitle"]).build());
    }
    b.append(&col);
    drop(st);
    let btn = gtk::Button::builder().child(&b).css_classes(["flat", "chat-title-button"]).build();
    let w = win.clone();
    btn.connect_clicked(move |_| info_sheet(&w, channel));
    btn.upcast()
}

/// The channel's details: topic, and what you can open from here.
fn info_sheet(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let (ch, name) = {
        let st = c.store();
        (st.channels.get(&channel).cloned().unwrap_or_default(), st.channel_name(channel))
    };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(18);
    if let Some(tp) = ch.topic.clone().filter(|x| !x.is_empty()) {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("ctrl-card");
        card.append(&crate::ui::richtext::render(&tp, &crate::ui::richtext::Ctx { win: win.clone(), guild: ch.guild_id }));
        body.append(&card);
    }
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    body.append(&list);
    let d = widgets::sheet(win, &name, &body);
    let add = |title: &'static str, icon: &'static str, target: String| {
        let (d2, w) = (d.clone(), win.clone());
        list.append(&widgets::nav_row(title, None, Some(icon), move || {
            d2.close();
            crate::ui::open_target(&w, &target);
        }));
    };
    if ch.guild_id.is_some() {
        add(t("Members"), "system-users-symbolic", format!("members/{channel}"));
    } else if ch.kind == channel_type::DM {
        if let Some(u) = ch.recipient_ids.first() {
            add(t("Profile"), "avatar-default-symbolic", format!("profile/{u}"));
        }
    }
    add(t("Pinned messages"), "cordctrl-pin-symbolic", format!("pins/{channel}"));
    add(t("Search"), "system-search-symbolic", format!("search/{channel}"));
    if matches!(ch.kind, channel_type::TEXT | channel_type::ANNOUNCEMENT) {
        add(t("Threads"), "cordctrl-thread-symbolic", format!("threads/{channel}"));
    }
    add(t("Notification settings"), "preferences-system-notifications-symbolic", format!("notify-channel/{channel}"));
    if ch.guild_id.is_some() {
        add(t("Slash commands"), "utilities-terminal-symbolic", format!("commands/{channel}"));
    }
    if ch.kind == channel_type::GROUP_DM {
        let st = c.store();
        let names: Vec<String> = ch.recipient_ids.iter().map(|u| st.display_name(None, *u)).collect();
        body.append(&widgets::text(&f("Members: {a0}", &[("a0", &names.join(", "))]), &["dim-label"]));
    }
    if ch.is_voice() {
        body.append(&widgets::text(t("CordCtrl can't join voice channels or calls. Join from the Discord app; you can still read and write in this channel's text chat."), &["dim-label"]));
    }
    if c.store().calls.contains_key(&channel) {
        body.append(&widgets::text(t("A call is going on here. Join it from the Discord app: CordCtrl can't do voice calls."), &["warning-text"]));
    }
}

pub fn open(win: &Window, channel: Id) {
    open_at(win, channel, None);
}

/// Opens a channel, at `around` (a message) or at the latest messages.
pub fn open_at(win: &Window, channel: Id, around: Option<Id>) {
    let Some(c) = Client::current() else { return };
    c.keep_unread(channel, false);
    let known = c.store().channels.get(&channel).cloned();
    let Some(ch) = known else {
        // A thread or DM not in memory yet (search results, links): ask Discord about it.
        let w = win.clone();
        crate::rt::spawn_local(async move {
            match c.call(move |r| async move { r.channel(channel).await }).await {
                Ok(ch) => {
                    c.store_mut().channels.insert(ch.id, ch);
                    open_at(&w, channel, around);
                }
                Err(e) => w.toast(&crate::ui::util::humanize(&e)),
            }
        });
        return;
    };
    if ch.is_thread_only() {
        crate::ui::forum::open(win, channel);
        return;
    }
    // Already open: go back to it.
    if let Some(existing) = chat_for(channel) {
        let tag = format!("chat-{channel}");
        if win.nav().find_page(&tag).is_some() {
            win.nav().pop_to_tag(&tag);
            if let Some(id) = around {
                existing.load(Some(id));
            }
            return;
        }
    }
    if ch.nsfw && !NSFW_OK.with(|n| n.borrow().contains(&channel)) {
        let w = win.clone();
        widgets::confirm(win, t("Age-restricted channel"), Some(t("This channel may contain content for adults (18+). Continue only if you're old enough to see it.")), t("Continue"), false, move || {
            NSFW_OK.with(|n| n.borrow_mut().push(channel));
            open_at(&w, channel, around);
        });
        return;
    }
    let guild = ch.guild_id;
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["messages"]).build();
    let clamp = adw::Clamp::builder().maximum_size(900).tightening_threshold(700).child(&list).valign(gtk::Align::End).build();
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    // (As tall as the page it shows, not as the tallest of them.)
    let stack = gtk::Stack::builder().vexpand(true).vhomogeneous(false).build();
    stack.add_named(&scrolls(&widgets::loading()), Some("loading"));
    let over = gtk::Overlay::new();
    over.set_child(Some(&scroller));
    let jump = gtk::Button::builder().label(t("Jump to present")).css_classes(["pill", "jump-button"]).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(10).visible(false).build();
    over.add_overlay(&jump);
    stack.add_named(&over, Some("list"));
    let typing = gtk::Label::builder().xalign(0.0).css_classes(["typing"]).visible(false).ellipsize(gtk::pango::EllipsizeMode::End).build();
    let composer = if crate::ui::composer::has_composer(ch.kind) { Some(Composer::new(win, channel)) } else { None };
    let new_after = {
        let st = c.store();
        if st.unread(channel) { st.last_read(channel) } else { None }
    };
    let chat = Rc::new(Chat {
        win: win.clone(),
        channel,
        guild,
        list,
        scroller: scroller.clone(),
        rows: RefCell::new(vec![]),
        pending: RefCell::new(HashMap::new()),
        loading_older: Cell::new(false),
        settled: Cell::new(i64::MAX),
        stick: Cell::new(true),
        anchor: Cell::new(None),
        new_after: Cell::new(new_after),
        composer: composer.clone(),
        typing: typing.clone(),
        jump: jump.clone(),
        stack: stack.clone(),
    });
    OPEN.with(|o| o.borrow_mut().insert(channel, Rc::downgrade(&chat)));
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&stack);
    body.append(&typing);
    if let Some(comp) = &composer {
        body.append(&comp.root);
        let weak = Rc::downgrade(&chat);
        comp.on_sent.replace(Some(Box::new(move || {
            if let Some(ch) = weak.upgrade() {
                ch.stick.set(true);
                // Sending from an older window: back to the present first.
                if ch.jump.is_visible() {
                    ch.load(None);
                }
            }
        })));
    }
    let (page, header) = widgets::page("", &body);
    if let (Some(comp), Some(tv)) = (&composer, page.child().and_downcast::<adw::ToolbarView>()) {
        page.set_child(gtk::Widget::NONE);
        page.set_child(Some(&keep_field(&tv, comp.suggest_rev.upcast_ref(), &comp.field, stack.upcast_ref())));
    }
    page.set_title(&c.store().channel_name(channel));
    page.set_tag(Some(&format!("chat-{channel}")));
    header.pack_start(&title_widget(win, channel));
    if guild.is_some() {
        let members = gtk::Button::builder().icon_name("system-users-symbolic").tooltip_text(t("Members")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
        let w = win.clone();
        members.connect_clicked(move |_| crate::ui::members::open(&w, channel));
        header.pack_end(&members);
    }
    let search = gtk::Button::builder().icon_name("system-search-symbolic").tooltip_text(t("Search")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    search.connect_clicked(move |_| crate::ui::search::open(&w, channel));
    header.pack_end(&search);
    // Scrolling: keep at the bottom while there, load older at the top.
    {
        let adj = scroller.vadjustment();
        let weak = Rc::downgrade(&chat);
        // Not while GTK is laying out: on the next idle round.
        adj.connect_changed(move |a| {
            let Some(ch) = weak.upgrade() else { return };
            let a = a.clone();
            if let Some((old_upper, old_value)) = ch.anchor.take() {
                gtk::glib::idle_add_local_once(move || a.set_value(a.upper() - old_upper + old_value));
            } else if ch.stick.get() {
                gtk::glib::idle_add_local_once(move || a.set_value(a.upper() - a.page_size()));
            }
        });
        let weak = Rc::downgrade(&chat);
        adj.connect_value_changed(move |a| {
            let Some(ch) = weak.upgrade() else { return };
            let bottom = a.value() >= a.upper() - a.page_size() - 48.0;
            ch.stick.set(bottom);
            let at_latest = Client::current().is_some_and(|c| c.store().messages.get(&ch.channel).is_some_and(|cm| cm.at_latest));
            ch.jump.set_visible(!at_latest || a.value() < a.upper() - a.page_size() * 3.0);
            if a.value() < 400.0 && a.upper() > a.page_size() * 1.5 && gtk::glib::monotonic_time() > ch.settled.get() {
                ch.load_older();
            }
            if bottom && at_latest {
                if let Some(c) = Client::current() {
                    if c.store().unread(ch.channel) {
                        c.ack(ch.channel, false);
                    }
                }
            }
        });
    }
    {
        let weak = Rc::downgrade(&chat);
        jump.connect_clicked(move |_| {
            if let Some(ch) = weak.upgrade() {
                ch.new_after.set(None);
                ch.load(None);
            }
        });
    }
    // Updates from the Gateway.
    {
        let weak = Rc::downgrade(&chat);
        c.subscribe(&page, move |u| {
            let Some(ch) = weak.upgrade() else { return };
            match u {
                Up::Change(Change::Messages(c2, mc)) if *c2 == ch.channel => match mc {
                    MsgChange::New(id) => ch.on_new(*id),
                    MsgChange::Edit(id) | MsgChange::Reactions(id) => ch.rebuild_row(*id),
                    MsgChange::Delete(_) | MsgChange::Many => ch.render_all(),
                },
                Up::Change(Change::Typing(c2)) if *c2 == ch.channel => ch.update_typing(),
                Up::Change(Change::Everything) => {
                    // Reconnected after a long break: fetch what was missed.
                    if Client::current().is_some_and(|c| c.store().messages.get(&ch.channel).is_none_or(|cm| cm.list.iter().all(|m| m.id == 0))) {
                        ch.load(None);
                    }
                }
                _ => {}
            }
        });
    }
    // Typing names expire after 10 seconds.
    {
        let weak = Rc::downgrade(&chat);
        gtk::glib::timeout_add_seconds_local(2, move || match weak.upgrade() {
            Some(ch) => {
                if ch.typing.is_visible() {
                    ch.update_typing();
                }
                gtk::glib::ControlFlow::Continue
            }
            None => gtk::glib::ControlFlow::Break,
        });
    }
    // The channel on screen: subscriptions, acks, notifications.
    page.connect_shown(move |_| {
        if let Some(c) = Client::current() {
            c.view_channel(Some(channel));
        }
    });
    page.connect_hidden(move |_| {
        if let Some(c) = Client::current() {
            if c.viewing() == Some(channel) {
                c.view_channel(None);
            }
        }
    });
    // Keeps the chat alive as long as its page.
    unsafe {
        page.set_data("cord-chat", chat.clone());
    }
    win.push(&page);
    chat.load(around);
    // For checking on a device: CORDCTRL_CHAT_TEST=send:<text> | actions | viewer | emoji | reply:<text>
    // acts on the newest message 3 seconds after opening.
    if let Some(what) = crate::test_env("CORDCTRL_CHAT_TEST") {
        let (weak, w) = (Rc::downgrade(&chat), win.clone());
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(3000), move || {
            let Some(ch) = weak.upgrade() else { return };
            let msgs = ch.messages();
            let last = msgs.iter().rev().find(|m| m.is_regular()).cloned();
            let with_media = msgs.iter().rev().find(|m| !m.attachments.is_empty()).cloned();
            let (cmd, arg) = what.split_once(':').unwrap_or((what.as_str(), ""));
            match cmd {
                "send" => {
                    if let Some(c) = &ch.composer {
                        c.insert(arg);
                        c.send();
                    }
                }
                "reply" => {
                    if let (Some(c), Some(m)) = (&ch.composer, &last) {
                        c.reply(m);
                        c.insert(arg);
                    }
                }
                "type" => {
                    if let Some(c) = &ch.composer {
                        c.insert(arg);
                    }
                }
                "actions" => {
                    if let Some(m) = &last {
                        crate::ui::actions::open(&w, ch.channel, m.id);
                    }
                }
                "viewer" => {
                    if let Some(m) = &with_media {
                        crate::ui::viewer::open_message(&w, ch.channel, m.id);
                    }
                }
                "react" => {
                    if let Some(m) = &with_media {
                        crate::ui::actions::react_picker(&w, ch.channel, m.id);
                    }
                }
                _ => {}
            }
        });
    }
    // For checking screens on a device: CORDCTRL_CHAT_SCROLL=<pixels from the top>.
    if let Some(px) = crate::test_env("CORDCTRL_CHAT_SCROLL").and_then(|v| v.parse::<f64>().ok()) {
        let weak = Rc::downgrade(&chat);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(2500), move || {
            if let Some(ch) = weak.upgrade() {
                ch.stick.set(false);
                ch.loading_older.set(true);
                ch.scroller.vadjustment().set_value(px);
            }
        });
    }
    chat.update_typing();
}

/// The phone on its side with the keyboard open: the field to write in stays on the screen. The suggestions above it make
/// room first, then the top bar (it's there again when the keyboard closes), in the end the messages too.
fn keep_field(tv: &adw::ToolbarView, suggestions: &gtk::Widget, field: &gtk::ScrolledWindow, messages: &gtk::Widget) -> gtk::Overlay {
    let (page, bin) = crate::ui::util::steps(tv, 320, 100);
    for (when, bar_goes, messages_go) in [("max-height: 293px", false, false), ("max-height: 240px or max-height: 160sp", true, false), ("max-height: 190px", true, true)] {
        let Ok(c) = adw::BreakpointCondition::parse(when) else { continue };
        let low = adw::Breakpoint::new(c);
        low.add_setter(suggestions, "visible", Some(&false.to_value()));
        low.add_setter(field, "max-content-height", Some(&64.to_value()));
        if bar_goes {
            low.add_setter(tv, "reveal-top-bars", Some(&false.to_value()));
        }
        if messages_go {
            low.add_setter(messages, "visible", Some(&false.to_value()));
        }
        bin.add_breakpoint(low);
    }
    // The line being written on stays in view when the field gets another height, and a text that fits is shown from its
    // top. (Worked out from the view itself: after a turn its adjustment still has the height of before, so
    // scroll_mark_onscreen went too far and left a gap below the text.)
    if let Some(v) = field.child().and_downcast::<gtk::TextView>() {
        let v = v.downgrade();
        field.vadjustment().connect_page_size_notify(move |_| {
            let Some(v) = v.upgrade() else { return };
            let frames = std::cell::Cell::new(0);
            v.add_tick_callback(move |v, _| {
                frames.set(frames.get() + 1);
                if frames.get() < 4 {
                    return gtk::glib::ControlFlow::Continue;
                }
                if let Some(a) = v.vadjustment() {
                    let (b, bottom) = (v.buffer(), |r: gtk::gdk::Rectangle| r.y() + r.height());
                    let below = bottom(v.iter_location(&b.end_iter())) - bottom(v.iter_location(&b.iter_at_mark(&b.get_insert())));
                    a.set_value((a.upper() - f64::from(v.height() + below)).max(0.0));
                }
                gtk::glib::ControlFlow::Break
            });
        });
    }
    page
}

/// A page that may be less tall than what is on it.
fn scrolls(w: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(w).build()
}
