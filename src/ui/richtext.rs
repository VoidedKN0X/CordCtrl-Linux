// SPDX-License-Identifier: GPL-3.0-only
//! Discord markdown on screen: paragraphs, headings, subtext and lists in a text view with
//! formatting (bold, italics, underline, strikethrough, inline code), tappable links, mentions,
//! channels and timestamps, spoilers that reveal on tap, custom emoji as pictures in the text
//! (big when a message is only emoji); quotes with a bar and code blocks in their own boxes.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::markdown::{self, Block, Inline};
use cordcore::discord::snowflake::Id;

use crate::client::Client;
use crate::i18n::t;
use crate::ui::window::Window;

/// Where text is shown: the server (for nicknames, roles and emoji) and the window.
#[derive(Clone)]
pub struct Ctx {
    pub win: Window,
    pub guild: Option<Id>,
}

/// The text views below `w`.
fn views(w: &gtk::Widget) -> Vec<gtk::TextView> {
    if let Some(v) = w.downcast_ref::<gtk::TextView>() {
        return vec![v.clone()];
    }
    let mut out = vec![];
    let mut c = w.first_child();
    while let Some(x) = c {
        out.extend(views(&x));
        c = x.next_sibling();
    }
    out
}

/// `new` takes the place of `old`, a message that is on screen. A text view doesn't know how tall it is before it has
/// had a width, and a list row doesn't ask again: its text was gone then, or had a large gap below it. So the new ones
/// get the old ones' width first.
pub fn keep_width(old: Option<&gtk::Widget>, new: &gtk::Widget) {
    let old = old.map(views).unwrap_or_default();
    for (i, v) in views(new).into_iter().enumerate() {
        if let Some(width) = old.get(i).or(old.last()).map(|o| o.width()).filter(|w| *w > 0) {
            let min = v.measure(gtk::Orientation::Horizontal, -1).0;
            v.measure(gtk::Orientation::Vertical, width.max(min));
            v.allocate(width.max(min), 100, -1, None);
        }
        // (Asked again once it has been drawn, for one that wasn't there before.)
        let frames = std::cell::Cell::new(0);
        v.add_tick_callback(move |v, _| {
            frames.set(frames.get() + 1);
            if frames.get() < 2 {
                return gtk::glib::ControlFlow::Continue;
            }
            v.queue_resize();
            gtk::glib::ControlFlow::Break
        });
    }
}

const SEP: char = '\u{1}';

struct Builder {
    view: gtk::TextView,
    buf: gtk::TextBuffer,
    jumbo: bool,
    spoilers: u32,
    reveal: bool,
}

fn rgba(hex: &str) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::parse(hex).unwrap_or(gtk::gdk::RGBA::BLACK)
}

impl Builder {
    fn new(jumbo: bool) -> Self {
        let buf = gtk::TextBuffer::new(None);
        let view = gtk::TextView::builder()
            .buffer(&buf)
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .focusable(false)
            .hexpand(true)
            .css_classes(["md"])
            .build();
        crate::ui::util::follows_width(&view);
        let tags = buf.tag_table();
        let tag = |name: &str| gtk::TextTag::new(Some(name));
        let b = tag("b");
        b.set_weight(700);
        let i = tag("i");
        i.set_style(gtk::pango::Style::Italic);
        let u = tag("u");
        u.set_underline(gtk::pango::Underline::Single);
        let s = tag("s");
        s.set_strikethrough(true);
        let code = tag("code");
        code.set_family(Some("monospace"));
        code.set_scale(0.92);
        code.set_background_rgba(Some(&rgba("rgba(127,127,127,0.18)")));
        let h1 = tag("h1");
        h1.set_scale(1.5);
        h1.set_weight(800);
        let h2 = tag("h2");
        h2.set_scale(1.3);
        h2.set_weight(700);
        let h3 = tag("h3");
        h3.set_scale(1.12);
        h3.set_weight(700);
        let sub = tag("sub");
        sub.set_scale(0.82);
        sub.set_foreground_rgba(Some(&rgba("rgba(127,127,127,1)")));
        let link = tag("link");
        link.set_foreground_rgba(Some(&rgba(&crate::theme::link_colour())));
        let mention = tag("mention");
        mention.set_background_rgba(Some(&rgba(&crate::theme::mention_bg())));
        mention.set_foreground_rgba(Some(&rgba(&crate::theme::link_colour())));
        mention.set_weight(600);
        let ts = tag("ts");
        ts.set_background_rgba(Some(&rgba("rgba(127,127,127,0.16)")));
        let jumbo_t = tag("jumbo");
        jumbo_t.set_scale(2.4);
        for x in [b, i, u, s, code, h1, h2, h3, sub, link, mention, ts, jumbo_t] {
            tags.add(&x);
        }
        let reveal = crate::data::prefs::load().reveal_spoilers;
        Self { view, buf, jumbo, spoilers: 0, reveal }
    }

    fn insert(&self, text: &str, tags: &[String]) {
        let mut end = self.buf.end_iter();
        let start_off = end.offset();
        self.buf.insert(&mut end, text);
        let s = self.buf.iter_at_offset(start_off);
        let e = self.buf.end_iter();
        for name in tags {
            self.buf.apply_tag_by_name(name, &s, &e);
        }
        if self.jumbo {
            self.buf.apply_tag_by_name("jumbo", &s, &e);
        }
    }

    /// A tag carrying data (a link, a user…), made once per view.
    fn data_tag(&self, kind: &str, value: &str) -> String {
        let name = format!("{kind}{SEP}{value}");
        if self.buf.tag_table().lookup(&name).is_none() {
            let t = gtk::TextTag::new(Some(&name));
            self.buf.tag_table().add(&t);
        }
        name
    }

    fn spoiler_tag(&mut self) -> String {
        self.spoilers += 1;
        let name = format!("spoiler{SEP}{}", self.spoilers);
        let t = gtk::TextTag::new(Some(&name));
        if !self.reveal {
            let c = rgba(&crate::theme::spoiler_colour());
            t.set_background_rgba(Some(&c));
            t.set_foreground_rgba(Some(&c));
        } else {
            t.set_background_rgba(Some(&rgba("rgba(127,127,127,0.2)")));
        }
        self.buf.tag_table().add(&t);
        name
    }

    fn emoji(&self, ctx: &Ctx, name: &str, id: Id, animated: bool, tags: &[String]) {
        let _ = (ctx, animated);
        let mut end = self.buf.end_iter();
        let anchor = self.buf.create_child_anchor(&mut end);
        let size = if self.jumbo { 48 } else { 22 };
        let img = crate::data::images::image(&cordcore::discord::api::emoji_url(&crate::client::endpoints(), id, size as u32 * 2), size);
        img.set_tooltip_text(Some(&format!(":{name}:")));
        img.update_property(&[gtk::accessible::Property::Label(&format!(":{name}:"))]);
        self.view.add_child_at_anchor(&img, &anchor);
        let s = self.buf.iter_at_offset(self.buf.end_iter().offset() - 1);
        let e = self.buf.end_iter();
        for t in tags {
            self.buf.apply_tag_by_name(t, &s, &e);
        }
    }

    fn inlines(&mut self, ctx: &Ctx, list: &[Inline], tags: &[String]) {
        let with = |tags: &[String], extra: &str| -> Vec<String> {
            let mut v = tags.to_vec();
            v.push(extra.to_string());
            v
        };
        for x in list {
            match x {
                Inline::Text(s) => self.insert(s, tags),
                Inline::Break => self.insert("\n", tags),
                Inline::Bold(c) => self.inlines(ctx, c, &with(tags, "b")),
                Inline::Italic(c) => self.inlines(ctx, c, &with(tags, "i")),
                Inline::Underline(c) => self.inlines(ctx, c, &with(tags, "u")),
                Inline::Strike(c) => self.inlines(ctx, c, &with(tags, "s")),
                Inline::Code(s) => self.insert(s, &with(tags, "code")),
                Inline::Spoiler(c) => {
                    let st = self.spoiler_tag();
                    self.inlines(ctx, c, &with(tags, &st));
                }
                Inline::Link { url, text, masked } => {
                    let lt = self.data_tag("url", url);
                    let mut tg = with(tags, "link");
                    tg.push(lt);
                    self.inlines(ctx, text, &tg);
                    let _ = masked;
                }
                Inline::User(id) => {
                    let name = crate::ui::widgets::name_of(ctx.guild, *id);
                    let lt = self.data_tag("user", &id.to_string());
                    let mut tg = with(tags, "mention");
                    tg.push(lt);
                    self.insert(&format!("@{name}"), &tg);
                }
                Inline::Role(id) => {
                    let (name, colour) = Client::current()
                        .and_then(|c| c.store().role(ctx.guild, *id).map(|r| (r.name.clone(), r.colour())))
                        .unwrap_or_else(|| (t("unknown role").to_string(), 0));
                    let tn = format!("role{SEP}{id}");
                    if self.buf.tag_table().lookup(&tn).is_none() {
                        let tag = gtk::TextTag::new(Some(&tn));
                        if colour != 0 {
                            let hx = crate::ui::util::hex(colour);
                            tag.set_foreground_rgba(Some(&rgba(&hx)));
                            let mut bg = rgba(&hx);
                            bg.set_alpha(0.15);
                            tag.set_background_rgba(Some(&bg));
                        }
                        tag.set_weight(600);
                        self.buf.tag_table().add(&tag);
                    }
                    let mut tg = tags.to_vec();
                    if colour == 0 {
                        tg.push("mention".into());
                    }
                    tg.push(tn);
                    self.insert(&format!("@{name}"), &tg);
                }
                Inline::Channel(id) => {
                    let name = Client::current().map(|c| c.store().channel_name(*id)).unwrap_or_else(|| "?".into());
                    let lt = self.data_tag("channel", &id.to_string());
                    let mut tg = with(tags, "mention");
                    tg.push(lt);
                    self.insert(&format!("#{name}"), &tg);
                }
                Inline::Everyone => self.insert("@everyone", &with(tags, "mention")),
                Inline::Here => self.insert("@here", &with(tags, "mention")),
                Inline::Emoji { name, id, animated } => {
                    if crate::data::images::auto_load() {
                        self.emoji(ctx, name, *id, *animated, tags);
                    } else {
                        self.insert(&format!(":{name}:"), tags);
                    }
                }
                Inline::Timestamp { secs, style } => {
                    let lt = self.data_tag("ts", &secs.to_string());
                    let mut tg = with(tags, "ts");
                    tg.push(lt);
                    self.insert(&crate::ui::util::timestamp(*secs, *style), &tg);
                }
                Inline::Command { name, .. } => self.insert(&format!("/{name}"), &with(tags, "mention")),
                Inline::GuildNav(n) => {
                    let label = match n.as_str() {
                        "customize" => t("Channels & Roles"),
                        "browse" => t("Browse Channels"),
                        "guide" => t("Server Guide"),
                        _ => n.as_str(),
                    };
                    let label = label.to_string();
                    self.insert(&label, &with(tags, "mention"));
                }
            }
        }
    }

    fn block(&mut self, ctx: &Ctx, b: &Block) {
        if self.buf.char_count() > 0 {
            self.insert("\n", &[]);
        }
        match b {
            Block::Text(x) => self.inlines(ctx, x, &[]),
            Block::Heading(l, x) => self.inlines(ctx, x, &[format!("h{l}")]),
            Block::Subtext(x) => self.inlines(ctx, x, &["sub".into()]),
            Block::Item { number, depth, content } => {
                let tn = format!("indent{SEP}{depth}");
                if self.buf.tag_table().lookup(&tn).is_none() {
                    let tag = gtk::TextTag::new(Some(&tn));
                    tag.set_left_margin(8 + 18 * *depth as i32);
                    tag.set_indent(-14);
                    self.buf.tag_table().add(&tag);
                }
                let bullet = match number {
                    Some(n) => format!("{n}. "),
                    None => if *depth == 0 { "• ".to_string() } else { "◦ ".to_string() },
                };
                let start = self.buf.end_iter().offset();
                self.insert(&bullet, &[]);
                self.inlines(ctx, content, &[]);
                let s = self.buf.iter_at_offset(start);
                let e = self.buf.end_iter();
                self.buf.apply_tag_by_name(&tn, &s, &e);
            }
            _ => {}
        }
    }

    fn finish(self, ctx: &Ctx) -> gtk::TextView {
        let view = self.view;
        let click = gtk::GestureClick::new();
        let (v2, ctx2) = (view.clone(), ctx.clone());
        let revealed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(vec![]));
        click.connect_released(move |g, _, x, y| {
            let (bx, by) = v2.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let Some(iter) = v2.iter_at_location(bx, by) else { return };
            for tag in iter.tags() {
                let Some(name) = tag.name() else { continue };
                let Some((kind, value)) = name.split_once(SEP) else { continue };
                let handled = match kind {
                    "url" => {
                        crate::ui::open_link(&ctx2.win, value);
                        true
                    }
                    "user" => {
                        if let Ok(id) = value.parse() {
                            crate::ui::profile::open(&ctx2.win, id, ctx2.guild);
                        }
                        true
                    }
                    "channel" => {
                        if let Ok(id) = value.parse() {
                            crate::ui::chat::open(&ctx2.win, id);
                        }
                        true
                    }
                    "ts" => {
                        if let Ok(s) = value.parse::<i64>() {
                            ctx2.win.toast(&crate::ui::util::timestamp(s, 'F'));
                        }
                        true
                    }
                    "spoiler" => {
                        if !revealed.borrow().contains(&name.to_string()) {
                            revealed.borrow_mut().push(name.to_string());
                            tag.set_foreground_rgba(None);
                            tag.set_background_rgba(Some(&rgba("rgba(127,127,127,0.2)")));
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                };
                if handled {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    return;
                }
            }
        });
        view.add_controller(click);
        view
    }
}

/// Renders markdown `text`.
pub fn render(text: &str, ctx: &Ctx) -> gtk::Widget {
    let blocks = markdown::parse(text);
    render_blocks(&blocks, ctx, markdown::emoji_only(&blocks).is_some())
}

fn render_blocks(blocks: &[Block], ctx: &Ctx, jumbo: bool) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let mut cur: Option<Builder> = None;
    let flush = |cur: &mut Option<Builder>, col: &gtk::Box| {
        if let Some(b) = cur.take() {
            col.append(&b.finish(ctx));
        }
    };
    for b in blocks {
        match b {
            Block::Quote(inner) => {
                flush(&mut cur, &col);
                let q = gtk::Box::new(gtk::Orientation::Vertical, 0);
                q.add_css_class("md-quote");
                q.append(&render_blocks(inner, ctx, false));
                col.append(&q);
            }
            Block::Code { lang, code } => {
                flush(&mut cur, &col);
                let l = gtk::Label::builder().label(code).xalign(0.0).selectable(true).css_classes(["md-code"]).build();
                let sc = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::Automatic).propagate_natural_height(true).child(&l).build();
                let frame = gtk::Box::new(gtk::Orientation::Vertical, 2);
                frame.add_css_class("md-codeblock");
                if let Some(lang) = lang {
                    frame.append(&gtk::Label::builder().label(lang).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["md-lang"]).build());
                }
                frame.append(&sc);
                col.append(&frame);
            }
            other => {
                if cur.is_none() {
                    cur = Some(Builder::new(jumbo));
                }
                if let Some(bd) = cur.as_mut() {
                    bd.block(ctx, other);
                }
            }
        }
    }
    flush(&mut cur, &col);
    col.upcast()
}

/// Plain text for previews (replies, notifications), mentions by name.
pub fn plain(text: &str, guild: Option<Id>) -> String {
    let Some(c) = Client::current() else { return text.to_string() };
    let st = c.store();
    markdown::plain(&markdown::parse(text), &cordcore::discord::state::NamesIn { store: &st, guild }).replace('\n', " ")
}
