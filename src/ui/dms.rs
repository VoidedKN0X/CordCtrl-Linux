// SPDX-License-Identifier: GPL-3.0-only
//! The Messages tab: your DMs and group DMs, most recent first, with the other person's status
//! (or the group's members), unread state and the number of unread messages; a new message starts
//! from your friends list.

use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::model::channel_type;
use cordcore::discord::snowflake::Id;
use cordcore::discord::state::Change;

use crate::client::{Client, Up};
use crate::i18n::{p, t};
use crate::ui::widgets;
use crate::ui::window::Window;

/// One DM's row (also used by the friends list).
pub fn dm_row(win: &Window, c: &Client, channel: Id) -> adw::ActionRow {
    let st = c.store();
    let Some(ch) = st.channels.get(&channel) else { return adw::ActionRow::new() };
    let name = st.channel_name(channel);
    let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&name)).activatable(true).build();
    if ch.kind == channel_type::GROUP_DM {
        let tile: gtk::Widget = match &ch.icon {
            Some(h) => {
                let av = adw::Avatar::builder().size(40).text(&name).show_initials(true).build();
                crate::data::images::set_avatar(&av, &cordcore::discord::api::channel_icon_url(&c.ep(), channel, h, 80));
                av.upcast()
            }
            None => {
                let i = gtk::Image::builder().icon_name("system-users-symbolic").pixel_size(20).css_classes(["group-tile"]).build();
                i.set_size_request(40, 40);
                i.upcast()
            }
        };
        row.add_prefix(&tile);
        row.set_subtitle(&p("{n} member", "{n} members", ch.recipient_ids.len() as i64 + 1, &[]));
    } else if let Some(u) = ch.recipient_ids.first().and_then(|u| st.user(*u)) {
        let status = st.status_of(u.id);
        row.add_prefix(&widgets::avatar(u, 40, Some(&status)));
        let sub = st.presence(u.id).and_then(|p| p.custom_status().and_then(|a| a.state.clone()).or_else(|| p.activity().map(|a| a.name.clone())));
        if let Some(s) = sub {
            row.set_subtitle(&gtk::glib::markup_escape_text(&s));
        }
    }
    let n = st.mention_count(channel);
    row.add_suffix(&widgets::badge(n));
    if st.unread(channel) && !st.channel_muted(channel) {
        row.add_css_class("unread");
    }
    if st.channel_muted(channel) {
        row.add_css_class("muted");
    }
    drop(st);
    let w = win.clone();
    row.connect_activated(move |_| crate::ui::chat::open(&w, channel));
    let lp = gtk::GestureLongPress::new();
    let w = win.clone();
    lp.connect_pressed(move |_, _, _| dm_menu(&w, channel));
    row.add_controller(lp);
    row
}

fn dm_menu(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let name = c.store().channel_name(channel);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_bottom(18).build();
    let d = widgets::sheet(win, &name, &list);
    let (d2, c2) = (d.clone(), c.clone());
    list.append(&widgets::button_row(t("Mark as read"), None, Some("object-select-symbolic"), move || {
        c2.ack(channel, true);
        d2.close();
    }));
    let (d2, w) = (d.clone(), win.clone());
    list.append(&widgets::button_row(t("Notification settings"), None, Some("preferences-system-notifications-symbolic"), move || {
        d2.close();
        crate::ui::notifsettings::open_channel(&w, channel);
    }));
    let other = c.store().channels.get(&channel).filter(|ch| ch.kind == channel_type::DM).and_then(|ch| ch.recipient_ids.first().copied());
    if let Some(u) = other {
        let (d2, w) = (d.clone(), win.clone());
        list.append(&widgets::button_row(t("Profile"), None, Some("avatar-default-symbolic"), move || {
            d2.close();
            crate::ui::profile::open(&w, u, None);
        }));
    }
}

fn fill(win: &Window, list: &gtk::ListBox, empty: &gtk::Box) {
    while let Some(ch) = list.first_child() {
        list.remove(&ch);
        crate::ui::release::removed(&ch);
    }
    let Some(c) = Client::current() else { return };
    let ids = c.store().private_list();
    widgets::clear(empty);
    if ids.is_empty() {
        empty.append(&widgets::empty_once_loaded(&c, "cordctrl-chat-symbolic", t("No messages yet"), Some(t("Start one with the pencil button."))));
    }
    list.set_visible(!ids.is_empty());
    for id in ids {
        list.append(&dm_row(win, &c, id));
    }
}

/// The tab and its header button (a new message).
pub fn tab(win: &Window) -> (gtk::Widget, Option<gtk::Widget>) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    body.append(&gtk::Label::builder().label(t("Messages")).xalign(0.0).css_classes(["tab-title"]).build());
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
    let empty = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&list);
    body.append(&empty);
    let refill = {
        let (w, list, empty) = (win.clone(), list.clone(), empty.clone());
        move || fill(&w, &list, &empty)
    };
    refill();
    let refill = widgets::gently(Rc::new(refill));
    if let Some(c) = Client::current() {
        c.subscribe(&list, move |u| match u {
            Up::Change(Change::Everything | Change::Private | Change::Relationships) => refill(),
            Up::Failed if Client::current().is_some_and(|c| !c.ready()) => refill(),
            Up::Change(Change::Unread(ch)) | Up::Change(Change::Channel(ch)) => {
                if Client::current().is_some_and(|c| c.store().channels.get(ch).is_some_and(|x| x.is_private())) {
                    refill();
                }
            }
            Up::Change(Change::Presence(u)) => {
                if Client::current().is_some_and(|c| c.store().relationships.contains_key(u)) {
                    refill();
                }
            }
            _ => {}
        });
    }
    let new = gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text(t("New message")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    new.connect_clicked(move |_| crate::ui::friends::open(&w, t("New message")));
    (widgets::scroll(&body).upcast(), Some(new.upcast()))
}
