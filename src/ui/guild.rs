// SPDX-License-Identifier: GPL-3.0-only
//! A server's channel list, as Discord shows it: channels without a category, then each category
//! (open or closed), text and announcement channels, forums, voice channels with who's in them,
//! and active threads under their channel. Unread channels are bold, muted ones dimmed, mentions
//! counted; channels you can't see aren't there.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::model::{Channel, channel_type};
use cordcore::discord::snowflake::Id;
use cordcore::discord::state::Change;

use crate::client::{Client, Up};
use crate::i18n::{p, t};
use crate::ui::widgets;
use crate::ui::window::Window;

thread_local! {
    /// Categories closed (by ID), kept while CordCtrl runs.
    static CLOSED: RefCell<HashSet<Id>> = RefCell::new(HashSet::new());
}

/// The icon for a channel type.
pub fn channel_icon(c: &Channel) -> &'static str {
    match c.kind {
        channel_type::ANNOUNCEMENT => "cordctrl-megaphone-symbolic",
        channel_type::VOICE => "audio-volume-high-symbolic",
        channel_type::STAGE => "cordctrl-stage-symbolic",
        channel_type::FORUM | channel_type::MEDIA => "cordctrl-forum-symbolic",
        channel_type::ANNOUNCEMENT_THREAD | channel_type::PUBLIC_THREAD | channel_type::PRIVATE_THREAD => "cordctrl-thread-symbolic",
        channel_type::DM => "avatar-default-symbolic",
        channel_type::GROUP_DM => "system-users-symbolic",
        _ => "cordctrl-hash-symbolic",
    }
}

fn channel_row(win: &Window, c: &Client, ch: &Channel, indent: bool) -> gtk::Widget {
    let st = c.store();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("channel-row");
    if indent {
        row.add_css_class("thread-row");
    }
    let icon = gtk::Image::builder().icon_name(channel_icon(ch)).pixel_size(18).css_classes(["channel-icon"]).build();
    row.append(&icon);
    let name = gtk::Label::builder().label(ch.name.clone().unwrap_or_default()).xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["channel-name"]).build();
    row.append(&name);
    if ch.nsfw {
        row.append(&gtk::Label::builder().label(t("18+")).css_classes(["chip", "chip-error"]).valign(gtk::Align::Center).build());
    }
    let mentions = st.mention_count(ch.id);
    row.append(&widgets::badge(mentions));
    let muted = st.muted(ch.id);
    if ch.is_thread_only() {
        // Forums: unread when a post is newer than what you read.
        if st.unread(ch.id) && !muted {
            row.add_css_class("unread");
        }
    } else if !ch.is_voice() && st.unread(ch.id) && !muted && st.notify_level(ch.id) != 2 {
        row.add_css_class("unread");
    }
    if muted {
        row.add_css_class("muted");
    }
    let voice = if ch.is_voice() { st.voice_members(ch.id) } else { vec![] };
    let guild = ch.guild_id;
    drop(st);
    let b = gtk::Button::builder().child(&row).css_classes(["channel-button"]).build();
    let (w, id, kind) = (win.clone(), ch.id, ch.kind);
    b.connect_clicked(move |_| match kind {
        channel_type::FORUM | channel_type::MEDIA => crate::ui::forum::open(&w, id),
        channel_type::VOICE | channel_type::STAGE => voice_sheet(&w, id),
        _ => crate::ui::chat::open(&w, id),
    });
    let lp = gtk::GestureLongPress::new();
    let w = win.clone();
    let cid = ch.id;
    lp.connect_pressed(move |_, _, _| channel_menu(&w, cid));
    b.add_controller(lp);
    if voice.is_empty() {
        return b.upcast();
    }
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.append(&b);
    let st = c.store();
    for v in voice {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        r.add_css_class("voice-member");
        if let Some(u) = st.user(v.user_id) {
            r.append(&widgets::avatar(u, 22, None));
        }
        r.append(&gtk::Label::builder().label(st.display_name(guild, v.user_id)).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
        if v.self_mute || v.self_deaf {
            r.append(&gtk::Image::from_icon_name(if v.self_deaf { "audio-volume-muted-symbolic" } else { "microphone-disabled-symbolic" }));
        }
        col.append(&r);
    }
    col.upcast()
}

/// Voice channels: who's there; joining needs the Discord app (CordCtrl has no voice).
pub fn voice_sheet(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(20);
    body.append(&widgets::text(t("CordCtrl can't join voice channels or calls. Join from the Discord app; you can still read and write in this channel's text chat."), &["dim-label"]));
    let members = c.store().voice_members(channel);
    if members.is_empty() {
        body.append(&widgets::text(t("Nobody is here right now."), &[]));
    } else {
        let st = c.store();
        let g = st.channels.get(&channel).and_then(|x| x.guild_id);
        for v in members {
            let r = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            if let Some(u) = st.user(v.user_id) {
                r.append(&widgets::avatar(u, 32, None));
            }
            r.append(&gtk::Label::builder().label(st.display_name(g, v.user_id)).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
            body.append(&r);
        }
    }
    let name = c.store().channel_name(channel);
    let d = widgets::sheet(win, &name, &body);
    let open = gtk::Button::builder().label(t("Open text chat")).css_classes(["pill"]).halign(gtk::Align::Center).build();
    let (w, d2) = (win.clone(), d.clone());
    open.connect_clicked(move |_| {
        d2.close();
        crate::ui::chat::open(&w, channel);
    });
    body.append(&open);
}

/// A long press on a channel: mark read, notification settings, threads.
pub fn channel_menu(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let name = c.store().channel_name(channel);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(12).margin_end(12).margin_bottom(18).build();
    let d = widgets::sheet(win, &format!("#{name}"), &list);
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
    let text_like = c.store().channels.get(&channel).is_some_and(|x| matches!(x.kind, channel_type::TEXT | channel_type::ANNOUNCEMENT));
    if text_like {
        let (d2, w) = (d.clone(), win.clone());
        list.append(&widgets::button_row(t("Threads"), None, Some("cordctrl-thread-symbolic"), move || {
            d2.close();
            crate::ui::forum::open_threads(&w, channel);
        }));
    }
    let (d2, w) = (d.clone(), win.clone());
    let link = {
        let g = c.store().channels.get(&channel).and_then(|x| x.guild_id);
        format!("{}/channels/{}/{channel}", c.ep().web, g.map(|g| g.to_string()).unwrap_or_else(|| "@me".into()))
    };
    list.append(&widgets::button_row(t("Copy link"), None, Some("edit-copy-symbolic"), move || {
        d2.close();
        widgets::copy(&w, &link);
    }));
}

fn fill(win: &Window, guild: Id, body: &gtk::Box) {
    widgets::clear(body);
    let Some(c) = Client::current() else { return };
    let (sections, desc) = {
        let st = c.store();
        (st.sections(guild), st.guilds.get(&guild).and_then(|g| g.description.clone()))
    };
    if let Some(d) = desc.filter(|d| !d.is_empty()) {
        let l = widgets::text(&d, &["dim-label", "guild-description"]);
        body.append(&l);
    }
    if sections.is_empty() {
        body.append(&widgets::empty_once_loaded(&c, "cordctrl-hash-symbolic", t("No channels you can see"), None));
        return;
    }
    for s in sections {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("channel-card");
        let inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
        if let Some(cat) = &s.category {
            let closed = CLOSED.with(|x| x.borrow().contains(&cat.id));
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let arrow = gtk::Image::from_icon_name(if closed { "pan-end-symbolic" } else { "pan-down-symbolic" });
            head.append(&arrow);
            head.append(&gtk::Label::builder().label(cat.name.clone().unwrap_or_default().to_uppercase()).xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["category-name"]).build());
            let hb = gtk::Button::builder().child(&head).css_classes(["category-button"]).build();
            let rev = gtk::Revealer::builder().reveal_child(!closed).transition_type(gtk::RevealerTransitionType::SlideDown).child(&inner).build();
            let (cid, rev2, arrow2) = (cat.id, rev.clone(), arrow.clone());
            hb.connect_clicked(move |_| {
                let open = !rev2.reveals_child();
                rev2.set_reveal_child(open);
                arrow2.set_icon_name(Some(if open { "pan-down-symbolic" } else { "pan-end-symbolic" }));
                CLOSED.with(|x| {
                    let mut x = x.borrow_mut();
                    if open {
                        x.remove(&cid);
                    } else {
                        x.insert(cid);
                    }
                });
            });
            card.append(&hb);
            card.append(&rev);
        } else {
            card.append(&inner);
        }
        for ch in &s.channels {
            inner.append(&channel_row(win, &c, ch, false));
            let threads = c.store().threads_of(ch.id);
            if !ch.is_thread_only() {
                for th in threads.iter().take(5) {
                    inner.append(&channel_row(win, &c, th, true));
                }
            }
        }
        body.append(&card);
    }
}

pub fn open(win: &Window, guild: Id) {
    let Some(c) = Client::current() else { return };
    let (name, member_count) = {
        let st = c.store();
        st.guilds.get(&guild).map(|g| (g.name.clone(), g.member_count)).unwrap_or_default()
    };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    if member_count > 0 {
        body.set_tooltip_text(Some(&p("{n} member", "{n} members", member_count as i64, &[])));
    }
    let (page, header) = widgets::page(&name, &widgets::scroll(&body));
    let bell = gtk::Button::builder().icon_name("preferences-system-notifications-symbolic").tooltip_text(t("Notification settings")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    bell.connect_clicked(move |_| crate::ui::notifsettings::open_guild(&w, Some(guild)));
    let more = gtk::Button::builder().icon_name("view-more-symbolic").tooltip_text(t("More")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    more.connect_clicked(move |_| crate::ui::servers::guild_menu(&w, guild));
    header.pack_end(&more);
    header.pack_end(&bell);
    fill(win, guild, &body);
    let (w, b) = (win.clone(), body.clone());
    let refill = widgets::gently(Rc::new(move || fill(&w, guild, &b)));
    c.subscribe(&body, move |u| {
        let Some(c) = Client::current() else { return };
        let relevant = match u {
            Up::Change(Change::Guild(g)) => *g == guild,
            Up::Change(Change::Everything | Change::Settings) => true,
            Up::Failed => !c.ready(),
            Up::Change(Change::Voice(g)) => *g == Some(guild),
            Up::Change(Change::Unread(ch) | Change::Channel(ch)) => c.store().channels.get(ch).and_then(|x| x.guild_id) == Some(guild),
            _ => false,
        };
        if relevant {
            refill();
        }
    });
    win.push(&page);
}
