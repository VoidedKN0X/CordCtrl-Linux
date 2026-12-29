// SPDX-License-Identifier: GPL-3.0-only
//! The Servers tab: your servers in your folders' order (folders open and close like Discord's),
//! each with its icon, unread state (bold), mention count (red) and mute (dimmed).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::snowflake::Id;
use cordcore::discord::state::{Change, GuildEntry};

use crate::client::{Client, Up};
use crate::i18n::{p, t};
use crate::ui::widgets;
use crate::ui::window::Window;

type Rows = Rc<RefCell<HashMap<Id, (adw::ActionRow, gtk::Label)>>>;

fn style_row(c: &Client, g: Id, row: &adw::ActionRow, badge: &gtk::Label) {
    let st = c.store();
    let (unread, mentions) = st.guild_unread(g);
    let muted = st.guild_muted(g);
    for (cls, on) in [("unread", unread), ("muted", muted && !unread)] {
        if on {
            row.add_css_class(cls);
        } else {
            row.remove_css_class(cls);
        }
    }
    badge.set_label(&if mentions > 99 { "99+".to_string() } else { mentions.to_string() });
    badge.set_visible(mentions > 0);
}

fn guild_row(win: &Window, c: &Client, g: Id, rows: &Rows) -> adw::ActionRow {
    let (name, icon) = {
        let st = c.store();
        let guild = st.guilds.get(&g);
        (guild.map(|x| x.name.clone()).unwrap_or_default(), guild.and_then(|x| x.icon.clone()))
    };
    let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&name)).activatable(true).build();
    row.add_css_class("guild-row");
    row.add_prefix(&widgets::guild_icon(g, &name, icon.as_deref(), 44));
    let badge = widgets::badge(0);
    row.add_suffix(&badge);
    style_row(c, g, &row, &badge);
    let w = win.clone();
    row.connect_activated(move |_| crate::ui::guild::open(&w, g));
    // Long press: mark read and notification settings.
    let lp = gtk::GestureLongPress::new();
    let w = win.clone();
    lp.connect_pressed(move |_, _, _| guild_menu(&w, g));
    row.add_controller(lp);
    rows.borrow_mut().insert(g, (row.clone(), badge));
    row
}

/// What a long press on a server offers.
pub fn guild_menu(win: &Window, g: Id) {
    let Some(c) = Client::current() else { return };
    let name = c.store().guilds.get(&g).map(|x| x.name.clone()).unwrap_or_default();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let d = widgets::sheet(win, &name, &list);
    let (d2, c2) = (d.clone(), c.clone());
    list.append(&widgets::button_row(t("Mark as read"), None, Some("object-select-symbolic"), move || {
        c2.ack_guild(g);
        d2.close();
    }));
    let (d2, w) = (d.clone(), win.clone());
    list.append(&widgets::button_row(t("Notification settings"), None, Some("preferences-system-notifications-symbolic"), move || {
        d2.close();
        crate::ui::notifsettings::open_guild(&w, Some(g));
    }));
    list.set_margin_start(12);
    list.set_margin_end(12);
    list.set_margin_bottom(18);
}

fn fill(win: &Window, list: &gtk::ListBox, rows: &Rows, empty: &gtk::Box) {
    while let Some(ch) = list.first_child() {
        list.remove(&ch);
        crate::ui::release::removed(&ch);
    }
    rows.borrow_mut().clear();
    let Some(c) = Client::current() else { return };
    let entries = c.store().guild_list();
    widgets::clear(empty);
    if entries.is_empty() && !widgets::on_its_way(&c) {
        empty.append(&widgets::empty_once_loaded(&c, "cordctrl-servers-symbolic", t("No servers yet"), Some(t("Servers you join in Discord show up here."))));
    }
    list.set_visible(!entries.is_empty());
    for e in entries {
        match e {
            GuildEntry::Guild(g) => list.append(&guild_row(win, &c, g, rows)),
            GuildEntry::Folder { id, name, color, guilds } => {
                let names: Vec<String> = {
                    let st = c.store();
                    guilds.iter().filter_map(|g| st.guilds.get(g).map(|x| x.name.clone())).collect()
                };
                let title = name.clone().unwrap_or_else(|| names.join(", "));
                let ex = adw::ExpanderRow::builder().title(gtk::glib::markup_escape_text(&title)).subtitle(p("{n} server", "{n} servers", guilds.len() as i64, &[])).build();
                let tile = gtk::Image::builder().icon_name("folder-symbolic").pixel_size(22).css_classes(["folder-tile"]).build();
                tile.set_size_request(44, 44);
                if let Some(col) = color.filter(|c| *c != 0) {
                    let css = gtk::CssProvider::new();
                    css.load_from_string(&format!("image {{ color: {}; }}", crate::ui::util::hex(col)));
                    #[allow(deprecated)]
                    tile.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
                }
                ex.add_prefix(&tile);
                let (unread, mentions) = {
                    let st = c.store();
                    guilds.iter().map(|g| st.guild_unread(*g)).fold((false, 0), |a, b| (a.0 || b.0, a.1 + b.1))
                };
                let badge = widgets::badge(mentions);
                ex.add_suffix(&badge);
                if unread {
                    ex.add_css_class("unread");
                }
                let open = FOLDERS.with(|f| f.borrow().contains(&id));
                ex.set_expanded(open);
                ex.connect_expanded_notify(move |e| {
                    FOLDERS.with(|f| {
                        let mut f = f.borrow_mut();
                        if e.is_expanded() {
                            f.push(id);
                        } else {
                            f.retain(|x| *x != id);
                        }
                    });
                });
                for g in guilds {
                    ex.add_row(&guild_row(win, &c, g, rows));
                }
                list.append(&ex);
            }
        }
    }
}

thread_local! {
    /// Folders opened (by folder ID), kept while CordCtrl runs.
    static FOLDERS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

pub fn tab(win: &Window) -> gtk::Widget {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    body.append(&gtk::Label::builder().label(t("Servers")).xalign(0.0).css_classes(["tab-title"]).build());
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
    let empty = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let loading = widgets::loading();
    body.append(&loading);
    body.append(&list);
    body.append(&empty);
    let rows: Rows = Rc::new(RefCell::new(HashMap::new()));
    let refill = {
        let (w, list, rows, empty, loading) = (win.clone(), list.clone(), rows.clone(), empty.clone(), loading.clone());
        move || {
            loading.set_visible(Client::current().is_some_and(|c| widgets::on_its_way(&c)));
            fill(&w, &list, &rows, &empty);
        }
    };
    refill();
    let refill = widgets::gently(Rc::new(refill));
    if let Some(c) = Client::current() {
        let rows = rows.clone();
        c.subscribe(&list, move |u| match u {
            Up::Change(Change::Everything | Change::Guilds | Change::Settings) => refill(),
            Up::Failed if Client::current().is_some_and(|c| !c.ready()) => refill(),
            Up::Change(Change::Unread(ch)) => {
                let Some(c) = Client::current() else { return };
                let g = c.store().channels.get(ch).and_then(|x| x.guild_id);
                if let Some(g) = g {
                    if let Some((row, badge)) = rows.borrow().get(&g) {
                        style_row(&c, g, row, badge);
                    }
                }
            }
            _ => {}
        });
    }
    widgets::scroll(&body).upcast()
}
