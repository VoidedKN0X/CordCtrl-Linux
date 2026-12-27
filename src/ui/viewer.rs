// SPDX-License-Identifier: GPL-3.0-only
//! Pictures and videos full screen: swipe between a message's media, pinch or double-tap to zoom,
//! videos and GIFs play (downloaded first, then played by GStreamer), save to a file of your
//! choice or open in the browser.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::{f, t};
use crate::ui::window::Window;

#[derive(Clone, Debug)]
pub struct Media {
    /// The original file.
    pub url: String,
    /// What to show while it isn't a video (the media proxy's copy).
    pub show: String,
    pub video: bool,
    /// GIFs as video: loop, no sound.
    pub gif: bool,
    pub name: String,
}

fn media_of_message(channel: Id, message: Id) -> (Vec<Media>, Vec<usize>) {
    let Some(c) = Client::current() else { return (vec![], vec![]) };
    let st = c.store();
    let Some(m) = st.message(channel, message) else { return (vec![], vec![]) };
    let mut out = vec![];
    let mut attach_index = vec![];
    for (i, a) in m.attachments.iter().enumerate() {
        if a.is_image() || a.is_video() {
            attach_index.push(i);
            out.push(Media {
                url: a.url.clone(),
                show: if a.is_video() { a.proxy_url.clone() } else { cordcore::discord::api::preview_url(&a.proxy_url, a.width.unwrap_or(1600).min(1600), a.height.unwrap_or(1600).min(1600)) },
                video: a.is_video(),
                gif: false,
                name: a.filename.clone(),
            });
        } else {
            attach_index.push(usize::MAX);
        }
    }
    (out, attach_index)
}

fn media_of_embed(e: &cordcore::discord::model::Embed) -> Option<Media> {
    let kind = e.kind.as_deref().unwrap_or("rich");
    if kind == "gifv" {
        let v = e.video.as_ref()?;
        return Some(Media { url: v.proxy_url.clone().unwrap_or(v.url.clone()), show: v.proxy_url.clone().unwrap_or_default(), video: true, gif: true, name: "animation.mp4".into() });
    }
    let img = e.image.as_ref().or(e.thumbnail.as_ref())?;
    if kind == "video" {
        // Videos on other sites open there.
        return None;
    }
    let name = img.url.rsplit('/').next().unwrap_or("image").split('?').next().unwrap_or("image").to_string();
    Some(Media { url: img.url.clone(), show: img.proxy_url.clone().unwrap_or_default(), video: false, gif: false, name })
}

/// A message's attachment number `index` (and its other pictures and videos to swipe to).
pub fn open_message_at(win: &Window, channel: Id, message: Id, index: usize) {
    let (items, map) = media_of_message(channel, message);
    let start = map.iter().take(index).filter(|i| **i != usize::MAX).count();
    if !items.is_empty() {
        open(win, items, start);
    }
}

pub fn open_message(win: &Window, channel: Id, message: Id) {
    open_message_at(win, channel, message, 0);
}

/// A message's embed number `index`.
pub fn open_embed(win: &Window, channel: Id, message: Id, index: usize) {
    let Some(c) = Client::current() else { return };
    let e = c.store().message(channel, message).and_then(|m| m.embeds.get(index).cloned());
    let Some(e) = e else { return };
    match media_of_embed(&e) {
        Some(m) => open(win, vec![m], 0),
        None => {
            if let Some(u) = e.url {
                crate::ui::open_link(win, &u);
            }
        }
    }
}

/// Pictures by address.
pub fn open_urls(win: &Window, urls: Vec<String>, index: usize) {
    let items = urls.into_iter().map(|u| Media { url: u.clone(), show: u.clone(), video: false, gif: false, name: u.rsplit('/').next().unwrap_or("image").split('?').next().unwrap_or("image").to_string() }).collect();
    open(win, items, index);
}

/// Said in place of a picture that doesn't open (taps go through it).
fn cant_show() -> gtk::Label {
    let text = t("This picture can't be shown here. It couldn't be loaded, is damaged or has too many pixels. Saving it may still work.");
    gtk::Label::builder().label(text).wrap(true).justify(gtk::Justification::Center).halign(gtk::Align::Center).valign(gtk::Align::Center).margin_start(32).margin_end(32).can_target(false).css_classes(["cant-show"]).build()
}

fn picture_page(m: &Media) -> gtk::Widget {
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).hexpand(true).vexpand(true).build();
    crate::data::images::set_picture(&pic, &m.show);
    let words = cant_show();
    words.set_visible(pic.has_css_class("no-picture"));
    let w2 = words.downgrade();
    pic.connect_css_classes_notify(move |p| {
        if let Some(w) = w2.upgrade() {
            w.set_visible(p.has_css_class("no-picture"));
        }
    });
    let sc = gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).child(&pic).build();
    let zoom = Rc::new(Cell::new(1.0f64));
    let apply = {
        // (Weak: the gestures on these hold this, and the picture would stay in memory.)
        let (pic, sc, zoom) = (pic.downgrade(), sc.downgrade(), zoom.clone());
        move |z: f64, x: f64, y: f64| {
            let (Some(pic), Some(sc)) = (pic.upgrade(), sc.upgrade()) else { return };
            let old = zoom.replace(z);
            // Zoomed in, a finger moves the picture instead of going to the next one.
            if let Some(c) = sc.ancestor(adw::Carousel::static_type()).and_downcast::<adw::Carousel>() {
                c.set_interactive(z <= 1.01);
            }
            let w = (sc.width() as f64 * z) as i32;
            let h = (sc.height() as f64 * z) as i32;
            if z <= 1.01 {
                pic.set_size_request(-1, -1);
                return;
            }
            pic.set_size_request(w, h);
            // The spot at (x, y) stays there.
            for (adj, at, side) in [(sc.hadjustment(), x, sc.width() as f64), (sc.vadjustment(), y, sc.height() as f64)] {
                let value = (adj.value() + at) * z / old - at;
                adj.set_upper((side * z).max(side));
                adj.set_value(value);
            }
        }
    };
    let g = gtk::GestureZoom::new();
    let (z2, a2) = (zoom.clone(), apply.clone());
    let base = Rc::new(Cell::new(1.0f64));
    let b2 = base.clone();
    g.connect_begin(move |_, _| b2.set(z2.get()));
    g.connect_scale_changed(move |g, s| {
        let (x, y) = g.bounding_box_center().unwrap_or_default();
        a2((base.get() * s).clamp(1.0, 5.0), x, y);
    });
    sc.add_controller(g);
    let dbl = gtk::GestureClick::new();
    dbl.connect_pressed(move |_, n, x, y| {
        if n == 2 {
            apply(if zoom.get() > 1.01 { 1.0 } else { 2.5 }, x, y);
        }
    });
    sc.add_controller(dbl);
    let o = gtk::Overlay::builder().child(&sc).hexpand(true).vexpand(true).build();
    o.add_overlay(&words);
    o.upcast()
}

fn video_page(win: &Window, m: &Media) -> gtk::Widget {
    let stack = gtk::Stack::new();
    stack.add_named(&crate::ui::widgets::loading(), Some("loading"));
    let (stack2, m2, w) = (stack.clone(), m.clone(), win.clone());
    crate::rt::spawn_local(async move {
        match crate::data::images::download(m2.url.clone(), m2.name.clone()).await {
            Ok(path) => {
                let v = gtk::Video::builder().autoplay(true).loop_(m2.gif).hexpand(true).vexpand(true).build();
                crate::ui::quiet::video(&v);
                v.set_filename(Some(&path));
                stack2.add_named(&v, Some("video"));
                stack2.set_visible_child_name("video");
            }
            Err(e) => {
                stack2.add_named(&crate::ui::widgets::empty("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(&e))), Some("error"));
                stack2.set_visible_child_name("error");
                let _ = w;
            }
        }
    });
    stack.upcast()
}

fn open(win: &Window, items: Vec<Media>, start: usize) {
    let carousel = adw::Carousel::builder().hexpand(true).vexpand(true).allow_long_swipes(false).build();
    for m in &items {
        let page = if m.video { video_page(win, m) } else { picture_page(m) };
        carousel.append(&page);
    }
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("viewer");
    root.append(&carousel);
    let (page, header) = crate::ui::widgets::page("", &root);
    page.add_css_class("viewer-page");
    let count = gtk::Label::builder().css_classes(["viewer-count"]).build();
    header.pack_start(&count);
    let n = items.len();
    let update = {
        let count = count.clone();
        move |i: usize| count.set_label(&if n > 1 { f("{a0} of {a1}", &[("a0", &(i + 1)), ("a1", &n)]) } else { String::new() })
    };
    update(start);
    carousel.connect_page_changed(move |_, i| update(i as usize));
    let items = Rc::new(items);
    let save = gtk::Button::builder().icon_name("document-save-symbolic").tooltip_text(t("Save")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let (w, it, car) = (win.clone(), items.clone(), carousel.clone());
    save.connect_clicked(move |_| {
        let i = car.position().round() as usize;
        if let Some(m) = it.get(i) {
            save_file(&w, &m.url, &m.name);
        }
    });
    let web = gtk::Button::builder().icon_name("web-browser-symbolic").tooltip_text(t("Open in browser")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let (w, it, car) = (win.clone(), items.clone(), carousel.clone());
    web.connect_clicked(move |_| {
        let i = car.position().round() as usize;
        if let Some(m) = it.get(i) {
            crate::ui::widgets::open_url(&w, &m.url);
        }
    });
    header.pack_end(&save);
    header.pack_end(&web);
    win.push(&page);
    if start > 0 {
        // Once it has a size (an idle can come before that, and the first page would stay).
        carousel.add_tick_callback(move |c, _| {
            if c.width() == 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            c.scroll_to(&c.nth_page(start as u32), false);
            gtk::glib::ControlFlow::Break
        });
    }
}

/// Saves a file (downloaded first) where you choose.
pub fn save_file(win: &Window, url: &str, name: &str) {
    crate::ui::lock::expect_return();
    let dialog = gtk::FileDialog::builder().title(t("Save")).initial_name(name).modal(true).build();
    let (w, url, name) = (win.clone(), url.to_string(), name.to_string());
    dialog.save(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(dest) = r else { return };
        let (w, url, name) = (w.clone(), url.clone(), name.clone());
        crate::rt::spawn_local(async move {
            match crate::data::images::download(url, name).await {
                Ok(path) => {
                    let src = gtk::gio::File::for_path(&path);
                    match src.copy(&dest, gtk::gio::FileCopyFlags::OVERWRITE, gtk::gio::Cancellable::NONE, None) {
                        Ok(()) => w.toast(t("Saved")),
                        Err(e) => w.toast(&e.to_string()),
                    }
                }
                Err(e) => w.toast(&crate::ui::util::humanize(&e)),
            }
        });
    });
}
