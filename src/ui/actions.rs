// SPDX-License-Identifier: GPL-3.0-only
//! What you can do with a message (a long press): react (quick reactions or any emoji), reply,
//! edit or delete your own, copy its text or link, pin, mark unread from here, open its thread,
//! see who reacted, the author's profile.

use adw::prelude::*;
use cordcore::discord::model::Emoji;
use cordcore::discord::perms;
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::t;
use crate::ui::widgets;
use crate::ui::window::Window;

const QUICK: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The emoji picker, to react with.
pub fn react_picker(win: &Window, channel: Id, message: Id) {
    let w = win.clone();
    crate::ui::emoji::pick(
        win,
        channel,
        std::rc::Rc::new(move |p| {
            if let crate::ui::emoji::Picked::Emoji(e) = p {
                let mine = Client::current().and_then(|c| c.store().message(channel, message).map(|m| m.reactions.iter().any(|r| r.me && r.emoji.same(&e)))).unwrap_or(false);
                crate::ui::message::toggle_reaction(&w, channel, message, &e, !mine);
            }
        }),
    );
}

/// Who reacted with `emoji`.
pub fn who_reacted(win: &Window, channel: Id, message: Id, emoji: &Emoji) {
    let Some(c) = Client::current() else { return };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(18);
    body.append(&widgets::loading());
    let title = emoji.name.clone().unwrap_or_default();
    widgets::sheet(win, &if emoji.id.is_some() { format!(":{title}:") } else { title }, &body).set_content_height(480);
    let (e, w, b) = (emoji.clone(), win.clone(), body.clone());
    let guild = c.store().channels.get(&channel).and_then(|x| x.guild_id);
    crate::rt::spawn_local(async move {
        let r = c.call(move |r| async move { r.reactions(channel, message, &e).await }).await;
        widgets::clear(&b);
        match r {
            Ok(users) => {
                let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
                for u in users {
                    let name = c.store().display_name(guild, u.id);
                    let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&name)).subtitle(gtk::glib::markup_escape_text(&u.username)).activatable(true).build();
                    row.add_prefix(&widgets::avatar(&u, 32, None));
                    let (w2, id) = (w.clone(), u.id);
                    row.connect_activated(move |_| crate::ui::profile::open(&w2, id, guild));
                    list.append(&row);
                }
                b.append(&list);
            }
            Err(e) => b.append(&widgets::text(&crate::ui::util::humanize(&e), &["error-text"])),
        }
    });
}

pub fn open(win: &Window, channel: Id, message: Id) {
    let Some(c) = Client::current() else { return };
    let Some(m) = c.store().message(channel, message).cloned() else { return };
    let me = c.me();
    let (guild, can_manage, can_pin, can_react, link) = {
        let st = c.store();
        let ch = st.channels.get(&channel);
        let g = ch.and_then(|x| x.guild_id);
        let private = ch.is_some_and(|x| x.is_private());
        let p = st.perms(channel);
        (
            g,
            p & perms::MANAGE_MESSAGES != 0 && !private,
            private || p & (perms::PIN_MESSAGES | perms::MANAGE_MESSAGES) != 0,
            private || p & perms::ADD_REACTIONS != 0 || !m.reactions.is_empty(),
            format!("{}/channels/{}/{channel}/{message}", c.ep().web, g.map(|g| g.to_string()).unwrap_or_else(|| "@me".into())),
        )
    };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(18);
    let d = widgets::sheet(win, t("Message"), &body);
    if can_react {
        let quick = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        quick.set_halign(gtk::Align::Center);
        // The emoji grow with the text up to 1.4 times, so all seven buttons fit the screen.
        let large = gtk::Settings::default().map_or(1.0, |s| s.gtk_xft_dpi() as f64 / 98304.0).max(1.0);
        for e in QUICK {
            let b = gtk::Button::builder().label(e).css_classes(["quick-reaction"]).build();
            if let Some(l) = b.child().and_downcast::<gtk::Label>().filter(|_| large > 1.4) {
                let a = gtk::pango::AttrList::new();
                a.insert(gtk::pango::AttrFloat::new_scale(1.4 / large));
                l.set_attributes(Some(&a));
            }
            let (w, d2, em) = (win.clone(), d.clone(), Emoji { name: Some(e.to_string()), ..Default::default() });
            let mine = m.reactions.iter().any(|r| r.me && r.emoji.same(&em));
            if mine {
                b.add_css_class("mine");
            }
            b.connect_clicked(move |_| {
                d2.close();
                crate::ui::message::toggle_reaction(&w, channel, message, &em, !mine);
            });
            quick.append(&b);
        }
        let more = gtk::Button::builder().icon_name("cordctrl-reaction-add-symbolic").tooltip_text(t("Add reaction")).css_classes(["quick-reaction"]).build();
        let (w, d2) = (win.clone(), d.clone());
        more.connect_clicked(move |_| {
            d2.close();
            react_picker(&w, channel, message);
        });
        quick.append(&more);
        body.append(&quick);
    }
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    body.append(&list);
    let can_send = c.store().can_send(channel);
    let add = |title: &str, icon: &str, f: Box<dyn Fn()>| {
        let d2 = d.clone();
        list.append(&widgets::button_row(title, None, Some(icon), move || {
            d2.close();
            f();
        }));
    };
    if can_send && m.is_regular() {
        let m2 = m.clone();
        add(t("Reply"), "mail-reply-sender-symbolic", Box::new(move || crate::ui::chat::reply(channel, &m2)));
    }
    if m.author.id == me && m.is_regular() && m.interaction_metadata.is_none() && m.poll.is_none() {
        let m2 = m.clone();
        add(t("Edit"), "document-edit-symbolic", Box::new(move || crate::ui::chat::edit(channel, &m2)));
    }
    if !m.content.is_empty() {
        let (w, text) = (win.clone(), m.content.clone());
        add(t("Copy text"), "edit-copy-symbolic", Box::new(move || widgets::copy(&w, &text)));
    }
    let (w, l2) = (win.clone(), link.clone());
    add(t("Copy message link"), "insert-link-symbolic", Box::new(move || widgets::copy(&w, &l2)));
    if can_pin {
        let (w, pinned) = (win.clone(), m.pinned);
        let c2 = c.clone();
        add(if pinned { t("Unpin") } else { t("Pin") }, "cordctrl-pin-symbolic", Box::new(move || {
            let (w, c2) = (w.clone(), c2.clone());
            crate::rt::spawn_local(async move {
                match c2.call(move |r| async move { r.set_pinned(channel, message, !pinned).await }).await {
                    Ok(()) => w.toast(if pinned { t("Unpinned") } else { t("Pinned") }),
                    Err(e) => w.toast(&crate::ui::util::humanize(&e)),
                }
            });
        }));
    }
    {
        let (c2, w) = (c.clone(), win.clone());
        add(t("Mark unread"), "mail-unread-symbolic", Box::new(move || {
            // The message before this one becomes the last one read.
            let before = message.saturating_sub(1);
            let (c, w) = (c2.clone(), w.clone());
            let was = {
                let mut st = c.store_mut();
                let rs = st.read_states.entry(channel).or_insert_with(|| cordcore::discord::model::ReadState { id: channel, ..Default::default() });
                rs.last_message_id.replace(before)
            };
            c.keep_unread(channel, true);
            c.emit(crate::client::Up::Change(cordcore::discord::state::Change::Unread(channel)));
            crate::rt::spawn_local(async move {
                let Err(e) = c.call(move |r| async move { r.mark_unread(channel, before, 0).await }).await else { return };
                c.keep_unread(channel, false);
                // Not taken: read again, as on the server (unless something was read meanwhile).
                if let Some(rs) = c.store_mut().read_states.get_mut(&channel).filter(|r| r.last_message_id == Some(before)) {
                    rs.last_message_id = was;
                }
                c.emit(crate::client::Up::Change(cordcore::discord::state::Change::Unread(channel)));
                w.toast(&crate::ui::util::humanize(&e));
            });
        }));
    }
    if let Some(th) = &m.thread {
        let (w, id) = (win.clone(), th.id);
        add(t("Open thread"), "cordctrl-thread-symbolic", Box::new(move || crate::ui::chat::open(&w, id)));
    }
    if !m.attachments.is_empty() {
        let (w, url, name) = (win.clone(), m.attachments[0].url.clone(), m.attachments[0].filename.clone());
        add(t("Save attachment"), "document-save-symbolic", Box::new(move || crate::ui::viewer::save_file(&w, &url, &name)));
    }
    if m.webhook_id.is_none() {
        let (w, author) = (win.clone(), m.author.id);
        add(t("Profile"), "avatar-default-symbolic", Box::new(move || crate::ui::profile::open(&w, author, guild)));
    }
    if m.author.id == me || can_manage {
        let (w, c2) = (win.clone(), c.clone());
        let d2 = d.clone();
        list.append(&widgets::button_row(t("Delete"), None, Some("user-trash-symbolic"), move || {
            d2.close();
            let c3 = c2.clone();
            let w2 = w.clone();
            widgets::confirm(&w, t("Delete message?"), Some(t("This can't be undone.")), t("Delete"), true, move || {
                let (w3, c4) = (w2.clone(), c3.clone());
                crate::rt::spawn_local(async move {
                    if let Err(e) = c4.call(move |r| async move { r.delete_message(channel, message).await }).await {
                        w3.toast(&crate::ui::util::humanize(&e));
                    }
                });
            });
        }));
    }
}
