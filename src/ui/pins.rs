// SPDX-License-Identifier: GPL-3.0-only
//! A channel's pinned messages, newest pin first; tap one to see it in the channel.

use adw::prelude::*;
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::t;
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    body.append(&widgets::loading());
    let (page, _) = widgets::page(t("Pinned messages"), &widgets::scroll(&body));
    win.push(&page);
    let (w, b) = (win.clone(), body.clone());
    crate::rt::spawn_local(async move {
        let r = c.call(move |r| async move { r.pins(channel).await }).await;
        widgets::clear(&b);
        match r {
            Ok(list) if list.is_empty() => b.append(&widgets::empty("cordctrl-pin-symbolic", t("No pinned messages"), None)),
            Ok(list) => {
                for p in list {
                    b.append(&crate::ui::inbox::message_card(&w, &p.message, false));
                }
            }
            Err(e) => b.append(&widgets::empty("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(&e)))),
        }
    });
}
