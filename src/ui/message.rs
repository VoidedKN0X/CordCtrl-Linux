// SPDX-License-Identifier: GPL-3.0-only
//! One message on screen: the author (picture, name in their role colour, bot tag, time), what it
//! replies to or which command it answers, the text (Discord markdown), pictures, videos, voice
//! messages and files, link previews and bot embeds, stickers, polls, buttons and menus, reactions
//! and the thread started from it; system messages (joins, pins, calls, boosts…) as one line.
//! Messages by the same person within a few minutes are grouped under one header.

use adw::prelude::*;
use cordcore::discord::api::{self, Unsent};
use cordcore::discord::model::{Attachment, Embed, Emoji, Message, message_flags};
use cordcore::discord::snowflake::Id;
use serde_json::{Value, json};

use crate::client::Client;
use crate::i18n::{f, p, t};
use crate::ui::richtext::{self, Ctx};
use crate::ui::widgets;
use crate::ui::window::Window;

/// Grouped under the previous message: same author, within 7 minutes, not a reply.
pub fn groups_with(prev: &Message, m: &Message) -> bool {
    prev.author.id == m.author.id
        && prev.is_regular()
        && m.is_regular()
        && m.kind != 19
        && m.interaction_metadata.is_none()
        && m.time_ms().saturating_sub(prev.time_ms()) < 7 * 60 * 1000
        && prev.webhook_id == m.webhook_id
}

fn colour_css(w: &impl IsA<gtk::Widget>, colour: u32, prop: &str) {
    if colour == 0 {
        return;
    }
    let css = gtk::CssProvider::new();
    css.load_from_string(&format!("* {{ {prop}: {}; }}", crate::ui::util::hex(colour)));
    #[allow(deprecated)]
    w.as_ref().style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
}

/// The author's name in their role colour (a button opening their profile).
fn author_button(win: &Window, guild: Option<Id>, m: &Message) -> gtk::Widget {
    let Some(c) = Client::current() else { return gtk::Label::new(None).upcast() };
    let name = if m.webhook_id.is_some() { m.author.display_name().to_string() } else { c.store().display_name(guild, m.author.id) };
    let l = gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["msg-author"]).build();
    if let Some(g) = guild {
        colour_css(&l, c.store().member_colour(g, m.author.id), "color");
        if m.webhook_id.is_none() {
            c.want_member(g, m.author.id);
        }
    }
    let b = gtk::Button::builder().child(&l).css_classes(["flat", "author-button"]).build();
    let (w, id) = (win.clone(), m.author.id);
    let webhook = m.webhook_id.is_some();
    b.connect_clicked(move |_| {
        if !webhook {
            crate::ui::profile::open(&w, id, guild);
        }
    });
    b.upcast()
}

fn system_line(icon: &str, text: &str, time: i64) -> gtk::Widget {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    r.add_css_class("msg-system");
    r.append(&gtk::Image::builder().icon_name(icon).pixel_size(16).valign(gtk::Align::Start).build());
    // (Large text: the time below, or the line is wider than the screen.)
    let large = gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304 * 5 / 4);
    let b = gtk::Box::new(if large { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, if large { 0 } else { 8 });
    b.append(&gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).hexpand(true).build());
    b.append(&gtk::Label::builder().label(crate::ui::util::message_time(time)).xalign(0.0).css_classes(["msg-time"]).valign(gtk::Align::Start).build());
    r.append(&b);
    r.upcast()
}

/// System messages as one line, or None for normal ones.
fn system(m: &Message, guild: Option<Id>) -> Option<gtk::Widget> {
    let c = Client::current()?;
    let who = c.store().display_name(guild, m.author.id);
    let time = m.time_ms() as i64;
    let (icon, text) = match m.kind {
        1 => ("list-add-symbolic", f("{a0} added {a1} to the group.", &[("a0", &who), ("a1", &m.mentions.first().map(|u| u.display_name().to_string()).unwrap_or_default())])),
        2 => ("list-remove-symbolic", f("{a0} left the group.", &[("a0", &who)])),
        3 => {
            let ended = m.call.as_ref().and_then(|c| c.get("ended_timestamp")).is_some_and(|e| !e.is_null());
            ("call-start-symbolic", if ended { f("{a0} started a call.", &[("a0", &who)]) } else { f("{a0} started a call. Join it in the Discord app.", &[("a0", &who)]) })
        }
        4 => ("document-edit-symbolic", f("{a0} changed the channel name: {a1}", &[("a0", &who), ("a1", &m.content)])),
        5 => ("image-x-generic-symbolic", f("{a0} changed the channel icon.", &[("a0", &who)])),
        6 => ("cordctrl-pin-symbolic", f("{a0} pinned a message to this channel.", &[("a0", &who)])),
        7 => ("go-next-symbolic", f("{a0} joined the server.", &[("a0", &who)])),
        8..=11 => ("starred-symbolic", f("{a0} boosted the server!", &[("a0", &who)])),
        12 => ("insert-link-symbolic", f("{a0} added {a1} to this channel.", &[("a0", &who), ("a1", &m.content)])),
        18 => ("cordctrl-thread-symbolic", f("{a0} started a thread: {a1}", &[("a0", &who), ("a1", &m.content)])),
        24 => ("dialog-warning-symbolic", t("AutoMod blocked a message.").to_string()),
        46 => ("view-list-symbolic", t("A poll has ended.").to_string()),
        0 | 19 | 20 | 21 | 23 => return None,
        _ => ("dialog-information-symbolic", t("A system message CordCtrl can't show.").to_string()),
    };
    Some(system_line(icon, &text, time))
}

/// The line above a reply: who and what it answers (tap to go there).
fn reply_line(win: &Window, guild: Option<Id>, m: &Message) -> Option<gtk::Widget> {
    let r = m.message_reference.as_ref().filter(|r| r.kind == 0 && m.kind == 19)?;
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("msg-reply");
    row.append(&gtk::Image::builder().icon_name("mail-reply-sender-symbolic").pixel_size(14).build());
    match &m.referenced_message {
        Some(orig) => {
            row.append(&widgets::avatar(&orig.author, 16, None));
            let name = widgets::name_of(guild, orig.author.id);
            row.append(&gtk::Label::builder().label(format!("@{name}")).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["msg-reply-author"]).build());
            let mut text = richtext::plain(&orig.content, guild);
            if text.trim().is_empty() {
                text = if orig.attachments.is_empty() { t("Click to see the message").to_string() } else { t("Attachment").to_string() };
            }
            row.append(&gtk::Label::builder().label(text).ellipsize(gtk::pango::EllipsizeMode::End).xalign(0.0).hexpand(true).css_classes(["msg-reply-text"]).build());
        }
        None => {
            row.append(&gtk::Label::builder().label(t("Original message was deleted")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["msg-reply-text"]).build());
        }
    }
    let b = gtk::Button::builder().child(&row).css_classes(["flat", "reply-button"]).build();
    let (w, ch, id) = (win.clone(), r.channel_id.unwrap_or(m.channel_id), r.message_id);
    b.connect_clicked(move |_| {
        if let Some(id) = id {
            crate::ui::chat::open_at(&w, ch, Some(id));
        }
    });
    Some(b.upcast())
}

fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (i32, i32) {
    if w == 0 || h == 0 {
        return (max_w as i32, (max_w * 3 / 4) as i32);
    }
    let s = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
    (((w as f64 * s) as i32).max(40), ((h as f64 * s) as i32).max(40))
}

/// A picture that loads by itself (or on tap with "Load pictures: on tap"), tap to view.
pub fn picture(url: &str, w: u32, h: u32, max_w: u32, max_h: u32, spoiler: bool, on_open: impl Fn() + 'static) -> gtk::Widget {
    let (pw, ph) = fit(w, h, max_w, max_h);
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).css_classes(["msg-picture"]).build();
    pic.set_size_request(pw, ph);
    let o = gtk::Overlay::new();
    o.set_child(Some(&pic));
    o.set_halign(gtk::Align::Start);
    o.add_css_class("msg-media");
    o.set_overflow(gtk::Overflow::Hidden);
    let reveal_spoilers = crate::data::prefs::load().reveal_spoilers;
    let auto = crate::data::images::auto_load();
    let url = url.to_string();
    let cover = gtk::Button::builder().css_classes(["media-cover"]).hexpand(true).vexpand(true).build();
    let hidden = spoiler && !reveal_spoilers;
    if hidden || !auto {
        cover.set_child(Some(&gtk::Label::builder().label(if hidden { t("Spoiler") } else { t("Tap to load") }).css_classes(["chip", "chip-strong"]).build()));
        o.add_overlay(&cover);
        let (pic2, url2) = (pic.clone(), url.clone());
        cover.connect_clicked(move |b| {
            crate::data::images::set_picture(&pic2, &url2);
            b.set_visible(false);
        });
        if auto {
            crate::data::images::set_picture(&pic, &url);
            pic.add_css_class("blurred");
            let p2 = pic.clone();
            cover.connect_clicked(move |_| p2.remove_css_class("blurred"));
        }
    } else {
        crate::data::images::set_picture(&pic, &url);
    }
    let click = gtk::GestureClick::new();
    let c2 = cover.clone();
    click.connect_released(move |_, _, _, _| {
        if !c2.is_visible() || c2.parent().is_none() {
            on_open();
        }
    });
    pic.add_controller(click);
    o.upcast()
}

fn file_chip(win: &Window, a: &Attachment) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("file-chip");
    let icon = if a.is_audio() { "audio-x-generic-symbolic" } else { "text-x-generic-symbolic" };
    row.append(&gtk::Image::builder().icon_name(icon).pixel_size(28).build());
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.append(&gtk::Label::builder().label(&a.filename).tooltip_text(&a.filename).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).css_classes(["file-name"]).build());
    col.append(&gtk::Label::builder().label(crate::ui::util::size(a.size)).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    col.set_hexpand(true);
    row.append(&col);
    let save = gtk::Button::builder().icon_name("document-save-symbolic").tooltip_text(t("Save")).css_classes(["flat"]).valign(gtk::Align::Center).build();
    let (w, url, name) = (win.clone(), a.url.clone(), a.filename.clone());
    save.connect_clicked(move |_| crate::ui::viewer::save_file(&w, &url, &name));
    row.append(&save);
    row.upcast()
}

/// Voice messages and audio files: play right here.
fn audio(win: &Window, a: &Attachment) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.add_css_class("file-chip");
    let voice = a.waveform.is_some();
    let title = if voice { t("Voice message").to_string() } else { a.filename.clone() };
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.append(&gtk::Image::from_icon_name(if voice { "audio-input-microphone-symbolic" } else { "audio-x-generic-symbolic" }));
    head.append(&gtk::Label::builder().label(title).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
    if let Some(d) = a.duration_secs {
        head.append(&gtk::Label::builder().label(format!("{}:{:02}", d as u64 / 60, d as u64 % 60)).css_classes(["dim-label", "numeric"]).build());
    }
    col.append(&head);
    let play = gtk::Button::builder().label(t("Play")).css_classes(["pill"]).halign(gtk::Align::Start).build();
    col.append(&play);
    let (url, name, col2, w) = (a.url.clone(), a.filename.clone(), col.clone(), win.clone());
    play.connect_clicked(move |b| {
        b.set_sensitive(false);
        let (url, name, col2, b, w) = (url.clone(), name.clone(), col2.clone(), b.clone(), w.clone());
        crate::rt::spawn_local(async move {
            match crate::data::images::download(url, name).await {
                Ok(path) => {
                    let mf = gtk::MediaFile::for_filename(&path);
                    let controls = gtk::MediaControls::new(Some(&mf));
                    b.set_visible(false);
                    crate::ui::quiet::sound(&controls);
                    col2.append(&controls);
                    mf.play();
                }
                Err(e) => {
                    b.set_sensitive(true);
                    w.toast(&crate::ui::util::humanize(&e));
                }
            }
        });
    });
    col.upcast()
}

fn attachments(win: &Window, m: &Message, list: &[Attachment], col: &gtk::Box) {
    for (i, a) in list.iter().enumerate() {
        let (ch, id) = (m.channel_id, m.id);
        let w = win.clone();
        if a.is_image() {
            let url = api::preview_url(&a.proxy_url, fit(a.width.unwrap_or(0), a.height.unwrap_or(0), 600, 600).0 as u32, fit(a.width.unwrap_or(0), a.height.unwrap_or(0), 600, 600).1 as u32);
            col.append(&picture(&url, a.width.unwrap_or(0), a.height.unwrap_or(0), 250, 300, a.is_spoiler(), move || crate::ui::viewer::open_message_at(&w, ch, id, i)));
        } else if a.is_video() {
            let o = gtk::Overlay::builder().css_classes(["film"]).build();
            o.set_child(Some(&picture(&api::video_thumb_url(&a.proxy_url), a.width.unwrap_or(0), a.height.unwrap_or(0), 250, 300, a.is_spoiler(), {
                let w = w.clone();
                move || crate::ui::viewer::open_message_at(&w, ch, id, i)
            })));
            o.add_overlay(&gtk::Image::builder().icon_name("media-playback-start-symbolic").pixel_size(36).css_classes(["play-badge"]).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).build());
            o.set_halign(gtk::Align::Start);
            col.append(&o);
        } else if a.is_audio() {
            col.append(&audio(win, a));
        } else {
            col.append(&file_chip(win, a));
        }
    }
}

fn embed(win: &Window, guild: Option<Id>, m: &Message, e: &Embed, idx: usize) -> gtk::Widget {
    let ctx = Ctx { win: win.clone(), guild };
    let kind = e.kind.as_deref().unwrap_or("rich");
    // Plain image and GIF links show as the picture alone.
    if kind == "image" || kind == "gifv" {
        let media = if kind == "gifv" { e.thumbnail.as_ref() } else { e.thumbnail.as_ref().or(e.image.as_ref()) };
        if let Some(img) = media.filter(|i| i.proxy_url.is_some()) {
            let url = img.proxy_url.clone().unwrap_or_default();
            let (w, ch, id) = (win.clone(), m.channel_id, m.id);
            let pic = picture(&api::preview_url(&url, 600, 600), img.width.unwrap_or(0), img.height.unwrap_or(0), 250, 300, false, move || crate::ui::viewer::open_embed(&w, ch, id, idx));
            if kind == "gifv" {
                let o = gtk::Overlay::new();
                o.set_child(Some(&pic));
                o.add_overlay(&gtk::Label::builder().label("GIF").css_classes(["thumb-badge"]).halign(gtk::Align::Start).valign(gtk::Align::Start).can_target(false).build());
                o.set_halign(gtk::Align::Start);
                return o.upcast();
            }
            return pic;
        }
    }
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    card.add_css_class("embed");
    colour_css(&card, e.color.unwrap_or(0), "border-left-color");
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    col.set_hexpand(true);
    card.append(&col);
    if let Some(p) = e.provider.as_ref().and_then(|p| p.name.clone()) {
        col.append(&gtk::Label::builder().label(p).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["embed-provider"]).build());
    }
    if let Some(a) = &e.author {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if let Some(icon) = a.proxy_icon_url.as_ref() {
            r.append(&crate::data::images::image(icon, 20));
        }
        r.append(&gtk::Label::builder().label(&a.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["embed-author"]).build());
        col.append(&r);
    }
    if let Some(title) = &e.title {
        let l = gtk::Label::builder().label(title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["embed-title"]).build();
        if let Some(u) = e.url.clone() {
            l.add_css_class("link");
            let b = gtk::Button::builder().child(&l).css_classes(["flat", "embed-link"]).halign(gtk::Align::Start).build();
            let w = win.clone();
            b.connect_clicked(move |_| crate::ui::open_link(&w, &u));
            col.append(&b);
        } else {
            col.append(&l);
        }
    }
    if let Some(d) = &e.description {
        col.append(&richtext::render(d, &ctx));
    }
    if !e.fields.is_empty() {
        let grid = gtk::Grid::builder().column_spacing(12).row_spacing(8).build();
        let (mut row, mut colx) = (0, 0);
        for fl in &e.fields {
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
            cell.append(&gtk::Label::builder().label(&fl.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["embed-field-name"]).build());
            cell.append(&richtext::render(&fl.value, &ctx));
            if !fl.inline || colx >= 2 {
                if colx > 0 {
                    row += 1;
                }
                colx = 0;
            }
            grid.attach(&cell, colx, row, if fl.inline { 1 } else { 2 }, 1);
            if fl.inline {
                colx += 1;
            } else {
                row += 1;
            }
        }
        col.append(&grid);
    }
    let (w, ch, id) = (win.clone(), m.channel_id, m.id);
    // Only the media proxy's copy: the picture's own host is never contacted.
    if let Some(img) = e.image.as_ref().filter(|i| i.proxy_url.is_some()) {
        let url = img.proxy_url.clone().unwrap_or_default();
        col.append(&picture(&api::preview_url(&url, 600, 600), img.width.unwrap_or(0), img.height.unwrap_or(0), 220, 240, false, move || crate::ui::viewer::open_embed(&w, ch, id, idx)));
    } else if let Some(th) = e.thumbnail.as_ref().filter(|t| t.proxy_url.is_some()) {
        let url = th.proxy_url.clone().unwrap_or_default();
        let big = kind == "video" || kind == "article";
        let (mw, mh) = if big { (220, 160) } else { (80, 80) };
        let pic = picture(&api::preview_url(&url, mw * 2, mh * 2), th.width.unwrap_or(0), th.height.unwrap_or(0), mw, mh, false, move || crate::ui::viewer::open_embed(&w, ch, id, idx));
        if big {
            col.append(&pic);
        } else {
            pic.set_valign(gtk::Align::Start);
            pic.set_margin_start(8);
            card.append(&pic);
        }
    }
    if e.footer.is_some() || e.timestamp.is_some() {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if let Some(icon) = e.footer.as_ref().and_then(|f| f.proxy_icon_url.clone()) {
            r.append(&crate::data::images::image(&icon, 16));
        }
        let mut text = e.footer.as_ref().map(|f| f.text.clone()).unwrap_or_default();
        if let Some(ts) = e.timestamp.as_deref().and_then(cordcore::discord::model::parse_time_ms) {
            if !text.is_empty() {
                text.push_str(" • ");
            }
            text.push_str(&crate::ui::util::message_time(ts));
        }
        r.append(&gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["embed-footer"]).build());
        col.append(&r);
    }
    card.upcast()
}

/// Sends a button press or menu choice to the bot (an interaction, as the web client does).
fn interact_component(win: &Window, m: &Message, kind: u64, custom_id: &str, values: Option<Vec<String>>) {
    let Some(c) = Client::current() else { return };
    let (session, guild) = {
        let st = c.store();
        (st.session_id.clone(), m.guild_id)
    };
    let mut data = json!({ "component_type": kind, "custom_id": custom_id });
    if let Some(v) = values {
        data["values"] = json!(v);
        data["type"] = json!(kind);
    }
    let mut payload = json!({
        "type": 3,
        "nonce": cordcore::discord::snowflake::nonce(),
        "channel_id": m.channel_id.to_string(),
        "message_flags": m.flags,
        "message_id": m.id.to_string(),
        "application_id": m.application_id.or(Some(m.author.id)).map(|a| a.to_string()),
        "session_id": session,
        "data": data,
    });
    if let Some(g) = guild {
        payload["guild_id"] = json!(g.to_string());
    }
    let w = win.clone();
    crate::rt::spawn_local(async move {
        if let Err(e) = c.call(move |r| async move { r.interact(payload).await }).await {
            w.toast(&crate::ui::util::humanize(&e));
        }
    });
}

/// Buttons, menus and the newer layout components (text, sections, galleries, containers).
fn components(win: &Window, guild: Option<Id>, m: &Message, list: &[Value], col: &gtk::Box) {
    let ctx = Ctx { win: win.clone(), guild };
    for c in list {
        match c.get("type").and_then(|t| t.as_u64()).unwrap_or(0) {
            1 => {
                let row = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(5).row_spacing(6).column_spacing(6).homogeneous(false).build();
                for b in c.get("components").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    match b.get("type").and_then(|t| t.as_u64()).unwrap_or(0) {
                        2 => {
                            let label = b.get("label").and_then(|l| l.as_str()).unwrap_or_default().to_string();
                            let emoji = b.get("emoji").and_then(|e| e.get("name")).and_then(|n| n.as_str()).unwrap_or_default();
                            let text = if emoji.is_empty() { label } else if label.is_empty() { emoji.to_string() } else { format!("{emoji} {label}") };
                            let style = b.get("style").and_then(|s| s.as_u64()).unwrap_or(2);
                            let btn = gtk::Button::builder().tooltip_text(&text).label(text).can_shrink(true).css_classes(["component-button"]).build();
                            btn.add_css_class(match style {
                                1 => "primary",
                                3 => "success",
                                4 => "danger",
                                5 => "link-button",
                                _ => "secondary",
                            });
                            btn.set_sensitive(!b.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false));
                            let (w, m2) = (win.clone(), m.clone());
                            let url = b.get("url").and_then(|u| u.as_str()).map(str::to_string);
                            let custom = b.get("custom_id").and_then(|u| u.as_str()).unwrap_or_default().to_string();
                            btn.connect_clicked(move |_| match &url {
                                Some(u) => crate::ui::open_link(&w, u),
                                None => interact_component(&w, &m2, 2, &custom, None),
                            });
                            row.insert(&btn, -1);
                        }
                        3 | 5 | 6 | 7 | 8 => {
                            let placeholder = b.get("placeholder").and_then(|l| l.as_str()).unwrap_or(t("Make a selection")).to_string();
                            let opts: Vec<(String, String)> = b
                                .get("options")
                                .and_then(|o| o.as_array())
                                .cloned()
                                .unwrap_or_default()
                                .iter()
                                .map(|o| (o.get("value").and_then(|v| v.as_str()).unwrap_or_default().to_string(), o.get("label").and_then(|v| v.as_str()).unwrap_or_default().to_string()))
                                .collect();
                            let btn = gtk::Button::builder().label(&placeholder).tooltip_text(&placeholder).can_shrink(true).css_classes(["component-button", "secondary"]).build();
                            let (w, m2) = (win.clone(), m.clone());
                            let custom = b.get("custom_id").and_then(|u| u.as_str()).unwrap_or_default().to_string();
                            btn.set_sensitive(!opts.is_empty());
                            btn.connect_clicked(move |_| {
                                let (w2, m3, custom) = (w.clone(), m2.clone(), custom.clone());
                                widgets::choose(&w, &placeholder, None, opts.clone(), None, move |v: String| interact_component(&w2, &m3, 3, &custom, Some(vec![v])));
                            });
                            row.insert(&btn, -1);
                        }
                        _ => {}
                    }
                }
                col.append(&row);
            }
            10 => {
                if let Some(text) = c.get("content").and_then(|x| x.as_str()) {
                    col.append(&richtext::render(text, &ctx));
                }
            }
            9 => {
                let inner = c.get("components").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                let mut all = inner;
                if let Some(acc) = c.get("accessory") {
                    all.push(acc.clone());
                }
                components(win, guild, m, &all, col);
            }
            11 => {
                if let Some(url) = c.get("media").and_then(|x| x.get("proxy_url")).and_then(|u| u.as_str()) {
                    col.append(&picture(&api::preview_url(url, 160, 160), 80, 80, 80, 80, false, || {}));
                }
            }
            12 => {
                for it in c.get("items").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let media = &it["media"];
                    let url = media.get("proxy_url").and_then(|u| u.as_str()).unwrap_or_default().to_string();
                    if url.is_empty() {
                        continue;
                    }
                    let (w, h) = (media.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32, media.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32);
                    let (win2, u2) = (win.clone(), url.clone());
                    let spoiler = it.get("spoiler").and_then(|s| s.as_bool()).unwrap_or(false);
                    col.append(&picture(&api::preview_url(&url, 600, 600), w, h, 220, 240, spoiler, move || crate::ui::viewer::open_urls(&win2, vec![u2.clone()], 0)));
                }
            }
            14 => col.append(&gtk::Separator::new(gtk::Orientation::Horizontal)),
            17 => {
                let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
                b.add_css_class("embed");
                colour_css(&b, c.get("accent_color").and_then(|a| a.as_u64()).unwrap_or(0) as u32, "border-left-color");
                components(win, guild, m, &c.get("components").and_then(|x| x.as_array()).cloned().unwrap_or_default(), &b);
                col.append(&b);
            }
            _ => {}
        }
    }
}

fn poll(win: &Window, m: &Message, col: &gtk::Box) {
    let Some(pl) = &m.poll else { return };
    let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    card.add_css_class("poll");
    card.append(&gtk::Label::builder().label(pl.question.text.clone().unwrap_or_default()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["poll-question"]).build());
    let counts = pl.results.clone().unwrap_or_default();
    let total: u32 = counts.answer_counts.iter().map(|a| a.count).sum();
    let voted = counts.answer_counts.iter().any(|a| a.me_voted);
    let ended = counts.is_finalized || pl.expiry.as_deref().and_then(cordcore::discord::model::parse_time_ms).is_some_and(|e| e < gtk::glib::real_time() / 1000);
    for a in &pl.answers {
        let n = counts.answer_counts.iter().find(|c| c.id == a.answer_id).map(|c| c.count).unwrap_or(0);
        let mine = counts.answer_counts.iter().any(|c| c.id == a.answer_id && c.me_voted);
        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let emoji = a.poll_media.emoji.as_ref().and_then(|e| e.name.clone()).filter(|_| a.poll_media.emoji.as_ref().is_some_and(|e| e.id.is_none())).unwrap_or_default();
        head.append(&gtk::Label::builder().label(format!("{emoji} {}", a.poll_media.text.clone().unwrap_or_default()).trim()).xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build());
        if voted || ended {
            let pct = if total > 0 { n * 100 / total } else { 0 };
            head.append(&gtk::Label::builder().label(format!("{pct}%")).css_classes(["numeric", "dim-label"]).build());
        }
        if mine {
            head.append(&gtk::Image::from_icon_name("object-select-symbolic"));
        }
        row.append(&head);
        if voted || ended {
            let bar = gtk::ProgressBar::builder().fraction(if total > 0 { n as f64 / total as f64 } else { 0.0 }).css_classes(["ctrl-progress", "accent"]).build();
            row.append(&bar);
        }
        let b = gtk::Button::builder().child(&row).css_classes(["poll-answer"]).sensitive(!ended).build();
        if mine {
            b.add_css_class("voted");
        }
        let (w, ch, id, aid) = (win.clone(), m.channel_id, m.id, a.answer_id);
        b.connect_clicked(move |_| {
            let Some(c) = Client::current() else { return };
            let w = w.clone();
            let answers = if mine { vec![] } else { vec![aid] };
            crate::rt::spawn_local(async move {
                if let Err(e) = c.call(move |r| async move { r.vote(ch, id, &answers).await }).await {
                    w.toast(&crate::ui::util::humanize(&e));
                }
            });
        });
        card.append(&b);
    }
    let footer = if ended { p("{n} vote · Poll closed", "{n} votes · Poll closed", total as i64, &[]) } else { p("{n} vote", "{n} votes", total as i64, &[]) };
    card.append(&gtk::Label::builder().label(footer).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    col.append(&card);
}

/// A reaction's emoji: the custom picture or the character.
pub fn emoji_widget(e: &Emoji, size: i32) -> gtk::Widget {
    match e.id {
        Some(id) => crate::data::images::image(&api::emoji_url(&crate::client::endpoints(), id, size as u32 * 2), size).upcast(),
        None => gtk::Label::builder().label(e.name.clone().unwrap_or_default()).css_classes(["reaction-emoji"]).build().upcast(),
    }
}

/// Adds or removes your reaction.
pub fn toggle_reaction(win: &Window, channel: Id, message: Id, emoji: &Emoji, add: bool) {
    let Some(c) = Client::current() else { return };
    let (w, e) = (win.clone(), emoji.clone());
    widgets::haptic(crate::haptic::TOUCH);
    crate::rt::spawn_local(async move {
        if let Err(err) = c.call(move |r| async move { r.react(channel, message, &e, add).await }).await {
            w.toast(&crate::ui::util::humanize(&err));
        }
    });
}

fn reactions(win: &Window, m: &Message, col: &gtk::Box) {
    if m.reactions.is_empty() {
        return;
    }
    let fb = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(8).row_spacing(4).column_spacing(4).homogeneous(false).css_classes(["reactions"]).build();
    for r in &m.reactions {
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        inner.append(&emoji_widget(&r.emoji, 18));
        inner.append(&gtk::Label::builder().label(r.count.to_string()).css_classes(["numeric"]).build());
        let b = gtk::Button::builder().child(&inner).css_classes(["reaction"]).build();
        if r.me {
            b.add_css_class("mine");
        }
        let name = r.emoji.name.clone().unwrap_or_default();
        b.update_property(&[gtk::accessible::Property::Label(&format!("{name} {}", r.count))]);
        let (w, ch, id, e, me) = (win.clone(), m.channel_id, m.id, r.emoji.clone(), r.me);
        b.connect_clicked(move |_| toggle_reaction(&w, ch, id, &e, !me));
        let lp = gtk::GestureLongPress::new();
        let (w, ch, id, e) = (win.clone(), m.channel_id, m.id, r.emoji.clone());
        lp.connect_pressed(move |g, _, _| {
            crate::haptic::haptic(crate::app_id(), crate::haptic::FIRM);
            g.set_state(gtk::EventSequenceState::Claimed);
            crate::ui::actions::who_reacted(&w, ch, id, &e);
        });
        b.add_controller(lp);
        fb.insert(&b, -1);
    }
    let add = gtk::Button::builder().icon_name("cordctrl-reaction-add-symbolic").tooltip_text(t("Add reaction")).css_classes(["reaction"]).build();
    let (w, ch, id) = (win.clone(), m.channel_id, m.id);
    add.connect_clicked(move |_| crate::ui::actions::react_picker(&w, ch, id));
    fb.insert(&add, -1);
    col.append(&fb);
}

/// The message's own content (no header): text, media, embeds, stickers, poll, components,
/// reactions, thread.
fn content(win: &Window, guild: Option<Id>, m: &Message, col: &gtk::Box) {
    let ctx = Ctx { win: win.clone(), guild };
    if m.flags & message_flags::LOADING != 0 {
        col.append(&gtk::Label::builder().label(t("Thinking…")).xalign(0.0).css_classes(["dim-label"]).build());
    }
    if !m.content.is_empty() {
        col.append(&richtext::render(&m.content, &ctx));
    }
    if m.edited_timestamp.is_some() {
        col.append(&gtk::Label::builder().label(t("(edited)")).xalign(0.0).css_classes(["msg-edited"]).build());
    }
    for snap in &m.message_snapshots {
        let fwd = gtk::Box::new(gtk::Orientation::Vertical, 4);
        fwd.add_css_class("md-quote");
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        h.append(&gtk::Image::from_icon_name("mail-forward-symbolic"));
        h.append(&gtk::Label::builder().label(t("Forwarded")).css_classes(["dim-label", "caption"]).build());
        fwd.append(&h);
        if !snap.message.content.is_empty() {
            fwd.append(&richtext::render(&snap.message.content, &ctx));
        }
        attachments(win, m, &snap.message.attachments, &fwd);
        col.append(&fwd);
    }
    attachments(win, m, &m.attachments, col);
    let show_links = crate::data::prefs::load().embeds;
    if m.flags & message_flags::SUPPRESS_EMBEDS == 0 {
        for (i, e) in m.embeds.iter().enumerate() {
            if !show_links && e.kind.as_deref() != Some("rich") {
                continue;
            }
            col.append(&embed(win, guild, m, e, i));
        }
    }
    for s in &m.sticker_items {
        if s.format_type == 3 {
            col.append(&gtk::Label::builder().label(f("Sticker: {a0}", &[("a0", &s.name)])).tooltip_text(&s.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["chip"]).halign(gtk::Align::Start).build());
        } else {
            let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).halign(gtk::Align::Start).build();
            pic.set_size_request(140, 140);
            pic.set_tooltip_text(Some(&s.name));
            crate::data::images::set_picture(&pic, &api::sticker_url(&crate::client::endpoints(), s));
            col.append(&pic);
        }
    }
    poll(win, m, col);
    if !m.components.is_empty() {
        components(win, guild, m, &m.components, col);
    }
    reactions(win, m, col);
    if let Some(th) = &m.thread {
        let b = gtk::Button::builder().css_classes(["thread-chip"]).halign(gtk::Align::Start).build();
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        r.append(&gtk::Image::from_icon_name("cordctrl-thread-symbolic"));
        r.append(&gtk::Label::builder().label(th.name.clone().unwrap_or_default()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["thread-name"]).build());
        r.append(&gtk::Label::builder().label(p("{n} message", "{n} messages", th.message_count as i64, &[])).css_classes(["dim-label", "caption"]).build());
        b.set_child(Some(&r));
        let (w, id) = (win.clone(), th.id);
        let thc = th.clone();
        b.connect_clicked(move |_| {
            if let Some(c) = Client::current() {
                if !c.store().channels.contains_key(&id) {
                    c.store_mut().channels.insert(id, thc.clone());
                }
            }
            crate::ui::chat::open(&w, id);
        });
        col.append(&b);
    }
    if m.flags & message_flags::EPHEMERAL != 0 {
        col.append(&gtk::Label::builder().label(t("Only you can see this")).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    }
}

/// What a message row shows; `grouped`: under the previous one's header.
pub fn build(win: &Window, guild: Option<Id>, m: &Message, grouped: bool, failed: Option<&Unsent>) -> gtk::Widget {
    if let Some(sys) = system(m, guild) {
        return sys;
    }
    let me = Client::current().map(|c| c.me()).unwrap_or(0);
    let compact = crate::data::prefs::load().compact;
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("msg");
    if grouped {
        row.add_css_class("grouped");
    }
    let mentioned = m.author.id != me && Client::current().is_some_and(|c| c.store().mentions_me(m));
    if mentioned {
        row.add_css_class("mentioned");
    }
    if m.id == 0 {
        row.add_css_class("pending");
    }
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_hexpand(true);
    if !compact {
        if grouped {
            let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            spacer.set_size_request(40, 1);
            row.append(&spacer);
        } else {
            let av = gtk::Button::builder().child(&widgets::avatar(&m.author, 40, None)).css_classes(["flat", "avatar-button"]).valign(gtk::Align::Start).build();
            let (w, id, wh) = (win.clone(), m.author.id, m.webhook_id.is_some());
            av.connect_clicked(move |_| {
                if !wh {
                    crate::ui::profile::open(&w, id, guild);
                }
            });
            row.append(&av);
        }
    }
    if let Some(r) = reply_line(win, guild, m) {
        col.append(&r);
    }
    if let Some(i) = m.interaction_metadata.as_ref().or(m.interaction.as_ref()) {
        if let (Some(u), Some(name)) = (&i.user, &i.name) {
            let l = gtk::Label::builder().label(f("{a0} used /{a1}", &[("a0", &widgets::name_of(guild, u.id)), ("a1", name)])).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["msg-reply"]).build();
            col.append(&l);
        }
    }
    if !grouped || compact {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        head.append(&author_button(win, guild, m));
        if m.author.bot || m.webhook_id.is_some() {
            head.append(&gtk::Label::builder().label(if m.webhook_id.is_some() && !m.author.bot { t("WEBHOOK") } else { t("APP") }).css_classes(["bot-tag"]).valign(gtk::Align::Center).build());
        }
        head.append(&gtk::Label::builder().label(crate::ui::util::message_time(m.time_ms() as i64)).css_classes(["msg-time"]).valign(gtk::Align::Center).build());
        col.append(&head);
    }
    content(win, guild, m, &col);
    if let Some(u) = failed {
        let why = if u.maybe { t("Discord didn't answer, so it isn't known whether this was sent. Look in the chat first. Long-press to retry or delete.").to_string() } else { f("Couldn't send: {a0}. Long-press to retry or delete.", &[("a0", &u.error)]) };
        let l = gtk::Label::builder().label(why).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["error-text", "caption"]).build();
        col.append(&l);
    }
    row.append(&col);
    // Long press (or right click): what you can do with it.
    let (w, ch, id) = (win.clone(), m.channel_id, m.id);
    let lp = gtk::GestureLongPress::new();
    lp.set_propagation_phase(gtk::PropagationPhase::Capture);
    let nonce = m.nonce_str();
    let (w2, ch2, nonce2) = (w.clone(), ch, nonce.clone());
    lp.connect_pressed(move |g, _, _| {
        crate::haptic::haptic(crate::app_id(), crate::haptic::FIRM);
        g.set_state(gtk::EventSequenceState::Claimed);
        if id == 0 {
            crate::ui::chat::pending_menu(&w2, ch2, nonce2.clone().unwrap_or_default());
        } else {
            crate::ui::actions::open(&w2, ch2, id);
        }
    });
    row.add_controller(lp);
    let rc = gtk::GestureClick::builder().button(3).build();
    rc.connect_pressed(move |_, _, _, _| {
        if id != 0 {
            crate::ui::actions::open(&w, ch, id);
        }
    });
    row.add_controller(rc);
    row.upcast()
}
