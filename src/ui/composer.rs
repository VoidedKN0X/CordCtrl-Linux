// SPDX-License-Identifier: GPL-3.0-only
//! Writing a message: the text field (Enter makes a new line unless "Enter sends" is on), files
//! to attach (as spoilers if you like), emoji and stickers, replies (pinging the author or not),
//! editing your last messages, and suggestions while you type: @people, roles, @everyone/@here,
//! #channels, :emoji: and /commands. Typing is announced to the channel as you type.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::api::{ReplyTo, Upload};
use cordcore::discord::model::{Command, Emoji, Message, channel_type};
use cordcore::discord::perms;
use cordcore::discord::snowflake::{self, Id};

use crate::client::Client;
use crate::i18n::{f, t};
use crate::ui::widgets;
use crate::ui::window::Window;

#[derive(Default)]
struct State {
    reply: Option<ReplyTo>,
    editing: Option<Id>,
    files: Vec<Upload>,
    /// What suggestions put in the text ("@Alex") and what it becomes when sent ("<@123>").
    tokens: Vec<(String, String)>,
    silent: bool,
    commands: Option<Rc<Vec<(Command, String)>>>,
    cooldown_until: u64,
}

pub struct Composer {
    pub root: gtk::Box,
    view: gtk::TextView,
    bar: gtk::Box,
    bar_label: gtk::Label,
    mention_toggle: gtk::ToggleButton,
    files_box: gtk::Box,
    suggest: gtk::ListBox,
    suggest_rev: gtk::Revealer,
    state: RefCell<State>,
    channel: Id,
    guild: Option<Id>,
    win: Window,
    /// After a message is sent here (the chat scrolls down).
    pub on_sent: RefCell<Option<Box<dyn Fn()>>>,
}

fn text_of(buf: &gtk::TextBuffer) -> String {
    buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string()
}

impl Composer {
    pub fn new(win: &Window, channel: Id) -> Rc<Composer> {
        let c = Client::current();
        let guild = c.as_ref().and_then(|c| c.store().channels.get(&channel).and_then(|x| x.guild_id));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.add_css_class("composer");
        let suggest = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "suggestions"]).build();
        let suggest_rev = gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::SlideUp).child(&gtk::ScrolledWindow::builder().child(&suggest).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(260).build()).build();
        root.append(&suggest_rev);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.add_css_class("composer-bar");
        bar.set_visible(false);
        let bar_label = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        bar.append(&bar_label);
        let mention_toggle = gtk::ToggleButton::builder().label("@").tooltip_text(t("Mention the author")).active(true).css_classes(["mention-toggle"]).build();
        bar.append(&mention_toggle);
        let cancel = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(t("Cancel")).css_classes(["flat", "circular"]).build();
        bar.append(&cancel);
        root.append(&bar);
        let files_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        files_box.add_css_class("composer-files");
        files_box.set_visible(false);
        let files_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::Automatic).child(&files_box).build();
        root.append(&files_scroll);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.add_css_class("composer-line");
        let attach = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(t("Attach files")).css_classes(["composer-round"]).valign(gtk::Align::End).build();
        line.append(&attach);
        let field = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        field.add_css_class("composer-field");
        field.set_hexpand(true);
        let view = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).hexpand(true).css_classes(["composer-text"]).input_hints(gtk::InputHints::SPELLCHECK | gtk::InputHints::EMOJI | gtk::InputHints::WORD_COMPLETION).build();
        let placeholder = match c.as_ref() {
            Some(c) => {
                let st = c.store();
                let ch = st.channels.get(&channel);
                match ch {
                    Some(x) if x.is_private() => f("Message {a0}", &[("a0", &format!("@{}", st.channel_name(channel)))]),
                    _ => f("Message {a0}", &[("a0", &format!("#{}", st.channel_name(channel)))]),
                }
            }
            None => String::new(),
        };
        let ph = gtk::Label::builder().label(&placeholder).css_classes(["composer-placeholder"]).xalign(0.0).can_target(false).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let field_over = gtk::Overlay::new();
        let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(140).child(&view).hexpand(true).build();
        field_over.set_child(Some(&sc));
        field_over.add_overlay(&ph);
        field_over.set_hexpand(true);
        field.append(&field_over);
        let emoji = gtk::Button::builder().icon_name("face-smile-symbolic").tooltip_text(t("Emoji")).css_classes(["flat", "composer-emoji"]).valign(gtk::Align::End).build();
        field.append(&emoji);
        line.append(&field);
        let send = gtk::Button::builder().icon_name("cordctrl-send-symbolic").tooltip_text(t("Send")).css_classes(["composer-send"]).valign(gtk::Align::End).build();
        line.append(&send);
        root.append(&line);
        let me = Rc::new(Composer {
            root,
            view: view.clone(),
            bar,
            bar_label,
            mention_toggle,
            files_box,
            suggest,
            suggest_rev,
            state: RefCell::new(State::default()),
            channel,
            guild,
            win: win.clone(),
            on_sent: RefCell::new(None),
        });
        // Placeholder, typing, suggestions.
        let buf = view.buffer();
        {
            let (ph, weak) = (ph.clone(), Rc::downgrade(&me));
            buf.connect_changed(move |b| {
                let empty = b.char_count() == 0;
                ph.set_visible(empty);
                let Some(me) = weak.upgrade() else { return };
                if !empty && me.state.borrow().editing.is_none() {
                    if let Some(c) = Client::current() {
                        c.typing(me.channel);
                    }
                }
                me.update_suggestions();
            });
        }
        {
            let weak = Rc::downgrade(&me);
            send.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.send();
                }
            });
        }
        {
            let weak = Rc::downgrade(&me);
            cancel.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.cancel();
                }
            });
        }
        {
            let weak = Rc::downgrade(&me);
            attach.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.pick_files();
                }
            });
        }
        {
            let weak = Rc::downgrade(&me);
            let w = win.clone();
            emoji.connect_clicked(move |_| {
                let weak = weak.clone();
                crate::ui::emoji::pick(
                    &w,
                    channel,
                    Rc::new(move |picked: crate::ui::emoji::Picked| {
                        let Some(me) = weak.upgrade() else { return };
                        match picked {
                            crate::ui::emoji::Picked::Emoji(e) => me.insert_emoji(&e),
                            crate::ui::emoji::Picked::Sticker(id) => me.send_sticker(id),
                        }
                    }),
                );
            });
        }
        // Enter sends with "Enter sends"; Shift+Enter always makes a new line.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        {
            let weak = Rc::downgrade(&me);
            keys.connect_key_pressed(move |_, key, _, mods| {
                let Some(me) = weak.upgrade() else { return gtk::glib::Propagation::Proceed };
                let enter = key == gtk::gdk::Key::Return || key == gtk::gdk::Key::KP_Enter;
                if enter && !mods.contains(gtk::gdk::ModifierType::SHIFT_MASK) && crate::data::prefs::load().enter_sends {
                    me.send();
                    return gtk::glib::Propagation::Stop;
                }
                if key == gtk::gdk::Key::Escape && (me.state.borrow().reply.is_some() || me.state.borrow().editing.is_some()) {
                    me.cancel();
                    return gtk::glib::Propagation::Stop;
                }
                // Up in an empty field edits your last message, as on Discord.
                if key == gtk::gdk::Key::Up && me.view.buffer().char_count() == 0 {
                    if let Some(c) = Client::current() {
                        let last = c.store().messages.get(&me.channel).and_then(|cm| cm.list.iter().rev().find(|m| m.author.id == c.me() && m.id != 0).cloned());
                        if let Some(m) = last {
                            me.edit(&m);
                            return gtk::glib::Propagation::Stop;
                        }
                    }
                }
                gtk::glib::Propagation::Proceed
            });
        }
        view.add_controller(keys);
        me.apply_permissions(&send);
        me
    }

    /// Who may write here: read-only channels say so instead.
    fn apply_permissions(&self, send: &gtk::Button) {
        let Some(c) = Client::current() else { return };
        let st = c.store();
        let can = st.can_send(self.channel);
        let attach_ok = st.channels.get(&self.channel).is_some_and(|x| x.is_private()) || st.can(self.channel, perms::ATTACH_FILES);
        let archived = st.channels.get(&self.channel).and_then(|x| x.thread_metadata.as_ref()).is_some_and(|m| m.archived);
        drop(st);
        if !can {
            self.view.set_sensitive(false);
            send.set_sensitive(false);
            self.view.buffer().set_text("");
            self.view.set_tooltip_text(Some(if archived { t("This thread is archived.") } else { t("You can't send messages here.") }));
            self.root.add_css_class("read-only");
        }
        if !attach_ok {
            if let Some(line) = self.root.last_child() {
                if let Some(first) = line.first_child() {
                    first.set_sensitive(false);
                }
            }
        }
    }

    pub fn focus(&self) {
        self.view.grab_focus();
    }

    /// Reply to `m` (the bar shows who; the @ toggle pings them or not).
    pub fn reply(&self, m: &Message) {
        let name = crate::ui::widgets::name_of(self.guild, m.author.id);
        let mine = Client::current().is_some_and(|c| c.me() == m.author.id);
        self.state.borrow_mut().reply = Some(ReplyTo { message_id: m.id, channel_id: m.channel_id, guild_id: self.guild, mention: !mine });
        self.state.borrow_mut().editing = None;
        self.bar_label.set_label(&f("Replying to {a0}", &[("a0", &name)]));
        self.mention_toggle.set_visible(!mine);
        self.mention_toggle.set_active(true);
        self.bar.set_visible(true);
        self.focus();
    }

    /// Edit your message `m` here.
    pub fn edit(&self, m: &Message) {
        self.state.borrow_mut().editing = Some(m.id);
        self.state.borrow_mut().reply = None;
        self.bar_label.set_label(t("Editing message"));
        self.mention_toggle.set_visible(false);
        self.bar.set_visible(true);
        self.view.buffer().set_text(&m.content);
        self.focus();
    }

    fn cancel(&self) {
        let editing = self.state.borrow().editing.is_some();
        {
            let mut s = self.state.borrow_mut();
            s.reply = None;
            s.editing = None;
        }
        self.bar.set_visible(false);
        if editing {
            self.view.buffer().set_text("");
        }
    }

    pub fn insert(&self, text: &str) {
        let buf = self.view.buffer();
        buf.insert_at_cursor(text);
        self.focus();
    }

    fn insert_emoji(&self, e: &Emoji) {
        match e.id {
            Some(_) => {
                let shown = format!(":{}:", e.name.clone().unwrap_or_default());
                self.state.borrow_mut().tokens.push((shown.clone(), e.message_form()));
                self.insert(&shown);
            }
            None => self.insert(&e.name.clone().unwrap_or_default()),
        }
    }

    fn send_sticker(&self, id: Id) {
        let Some(c) = Client::current() else { return };
        let (ch, w) = (self.channel, self.win.clone());
        let reply = self.state.borrow().reply.clone();
        crate::rt::spawn_local(async move {
            let nonce = snowflake::nonce();
            if let Err(e) = c.call(move |r| async move { r.send(ch, "", reply.as_ref(), &[], &[id], false, &nonce).await }).await {
                w.toast(&crate::ui::util::humanize(&e));
            }
        });
        self.cancel();
    }

    fn pick_files(self: &Rc<Self>) {
        crate::ui::lock::expect_return();
        let dialog = gtk::FileDialog::builder().title(t("Attach files")).modal(true).build();
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(self.win.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(list) = r else { return };
            let Some(me) = weak.upgrade() else { return };
            for i in 0..list.n_items() {
                let Some(file) = list.item(i).and_downcast::<gtk::gio::File>() else { continue };
                let weak = Rc::downgrade(&me);
                let name = file.basename().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                file.load_contents_async(gtk::gio::Cancellable::NONE, move |r| {
                    let Some(me) = weak.upgrade() else { return };
                    match r {
                        Ok((bytes, _)) => me.add_file(name, bytes.to_vec()),
                        Err(e) => me.win.toast(&e.to_string()),
                    }
                });
            }
        });
    }

    /// Adds a file to send.
    pub fn add_file(self: &Rc<Self>, filename: String, data: Vec<u8>) {
        self.state.borrow_mut().files.push(Upload { filename, data, spoiler: false, description: None });
        self.show_files();
    }

    fn show_files(self: &Rc<Self>) {
        widgets::clear(&self.files_box);
        let files: Vec<(String, usize, bool)> = self.state.borrow().files.iter().map(|f| (f.filename.clone(), f.data.len(), f.spoiler)).collect();
        self.files_box.set_visible(!files.is_empty());
        for (i, (name, size, spoiler)) in files.into_iter().enumerate() {
            let chip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            chip.add_css_class("file-pill");
            chip.append(&gtk::Label::builder().label(format!("{name} · {}", crate::ui::util::size(size as u64))).ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(18).build());
            let sp = gtk::ToggleButton::builder().icon_name("view-conceal-symbolic").tooltip_text(t("Mark as spoiler")).active(spoiler).css_classes(["flat", "circular"]).build();
            let weak = Rc::downgrade(self);
            sp.connect_toggled(move |b| {
                if let Some(me) = weak.upgrade() {
                    if let Some(f) = me.state.borrow_mut().files.get_mut(i) {
                        f.spoiler = b.is_active();
                    }
                }
            });
            chip.append(&sp);
            let rm = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(t("Remove")).css_classes(["flat", "circular"]).build();
            let weak = Rc::downgrade(self);
            rm.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    if i < me.state.borrow().files.len() {
                        me.state.borrow_mut().files.remove(i);
                    }
                    me.show_files();
                }
            });
            chip.append(&rm);
            self.files_box.append(&chip);
        }
    }

    /// The text as it's sent: suggestions turned into mentions, :shortcodes: into emoji.
    fn outgoing_text(&self) -> String {
        let mut text = text_of(&self.view.buffer());
        let tokens = self.state.borrow().tokens.clone();
        for (shown, raw) in tokens.iter().rev() {
            text = text.replace(shown.as_str(), raw);
        }
        crate::data::emoji::replace_shortcodes(&text)
    }

    pub fn send(self: &Rc<Self>) {
        let Some(c) = Client::current() else { return };
        let text = self.outgoing_text();
        let files = std::mem::take(&mut self.state.borrow_mut().files);
        if text.trim().is_empty() && files.is_empty() {
            self.state.borrow_mut().files = files;
            return;
        }
        // Slow mode (moderators are exempt).
        let (slow, exempt) = {
            let st = c.store();
            (st.channels.get(&self.channel).map(|x| x.rate_limit_per_user).unwrap_or(0), st.can(self.channel, perms::MANAGE_MESSAGES))
        };
        let now = snowflake::now_ms();
        let until = self.state.borrow().cooldown_until;
        if slow > 0 && !exempt && now < until {
            self.state.borrow_mut().files = files;
            self.win.toast(&f("Slow mode: wait {a0} s", &[("a0", &((until - now) / 1000 + 1))]));
            return;
        }
        let (reply, editing, silent) = {
            let s = self.state.borrow();
            (s.reply.clone().map(|mut r| {
                r.mention = self.mention_toggle.is_active();
                r
            }), s.editing, s.silent)
        };
        self.view.buffer().set_text("");
        self.files_box.set_visible(false);
        widgets::clear(&self.files_box);
        {
            let mut s = self.state.borrow_mut();
            s.tokens.clear();
            s.reply = None;
            s.editing = None;
            if slow > 0 {
                s.cooldown_until = now + slow as u64 * 1000;
            }
        }
        self.bar.set_visible(false);
        c.typing_done(self.channel);
        let ch = self.channel;
        let w = self.win.clone();
        if let Some(id) = editing {
            crate::rt::spawn_local(async move {
                if let Err(e) = c.call(move |r| async move { r.edit(ch, id, &text).await }).await {
                    w.toast(&crate::ui::util::humanize(&e));
                }
            });
            return;
        }
        // Shown at once, greyed out until Discord confirms it.
        let nonce = snowflake::nonce();
        let pending = {
            let st = c.store();
            Message {
                id: 0,
                channel_id: ch,
                guild_id: self.guild,
                author: st.me.clone(),
                content: text.clone(),
                timestamp: String::new(),
                nonce: Some(serde_json::Value::String(nonce.clone())),
                kind: if reply.is_some() { 19 } else { 0 },
                ..Default::default()
            }
        };
        c.store_mut().add_pending(pending);
        crate::ui::chat::pending_added(ch, &nonce);
        if let Some(f) = self.on_sent.borrow().as_ref() {
            f();
        }
        let n2 = nonce.clone();
        crate::rt::spawn_local(async move {
            let r = c.call(move |r| async move { r.send(ch, &text, reply.as_ref(), &files, &[], silent, &n2).await }).await;
            match r {
                Ok(m) => {
                    // In case the Gateway is slow or down: put it in from the answer.
                    let v = serde_json::to_value(&m).unwrap_or_default();
                    let changes = c.store_mut().apply("MESSAGE_CREATE", &v);
                    for ch in changes {
                        c.emit(crate::client::Up::Change(ch));
                    }
                }
                Err(e) => crate::ui::chat::pending_failed(ch, &nonce, &crate::ui::util::humanize(&e)),
            }
        });
    }

    // ------------------------------------------------------------------ suggestions

    /// The word being typed before the cursor.
    fn current_token(&self) -> Option<(String, gtk::TextIter, gtk::TextIter)> {
        let buf = self.view.buffer();
        let end = buf.iter_at_mark(&buf.get_insert());
        let mut start = end;
        loop {
            if !start.backward_char() {
                break;
            }
            let ch = start.char();
            if ch.is_whitespace() {
                start.forward_char();
                break;
            }
        }
        let text = buf.text(&start, &end, false).to_string();
        if text.is_empty() {
            return None;
        }
        Some((text, start, end))
    }

    fn replace_token(&self, start: &gtk::TextIter, end: &gtk::TextIter, with: &str) {
        let buf = self.view.buffer();
        let (mut s, mut e) = (*start, *end);
        buf.delete(&mut s, &mut e);
        buf.insert(&mut s, with);
        self.suggest_rev.set_reveal_child(false);
        self.focus();
    }

    fn suggestion_row(&self, prefix: gtk::Widget, title: &str, subtitle: Option<&str>, on: impl Fn() + 'static) {
        let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(title)).activatable(true).build();
        if let Some(s) = subtitle {
            row.set_subtitle(&gtk::glib::markup_escape_text(s));
        }
        row.add_prefix(&prefix);
        row.connect_activated(move |_| on());
        self.suggest.append(&row);
    }

    fn update_suggestions(self: &Rc<Self>) {
        widgets::clear_list(&self.suggest);
        let Some(c) = Client::current() else { return };
        let Some((tok, start, end)) = self.current_token() else {
            self.suggest_rev.set_reveal_child(false);
            return;
        };
        let at_start = start.offset() == 0;
        let mut n = 0;
        let first = tok.chars().next().unwrap_or(' ');
        let q: String = tok.chars().skip(1).collect();
        match first {
            '@' => {
                let ids = c.store().find_members(self.guild, self.channel, &q, 8);
                if let Some(g) = self.guild {
                    if ids.len() < 3 && !q.is_empty() {
                        c.search_members(g, &q);
                    }
                }
                for u in ids {
                    let (user, name) = {
                        let st = c.store();
                        (st.user(u).cloned(), st.display_name(self.guild, u))
                    };
                    let Some(user) = user else { continue };
                    let weak = Rc::downgrade(self);
                    let (s, e) = (start, end);
                    let shown = format!("@{name}");
                    self.suggestion_row(widgets::avatar(&user, 28, None), &name, Some(&user.username), move || {
                        if let Some(me) = weak.upgrade() {
                            me.state.borrow_mut().tokens.push((shown.clone(), format!("<@{u}>")));
                            me.replace_token(&s, &e, &format!("{shown} "));
                        }
                    });
                    n += 1;
                }
                if let Some(g) = self.guild {
                    let (roles, everyone) = {
                        let st = c.store();
                        let can_all = st.can(self.channel, perms::MENTION_EVERYONE);
                        let roles: Vec<(Id, String)> = st.guilds.get(&g).map(|x| x.roles.iter().filter(|r| r.id != g && (r.mentionable || can_all) && r.name.to_lowercase().starts_with(&q.to_lowercase())).take(4).map(|r| (r.id, r.name.clone())).collect()).unwrap_or_default();
                        (roles, can_all)
                    };
                    for (rid, rname) in roles {
                        let weak = Rc::downgrade(self);
                        let (s, e) = (start, end);
                        let shown = format!("@{rname}");
                        self.suggestion_row(gtk::Image::from_icon_name("system-users-symbolic").upcast(), &rname, Some(t("Role")), move || {
                            if let Some(me) = weak.upgrade() {
                                me.state.borrow_mut().tokens.push((shown.clone(), format!("<@&{rid}>")));
                                me.replace_token(&s, &e, &format!("{shown} "));
                            }
                        });
                        n += 1;
                    }
                    if everyone {
                        for word in ["everyone", "here"] {
                            if word.starts_with(&q.to_lowercase()) {
                                let weak = Rc::downgrade(self);
                                let (s, e) = (start, end);
                                self.suggestion_row(gtk::Image::from_icon_name("cordctrl-at-symbolic").upcast(), &format!("@{word}"), Some(if word == "everyone" { t("Notify everyone in this channel") } else { t("Notify everyone online in this channel") }), move || {
                                    if let Some(me) = weak.upgrade() {
                                        me.replace_token(&s, &e, &format!("@{word} "));
                                    }
                                });
                                n += 1;
                            }
                        }
                    }
                }
            }
            '#' if self.guild.is_some() => {
                let list: Vec<(Id, String, String)> = {
                    let st = c.store();
                    let g = self.guild.unwrap_or(0);
                    st.sections(g).into_iter().flat_map(|s| s.channels).filter(|ch| !ch.is_voice() && ch.name.as_deref().unwrap_or("").to_lowercase().starts_with(&q.to_lowercase())).take(6).map(|ch| (ch.id, ch.name.clone().unwrap_or_default(), crate::ui::guild::channel_icon(&ch).to_string())).collect()
                };
                for (id, name, icon) in list {
                    let weak = Rc::downgrade(self);
                    let (s, e) = (start, end);
                    let shown = format!("#{name}");
                    self.suggestion_row(gtk::Image::from_icon_name(&icon).upcast(), &name, None, move || {
                        if let Some(me) = weak.upgrade() {
                            me.state.borrow_mut().tokens.push((shown.clone(), format!("<#{id}>")));
                            me.replace_token(&s, &e, &format!("{shown} "));
                        }
                    });
                    n += 1;
                }
            }
            ':' if q.chars().count() >= 2 && !q.contains(':') => {
                let custom: Vec<Emoji> = c.store().usable_emoji(self.guild).into_iter().map(|(_, e)| e).filter(|e| e.name.as_deref().unwrap_or("").to_lowercase().contains(&q.to_lowercase())).take(4).collect();
                for e in custom {
                    let weak = Rc::downgrade(self);
                    let (s, en) = (start, end);
                    let name = e.name.clone().unwrap_or_default();
                    let e2 = e.clone();
                    self.suggestion_row(crate::ui::message::emoji_widget(&e, 24), &format!(":{name}:"), None, move || {
                        if let Some(me) = weak.upgrade() {
                            let shown = format!(":{}:", e2.name.clone().unwrap_or_default());
                            me.state.borrow_mut().tokens.push((shown.clone(), e2.message_form()));
                            me.replace_token(&s, &en, &format!("{shown} "));
                        }
                    });
                    n += 1;
                }
                for em in crate::data::emoji::search(&q, 6) {
                    let weak = Rc::downgrade(self);
                    let (s, e) = (start, end);
                    let ch = em.ch;
                    self.suggestion_row(gtk::Label::builder().label(ch).css_classes(["reaction-emoji"]).build().upcast(), &format!(":{}:", em.names[0]), None, move || {
                        if let Some(me) = weak.upgrade() {
                            me.replace_token(&s, &e, &format!("{ch} "));
                        }
                    });
                    n += 1;
                }
            }
            '/' if at_start => {
                let cmds = self.state.borrow().commands.clone();
                match cmds {
                    Some(list) => {
                        for (cmd, app) in list.iter().filter(|(cmd, _)| cmd.name.starts_with(&q)).take(8) {
                            let (w, ch, cmd2, app2) = (self.win.clone(), self.channel, cmd.clone(), app.clone());
                            let weak = Rc::downgrade(self);
                            self.suggestion_row(gtk::Image::from_icon_name("utilities-terminal-symbolic").upcast(), &format!("/{}", cmd.name), Some(&format!("{} · {app}", cmd.description)), move || {
                                if let Some(me) = weak.upgrade() {
                                    me.view.buffer().set_text("");
                                    me.suggest_rev.set_reveal_child(false);
                                }
                                crate::ui::commands::run_form(&w, ch, &cmd2, &app2);
                            });
                            n += 1;
                        }
                    }
                    None => self.load_commands(),
                }
            }
            _ => {}
        }
        self.suggest_rev.set_reveal_child(n > 0);
    }

    fn load_commands(self: &Rc<Self>) {
        let Some(c) = Client::current() else { return };
        self.state.borrow_mut().commands = Some(Rc::new(vec![]));
        let (g, ch) = (self.guild, self.channel);
        let weak = Rc::downgrade(self);
        crate::rt::spawn_local(async move {
            if let Ok(idx) = c.call(move |r| async move { r.command_index(g, ch).await }).await {
                let list: Vec<(Command, String)> = idx
                    .application_commands
                    .iter()
                    .filter(|c| c.kind == 1)
                    .map(|cmd| (cmd.clone(), idx.applications.iter().find(|a| a.id == cmd.application_id).map(|a| a.name.clone()).unwrap_or_default()))
                    .collect();
                if let Some(me) = weak.upgrade() {
                    me.state.borrow_mut().commands = Some(Rc::new(list));
                    me.update_suggestions();
                }
            }
        });
    }

    /// Silent messages (@silent): no notifications for others.
    #[allow(dead_code)]
    pub fn set_silent(&self, on: bool) {
        self.state.borrow_mut().silent = on;
    }
}

/// Channels where only threads can be posted can't have a composer.
pub fn has_composer(kind: u8) -> bool {
    !matches!(kind, channel_type::FORUM | channel_type::MEDIA | channel_type::CATEGORY)
}
