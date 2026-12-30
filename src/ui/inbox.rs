// SPDX-License-Identifier: GPL-3.0-only
//! The Mentions tab (Discord's inbox): recent messages that mention you, by name, role or
//! @everyone, newest first; tap one to read it in its channel.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::markdown;
use cordcore::discord::model::Message;
use cordcore::discord::state::NamesIn;

use crate::client::Client;
use crate::i18n::t;
use crate::ui::widgets;
use crate::ui::window::Window;

/// A found message as a compact card: where, who, when, what (Mentions, pins, search).
pub fn message_card(win: &Window, m: &Message, show_place: bool) -> gtk::Widget {
    let Some(c) = Client::current() else { return gtk::Box::new(gtk::Orientation::Vertical, 0).upcast() };
    let st = c.store();
    let guild = m.guild_id.or_else(|| st.channels.get(&m.channel_id).and_then(|x| x.guild_id));
    let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
    card.add_css_class("found-card");
    if show_place {
        let place = match guild {
            Some(g) => format!("#{} · {}", st.channel_name(m.channel_id), st.guilds.get(&g).map(|x| x.name.clone()).unwrap_or_default()),
            None => st.channel_name(m.channel_id),
        };
        card.append(&gtk::Label::builder().label(place).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["found-place"]).build());
    }
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.append(&widgets::avatar(&m.author, 28, None));
    let name = st.display_name(guild, m.author.id);
    head.append(&gtk::Label::builder().label(name).css_classes(["msg-author"]).ellipsize(gtk::pango::EllipsizeMode::End).build());
    head.append(&gtk::Label::builder().label(crate::ui::util::message_time(m.time_ms() as i64)).css_classes(["msg-time"]).build());
    card.append(&head);
    let mut text = markdown::plain(&markdown::parse(&m.content), &NamesIn { store: &st, guild });
    if text.trim().is_empty() && !m.attachments.is_empty() {
        text = m.attachments.iter().map(|a| a.filename.clone()).collect::<Vec<_>>().join(", ");
    }
    let body = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(6).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["found-text"]).build();
    card.append(&body);
    drop(st);
    let b = gtk::Button::builder().child(&card).css_classes(["card-button"]).build();
    let (w, ch, id) = (win.clone(), m.channel_id, m.id);
    b.connect_clicked(move |_| crate::ui::chat::open_at(&w, ch, Some(id)));
    b.upcast()
}

pub fn tab(win: &Window) -> (gtk::Widget, Option<gtk::Widget>) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    body.append(&gtk::Label::builder().label(t("Mentions")).xalign(0.0).css_classes(["tab-title"]).build());
    let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
    list.set_margin_start(20);
    list.set_margin_end(20);
    body.append(&list);
    let more = gtk::Button::builder().label(t("Load more")).css_classes(["pill"]).halign(gtk::Align::Center).visible(false).build();
    body.append(&more);
    let oldest: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let loading = Rc::new(Cell::new(false));
    let load: Rc<dyn Fn(bool)> = {
        let (w, list, more, oldest, loading) = (win.clone(), list.clone(), more.clone(), oldest.clone(), loading.clone());
        Rc::new(move |fresh: bool| {
            let Some(c) = Client::current() else { return };
            if loading.replace(true) {
                return;
            }
            if fresh {
                widgets::clear(&list);
                oldest.set(None);
                list.append(&widgets::loading());
            }
            let before = oldest.get();
            let (w, list, more, oldest, loading) = (w.clone(), list.clone(), more.clone(), oldest.clone(), loading.clone());
            crate::rt::spawn_local(async move {
                let r = c.call(move |r| async move { r.mentions(before).await }).await;
                loading.set(false);
                if fresh {
                    widgets::clear(&list);
                }
                match r {
                    Ok(msgs) => {
                        if msgs.is_empty() && fresh {
                            list.append(&widgets::empty("cordctrl-at-symbolic", t("No mentions"), Some(t("When someone mentions you, it shows up here."))));
                        }
                        more.set_visible(msgs.len() >= 25);
                        for m in &msgs {
                            list.append(&message_card(&w, m, true));
                        }
                        if let Some(l) = msgs.last() {
                            oldest.set(Some(l.id));
                        }
                    }
                    Err(e) => list.append(&widgets::empty("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(&e)))),
                }
            });
        })
    };
    {
        let l = load.clone();
        more.connect_clicked(move |_| l(false));
    }
    // Loads when first shown, and again on each visit (mentions come and go).
    let shown = Rc::new(Cell::new(false));
    {
        let (l, shown) = (load.clone(), shown.clone());
        body.connect_map(move |_| {
            if !shown.replace(true) || Client::current().is_some() {
                l(true);
            }
        });
    }
    let refresh = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Refresh")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let l = load.clone();
    refresh.connect_clicked(move |_| l(true));
    (widgets::scroll(&body).upcast(), Some(refresh.upcast()))
}
