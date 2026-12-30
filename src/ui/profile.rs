// SPDX-License-Identifier: GPL-3.0-only
//! Someone's profile: picture and banner colour, names, status and activity, pronouns, bio, their
//! roles in this server, since when they're a member, mutual servers, and a button to message them.

use adw::prelude::*;
use cordcore::discord::snowflake::{self, Id};

use crate::client::Client;
use crate::i18n::{f, t};
use crate::ui::richtext::{self, Ctx};
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window, user: Id, guild: Option<Id>) {
    let Some(c) = Client::current() else { return };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(20);
    let known = c.store().user(user).cloned();
    let title = known.as_ref().map(|u| u.display_name().to_string()).unwrap_or_default();
    let d = widgets::sheet(win, &title, &body);
    d.set_content_height(620);
    body.append(&widgets::loading());
    let (w, b) = (win.clone(), body.clone());
    crate::rt::spawn_local(async move {
        let r = c.call(move |r| async move { r.profile(user, guild).await }).await;
        widgets::clear(&b);
        let (profile, err) = match r {
            Ok(p) => (Some(p), None),
            Err(e) => (None, Some(crate::ui::util::humanize(&e))),
        };
        let u = profile.as_ref().map(|p| p.user.clone()).or(known.clone()).unwrap_or_default();
        let extra = profile.as_ref().and_then(|p| p.user_profile.clone()).unwrap_or_default();
        let gextra = profile.as_ref().and_then(|p| p.guild_member_profile.clone()).unwrap_or_default();
        // Banner: their colour (or picture).
        let banner = gtk::Box::new(gtk::Orientation::Vertical, 0);
        banner.add_css_class("profile-banner");
        banner.set_size_request(-1, 84);
        let accent = gextra.accent_color.or(extra.accent_color).or(u.accent_color);
        if let Some(col) = accent {
            let css = gtk::CssProvider::new();
            css.load_from_string(&format!("box {{ background: {}; }}", crate::ui::util::hex(col)));
            #[allow(deprecated)]
            banner.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
        }
        if let Some(h) = extra.banner.clone().or(u.banner.clone()) {
            let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
            pic.set_size_request(-1, 84);
            crate::data::images::set_picture(&pic, &cordcore::discord::api::banner_url(&c.ep(), u.id, &h));
            banner.append(&pic);
        }
        b.append(&banner);
        let (status, presence) = {
            let st = c.store();
            (st.status_of(u.id), st.presence(u.id).cloned())
        };
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        head.append(&widgets::avatar(&u, 72, Some(&status)));
        let names = gtk::Box::new(gtk::Orientation::Vertical, 2);
        names.set_valign(gtk::Align::Center);
        let shown = c.store().display_name(guild, u.id);
        names.append(&gtk::Label::builder().label(&shown).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["profile-name"]).build());
        names.append(&gtk::Label::builder().label(u.tag()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).can_focus(false).css_classes(["dim-label"]).build());
        if let Some(pn) = gextra.pronouns.clone().or(extra.pronouns.clone()).filter(|x| !x.is_empty()) {
            names.append(&gtk::Label::builder().label(pn).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["dim-label", "caption"]).build());
        }
        head.append(&names);
        b.append(&head);
        if let Some(p) = presence {
            if let Some(cs) = p.custom_status() {
                let text = format!("{} {}", cs.emoji.as_ref().and_then(|e| e.name.clone()).filter(|_| cs.emoji.as_ref().is_some_and(|e| e.id.is_none())).unwrap_or_default(), cs.state.clone().unwrap_or_default());
                b.append(&widgets::text(text.trim(), &["custom-status"]));
            }
            if let Some(a) = p.activity() {
                let what = match a.kind {
                    0 => f("Playing {a0}", &[("a0", &a.name)]),
                    1 => f("Streaming {a0}", &[("a0", &a.name)]),
                    2 => f("Listening to {a0}", &[("a0", &a.name)]),
                    3 => f("Watching {a0}", &[("a0", &a.name)]),
                    5 => f("Competing in {a0}", &[("a0", &a.name)]),
                    _ => a.name.clone(),
                };
                let mut text = what;
                if let Some(dt) = &a.details {
                    text.push_str(&format!("\n{dt}"));
                }
                if let Some(s) = &a.state {
                    text.push_str(&format!("\n{s}"));
                }
                b.append(&widgets::text(&text, &["dim-label"]));
            }
        }
        if let Some(e) = err {
            b.append(&widgets::text(&e, &["error-text"]));
        }
        let bio = gextra.bio.clone().filter(|x| !x.is_empty()).or(extra.bio.clone()).filter(|x| !x.is_empty());
        if let Some(bio) = bio {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
            card.add_css_class("ctrl-card");
            card.append(&widgets::label(t("About me")));
            card.append(&richtext::render(&bio, &Ctx { win: w.clone(), guild }));
            b.append(&card);
        }
        if let Some(g) = guild {
            let roles = c.store().member_roles(g, u.id);
            if !roles.is_empty() {
                b.append(&widgets::label(t("Roles")));
                let fb = gtk::FlowBox::builder().halign(gtk::Align::Start).selection_mode(gtk::SelectionMode::None).max_children_per_line(6).row_spacing(4).column_spacing(4).build();
                for r in roles.iter().filter(|r| r.id != g) {
                    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                    chip.add_css_class("role-chip");
                    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    dot.add_css_class("role-dot");
                    if r.colour() != 0 {
                        let css = gtk::CssProvider::new();
                        css.load_from_string(&format!("box {{ background: {}; }}", crate::ui::util::hex(r.colour())));
                        #[allow(deprecated)]
                        dot.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
                    }
                    chip.append(&dot);
                    chip.set_tooltip_text(Some(&r.name));
                    chip.append(&gtk::Label::builder().label(&r.name).max_width_chars(28).ellipsize(gtk::pango::EllipsizeMode::End).build());
                    fb.insert(&chip, -1);
                }
                b.append(&fb);
            }
        }
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        let since = crate::ui::util::local(snowflake::time_ms(u.id) as i64).map(|d| crate::i18n::format_date(&d, "%e %B %Y")).map(|s| s.trim().to_string()).unwrap_or_default();
        list.append(&widgets::row(t("Discord member since"), Some(&since), Some("x-office-calendar-symbolic")));
        if let Some(j) = profile.as_ref().and_then(|p| p.guild_member.as_ref()).and_then(|m| m.joined_at.as_deref()).and_then(cordcore::discord::model::parse_time_ms) {
            let s = crate::ui::util::local(j).map(|d| crate::i18n::format_date(&d, "%e %B %Y")).map(|s| s.trim().to_string()).unwrap_or_default();
            list.append(&widgets::row(t("Server member since"), Some(&s), Some("go-home-symbolic")));
        }
        let mutual: Vec<String> = profile.as_ref().map(|p| p.mutual_guilds.iter().filter_map(|m| c.store().guilds.get(&m.id).map(|g| g.name.clone())).collect()).unwrap_or_default();
        if !mutual.is_empty() {
            list.append(&widgets::row(t("Mutual servers"), Some(&mutual.join(", ")), Some("cordctrl-servers-symbolic")));
        }
        b.append(&list);
        if u.id != c.me() && !u.bot || (u.bot && u.id != c.me()) {
            let msg = widgets::cta(t("Message"), Some("cordctrl-chat-symbolic"), {
                let (w, d, c) = (w.clone(), d.clone(), c.clone());
                move |_| {
                    let (w, d, c) = (w.clone(), d.clone(), c.clone());
                    crate::rt::spawn_local(async move {
                        match open_dm(&c, user).await {
                            Ok(ch) => {
                                d.close();
                                crate::ui::chat::open(&w, ch);
                            }
                            Err(e) => w.toast(&crate::ui::util::humanize(&e)),
                        }
                    });
                }
            });
            b.append(&msg);
        }
    });
}

/// The DM with `user` (opened on Discord when there's none yet).
pub async fn open_dm(c: &Client, user: Id) -> anyhow::Result<Id> {
    let existing = {
        let st = c.store();
        st.private.iter().copied().find(|ch| st.channels.get(ch).is_some_and(|x| x.kind == 1 && x.recipient_ids == vec![user]))
    };
    if let Some(e) = existing {
        return Ok(e);
    }
    let ch = c.call(move |r| async move { r.open_dm(user).await }).await?;
    let id = ch.id;
    let v = serde_json::to_value(&ch).unwrap_or_default();
    let changes = c.store_mut().apply("CHANNEL_CREATE", &v);
    for x in changes {
        c.emit(crate::client::Up::Change(x));
    }
    Ok(id)
}
