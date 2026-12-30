// SPDX-License-Identifier: GPL-3.0-only
//! Searching messages: the whole server (or only this channel), or this DM; results newest first,
//! tap one to see it in its channel.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::{p, t};
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let guild = c.store().channels.get(&channel).and_then(|x| x.guild_id);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Search messages")).css_classes(["search-field"]).build();
    crate::ui::hint::fits(&entry);
    body.append(&entry);
    let only_here = Rc::new(Cell::new(false));
    if guild.is_some() {
        let o2 = only_here.clone();
        body.append(&widgets::chips(vec![(false, t("Whole server").to_string()), (true, t("This channel").to_string())], Some(false), move |v| o2.set(v)));
    }
    let results = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.append(&results);
    let (page, _) = widgets::page(t("Search"), &widgets::scroll(&body));
    // (Once the page is there: before, the cursor went to its first button.)
    let (e, first) = (entry.downgrade(), Cell::new(true));
    page.connect_shown(move |_| {
        if let (true, Some(e)) = (first.replace(false), e.upgrade()) {
            e.grab_focus();
        }
    });
    win.push(&page);
    let w = win.clone();
    entry.connect_activate(move |e| {
        let q = e.text().to_string();
        if q.trim().is_empty() {
            return;
        }
        widgets::clear(&results);
        results.append(&widgets::loading());
        let (c, w, results) = (c.clone(), w.clone(), results.clone());
        let ch = if guild.is_none() || only_here.get() { Some(channel) } else { None };
        crate::rt::spawn_local(async move {
            let r = c.call(move |r| async move { r.search(guild, ch, &q, 0).await }).await;
            widgets::clear(&results);
            match r {
                Ok(pg) if pg.messages.is_empty() => results.append(&widgets::empty("system-search-symbolic", t("Nothing found"), Some(t("Discord may still be indexing: try again in a moment.")))),
                Ok(pg) => {
                    results.append(&widgets::label(&p("{n} result", "{n} results", pg.total as i64, &[])));
                    for m in pg.messages {
                        results.append(&crate::ui::inbox::message_card(&w, &m, true));
                    }
                }
                Err(e) => results.append(&widgets::empty("dialog-warning-symbolic", t("Couldn't search"), Some(&crate::ui::util::humanize(&e)))),
            }
        });
    });
}
