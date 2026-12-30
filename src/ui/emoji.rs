// SPDX-License-Identifier: GPL-3.0-only
//! The emoji picker: your servers' custom emoji, every Unicode emoji by category, search by name,
//! and (when writing) the server's stickers.

use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::model::{Emoji, StickerItem};
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::data::emoji as table;
use crate::i18n::t;
use crate::ui::widgets;
use crate::ui::window::Window;

pub enum Picked {
    Emoji(Emoji),
    Sticker(Id),
}

pub type OnPick = Rc<dyn Fn(Picked)>;

fn custom_grid(list: &[Emoji], d: &adw::Dialog, on: &OnPick) -> gtk::FlowBox {
    let fb = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(8).min_children_per_line(6).homogeneous(true).build();
    for e in list {
        let b = gtk::Button::builder().child(&crate::ui::message::emoji_widget(e, 30)).css_classes(["emoji-cell"]).tooltip_text(format!(":{}:", e.name.clone().unwrap_or_default())).build();
        let (d, on, e) = (d.clone(), on.clone(), e.clone());
        b.connect_clicked(move |_| {
            d.close();
            on(Picked::Emoji(e.clone()));
        });
        fb.insert(&b, -1);
    }
    fb
}

fn sticker_grid(list: &[StickerItem], d: &adw::Dialog, on: &OnPick) -> gtk::FlowBox {
    let fb = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(4).min_children_per_line(3).homogeneous(true).build();
    for s in list.iter().filter(|s| s.format_type != 3) {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).build();
        pic.set_size_request(72, 72);
        crate::data::images::set_picture(&pic, &cordcore::discord::api::sticker_url(&crate::client::endpoints(), s));
        let b = gtk::Button::builder().child(&pic).css_classes(["emoji-cell"]).tooltip_text(&s.name).build();
        let (d, on, id) = (d.clone(), on.clone(), s.id);
        b.connect_clicked(move |_| {
            d.close();
            on(Picked::Sticker(id));
        });
        fb.insert(&b, -1);
    }
    fb
}

/// A grid of Unicode emoji (only the visible ones are made).
fn unicode_grid(chars: Vec<&'static str>, d: &adw::Dialog, on: &OnPick) -> gtk::GridView {
    let model = gtk::StringList::new(&chars);
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        item.set_child(Some(&gtk::Label::builder().css_classes(["emoji-big"]).build()));
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let s = item.item().and_downcast::<gtk::StringObject>().map(|s| s.string().to_string()).unwrap_or_default();
        if let Some(l) = item.child().and_downcast::<gtk::Label>() {
            l.set_label(&s);
            l.set_tooltip_text(table::name_of(&s).map(|n| format!(":{n}:")).as_deref());
        }
    });
    let sel = gtk::NoSelection::new(Some(model));
    // (Large text: six don't fit beside each other.)
    let large = gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304 * 5 / 4);
    let grid = gtk::GridView::builder().model(&sel).factory(&factory).max_columns(8).min_columns(if large { 4 } else { 6 }).single_click_activate(true).css_classes(["emoji-grid"]).build();
    let (d, on) = (d.clone(), on.clone());
    grid.connect_activate(move |g, pos| {
        let s = g.model().and_then(|m| m.item(pos)).and_downcast::<gtk::StringObject>().map(|s| s.string().to_string()).unwrap_or_default();
        d.close();
        on(Picked::Emoji(Emoji { name: Some(s), ..Default::default() }));
    });
    grid
}

/// Opens the picker for `channel` (its server's emoji and stickers first).
pub fn pick(win: &Window, channel: Id, on: OnPick) {
    let Some(c) = Client::current() else { return };
    let guild = c.store().channels.get(&channel).and_then(|x| x.guild_id);
    let servers = c.store().all_emoji();
    let stickers: Vec<StickerItem> = guild.and_then(|g| c.store().guilds.get(&g).map(|x| x.stickers.clone())).unwrap_or_default();
    let d = adw::Dialog::builder().title(t("Emoji")).content_width(440).content_height(560).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.set_margin_start(10);
    col.set_margin_end(10);
    col.set_margin_bottom(10);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Find an emoji")).build();
    crate::ui::hint::fits(&search);
    col.append(&search);
    let area = gtk::Stack::builder().vexpand(true).build();
    // Category choices.
    let mut cats: Vec<(String, String)> = vec![];
    if !servers.is_empty() {
        cats.push(("custom".into(), t("Servers").into()));
    }
    if !stickers.is_empty() {
        cats.push(("stickers".into(), t("Stickers").into()));
    }
    let names = [t("Smileys"), t("People"), t("Nature"), t("Food"), t("Travel"), t("Activities"), t("Objects"), t("Symbols"), t("Flags")];
    for (i, n) in names.iter().enumerate() {
        cats.push((format!("u{i}"), n.to_string()));
    }
    let on2 = on.clone();
    let (area2, d2) = (area.clone(), d.clone());
    let show = Rc::new(move |key: String| {
        if area2.child_by_name(&key).is_none() {
            let w: gtk::Widget = if key == "custom" {
                let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
                for (gid, gname, list) in &servers {
                    let _ = gid;
                    b.append(&widgets::label(gname));
                    b.append(&custom_grid(list, &d2, &on2));
                }
                gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&b).build().upcast()
            } else if key == "stickers" {
                gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&sticker_grid(&stickers, &d2, &on2)).build().upcast()
            } else {
                let cat: u8 = key[1..].parse().unwrap_or(0);
                let chars: Vec<&'static str> = table::all().iter().filter(|e| e.category == cat).map(|e| e.ch).collect();
                gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&unicode_grid(chars, &d2, &on2)).build().upcast()
            };
            area2.add_named(&w, Some(&key));
        }
        area2.set_visible_child_name(&key);
    });
    let first = cats.first().map(|c| c.0.clone()).unwrap_or_else(|| "u0".into());
    let s2 = show.clone();
    col.append(&widgets::chips(cats, Some(first.clone()), move |k: String| s2(k)));
    col.append(&area);
    show(first);
    // Search: custom and Unicode emoji by name.
    {
        let (area, d, on, c) = (area.clone(), d.clone(), on.clone(), c.clone());
        search.connect_search_changed(move |e| {
            let q = e.text().to_string();
            if let Some(old) = area.child_by_name("search") {
                area.remove(&old);
            }
            if q.trim().is_empty() {
                return;
            }
            let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
            let custom: Vec<Emoji> = c.store().all_emoji().into_iter().flat_map(|(_, _, l)| l).filter(|e| e.name.as_deref().unwrap_or("").to_lowercase().contains(&q.to_lowercase())).take(40).collect();
            if !custom.is_empty() {
                b.append(&custom_grid(&custom, &d, &on));
            }
            let found: Vec<&'static str> = table::search(&q, 80).into_iter().map(|e| e.ch).collect();
            if !found.is_empty() {
                let g = unicode_grid(found, &d, &on);
                g.set_vexpand(true);
                b.append(&g);
            }
            let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&b).build();
            area.add_named(&sc, Some("search"));
            area.set_visible_child_name("search");
        });
    }
    tv.set_content(Some(&col));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}
