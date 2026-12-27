// SPDX-License-Identifier: GPL-3.0-only
//! A channel's member list, as Discord sends it (the server's list for that channel: hoisted roles,
//! online, offline), with statuses and what people are doing; more loads as you scroll.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::snowflake::Id;
use cordcore::discord::state::{Change, ListItem};

use crate::client::{Client, Up};
use crate::i18n::{f, t};
use crate::ui::widgets;
use crate::ui::window::Window;

fn group_name(c: &Client, guild: Id, id: &str) -> String {
    match id {
        "online" => t("Online").to_string(),
        "offline" => t("Offline").to_string(),
        other => other.parse::<Id>().ok().and_then(|r| c.store().role(Some(guild), r).map(|r| r.name.clone())).unwrap_or_else(|| other.to_string()),
    }
}

fn fill(win: &Window, guild: Id, body: &gtk::Box) {
    widgets::clear(body);
    let Some(c) = Client::current() else { return };
    let items: Vec<ListItem> = c.store().member_list.as_ref().filter(|l| l.guild == guild).map(|l| l.items.iter().flatten().cloned().collect()).unwrap_or_default();
    if items.is_empty() {
        body.append(&widgets::loading());
        return;
    }
    let mut list: Option<gtk::ListBox> = None;
    for it in items {
        match it {
            ListItem::Group { id, count } => {
                body.append(&widgets::label(&f("{a0} — {a1}", &[("a0", &group_name(&c, guild, &id)), ("a1", &count)])));
                let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
                body.append(&l);
                list = Some(l);
            }
            ListItem::Member(u) => {
                let Some(l) = list.clone().or_else(|| {
                    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
                    body.append(&l);
                    list = Some(l.clone());
                    Some(l)
                }) else {
                    continue;
                };
                let st = c.store();
                let Some(user) = st.user(u).cloned() else { continue };
                let name = st.display_name(Some(guild), u);
                let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&name)).activatable(true).build();
                let status = st.status_of(u);
                row.add_prefix(&widgets::avatar(&user, 36, Some(&status)));
                let sub = st.presence(u).and_then(|p| p.custom_status().and_then(|a| a.state.clone()).or_else(|| p.activity().map(|a| a.name.clone())));
                if let Some(s) = sub {
                    row.set_subtitle(&gtk::glib::markup_escape_text(&s));
                }
                if user.bot {
                    row.add_suffix(&gtk::Label::builder().label(t("APP")).css_classes(["bot-tag"]).valign(gtk::Align::Center).build());
                }
                if status == "offline" {
                    row.add_css_class("muted");
                }
                let colour = st.member_colour(guild, u);
                if colour != 0 {
                    let css = gtk::CssProvider::new();
                    css.load_from_string(&format!(".title {{ color: {}; }}", crate::ui::util::hex(colour)));
                    #[allow(deprecated)]
                    row.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
                }
                drop(st);
                let w = win.clone();
                row.connect_activated(move |_| crate::ui::profile::open(&w, u, Some(guild)));
                l.append(&row);
            }
        }
    }
}

pub fn open(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let Some(guild) = c.store().channels.get(&channel).and_then(|x| x.guild_id) else { return };
    let list_channel = c.store().channels.get(&channel).filter(|x| x.is_thread()).and_then(|x| x.parent_id).unwrap_or(channel);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    let sc = widgets::scroll(&body);
    let (page, _) = widgets::page(t("Members"), &sc);
    fill(win, guild, &body);
    let pages = Rc::new(Cell::new(1u32));
    c.member_list_pages(list_channel, 1);
    let (w, b) = (win.clone(), body.clone());
    let refill = widgets::gently(Rc::new(move || fill(&w, guild, &b)));
    c.subscribe(&body, move |u| {
        if matches!(u, Up::Change(Change::MemberList(g)) if *g == guild) {
            refill();
        }
    });
    // Near the end: the next 100.
    let adj = sc.vadjustment();
    adj.connect_value_changed(move |a| {
        if a.value() + a.page_size() > a.upper() - 300.0 {
            let total = Client::current().and_then(|c| c.store().member_list.as_ref().map(|l| l.member_count)).unwrap_or(0);
            if pages.get() * 100 < total && pages.get() < 10 {
                pages.set(pages.get() + 1);
                if let Some(c) = Client::current() {
                    c.member_list_pages(list_channel, pages.get());
                }
            }
        }
    });
    win.push(&page);
}
