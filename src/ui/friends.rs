// SPDX-License-Identifier: GPL-3.0-only
//! Your friends with their status, to start a conversation (the Messages tab's pencil, and You).

use adw::prelude::*;

use crate::client::Client;
use crate::i18n::t;
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window, title: &str) {
    let Some(c) = Client::current() else { return };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Find a friend")).build();
    body.append(&entry);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    body.append(&list);
    let fill = {
        let (w, list, c) = (win.clone(), list.clone(), c.clone());
        move |q: &str| {
            widgets::clear_list(&list);
            let q = q.to_lowercase();
            let friends = c.store().friends();
            let mut n = 0;
            for u in friends {
                let (user, name, status) = {
                    let st = c.store();
                    (st.user(u).cloned(), st.display_name(None, u), st.status_of(u))
                };
                let Some(user) = user else { continue };
                if !q.is_empty() && !name.to_lowercase().contains(&q) && !user.username.contains(&q) {
                    continue;
                }
                let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&name)).subtitle(widgets::status_name(&status)).activatable(true).build();
                row.add_prefix(&widgets::avatar(&user, 36, Some(&status)));
                let (w, c) = (w.clone(), c.clone());
                row.connect_activated(move |_| {
                    let (w, c) = (w.clone(), c.clone());
                    crate::rt::spawn_local(async move {
                        match crate::ui::profile::open_dm(&c, u).await {
                            Ok(ch) => crate::ui::chat::open(&w, ch),
                            Err(e) => w.toast(&crate::ui::util::humanize(&e)),
                        }
                    });
                });
                list.append(&row);
                n += 1;
            }
            list.set_visible(n > 0);
        }
    };
    fill("");
    if c.store().friends().is_empty() {
        body.append(&widgets::empty("system-users-symbolic", t("No friends yet"), Some(t("Add friends in the Discord app."))));
    }
    entry.connect_search_changed(move |e| fill(&e.text()));
    let (page, _) = widgets::page(title, &widgets::scroll(&body));
    win.push(&page);
}
