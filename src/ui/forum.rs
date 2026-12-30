// SPDX-License-Identifier: GPL-3.0-only
//! Forum and media channels (their posts, with tags, the first message and how many replies),
//! a text channel's threads (active and archived), and starting a new forum post.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::model::{Channel, Message};
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::{p, t};
use crate::ui::widgets;
use crate::ui::window::Window;

fn post_card(win: &Window, forum: Option<&Channel>, th: &Channel, first: Option<&Message>) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
    card.add_css_class("found-card");
    card.append(&gtk::Label::builder().label(th.name.clone().unwrap_or_default()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["post-title"]).build());
    if let Some(f) = forum {
        let tags: Vec<String> = th.applied_tags.iter().filter_map(|t| f.available_tags.iter().find(|x| x.id == *t)).map(|t| format!("{} {}", t.emoji_name.clone().unwrap_or_default(), t.name).trim().to_string()).collect();
        if !tags.is_empty() {
            let fb = gtk::FlowBox::builder().halign(gtk::Align::Start).selection_mode(gtk::SelectionMode::None).max_children_per_line(5).row_spacing(4).column_spacing(4).build();
            for tg in tags {
                fb.insert(&gtk::Label::builder().tooltip_text(&tg).label(tg).max_width_chars(28).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["chip"]).build(), -1);
            }
            card.append(&fb);
        }
    }
    if let Some(m) = first {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        r.append(&widgets::avatar(&m.author, 22, None));
        let text = crate::ui::richtext::plain(&m.content, th.guild_id);
        r.append(&gtk::Label::builder().label(if text.is_empty() { m.author.display_name().to_string() } else { text }).xalign(0.0).hexpand(true).lines(3).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["found-text"]).build());
        card.append(&r);
    }
    let meta = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    meta.append(&gtk::Label::builder().label(p("{n} message", "{n} messages", th.message_count as i64, &[])).css_classes(["dim-label", "caption"]).build());
    if let Some(last) = th.last_message_id {
        meta.append(&gtk::Label::builder().label(crate::ui::util::relative(cordcore::discord::snowflake::time_ms(last) as i64)).css_classes(["dim-label", "caption"]).build());
    }
    if th.thread_metadata.as_ref().is_some_and(|m| m.archived) {
        meta.append(&gtk::Label::builder().label(t("Archived")).css_classes(["chip"]).build());
    }
    if Client::current().is_some_and(|c| c.store().unread(th.id)) {
        card.add_css_class("unread");
    }
    card.append(&meta);
    let b = gtk::Button::builder().child(&card).css_classes(["card-button"]).build();
    let (w, thc) = (win.clone(), th.clone());
    b.connect_clicked(move |_| {
        if let Some(c) = Client::current() {
            c.store_mut().channels.entry(thc.id).or_insert_with(|| thc.clone());
        }
        crate::ui::chat::open(&w, thc.id);
    });
    b.upcast()
}

fn listing(win: &Window, channel: Id, title: &str, is_forum: bool) {
    let Some(c) = Client::current() else { return };
    let forum = c.store().channels.get(&channel).cloned();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    let archived = Rc::new(RefCell::new(false));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let load: Rc<dyn Fn()> = {
        let (w, list, c, archived, forum) = (win.clone(), list.clone(), c.clone(), archived.clone(), forum.clone());
        Rc::new(move || {
            widgets::clear(&list);
            list.append(&widgets::loading());
            let (w, list, c, forum) = (w.clone(), list.clone(), c.clone(), forum.clone());
            let arch = *archived.borrow();
            crate::rt::spawn_local(async move {
                let r = c.call(move |r| async move { r.threads(channel, arch, 0).await }).await;
                widgets::clear(&list);
                match r {
                    Ok(pg) => {
                        // Joined active threads known from the Gateway, too.
                        let mut threads = pg.threads.clone();
                        if !arch {
                            for t in c.store().threads_of(channel) {
                                if !threads.iter().any(|x| x.id == t.id) {
                                    threads.push(t);
                                }
                            }
                        }
                        if threads.is_empty() {
                            list.append(&widgets::empty("cordctrl-thread-symbolic", if is_forum { t("No posts yet") } else { t("No threads") }, None));
                        }
                        for th in &threads {
                            let first = pg.first_messages.iter().find(|m| m.channel_id == th.id);
                            list.append(&post_card(&w, forum.as_ref(), th, first));
                        }
                    }
                    Err(e) => list.append(&widgets::empty("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(&e)))),
                }
            });
        })
    };
    let (a2, l2) = (archived.clone(), load.clone());
    body.append(&widgets::chips(vec![(false, t("Active").to_string()), (true, t("Archived").to_string())], Some(false), move |v| {
        *a2.borrow_mut() = v;
        l2();
    }));
    body.append(&list);
    let (page, header) = widgets::page(title, &widgets::scroll(&body));
    if is_forum && c.store().can_send(channel) || is_forum && c.store().can(channel, cordcore::discord::perms::SEND_MESSAGES) {
        let new = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(t("New post")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
        let w = win.clone();
        new.connect_clicked(move |_| new_post(&w, channel));
        header.pack_end(&new);
    }
    if is_forum {
        let bell = gtk::Button::builder().icon_name("preferences-system-notifications-symbolic").tooltip_text(t("Notification settings")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
        let w = win.clone();
        bell.connect_clicked(move |_| crate::ui::notifsettings::open_channel(&w, channel));
        header.pack_end(&bell);
    }
    page.connect_shown(move |_| {
        if let Some(c) = Client::current() {
            c.view_channel(Some(channel));
        }
    });
    win.push(&page);
    load();
}

/// A forum or media channel.
pub fn open(win: &Window, forum: Id) {
    let name = Client::current().map(|c| c.store().channel_name(forum)).unwrap_or_default();
    listing(win, forum, &name, true);
}

/// A text channel's threads.
pub fn open_threads(win: &Window, channel: Id) {
    listing(win, channel, t("Threads"), false);
}

/// Writing a new forum post: a title, the first message and tags.
pub fn new_post(win: &Window, forum: Id) {
    let Some(c) = Client::current() else { return };
    let tags = c.store().channels.get(&forum).map(|f| f.available_tags.clone()).unwrap_or_default();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(18);
    let title = gtk::Entry::builder().placeholder_text(t("Title")).build();
    crate::ui::hint::fits(&title);
    body.append(&title);
    let text = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).css_classes(["ctrl-text", "post-text"]).height_request(140).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).build();
    text.update_property(&[gtk::accessible::Property::Label(t("Message"))]);
    body.append(&widgets::label(t("Message")));
    crate::ui::util::follows_cursor(&text);
    body.append(&gtk::Frame::builder().child(&text).build());
    let chosen: Rc<RefCell<Vec<Id>>> = Rc::new(RefCell::new(vec![]));
    if !tags.is_empty() {
        body.append(&widgets::label(t("Tags")));
        let fb = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(4).row_spacing(4).column_spacing(4).build();
        for tg in tags {
            let b = gtk::ToggleButton::builder().label(format!("{} {}", tg.emoji_name.clone().unwrap_or_default(), tg.name).trim()).css_classes(["lib-chip"]).build();
            let ch = chosen.clone();
            b.connect_toggled(move |b| {
                let mut v = ch.borrow_mut();
                if b.is_active() {
                    v.push(tg.id);
                } else {
                    v.retain(|x| *x != tg.id);
                }
            });
            fb.insert(&b, -1);
        }
        body.append(&fb);
    }
    let d = widgets::sheet(win, t("New post"), &body);
    let post = widgets::cta(t("Post"), Some("cordctrl-send-symbolic"), {
        let (w, d) = (win.clone(), d.clone());
        move |b| {
            let name = title.text().to_string();
            let buf = text.buffer();
            let content = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
            if name.trim().is_empty() || content.trim().is_empty() {
                w.toast(t("A post needs a title and a message"));
                return;
            }
            b.set_sensitive(false);
            let (w, d, c, tags, b) = (w.clone(), d.clone(), c.clone(), chosen.borrow().clone(), b.clone());
            crate::rt::spawn_local(async move {
                match c.call(move |r| async move { r.new_post(forum, &name, &content, &tags).await }).await {
                    Ok(th) => {
                        let id = th.id;
                        c.store_mut().channels.insert(id, th);
                        d.close();
                        crate::ui::chat::open(&w, id);
                    }
                    Err(e) => {
                        b.set_sensitive(true);
                        w.toast(&crate::ui::util::humanize(&e));
                    }
                }
            });
        }
    });
    body.append(&post);
}
