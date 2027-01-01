// SPDX-License-Identifier: GPL-3.0-only
//! The signed-in session on the GTK side: the REST client and the Gateway, the state they build
//! (applied on the main loop, so screens read it directly), and what follows from events:
//! screens redraw what changed, notifications come and go, read states are acknowledged when you
//! read, typing is sent while you type (at most every 8 seconds), you show as idle after 10
//! minutes away (as the web client does) and server subscriptions follow the screen you're on.

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use cordcore::discord::gateway::{self, ConnState, Event, Gateway};
use cordcore::discord::model::Message;
use cordcore::discord::props::{self, ClientInfo};
use cordcore::discord::rest::{CaptchaAnswer, Rest};
use cordcore::discord::snowflake::{self, Id};
use cordcore::discord::state::{Change, Notify, Store};
use cordcore::discord::{Endpoints, proto};
use gtk::glib;
use gtk::prelude::*;
use serde_json::json;

use crate::data::{account, notify, prefs};

/// What screens hear about.
#[derive(Clone, Debug)]
pub enum Up {
    Change(Change),
    /// The connection state changed.
    Conn,
    /// Whether the last try to connect failed changed: once, not at every new try.
    Failed,
}

pub struct Inner {
    rest: Arc<Rest>,
    store: RefCell<Store>,
    gateway: RefCell<Option<Gateway>>,
    conn: RefCell<ConnState>,
    /// The last try to connect failed. Stays so while it tries again, until it is connected.
    failed: Cell<bool>,
    /// Weak: each screen keeps its own listener (release::tie), so a closed screen goes with it.
    listeners: RefCell<Vec<std::rc::Weak<dyn Fn(&Up)>>>,
    viewing: Cell<Option<Id>>,
    subscribed: RefCell<HashSet<Id>>,
    typing_sent: RefCell<HashMap<Id, u64>>,
    idle: Cell<bool>,
    hidden_at: Cell<Option<u64>>,
    /// Waits for the end of your custom status.
    status_end: RefCell<Option<glib::SourceId>>,
    want_members: RefCell<HashMap<Id, HashSet<Id>>>,
    op8_at: RefCell<HashMap<Id, u64>>,
    window_active: Cell<bool>,
    /// Marked unread by hand: the open chat doesn't mark these read again by itself. Opening the chat anew does.
    kept_unread: RefCell<HashSet<Id>>,
}

#[derive(Clone)]
pub struct Client(Rc<Inner>);

thread_local! {
    static CURRENT: RefCell<Option<Client>> = const { RefCell::new(None) };
}

static FILES: Mutex<Option<Arc<Rest>>> = Mutex::new(None);

/// Where Discord is: Discord itself, or the local mock for a test instance (CORDCTRL_MOCK).
pub fn endpoints() -> Endpoints {
    match crate::test_env("CORDCTRL_MOCK") {
        Some(base) => Endpoints::local(&base),
        None => Endpoints::default(),
    }
}

/// Discord's locale code for the phone's language.
pub fn locale() -> String {
    for name in glib::language_names() {
        let n = name.as_str();
        let base = n.split('.').next().unwrap_or(n);
        match base.split('_').next().unwrap_or("") {
            "nl" => return "nl".into(),
            "fr" => return "fr".into(),
            "de" => return "de".into(),
            "en" if base == "en_GB" => return "en-GB".into(),
            "en" => return "en-US".into(),
            _ => {}
        }
    }
    "en-US".into()
}

/// The user agent to present: the one the browser view had at sign-in (Discord saw that one).
pub fn user_agent() -> String {
    let p = prefs::load();
    if !p.user_agent.is_empty() {
        return p.user_agent;
    }
    crate::ui::signin::browser_user_agent().unwrap_or_else(|| props::FALLBACK_UA.to_string())
}

/// A REST client for downloading files (pictures): the session's, or one without a token.
pub fn rest_for_files() -> Option<Arc<Rest>> {
    let mut g = FILES.lock().ok()?;
    if g.is_none() {
        let info = Arc::new(ClientInfo::new(&prefs::load().user_agent, "en-US", props::FALLBACK_BUILD));
        *g = Some(Arc::new(Rest::new(endpoints(), info, "", "en-US")));
    }
    g.clone()
}

/// A REST client without a token (QR sign-in).
pub fn anonymous_rest() -> Arc<Rest> {
    let info = Arc::new(ClientInfo::new(&user_agent(), &locale(), build_number()));
    Arc::new(Rest::new(endpoints(), info, "", &locale()))
}

fn build_number() -> u32 {
    let n = prefs::load().build_number;
    if n > 0 { n } else { props::FALLBACK_BUILD }
}

fn now_s() -> i64 {
    (snowflake::now_ms() / 1000) as i64
}

impl Client {
    pub fn current() -> Option<Client> {
        CURRENT.with(|c| c.borrow().clone())
    }

    /// Connects with `token`.
    pub fn start(token: &str) -> Client {
        if let Some(c) = Self::current() {
            c.stop();
        }
        let info = Arc::new(ClientInfo::new(&user_agent(), &locale(), build_number()));
        let rest = Arc::new(Rest::new(endpoints(), info.clone(), token, &locale()));
        if let Ok(mut f) = FILES.lock() {
            *f = Some(rest.clone());
        }
        let c = Client(Rc::new(Inner {
            rest: rest.clone(),
            store: RefCell::new(Store::new()),
            gateway: RefCell::new(None),
            conn: RefCell::new(ConnState::Connecting),
            failed: Cell::new(false),
            listeners: RefCell::new(vec![]),
            viewing: Cell::new(None),
            subscribed: RefCell::new(HashSet::new()),
            typing_sent: RefCell::new(HashMap::new()),
            idle: Cell::new(false),
            hidden_at: Cell::new(None),
            status_end: RefCell::new(None),
            kept_unread: RefCell::new(HashSet::new()),
            want_members: RefCell::new(HashMap::new()),
            op8_at: RefCell::new(HashMap::new()),
            window_active: Cell::new(true),
        }));
        CURRENT.with(|cur| cur.replace(Some(c.clone())));
        c.hooks();
        c.refresh_build_number();
        let cfg = gateway::Config { url: rest.ep.gateway.clone(), token: token.to_string(), info, origin: rest.ep.web.clone(), compress: true };
        let (gw, rx) = {
            let _g = crate::rt::rt().enter();
            Gateway::start(cfg)
        };
        c.0.gateway.replace(Some(gw));
        let weak = Rc::downgrade(&c.0);
        crate::rt::spawn_local(async move {
            while let Ok(ev) = rx.recv().await {
                let Some(inner) = weak.upgrade() else { break };
                Client(inner).on_event(ev);
            }
        });
        // The network came back (or changed): check the connection at once instead of waiting
        // for the next heartbeat.
        let weak = Rc::downgrade(&c.0);
        gtk::gio::NetworkMonitor::default().connect_network_changed(move |_, up| {
            if up {
                if let Some(i) = weak.upgrade() {
                    if let Some(g) = i.gateway.borrow().as_ref() {
                        g.check();
                    }
                }
            }
        });
        crate::data::images::trim_disk();
        c
    }

    fn hooks(&self) {
        // CAPTCHAs are solved by you, in a browser view, on the main loop.
        let (tx, rx) = async_channel::unbounded::<(cordcore::discord::rest::Captcha, tokio::sync::oneshot::Sender<Option<CaptchaAnswer>>)>();
        self.0.rest.set_captcha_hook(Arc::new(move |c| {
            let tx = tx.clone();
            Box::pin(async move {
                let (otx, orx) = tokio::sync::oneshot::channel();
                tx.send((c, otx)).await.ok()?;
                orx.await.ok().flatten()
            })
        }));
        crate::rt::spawn_local(async move {
            while let Ok((c, reply)) = rx.recv().await {
                let ans = crate::ui::captcha::solve(c).await;
                let _ = reply.send(ans.map(|key| CaptchaAnswer { key }));
            }
        });
        // The token stopped working (signed out elsewhere, password changed).
        let (utx, urx) = async_channel::bounded::<()>(1);
        self.0.rest.set_unauthorized_hook(Arc::new(move || {
            let _ = utx.try_send(());
        }));
        let weak = Rc::downgrade(&self.0);
        crate::rt::spawn_local(async move {
            if urx.recv().await.is_ok() {
                if let Some(i) = weak.upgrade() {
                    Client(i).token_gone();
                }
            }
        });
    }

    /// Learns the web client's current build number at most once a day.
    fn refresh_build_number(&self) {
        let p = prefs::load();
        if crate::test_mode() && crate::test_env("CORDCTRL_MOCK").is_none() || now_s() - p.build_checked < 86_400 {
            return;
        }
        let rest = self.0.rest.clone();
        crate::rt::spawn_local(async move {
            let r2 = rest.clone();
            let n = crate::rt::run(async move { cordcore::discord::build::discover(r2.client(), &r2.ep.web, &r2.info.user_agent).await }).await;
            prefs::update(|p| {
                p.build_checked = now_s();
                if let Some(n) = n {
                    p.build_number = n;
                }
            });
            if let Some(n) = n {
                rest.info.set_build_number(n);
            }
        });
    }


    pub fn ep(&self) -> Endpoints {
        self.0.rest.ep.clone()
    }

    pub fn store(&self) -> Ref<'_, Store> {
        self.0.store.borrow()
    }

    pub fn store_mut(&self) -> RefMut<'_, Store> {
        self.0.store.borrow_mut()
    }

    pub fn conn(&self) -> ConnState {
        self.0.conn.borrow().clone()
    }

    pub fn me(&self) -> Id {
        self.0.store.borrow().me.id
    }

    /// The last try to connect failed.
    pub fn failed(&self) -> bool {
        self.0.failed.get()
    }

    pub fn ready(&self) -> bool {
        self.0.store.borrow().ready
    }

    /// Calls `f` on every update while `owner` lives.
    pub fn subscribe(&self, owner: &impl IsA<gtk::Widget>, f: impl Fn(&Up) + 'static) {
        let f: Rc<dyn Fn(&Up)> = Rc::new(f);
        self.0.listeners.borrow_mut().push(crate::ui::release::tie(owner, f));
    }

    pub fn emit(&self, up: Up) {
        if matches!(up, Up::Change(Change::Settings | Change::Everything)) {
            self.watch_status_end();
        }
        let list: Vec<Rc<dyn Fn(&Up)>> = {
            let mut l = self.0.listeners.borrow_mut();
            l.retain(|f| f.strong_count() > 0);
            l.iter().filter_map(|f| f.upgrade()).collect()
        };
        for f in list {
            f(&up);
        }
    }

    fn on_event(&self, ev: Event) {
        match ev {
            Event::State(s) => {
                let failed = s == ConnState::AuthFailed;
                let lost = match s {
                    ConnState::Connected => false,
                    ConnState::Connecting => self.0.failed.get(),
                    ConnState::Waiting(_) | ConnState::AuthFailed | ConnState::Stopped => true,
                };
                self.0.conn.replace(s);
                self.emit(Up::Conn);
                if self.0.failed.replace(lost) != lost {
                    self.emit(Up::Failed);
                }
                if failed {
                    self.token_gone();
                }
            }
            Event::Dispatch { name, data } => {
                let msg: Option<Message> = (name == "MESSAGE_CREATE").then(|| serde_json::from_value(data.clone()).ok()).flatten();
                let changes = self.0.store.borrow_mut().apply(&name, &data);
                match name.as_str() {
                    "READY" => {
                        self.0.subscribed.borrow_mut().clear();
                        if let Some(c) = self.0.viewing.get() {
                            self.subscribe_for(c);
                        }
                        self.0.idle.set(false);
                    }
                    "MESSAGE_CREATE" => {
                        if let Some(m) = msg {
                            self.on_message(&m);
                        }
                    }
                    "MESSAGE_ACK" => {
                        if let Some(c) = data.get("channel_id").and_then(snowflake::of) {
                            notify::withdraw(c);
                        }
                    }
                    "CALL_CREATE" | "CALL_UPDATE" | "CALL_DELETE" => {
                        if let Some(c) = data.get("channel_id").and_then(snowflake::of) {
                            let st = self.0.store.borrow();
                            let ringing = st.calls.get(&c).is_some_and(|call| call.ringing.contains(&st.me.id));
                            notify::call(&st, c, ringing);
                        }
                    }
                    _ => {}
                }
                for ch in changes {
                    self.emit(Up::Change(ch));
                }
            }
        }
    }

    fn on_message(&self, m: &Message) {
        let me = self.me();
        if m.author.id == me {
            self.keep_unread(m.channel_id, false);
            notify::withdraw(m.channel_id);
            return;
        }
        let on_screen = self.0.viewing.get() == Some(m.channel_id) && self.0.window_active.get();
        if on_screen {
            // You're looking at it: read straight away.
            self.ack(m.channel_id, false);
            return;
        }
        let kind = self.0.store.borrow().should_notify(m);
        if crate::test_mode() {
            eprintln!("cordctrl: message in {} notifies: {kind:?}", m.channel_id);
        }
        if kind != Notify::No {
            let st = self.0.store.borrow();
            notify::message(&st, m, &kind, &self.0.rest.ep);
        }
    }

    /// The token was refused: sign in again.
    fn token_gone(&self) {
        if let Some(g) = self.0.gateway.borrow_mut().take() {
            g.stop();
        }
        account::forget();
        notify::withdraw_all();
        notify::forget_token();
        notify::sync_autostart();
        CURRENT.with(|c| c.replace(None));
        if let Some(w) = crate::ui::window::Window::current() {
            w.toast(crate::i18n::t("Discord signed you out. Sign in again."));
            w.show_main();
        }
    }

    /// Ends the session here (the token stays; used when switching).
    pub fn stop(&self) {
        if let Some(g) = self.0.gateway.borrow_mut().take() {
            g.stop();
        }
        CURRENT.with(|c| c.replace(None));
    }

    /// Signs out: Discord revokes the token, then everything about the account goes from here.
    pub async fn sign_out(&self) {
        let rest = self.0.rest.clone();
        let _ = crate::rt::run(async move { rest.logout().await }).await;
        self.stop();
        account::forget();
        notify::withdraw_all();
        notify::forget_token();
        crate::ui::composer::forget_drafts();
        crate::data::images::clear();
        prefs::update(|p| p.user_agent.clear());
        notify::sync_autostart();
    }

    // ------------------------------------------------------------------ gateway commands

    /// Tries again at once, where the next try would come after a wait.
    pub fn connect_now(&self) {
        if let Some(g) = self.0.gateway.borrow().as_ref() {
            g.check();
        }
    }

    fn send(&self, op: u8, d: serde_json::Value) {
        if let Some(g) = self.0.gateway.borrow().as_ref() {
            g.send(op, d);
        }
    }

    /// Follows a server while one of its channels is on screen (typing, member list, messages of
    /// large servers), as the web client does.
    fn subscribe_for(&self, channel: Id) {
        let Some(guild) = self.0.store.borrow().channels.get(&channel).and_then(|c| c.guild_id) else { return };
        let list_channel = {
            let st = self.0.store.borrow();
            let c = st.channels.get(&channel);
            // Threads show their parent's member list.
            c.filter(|c| c.is_thread()).and_then(|c| c.parent_id).unwrap_or(channel)
        };
        self.0.subscribed.borrow_mut().insert(guild);
        self.send(37, gateway::subscriptions(guild, Some((list_channel, 1))));
    }

    /// More of the member list (pages of 100).
    pub fn member_list_pages(&self, channel: Id, pages: u32) {
        let Some(guild) = self.0.store.borrow().channels.get(&channel).and_then(|c| c.guild_id) else { return };
        self.send(37, gateway::subscriptions(guild, Some((channel, pages))));
    }

    /// The channel on screen (None: none). Sets the page Discord sees and follows its server.
    pub fn view_channel(&self, channel: Option<Id>) {
        self.0.viewing.set(channel);
        let page = match channel {
            Some(c) => {
                let g = self.0.store.borrow().channels.get(&c).and_then(|c| c.guild_id);
                format!("/channels/{}/{c}", g.map(|g| g.to_string()).unwrap_or_else(|| "@me".into()))
            }
            None => "/channels/@me".into(),
        };
        self.0.rest.set_page(&page);
        if let Some(c) = channel {
            self.subscribe_for(c);
            notify::withdraw(c);
        }
    }

    pub fn viewing(&self) -> Option<Id> {
        self.0.viewing.get()
    }

    /// "Mark unread" was chosen (or ended: opened anew, refused).
    pub fn keep_unread(&self, channel: Id, on: bool) {
        let mut kept = self.0.kept_unread.borrow_mut();
        if on {
            kept.insert(channel);
        } else {
            kept.remove(&channel);
        }
    }

    /// Marks a channel read up to its last message (`manual`: from a button, even if not viewed or marked unread by hand).
    pub fn ack(&self, channel: Id, manual: bool) {
        if manual {
            self.keep_unread(channel, false);
        } else if self.0.kept_unread.borrow().contains(&channel) {
            notify::withdraw(channel);
            return;
        }
        let last = self.0.store.borrow_mut().mark_read(channel);
        notify::withdraw(channel);
        let Some(last) = last else { return };
        let flags = self.0.store.borrow().ack_flags(channel);
        let rest = self.0.rest.clone();
        crate::rt::spawn_local(async move {
            let _ = crate::rt::run(async move { rest.ack(channel, last, Some(flags)).await }).await;
        });
        self.emit(Up::Change(Change::Unread(channel)));
    }

    /// Every channel of a server read.
    pub fn ack_guild(&self, guild: Id) {
        let channels: Vec<Id> = {
            let st = self.0.store.borrow();
            st.guilds.get(&guild).map(|g| g.channels.iter().copied().filter(|c| st.unread(*c) || st.mention_count(*c) > 0).collect()).unwrap_or_default()
        };
        for c in channels {
            self.ack(c, true);
        }
    }

    /// You're typing in `channel` (sent at most every 8 seconds).
    pub fn typing(&self, channel: Id) {
        let now = snowflake::now_ms();
        let last = self.0.typing_sent.borrow().get(&channel).copied().unwrap_or(0);
        if now.saturating_sub(last) < 8_000 {
            return;
        }
        self.0.typing_sent.borrow_mut().insert(channel, now);
        let rest = self.0.rest.clone();
        crate::rt::spawn_local(async move {
            let _ = crate::rt::run(async move { rest.typing(channel).await }).await;
        });
    }

    /// Sent a message: the next keystroke may announce typing again.
    pub fn typing_done(&self, channel: Id) {
        self.0.typing_sent.borrow_mut().remove(&channel);
    }

    /// Asks for members not known yet (authors on screen), batched, at most once per server
    /// every 30 seconds (Discord's limit for this request).
    pub fn want_member(&self, guild: Id, user: Id) {
        {
            let mut st = self.0.store.borrow_mut();
            if st.members.contains_key(&(guild, user)) || st.asked_members.contains(&(guild, user)) {
                return;
            }
            st.asked_members.insert((guild, user));
        }
        let first = {
            let mut w = self.0.want_members.borrow_mut();
            let set = w.entry(guild).or_default();
            set.insert(user);
            set.len() == 1
        };
        if first {
            let me = self.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || me.flush_members(guild));
        }
    }

    fn flush_members(&self, guild: Id) {
        let now = snowflake::now_ms();
        let last = self.0.op8_at.borrow().get(&guild).copied().unwrap_or(0);
        if now.saturating_sub(last) < 30_000 {
            let me = self.clone();
            let wait = 30_000 - now.saturating_sub(last);
            glib::timeout_add_local_once(std::time::Duration::from_millis(wait + 50), move || me.flush_members(guild));
            return;
        }
        let ids: Vec<Id> = self.0.want_members.borrow_mut().remove(&guild).map(|s| s.into_iter().take(100).collect()).unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        self.0.op8_at.borrow_mut().insert(guild, now);
        self.send(8, gateway::request_member_ids(guild, &ids));
    }

    /// Members whose names start with `query` (mention suggestions), when allowed right now.
    pub fn search_members(&self, guild: Id, query: &str) {
        let now = snowflake::now_ms();
        let last = self.0.op8_at.borrow().get(&guild).copied().unwrap_or(0);
        if now.saturating_sub(last) < 30_000 || query.is_empty() {
            return;
        }
        self.0.op8_at.borrow_mut().insert(guild, now);
        self.send(8, gateway::request_members(guild, query, &snowflake::nonce()));
    }

    /// Sets your status (online, idle, dnd, invisible) and custom status, everywhere (settings)
    /// and for this session. Refused: the one from before is back, and `failed` gets why.
    pub fn set_status(&self, status: &str, custom: Option<proto::CustomStatus>, failed: impl FnOnce(anyhow::Error) + 'static) {
        let raw = self.0.store.borrow().settings.raw_status.clone();
        let b64 = proto::encode_status(&raw, status, custom.as_ref());
        let before = {
            let st = self.0.store.borrow();
            (st.status.clone(), st.settings.status.clone(), st.settings.custom_status.clone())
        };
        self.show_status((status.to_string(), Some(status.to_string()), custom.clone()));
        let (c, status) = (self.clone(), status.to_string());
        crate::rt::spawn_local(async move {
            let Err(e) = c.call(move |r| async move { r.settings_proto(&b64).await }).await else { return };
            if !Client::current().is_some_and(|x| Rc::ptr_eq(&x.0, &c.0)) {
                return;
            }
            // Not taken: the one from before again, unless it was changed once more meanwhile.
            let same = {
                let st = c.0.store.borrow();
                st.settings.status.as_ref() == Some(&status) && st.settings.custom_status == custom
            };
            if same {
                c.show_status(before);
            }
            failed(e);
        });
    }

    /// The status, the one in the settings and the custom one: here and for this session.
    fn show_status(&self, (status, set, custom): (String, Option<String>, Option<proto::CustomStatus>)) {
        self.0.idle.set(false);
        self.send(3, gateway::presence(&status, false, 0, custom.as_ref().map(custom_activity)));
        {
            let mut st = self.0.store.borrow_mut();
            st.status = status;
            st.settings.status = set;
            st.settings.custom_status = custom;
        }
        self.emit(Up::Change(Change::Settings));
    }

    /// The window was shown or hidden, or got or lost focus.
    pub fn window_state(&self, visible: bool, active: bool) {
        self.0.window_active.set(visible && active);
        if visible {
            self.0.hidden_at.set(None);
            if self.0.idle.replace(false) {
                self.presence_now(false);
            }
            if active {
                if let Some(c) = self.0.viewing.get() {
                    self.ack(c, false);
                }
            }
            return;
        }
        if self.0.hidden_at.get().is_none() {
            self.0.hidden_at.set(Some(snowflake::now_ms()));
            // Away for 10 minutes: idle, as the web client reports it.
            let weak = Rc::downgrade(&self.0);
            glib::timeout_add_seconds_local_once(600, move || {
                let Some(i) = weak.upgrade() else { return };
                let c = Client(i);
                if c.0.hidden_at.get().is_some_and(|t| snowflake::now_ms() - t >= 599_000) && !c.0.idle.get() {
                    c.0.idle.set(true);
                    c.presence_now(true);
                }
            });
            // Messages of channels off screen go from memory.
            let keep: Vec<Id> = self.0.viewing.get().into_iter().collect();
            self.0.store.borrow_mut().trim_messages(&keep);
        }
    }

    /// A custom status with an end: goes from the You page and from this session when it ends.
    fn watch_status_end(&self) {
        if let Some(s) = self.0.status_end.take() {
            s.remove();
        }
        let now = snowflake::now_ms();
        let end = self.0.store.borrow().settings.custom_now(now).map(|c| c.expires_at_ms).filter(|e| *e != 0);
        let Some(end) = end else { return };
        // (A minute at a time at most: the clock of a phone that sleeps stands still here.)
        let wait = (end - now + 100).min(60_000);
        let weak = Rc::downgrade(&self.0);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(wait), move || {
            let Some(c) = weak.upgrade().map(Client) else { return };
            c.0.status_end.take();
            if snowflake::now_ms() < end {
                return c.watch_status_end();
            }
            let own = c.0.store.borrow().settings.status.clone().unwrap_or_else(|| "online".into());
            let (status, away) = gateway::shown(&own, c.0.idle.get());
            c.send(3, gateway::presence(status, away, if away { snowflake::now_ms() } else { 0 }, None));
            c.emit(Up::Change(Change::Settings));
        });
        self.0.status_end.replace(Some(id));
    }

    fn presence_now(&self, idle: bool) {
        let (status, custom) = {
            let st = self.0.store.borrow();
            (st.settings.status.clone().unwrap_or_else(|| "online".into()), st.settings.custom_now(snowflake::now_ms()).cloned())
        };
        if status != "online" {
            return;
        }
        let since = if idle { snowflake::now_ms() } else { 0 };
        self.send(3, gateway::presence(if idle { "idle" } else { "online" }, idle, since, custom.as_ref().map(custom_activity)));
    }

    /// Runs a REST call on Tokio and returns its result to the main loop.
    pub async fn call<T, F, Fut>(&self, f: F) -> anyhow::Result<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Rest>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = cordcore::discord::rest::Result<T>> + Send + 'static,
    {
        let rest = self.0.rest.clone();
        crate::rt::run(async move { f(rest).await.map_err(anyhow::Error::from) }).await
    }
}

/// Your custom status as the presence activity Discord expects.
fn custom_activity(c: &proto::CustomStatus) -> serde_json::Value {
    let mut a = json!({ "name": "Custom Status", "type": 4, "state": c.text });
    if !c.emoji_name.is_empty() || c.emoji_id != 0 {
        a["emoji"] = json!({ "name": c.emoji_name, "id": if c.emoji_id != 0 { json!(c.emoji_id.to_string()) } else { serde_json::Value::Null }, "animated": false });
    }
    a
}
