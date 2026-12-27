// SPDX-License-Identifier: GPL-3.0-only
//! Everything the Gateway tells CordCtrl, kept up to date: servers with their channels, roles and
//! emoji; DMs; users, members and presences; read states (unread and mention counts) and your
//! notification settings, worked out the way Discord's clients do; recent messages of the channels
//! you opened; typing; member lists; calls. Pure data: the app applies events and redraws what the
//! returned changes name.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::api::Unsent;
use super::markdown::Names;
use super::model::*;
use super::perms;
use super::proto;
use super::snowflake::{self, Id};

/// How many messages a channel keeps in memory.
pub const KEEP: usize = 300;

#[derive(Clone, Debug, Default)]
pub struct Guild {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    pub owner_id: Option<Id>,
    /// The server's default notification level (0 all, 1 mentions).
    pub default_notifications: u8,
    pub joined_at: Option<String>,
    pub member_count: u64,
    pub large: bool,
    pub unavailable: bool,
    pub channels: Vec<Id>,
    pub roles: Vec<Role>,
    pub emojis: Vec<Emoji>,
    pub stickers: Vec<StickerItem>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MsgChange {
    New(Id),
    Edit(Id),
    Delete(Id),
    Reactions(Id),
    /// Many at once (bulk delete, poll votes…): redraw the list.
    Many,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A new READY: everything.
    Everything,
    /// The server list (joined, left, renamed, folders).
    Guilds,
    /// A server's channels, roles or emoji.
    Guild(Id),
    /// One channel's details (name, topic…).
    Channel(Id),
    /// The DM list.
    Private,
    Messages(Id, MsgChange),
    /// A channel's unread or mention count.
    Unread(Id),
    Typing(Id),
    Presence(Id),
    User(Id),
    MemberList(Id),
    /// Members came in (names and colours of authors can be shown now).
    Members(Id),
    /// Your settings (status, folders, notification settings).
    Settings,
    Relationships,
    /// A call in a DM started, changed or ended.
    Call(Id),
    Voice(Option<Id>),
    /// A slash command failed or needs a reply only you see.
    Interaction(String),
}

#[derive(Clone, Debug, Default)]
pub struct ChannelMessages {
    /// Oldest first.
    pub list: Vec<Message>,
    /// There are older messages than the first one here.
    pub more_before: bool,
    /// The newest messages are here (not a window around an older one).
    pub at_latest: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListItem {
    Group { id: String, count: u32 },
    Member(Id),
}

#[derive(Clone, Debug, Default)]
pub struct MemberList {
    pub guild: Id,
    pub id: String,
    pub member_count: u32,
    pub online_count: u32,
    pub items: Vec<Option<ListItem>>,
}

#[derive(Clone, Debug, Default)]
pub struct Call {
    pub channel: Id,
    pub ringing: Vec<Id>,
    pub message_id: Option<Id>,
}

/// One section of a server's channel list.
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub category: Option<Channel>,
    pub channels: Vec<Channel>,
}

/// A server or a folder of servers in the server list.
#[derive(Clone, Debug)]
pub enum GuildEntry {
    Guild(Id),
    Folder { id: i64, name: Option<String>, color: Option<u32>, guilds: Vec<Id> },
}

/// Why a message notifies (or not).
#[derive(Clone, Debug, PartialEq)]
pub enum Notify {
    No,
    Message,
    Mention,
}

#[derive(Default)]
pub struct Store {
    pub me: User,
    pub session_id: String,
    pub guilds: HashMap<Id, Guild>,
    pub guild_order: Vec<Id>,
    pub channels: HashMap<Id, Channel>,
    pub private: Vec<Id>,
    pub users: HashMap<Id, User>,
    pub members: HashMap<(Id, Id), Member>,
    pub presences: HashMap<Id, Presence>,
    pub read_states: HashMap<Id, ReadState>,
    pub guild_settings: HashMap<Option<Id>, UserGuildSettings>,
    pub settings: proto::Settings,
    pub relationships: HashMap<Id, Relationship>,
    pub messages: HashMap<Id, ChannelMessages>,
    /// Messages of ours that couldn't be sent, by nonce: whole, so they can be sent again as they were.
    pub unsent: HashMap<String, std::sync::Arc<Unsent>>,
    pub typing: HashMap<Id, Vec<(Id, u64)>>,
    pub voice: HashMap<Id, Vec<VoiceState>>,
    pub member_list: Option<MemberList>,
    pub calls: HashMap<Id, Call>,
    /// Your status from your other sessions (the one Discord shows).
    pub status: String,
    /// Members asked for (op 8) and not answered yet.
    pub asked_members: HashSet<(Id, Id)>,
    pub ready: bool,
}

fn get<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
    serde_json::from_value(v.clone()).ok()
}

fn arr(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// A versioned list ({entries, partial, version}) or a plain one.
fn entries(v: &Value) -> Vec<Value> {
    match v.get("entries") {
        Some(e) => arr(e),
        None => arr(v),
    }
}

fn id_of(v: &Value, key: &str) -> Option<Id> {
    v.get(key).and_then(snowflake::of)
}

/// Whether a mute (with its optional end time) is still on.
pub fn mute_active(muted: bool, cfg: &Option<MuteConfig>, now_ms: i64) -> bool {
    if !muted {
        return false;
    }
    match cfg.as_ref().and_then(|c| c.end_time.as_deref()).and_then(parse_time_ms) {
        Some(end) => end > now_ms,
        None => true,
    }
}

/// Those of `pending` that aren't among `fetched` yet; the others did arrive. The history doesn't always carry the nonce:
/// then it is a message of ours with the same text, made after we sent it (the clocks may differ a minute). By the text goes
/// only what may have arrived: not one known as not sent, nor one that is only a file.
fn still_waiting(me: Id, pending: Vec<Message>, fetched: &[Message], unsent: &mut HashMap<String, std::sync::Arc<Unsent>>) -> Vec<Message> {
    let mut mine: Vec<&Message> = fetched.iter().filter(|m| m.author.id == me).collect();
    mine.sort_by_key(|m| m.id);
    pending
        .into_iter()
        .filter(|p| {
            let Some(nonce) = p.nonce_str() else { return true };
            let text = p.content.trim();
            let by_text = !text.is_empty() && unsent.get(&nonce).is_none_or(|u| u.maybe);
            let at = mine.iter().position(|m| m.nonce_str().as_ref() == Some(&nonce)).or_else(|| mine.iter().position(|m| by_text && m.nonce_str().is_none() && m.content.trim() == text && m.time_ms() + 60_000 >= p.time_ms()));
            // (Each fetched one stands for one of ours.)
            let Some(at) = at else { return true };
            mine.remove(at);
            unsent.remove(&nonce);
            false
        })
        .collect()
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn me(&self) -> Id {
        self.me.id
    }

    // ------------------------------------------------------------------ READY

    fn add_guild(&mut self, g: &Value) -> Id {
        let id = id_of(g, "id").unwrap_or(0);
        let props = g.get("properties").unwrap_or(g);
        let mut guild = Guild {
            id,
            name: props.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
            icon: props.get("icon").and_then(|v| v.as_str()).map(str::to_string),
            owner_id: id_of(props, "owner_id"),
            default_notifications: props.get("default_message_notifications").and_then(|v| v.as_u64()).unwrap_or(0) as u8,
            description: props.get("description").and_then(|v| v.as_str()).map(str::to_string),
            joined_at: g.get("joined_at").and_then(|v| v.as_str()).map(str::to_string),
            member_count: g.get("member_count").and_then(|v| v.as_u64()).unwrap_or(0),
            large: g.get("large").and_then(|v| v.as_bool()).unwrap_or(false),
            unavailable: g.get("unavailable").and_then(|v| v.as_bool()).unwrap_or(false),
            roles: get(g.get("roles").unwrap_or(&Value::Null)).unwrap_or_default(),
            emojis: get(g.get("emojis").unwrap_or(&Value::Null)).unwrap_or_default(),
            stickers: get(g.get("stickers").unwrap_or(&Value::Null)).unwrap_or_default(),
            channels: vec![],
        };
        if let Some(old) = self.guilds.get(&id) {
            if guild.name.is_empty() {
                guild.name = old.name.clone();
            }
        }
        for key in ["channels", "threads"] {
            for c in arr(g.get(key).unwrap_or(&Value::Null)) {
                if let Some(mut ch) = get::<Channel>(&c) {
                    ch.guild_id = Some(id);
                    guild.channels.push(ch.id);
                    self.channels.insert(ch.id, ch);
                }
            }
        }
        for m in arr(g.get("members").unwrap_or(&Value::Null)) {
            self.add_member(id, &m);
        }
        for p in arr(g.get("presences").unwrap_or(&Value::Null)) {
            self.add_presence(&p);
        }
        for v in arr(g.get("voice_states").unwrap_or(&Value::Null)) {
            if let Some(vs) = get::<VoiceState>(&v) {
                self.voice.entry(id).or_default().push(vs);
            }
        }
        self.guilds.insert(id, guild);
        if !self.guild_order.contains(&id) {
            self.guild_order.push(id);
        }
        id
    }

    fn add_member(&mut self, guild: Id, m: &Value) {
        let Some(mut mem) = get::<Member>(m) else { return };
        if let Some(u) = mem.user.take() {
            mem.user_id = Some(u.id);
            self.users.insert(u.id, u);
        }
        let uid = mem.id();
        if uid != 0 {
            self.asked_members.remove(&(guild, uid));
            self.members.insert((guild, uid), mem);
        }
    }

    fn add_presence(&mut self, p: &Value) {
        let uid = p.get("user").and_then(|u| id_of(u, "id")).or_else(|| id_of(p, "user_id"));
        if let (Some(uid), Some(pr)) = (uid, get::<Presence>(p)) {
            if let Some(u) = p.get("user").filter(|u| u.get("username").is_some()).and_then(get::<User>) {
                self.users.insert(u.id, u);
            }
            self.presences.insert(uid, pr);
        }
    }

    fn add_private(&mut self, c: &Value) {
        let Some(mut ch) = get::<Channel>(c) else { return };
        for u in ch.recipients.drain(..) {
            if !ch.recipient_ids.contains(&u.id) {
                ch.recipient_ids.push(u.id);
            }
            self.users.insert(u.id, u);
        }
        if !self.private.contains(&ch.id) {
            self.private.push(ch.id);
        }
        self.channels.insert(ch.id, ch);
    }

    pub fn ready(&mut self, d: &Value) {
        let old = std::mem::take(self);
        self.me = get(&d["user"]).unwrap_or_default();
        // (What isn't on Discord yet is known only here.)
        if old.me.id == self.me.id {
            self.messages = old.messages;
            self.trim_messages(&[]);
            self.unsent = old.unsent;
        }
        self.users.insert(self.me.id, self.me.clone());
        self.session_id = d.get("session_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        for u in arr(&d["users"]) {
            if let Some(u) = get::<User>(&u) {
                self.users.insert(u.id, u);
            }
        }
        let guilds = arr(&d["guilds"]);
        let mut order = vec![];
        for g in &guilds {
            order.push(self.add_guild(g));
        }
        for (i, list) in arr(&d["merged_members"]).iter().enumerate() {
            if let Some(gid) = order.get(i) {
                for m in arr(list) {
                    self.add_member(*gid, &m);
                }
            }
        }
        for c in arr(&d["private_channels"]) {
            self.add_private(&c);
        }
        for rs in entries(&d["read_state"]) {
            if let Some(r) = get::<ReadState>(&rs) {
                if r.read_state_type == 0 {
                    self.read_states.insert(r.id, r);
                }
            }
        }
        for s in entries(&d["user_guild_settings"]) {
            if let Some(s) = get::<UserGuildSettings>(&s) {
                self.guild_settings.insert(s.guild_id, s);
            }
        }
        if let Some(p) = d.get("user_settings_proto").and_then(|v| v.as_str()) {
            self.settings = proto::decode_b64(p).unwrap_or_default();
        }
        for r in arr(&d["relationships"]) {
            if let Some(mut rel) = get::<Relationship>(&r) {
                if let Some(u) = rel.user.take() {
                    rel.user_id = Some(u.id);
                    self.users.insert(u.id, u);
                }
                self.relationships.insert(rel.id, rel);
            }
        }
        for p in arr(&d["presences"]) {
            self.add_presence(&p);
        }
        if let Some(mp) = d.get("merged_presences") {
            self.merged_presences(mp);
        }
        self.status = self.settings.status.clone().unwrap_or_else(|| "online".into());
        for s in arr(&d["sessions"]) {
            if s.get("session_id").and_then(|v| v.as_str()) == Some("all") {
                if let Some(st) = s.get("status").and_then(|v| v.as_str()) {
                    self.status = st.to_string();
                }
            }
        }
        self.ready = true;
    }

    fn merged_presences(&mut self, mp: &Value) {
        for p in arr(&mp["friends"]) {
            self.add_presence(&p);
        }
        for list in arr(&mp["guilds"]) {
            for p in arr(&list) {
                self.add_presence(&p);
            }
        }
    }

    pub fn ready_supplemental(&mut self, d: &Value) {
        let order: Vec<Id> = arr(&d["guilds"]).iter().filter_map(|g| id_of(g, "id")).collect();
        for (i, g) in arr(&d["guilds"]).iter().enumerate() {
            if let Some(gid) = order.get(i) {
                let list: Vec<VoiceState> = arr(&g["voice_states"]).iter().filter_map(get).collect();
                if !list.is_empty() {
                    self.voice.insert(*gid, list);
                }
            }
        }
        for (i, list) in arr(&d["merged_members"]).iter().enumerate() {
            if let Some(gid) = order.get(i) {
                for m in arr(list) {
                    self.add_member(*gid, &m);
                }
            }
        }
        if let Some(mp) = d.get("merged_presences") {
            self.merged_presences(mp);
        }
        for c in arr(&d["lazy_private_channels"]) {
            self.add_private(&c);
        }
    }

    // ------------------------------------------------------------------ events

    /// Applies a Gateway event; returns what changed.
    pub fn apply(&mut self, name: &str, d: &Value) -> Vec<Change> {
        let now = snowflake::now_ms();
        match name {
            "READY" => {
                self.ready(d);
                vec![Change::Everything]
            }
            "READY_SUPPLEMENTAL" => {
                self.ready_supplemental(d);
                vec![Change::Everything]
            }
            "MESSAGE_CREATE" => self.message_create(d),
            "MESSAGE_UPDATE" => self.message_update(d),
            "MESSAGE_DELETE" => {
                let (Some(c), Some(m)) = (id_of(d, "channel_id"), id_of(d, "id")) else { return vec![] };
                if let Some(cm) = self.messages.get_mut(&c) {
                    cm.list.retain(|x| x.id != m);
                }
                vec![Change::Messages(c, MsgChange::Delete(m))]
            }
            "MESSAGE_DELETE_BULK" => {
                let Some(c) = id_of(d, "channel_id") else { return vec![] };
                let ids: HashSet<Id> = arr(&d["ids"]).iter().filter_map(snowflake::of).collect();
                if let Some(cm) = self.messages.get_mut(&c) {
                    cm.list.retain(|x| !ids.contains(&x.id));
                }
                vec![Change::Messages(c, MsgChange::Many)]
            }
            "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => {
                let (Some(c), Some(m), Some(u)) = (id_of(d, "channel_id"), id_of(d, "message_id"), id_of(d, "user_id")) else { return vec![] };
                let emoji: Emoji = get(&d["emoji"]).unwrap_or_default();
                if let Some(mem) = d.get("member") {
                    if let Some(g) = id_of(d, "guild_id") {
                        self.add_member(g, mem);
                    }
                }
                let me = u == self.me.id;
                self.react(c, m, &emoji, if name == "MESSAGE_REACTION_ADD" { 1 } else { -1 }, me);
                vec![Change::Messages(c, MsgChange::Reactions(m))]
            }
            "MESSAGE_REACTION_ADD_MANY" => {
                let (Some(c), Some(m)) = (id_of(d, "channel_id"), id_of(d, "message_id")) else { return vec![] };
                for r in arr(&d["reactions"]) {
                    let emoji: Emoji = get(&r["emoji"]).unwrap_or_default();
                    for u in arr(&r["users"]).iter().filter_map(snowflake::of) {
                        let me = u == self.me.id;
                        self.react(c, m, &emoji, 1, me);
                    }
                }
                vec![Change::Messages(c, MsgChange::Reactions(m))]
            }
            "MESSAGE_REACTION_REMOVE_ALL" | "MESSAGE_REACTION_REMOVE_EMOJI" => {
                let (Some(c), Some(m)) = (id_of(d, "channel_id"), id_of(d, "message_id")) else { return vec![] };
                let emoji: Option<Emoji> = d.get("emoji").and_then(get);
                if let Some(msg) = self.message_mut(c, m) {
                    match emoji {
                        Some(e) => msg.reactions.retain(|r| !r.emoji.same(&e)),
                        None => msg.reactions.clear(),
                    }
                }
                vec![Change::Messages(c, MsgChange::Reactions(m))]
            }
            "MESSAGE_POLL_VOTE_ADD" | "MESSAGE_POLL_VOTE_REMOVE" => {
                let (Some(c), Some(m)) = (id_of(d, "channel_id"), id_of(d, "message_id")) else { return vec![] };
                let answer = d.get("answer_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let me = id_of(d, "user_id") == Some(self.me.id);
                let add = name.ends_with("ADD");
                if let Some(poll) = self.message_mut(c, m).and_then(|x| x.poll.as_mut()) {
                    let res = poll.results.get_or_insert_with(Default::default);
                    match res.answer_counts.iter_mut().find(|a| a.id == answer) {
                        Some(a) => {
                            a.count = if add { a.count + 1 } else { a.count.saturating_sub(1) };
                            if me {
                                a.me_voted = add;
                            }
                        }
                        None if add => res.answer_counts.push(PollCount { id: answer, count: 1, me_voted: me }),
                        None => {}
                    }
                }
                vec![Change::Messages(c, MsgChange::Edit(m))]
            }
            "MESSAGE_ACK" => {
                let Some(c) = id_of(d, "channel_id") else { return vec![] };
                let rs = self.read_states.entry(c).or_insert_with(|| ReadState { id: c, ..Default::default() });
                rs.last_message_id = id_of(d, "message_id");
                rs.mention_count = d.get("mention_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                vec![Change::Unread(c)]
            }
            "CHANNEL_PINS_ACK" => vec![],
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE" | "THREAD_UPDATE" => {
                let Some(ch) = get::<Channel>(d) else { return vec![] };
                if ch.is_private() {
                    self.add_private(d);
                    return vec![Change::Private, Change::Channel(ch.id)];
                }
                let gid = ch.guild_id;
                let id = ch.id;
                if let Some(g) = gid.and_then(|g| self.guilds.get_mut(&g)) {
                    if !g.channels.contains(&id) {
                        g.channels.push(id);
                    }
                }
                let keep_last = self.channels.get(&id).and_then(|c| c.last_message_id);
                let mut ch = ch;
                if ch.last_message_id.is_none() {
                    ch.last_message_id = keep_last;
                }
                self.channels.insert(id, ch);
                vec![Change::Channel(id), Change::Guild(gid.unwrap_or(0))]
            }
            "CHANNEL_DELETE" | "THREAD_DELETE" => {
                let Some(id) = id_of(d, "id") else { return vec![] };
                let gid = id_of(d, "guild_id");
                self.channels.remove(&id);
                self.forget(id);
                self.private.retain(|c| *c != id);
                if let Some(g) = gid.and_then(|g| self.guilds.get_mut(&g)) {
                    g.channels.retain(|c| *c != id);
                }
                vec![Change::Channel(id), Change::Guild(gid.unwrap_or(0)), Change::Private]
            }
            "THREAD_LIST_SYNC" => {
                let Some(gid) = id_of(d, "guild_id") else { return vec![] };
                for t in arr(&d["threads"]) {
                    if let Some(mut ch) = get::<Channel>(&t) {
                        ch.guild_id = Some(gid);
                        if let Some(g) = self.guilds.get_mut(&gid) {
                            if !g.channels.contains(&ch.id) {
                                g.channels.push(ch.id);
                            }
                        }
                        self.channels.insert(ch.id, ch);
                    }
                }
                vec![Change::Guild(gid)]
            }
            "CHANNEL_RECIPIENT_ADD" | "CHANNEL_RECIPIENT_REMOVE" => {
                let Some(c) = id_of(d, "channel_id") else { return vec![] };
                let user: Option<User> = d.get("user").and_then(get);
                if let (Some(u), Some(ch)) = (user, self.channels.get_mut(&c)) {
                    if name.ends_with("ADD") {
                        if !ch.recipient_ids.contains(&u.id) {
                            ch.recipient_ids.push(u.id);
                        }
                        self.users.insert(u.id, u);
                    } else {
                        ch.recipient_ids.retain(|x| *x != u.id);
                    }
                }
                vec![Change::Channel(c), Change::Private]
            }
            "GUILD_CREATE" => {
                let id = self.add_guild(d);
                vec![Change::Guilds, Change::Guild(id)]
            }
            "GUILD_UPDATE" => {
                let Some(id) = id_of(d, "id").or_else(|| id_of(d, "guild_id")) else { return vec![] };
                if let Some(g) = self.guilds.get_mut(&id) {
                    if let Some(n) = d.get("name").and_then(|v| v.as_str()) {
                        g.name = n.to_string();
                    }
                    if d.get("icon").is_some() {
                        g.icon = d.get("icon").and_then(|v| v.as_str()).map(str::to_string);
                    }
                    if let Some(r) = d.get("roles").and_then(get) {
                        g.roles = r;
                    }
                    if let Some(n) = d.get("default_message_notifications").and_then(|v| v.as_u64()) {
                        g.default_notifications = n as u8;
                    }
                    g.owner_id = id_of(d, "owner_id").or(g.owner_id);
                }
                vec![Change::Guilds, Change::Guild(id)]
            }
            "GUILD_DELETE" => {
                let Some(id) = id_of(d, "id") else { return vec![] };
                if d.get("unavailable").and_then(|v| v.as_bool()) == Some(true) {
                    if let Some(g) = self.guilds.get_mut(&id) {
                        g.unavailable = true;
                    }
                } else if let Some(g) = self.guilds.remove(&id) {
                    for c in g.channels {
                        self.channels.remove(&c);
                        self.forget(c);
                    }
                    self.guild_order.retain(|x| *x != id);
                }
                vec![Change::Guilds]
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
                let Some(gid) = id_of(d, "guild_id") else { return vec![] };
                if let (Some(role), Some(g)) = (d.get("role").and_then(get::<Role>), self.guilds.get_mut(&gid)) {
                    g.roles.retain(|r| r.id != role.id);
                    g.roles.push(role);
                }
                vec![Change::Guild(gid), Change::Members(gid)]
            }
            "GUILD_ROLE_DELETE" => {
                let (Some(gid), Some(rid)) = (id_of(d, "guild_id"), id_of(d, "role_id")) else { return vec![] };
                if let Some(g) = self.guilds.get_mut(&gid) {
                    g.roles.retain(|r| r.id != rid);
                }
                vec![Change::Guild(gid)]
            }
            "GUILD_EMOJIS_UPDATE" => {
                let Some(gid) = id_of(d, "guild_id") else { return vec![] };
                if let (Some(e), Some(g)) = (d.get("emojis").and_then(get), self.guilds.get_mut(&gid)) {
                    g.emojis = e;
                }
                vec![Change::Guild(gid)]
            }
            "GUILD_STICKERS_UPDATE" => {
                let Some(gid) = id_of(d, "guild_id") else { return vec![] };
                if let (Some(s), Some(g)) = (d.get("stickers").and_then(get), self.guilds.get_mut(&gid)) {
                    g.stickers = s;
                }
                vec![Change::Guild(gid)]
            }
            "GUILD_MEMBER_UPDATE" | "GUILD_MEMBER_ADD" => {
                let Some(gid) = id_of(d, "guild_id") else { return vec![] };
                self.add_member(gid, d);
                let me = d.get("user").and_then(|u| id_of(u, "id")) == Some(self.me.id);
                let mut ch = vec![Change::Members(gid)];
                if me {
                    ch.push(Change::Guild(gid));
                }
                ch
            }
            "GUILD_MEMBERS_CHUNK" => {
                let Some(gid) = id_of(d, "guild_id") else { return vec![] };
                for m in arr(&d["members"]) {
                    self.add_member(gid, &m);
                }
                for p in arr(&d["presences"]) {
                    self.add_presence(&p);
                }
                for nf in arr(&d["not_found"]).iter().filter_map(snowflake::of) {
                    self.asked_members.remove(&(gid, nf));
                }
                vec![Change::Members(gid)]
            }
            "GUILD_MEMBER_LIST_UPDATE" => self.member_list_update(d),
            "PRESENCE_UPDATE" => {
                let uid = d.get("user").and_then(|u| id_of(u, "id"));
                self.add_presence(d);
                uid.map(|u| vec![Change::Presence(u)]).unwrap_or_default()
            }
            "TYPING_START" => {
                let (Some(c), Some(u)) = (id_of(d, "channel_id"), id_of(d, "user_id")) else { return vec![] };
                if let (Some(g), Some(m)) = (id_of(d, "guild_id"), d.get("member")) {
                    self.add_member(g, m);
                }
                if u == self.me.id {
                    return vec![];
                }
                let list = self.typing.entry(c).or_default();
                list.retain(|(x, until)| *x != u && *until > now);
                list.push((u, now + 10_000));
                vec![Change::Typing(c)]
            }
            "USER_GUILD_SETTINGS_UPDATE" => {
                if let Some(s) = get::<UserGuildSettings>(d) {
                    self.guild_settings.insert(s.guild_id, s);
                }
                vec![Change::Settings, Change::Guilds]
            }
            "USER_SETTINGS_PROTO_UPDATE" => {
                let s = &d["settings"];
                if s.get("type").and_then(|t| t.as_u64()) == Some(1) {
                    if let Some(p) = s.get("proto").and_then(|v| v.as_str()).and_then(proto::decode_b64) {
                        let partial = d.get("partial").and_then(|v| v.as_bool()).unwrap_or(false);
                        if partial {
                            if !p.folders.is_empty() {
                                self.settings.folders = p.folders;
                            }
                            if !p.raw_status.is_empty() {
                                self.settings.status = p.status;
                                self.settings.custom_status = p.custom_status;
                                self.settings.raw_status = p.raw_status;
                            }
                        } else {
                            self.settings = p;
                        }
                        if let Some(st) = &self.settings.status {
                            self.status = st.clone();
                        }
                    }
                }
                vec![Change::Settings, Change::Guilds]
            }
            "SESSIONS_REPLACE" => {
                for s in arr(d) {
                    if s.get("session_id").and_then(|v| v.as_str()) == Some("all") {
                        if let Some(st) = s.get("status").and_then(|v| v.as_str()) {
                            self.status = st.to_string();
                        }
                    }
                }
                vec![Change::Settings]
            }
            "USER_UPDATE" => {
                if let Some(u) = get::<User>(d) {
                    if u.id == self.me.id {
                        self.me = u.clone();
                    }
                    let id = u.id;
                    self.users.insert(id, u);
                    return vec![Change::User(id), Change::Settings];
                }
                vec![]
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                if let Some(mut rel) = get::<Relationship>(d) {
                    if let Some(u) = rel.user.take() {
                        rel.user_id = Some(u.id);
                        self.users.insert(u.id, u);
                    }
                    self.relationships.insert(rel.id, rel);
                }
                vec![Change::Relationships]
            }
            "RELATIONSHIP_REMOVE" => {
                if let Some(id) = id_of(d, "id") {
                    self.relationships.remove(&id);
                }
                vec![Change::Relationships]
            }
            "PASSIVE_UPDATE_V2" | "PASSIVE_UPDATE_V1" | "CHANNEL_UNREAD_UPDATE" => {
                let mut out = vec![];
                let key = if name == "PASSIVE_UPDATE_V2" { "updated_channels" } else if name == "PASSIVE_UPDATE_V1" { "channels" } else { "channel_unread_updates" };
                for c in arr(&d[key]) {
                    if let Some(id) = id_of(&c, "id") {
                        if let Some(ch) = self.channels.get_mut(&id) {
                            ch.last_message_id = id_of(&c, "last_message_id").or(ch.last_message_id);
                            if let Some(p) = c.get("last_pin_timestamp").and_then(|v| v.as_str()) {
                                ch.last_pin_timestamp = Some(p.to_string());
                            }
                            out.push(Change::Unread(id));
                        }
                    }
                }
                if let Some(gid) = id_of(d, "guild_id") {
                    let vs = self.voice.entry(gid).or_default();
                    let removed: Vec<Id> = arr(&d["removed_voice_states"]).iter().filter_map(snowflake::of).collect();
                    vs.retain(|v| !removed.contains(&v.user_id));
                    for v in arr(&d["updated_voice_states"]).iter().chain(arr(&d["voice_states"]).iter()) {
                        if let Some(v) = get::<VoiceState>(v) {
                            vs.retain(|x| x.user_id != v.user_id);
                            if v.channel_id.is_some() {
                                vs.push(v);
                            }
                        }
                    }
                    for m in arr(&d["updated_members"]).iter().chain(arr(&d["members"]).iter()) {
                        self.add_member(gid, m);
                    }
                    out.push(Change::Voice(Some(gid)));
                }
                out
            }
            "VOICE_STATE_UPDATE" => {
                let Some(v) = get::<VoiceState>(d) else { return vec![] };
                if let (Some(g), Some(m)) = (v.guild_id, d.get("member")) {
                    self.add_member(g, m);
                }
                let key = v.guild_id.unwrap_or(0);
                let vs = self.voice.entry(key).or_default();
                vs.retain(|x| x.user_id != v.user_id || (v.guild_id.is_none() && x.channel_id != v.channel_id && v.channel_id.is_some()));
                if v.channel_id.is_some() {
                    vs.push(v.clone());
                }
                vec![Change::Voice(v.guild_id)]
            }
            "CALL_CREATE" | "CALL_UPDATE" => {
                let Some(c) = id_of(d, "channel_id") else { return vec![] };
                let ringing: Vec<Id> = arr(&d["ringing"]).iter().filter_map(snowflake::of).collect();
                self.calls.insert(c, Call { channel: c, ringing, message_id: id_of(d, "message_id") });
                for v in arr(&d["voice_states"]) {
                    if let Some(v) = get::<VoiceState>(&v) {
                        let vs = self.voice.entry(0).or_default();
                        vs.retain(|x| x.user_id != v.user_id);
                        vs.push(v);
                    }
                }
                vec![Change::Call(c)]
            }
            "CALL_DELETE" => {
                let Some(c) = id_of(d, "channel_id") else { return vec![] };
                self.calls.remove(&c);
                if let Some(vs) = self.voice.get_mut(&0) {
                    vs.retain(|v| v.channel_id != Some(c));
                }
                vec![Change::Call(c)]
            }
            "INTERACTION_FAILURE" => vec![Change::Interaction("failed".into())],
            "INTERACTION_SUCCESS" | "INTERACTION_CREATE" => vec![],
            _ => vec![],
        }
    }

    fn message_mut(&mut self, c: Id, m: Id) -> Option<&mut Message> {
        self.messages.get_mut(&c)?.list.iter_mut().find(|x| x.id == m)
    }

    fn react(&mut self, c: Id, m: Id, emoji: &Emoji, delta: i32, me: bool) {
        let Some(msg) = self.message_mut(c, m) else { return };
        match msg.reactions.iter_mut().position(|r| r.emoji.same(emoji)) {
            Some(i) => {
                let r = &mut msg.reactions[i];
                r.count = (r.count as i64 + delta as i64).max(0) as u32;
                r.count_details.normal = (r.count_details.normal as i64 + delta as i64).max(0) as u32;
                if me {
                    r.me = delta > 0;
                }
                if r.count == 0 {
                    msg.reactions.remove(i);
                }
            }
            None if delta > 0 => msg.reactions.push(Reaction { count: 1, count_details: ReactionCounts { burst: 0, normal: 1 }, me, me_burst: false, emoji: emoji.clone() }),
            None => {}
        }
    }

    fn message_create(&mut self, d: &Value) -> Vec<Change> {
        let Some(mut m) = get::<Message>(d) else { return vec![] };
        let c = m.channel_id;
        let gid = m.guild_id.or_else(|| self.channels.get(&c).and_then(|ch| ch.guild_id));
        m.guild_id = gid;
        if let (Some(g), Some(mem)) = (gid, d.get("member")) {
            let mut mv = mem.clone();
            mv["user"] = d["author"].clone();
            self.add_member(g, &mv);
        }
        if m.author.id != 0 && !m.author.username.is_empty() && m.webhook_id.is_none() {
            self.users.insert(m.author.id, m.author.clone());
        }
        for u in &m.mentions {
            self.users.insert(u.id, u.clone());
        }
        let mut changes = vec![];
        if let Some(ch) = self.channels.get_mut(&c) {
            ch.last_message_id = Some(m.id);
            if ch.is_private() {
                // The DM moves to the top of the list.
                if let Some(pos) = self.private.iter().position(|x| *x == c) {
                    self.private.remove(pos);
                }
                self.private.insert(0, c);
                changes.push(Change::Private);
            }
        } else if gid.is_none() {
            // A DM that wasn't known (someone wrote first): its details come with CHANNEL_CREATE.
            changes.push(Change::Private);
        }
        if m.author.id == self.me.id {
            let rs = self.read_states.entry(c).or_insert_with(|| ReadState { id: c, ..Default::default() });
            rs.last_message_id = Some(m.id);
            rs.mention_count = 0;
        } else if !self.blocked(m.author.id) && self.counts_as_mention(&m) {
            let rs = self.read_states.entry(c).or_insert_with(|| ReadState { id: c, ..Default::default() });
            rs.mention_count += 1;
        }
        if let Some(t) = self.typing.get_mut(&c) {
            t.retain(|(u, _)| *u != m.author.id);
        }
        let id = m.id;
        let mut known = false;
        if let Some(cm) = self.messages.get_mut(&c) {
            // Our own message comes back with the nonce: it replaces the one being sent.
            let before = cm.list.len();
            if let Some(n) = m.nonce_str() {
                cm.list.retain(|x| !(x.id == 0 && x.nonce_str().as_deref() == Some(n.as_str())));
                self.unsent.remove(&n);
            }
            if !cm.at_latest && cm.list.len() < before {
                changes.push(Change::Messages(c, MsgChange::Many));
            }
            if cm.at_latest {
                if !cm.list.iter().any(|x| x.id == id) {
                    cm.list.push(m);
                    cm.list.sort_by_key(|x| if x.id == 0 { u64::MAX } else { x.id });
                    if cm.list.len() > KEEP {
                        let drop = cm.list.len() - KEEP;
                        cm.list.drain(..drop);
                        cm.more_before = true;
                    }
                }
                known = true;
            }
        }
        changes.push(Change::Unread(c));
        if known {
            changes.push(Change::Messages(c, MsgChange::New(id)));
        }
        changes.push(Change::Typing(c));
        changes
    }

    fn message_update(&mut self, d: &Value) -> Vec<Change> {
        let (Some(c), Some(id)) = (id_of(d, "channel_id"), id_of(d, "id")) else { return vec![] };
        let Some(old) = self.message_mut(c, id) else { return vec![] };
        // Updates can be partial: lay the new fields over the old message.
        let mut merged = serde_json::to_value(&*old).unwrap_or(Value::Null);
        if let (Some(obj), Some(new)) = (merged.as_object_mut(), d.as_object()) {
            for (k, v) in new {
                obj.insert(k.clone(), v.clone());
            }
        }
        if let Some(m) = get::<Message>(&merged) {
            *old = m;
        }
        vec![Change::Messages(c, MsgChange::Edit(id))]
    }

    fn member_list_update(&mut self, d: &Value) -> Vec<Change> {
        let Some(gid) = id_of(d, "guild_id") else { return vec![] };
        let list_id = d.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let fresh = !matches!(&self.member_list, Some(l) if l.guild == gid && l.id == list_id);
        if fresh {
            self.member_list = Some(MemberList { guild: gid, id: list_id, ..Default::default() });
        }
        let mut members: Vec<Value> = vec![];
        let mut ops = arr(&d["ops"]);
        {
            let Some(list) = self.member_list.as_mut() else { return vec![] };
            list.member_count = d.get("member_count").and_then(|v| v.as_u64()).unwrap_or(list.member_count as u64) as u32;
            list.online_count = d.get("online_count").and_then(|v| v.as_u64()).unwrap_or(list.online_count as u64) as u32;
            let item_of = |it: &Value, members: &mut Vec<Value>| -> Option<ListItem> {
                if let Some(g) = it.get("group") {
                    return Some(ListItem::Group { id: g.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string(), count: g.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as u32 });
                }
                let m = it.get("member")?;
                let uid = m.get("user").and_then(|u| id_of(u, "id"))?;
                members.push(m.clone());
                Some(ListItem::Member(uid))
            };
            let ensure = |items: &mut Vec<Option<ListItem>>, n: usize| {
                if items.len() < n {
                    items.resize(n, None);
                }
            };
            for op in ops.iter_mut() {
                match op.get("op").and_then(|v| v.as_str()).unwrap_or_default() {
                    "SYNC" => {
                        let r = arr(&op["range"]);
                        let start = r.first().and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let end = r.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let items = arr(&op["items"]);
                        ensure(&mut list.items, end + 1);
                        for k in start..=end {
                            list.items[k] = None;
                        }
                        for (k, it) in items.iter().enumerate() {
                            let x = item_of(it, &mut members);
                            ensure(&mut list.items, start + k + 1);
                            list.items[start + k] = x;
                        }
                    }
                    "INSERT" => {
                        let idx = op.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let x = item_of(&op["item"], &mut members);
                        ensure(&mut list.items, idx);
                        list.items.insert(idx, x);
                    }
                    "UPDATE" => {
                        let idx = op.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let x = item_of(&op["item"], &mut members);
                        ensure(&mut list.items, idx + 1);
                        list.items[idx] = x;
                    }
                    "DELETE" => {
                        let idx = op.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        if idx < list.items.len() {
                            list.items.remove(idx);
                        }
                    }
                    "INVALIDATE" => {
                        let r = arr(&op["range"]);
                        let start = r.first().and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let end = r.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        for k in start..=end.min(list.items.len().saturating_sub(1)) {
                            if k < list.items.len() {
                                list.items[k] = None;
                            }
                        }
                    }
                    _ => {}
                }
            }
            // The group headers carry their counts too.
            for g in arr(&d["groups"]) {
                let gid_s = g.get("id").and_then(|v| v.as_str()).unwrap_or_default();
                let count = g.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                for it in list.items.iter_mut().flatten() {
                    if let ListItem::Group { id, count: c } = it {
                        if id == gid_s {
                            *c = count;
                        }
                    }
                }
            }
        }
        for m in &members {
            self.add_member(gid, m);
            if let Some(p) = m.get("presence") {
                let mut p = p.clone();
                if p.get("user").is_none() {
                    p["user"] = m["user"].clone();
                }
                self.add_presence(&p);
            }
        }
        vec![Change::MemberList(gid), Change::Members(gid)]
    }

    // ------------------------------------------------------------------ messages

    /// Puts fetched messages into the channel's list. `latest`: these are the newest ones.
    pub fn add_messages(&mut self, channel: Id, mut list: Vec<Message>, latest: bool, older: bool, requested: u32) {
        let gid = self.channels.get(&channel).and_then(|c| c.guild_id);
        for m in &mut list {
            m.guild_id = m.guild_id.or(gid);
            if m.author.id != 0 && m.webhook_id.is_none() {
                self.users.entry(m.author.id).or_insert_with(|| m.author.clone());
            }
            if let (Some(g), Some(mem)) = (gid, m.member.clone()) {
                let mut mem = mem;
                mem.user_id = Some(m.author.id);
                self.members.insert((g, m.author.id), mem);
            }
        }
        let full = list.len() as u32 >= requested;
        let cm = self.messages.entry(channel).or_default();
        // (Ours that aren't on Discord yet have no ID: they stay, at the end.)
        let (ours, known): (Vec<_>, Vec<_>) = cm.list.drain(..).partition(|m| m.id == 0);
        cm.list = known;
        let ours = still_waiting(self.me.id, ours, &list, &mut self.unsent);
        if older {
            cm.more_before = full;
            list.extend(cm.list.drain(..));
            list.sort_by_key(|m| m.id);
            list.dedup_by_key(|m| m.id);
            cm.list = list;
        } else {
            list.sort_by_key(|m| m.id);
            cm.list = list;
            cm.more_before = full;
            cm.at_latest = latest;
        }
        cm.list.extend(ours);
    }

    /// A message being sent, shown before Discord confirms it (its ID is 0 until then).
    pub fn add_pending(&mut self, m: Message) {
        let cm = self.messages.entry(m.channel_id).or_default();
        cm.list.push(m);
    }

    /// The message [`Self::add_pending`] shows couldn't be sent. False when it isn't there any more (it did arrive).
    pub fn keep_unsent(&mut self, channel: Id, nonce: &str, m: Unsent) -> bool {
        let there = self.messages.get(&channel).is_some_and(|cm| cm.list.iter().any(|m| m.id == 0 && m.nonce_str().as_deref() == Some(nonce)));
        if there {
            self.unsent.insert(nonce.to_string(), std::sync::Arc::new(m));
        }
        there
    }

    pub fn remove_pending(&mut self, channel: Id, nonce: &str) {
        self.unsent.remove(nonce);
        if let Some(cm) = self.messages.get_mut(&channel) {
            cm.list.retain(|m| !(m.id == 0 && m.nonce_str().as_deref() == Some(nonce)));
        }
    }

    pub fn message(&self, channel: Id, id: Id) -> Option<&Message> {
        self.messages.get(&channel)?.list.iter().find(|m| m.id == id)
    }

    /// The channel is gone, and with it what couldn't be sent there.
    fn forget(&mut self, channel: Id) {
        for n in self.messages.remove(&channel).into_iter().flat_map(|cm| cm.list).filter(|m| m.id == 0).filter_map(|m| m.nonce_str()) {
            self.unsent.remove(&n);
        }
    }

    /// Forgets the messages of channels not on screen (going to the background).
    pub fn trim_messages(&mut self, keep: &[Id]) {
        for (_, cm) in self.messages.iter_mut().filter(|(c, _)| !keep.contains(c)) {
            cm.list.retain(|m| m.id == 0);
            cm.at_latest = false;
        }
        self.messages.retain(|c, cm| keep.contains(c) || !cm.list.is_empty());
    }

    // ------------------------------------------------------------------ names and looks

    pub fn user(&self, id: Id) -> Option<&User> {
        self.users.get(&id)
    }

    pub fn member(&self, guild: Id, user: Id) -> Option<&Member> {
        self.members.get(&(guild, user))
    }

    /// The name shown for `user` in `guild`: the server nickname, the display name, the username.
    pub fn display_name(&self, guild: Option<Id>, user: Id) -> String {
        if let Some(n) = guild.and_then(|g| self.member(g, user)).and_then(|m| m.nick.clone()).filter(|n| !n.is_empty()) {
            return n;
        }
        if let Some(rel) = self.relationships.get(&user).and_then(|r| r.nickname.clone()).filter(|n| !n.is_empty()) {
            return rel;
        }
        self.user(user).map(|u| u.display_name().to_string()).unwrap_or_else(|| "?".into())
    }

    /// The colour of a member's highest coloured role (0: none).
    pub fn member_colour(&self, guild: Id, user: Id) -> u32 {
        let (Some(m), Some(g)) = (self.member(guild, user), self.guilds.get(&guild)) else { return 0 };
        g.roles.iter().filter(|r| m.roles.contains(&r.id) && r.colour() != 0).max_by_key(|r| r.position).map(|r| r.colour()).unwrap_or(0)
    }

    /// A member's roles, highest first.
    pub fn member_roles(&self, guild: Id, user: Id) -> Vec<Role> {
        let (Some(m), Some(g)) = (self.member(guild, user), self.guilds.get(&guild)) else { return vec![] };
        let mut r: Vec<Role> = g.roles.iter().filter(|r| m.roles.contains(&r.id)).cloned().collect();
        r.sort_by_key(|r| -r.position);
        r
    }

    pub fn role(&self, guild: Option<Id>, id: Id) -> Option<&Role> {
        match guild {
            Some(g) => self.guilds.get(&g)?.roles.iter().find(|r| r.id == id),
            None => self.guilds.values().flat_map(|g| g.roles.iter()).find(|r| r.id == id),
        }
    }

    pub fn emoji(&self, id: Id) -> Option<(&Guild, &Emoji)> {
        self.guilds.values().find_map(|g| g.emojis.iter().find(|e| e.id == Some(id)).map(|e| (g, e)))
    }

    /// A channel's name for people: #name, the DM partner, or the group's name or members.
    pub fn channel_name(&self, id: Id) -> String {
        let Some(c) = self.channels.get(&id) else { return "?".into() };
        if let Some(n) = c.name.as_deref().filter(|n| !n.is_empty()) {
            return n.to_string();
        }
        if c.is_private() {
            let names: Vec<String> = c.recipient_ids.iter().map(|u| self.display_name(None, *u)).collect();
            if !names.is_empty() {
                return names.join(", ");
            }
        }
        "?".into()
    }

    pub fn presence(&self, user: Id) -> Option<&Presence> {
        self.presences.get(&user)
    }

    /// "online", "idle", "dnd" or "offline".
    pub fn status_of(&self, user: Id) -> String {
        if user == self.me.id {
            return self.status.clone();
        }
        self.presences.get(&user).map(|p| p.status.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "offline".into())
    }

    pub fn blocked(&self, user: Id) -> bool {
        self.relationships.get(&user).is_some_and(|r| r.kind == 2)
    }

    pub fn friends(&self) -> Vec<Id> {
        let mut f: Vec<Id> = self.relationships.values().filter(|r| r.kind == 1).map(|r| r.id).collect();
        f.sort_by_key(|u| self.display_name(None, *u).to_lowercase());
        f
    }

    // ------------------------------------------------------------------ permissions

    fn my_roles(&self, guild: Id) -> Vec<Id> {
        self.member(guild, self.me.id).map(|m| m.roles.clone()).unwrap_or_default()
    }

    /// Your permissions in a channel (everything in DMs).
    pub fn perms(&self, channel: Id) -> u64 {
        let Some(c) = self.channels.get(&channel) else { return 0 };
        let Some(gid) = c.guild_id else { return perms::ALL };
        let Some(g) = self.guilds.get(&gid) else { return 0 };
        // Threads follow their parent channel.
        let base_ch = if c.is_thread() { c.parent_id.and_then(|p| self.channels.get(&p)).unwrap_or(c) } else { c };
        let roles = self.my_roles(gid);
        let base = perms::base(gid, g.owner_id, self.me.id, &roles, &g.roles);
        let mut p = perms::channel(base, gid, self.me.id, &roles, &base_ch.permission_overwrites);
        let timed_out = self.member(gid, self.me.id).and_then(|m| m.communication_disabled_until.as_deref()).and_then(parse_time_ms).is_some_and(|t| t > snowflake::now_ms() as i64);
        if timed_out {
            p = perms::timed_out(p);
        }
        p
    }

    pub fn can(&self, channel: Id, perm: u64) -> bool {
        self.perms(channel) & perm == perm
    }

    /// Whether you can write in `channel` (threads need their own permission; locked or archived
    /// threads only for moderators).
    pub fn can_send(&self, channel: Id) -> bool {
        let Some(c) = self.channels.get(&channel) else { return false };
        if c.is_private() {
            return true;
        }
        let p = self.perms(channel);
        if c.is_thread() {
            let locked = c.thread_metadata.as_ref().is_some_and(|t| t.locked);
            p & perms::SEND_MESSAGES_IN_THREADS != 0 && (!locked || p & perms::MANAGE_MESSAGES != 0)
        } else {
            p & perms::SEND_MESSAGES != 0
        }
    }

    // ------------------------------------------------------------------ server and channel lists

    /// The server list as Discord shows it: in your folders' order, new servers (not yet in any
    /// folder) on top.
    pub fn guild_list(&self) -> Vec<GuildEntry> {
        let mut out = vec![];
        let mut placed: HashSet<Id> = HashSet::new();
        for f in &self.settings.folders {
            for g in &f.guild_ids {
                placed.insert(*g);
            }
        }
        // Servers not in the settings yet (just joined) come first, newest first.
        let mut loose: Vec<Id> = self.guild_order.iter().copied().filter(|g| !placed.contains(g)).collect();
        loose.sort_by_key(|g| std::cmp::Reverse(self.guilds.get(g).and_then(|x| x.joined_at.as_deref()).and_then(parse_time_ms).unwrap_or(0)));
        out.extend(loose.into_iter().map(GuildEntry::Guild));
        for f in &self.settings.folders {
            let guilds: Vec<Id> = f.guild_ids.iter().copied().filter(|g| self.guilds.contains_key(g)).collect();
            if guilds.is_empty() {
                continue;
            }
            match f.id {
                Some(id) if guilds.len() > 1 || f.name.is_some() => out.push(GuildEntry::Folder { id, name: f.name.clone(), color: f.color, guilds }),
                _ => out.extend(guilds.into_iter().map(GuildEntry::Guild)),
            }
        }
        out
    }

    /// DMs and group DMs, most recent first.
    pub fn private_list(&self) -> Vec<Id> {
        let mut l: Vec<Id> = self.private.iter().copied().filter(|c| self.channels.contains_key(c)).collect();
        l.sort_by_key(|c| std::cmp::Reverse(self.channels.get(c).and_then(|x| x.last_message_id).unwrap_or(*c)));
        l
    }

    /// A server's channel list: channels without a category first, then each category; text-like
    /// channels before voice ones, by position. Channels you can't see are left out, and so are
    /// empty categories.
    pub fn sections(&self, guild: Id) -> Vec<Section> {
        let Some(g) = self.guilds.get(&guild) else { return vec![] };
        let visible: Vec<&Channel> = g.channels.iter().filter_map(|c| self.channels.get(c)).filter(|c| !c.is_thread()).filter(|c| self.perms(c.id) & perms::VIEW_CHANNEL != 0).collect();
        let sort = |list: &mut Vec<Channel>| list.sort_by_key(|c| (c.is_voice(), c.position, c.id));
        let mut top: Vec<Channel> = visible.iter().filter(|c| c.kind != channel_type::CATEGORY && c.parent_id.is_none()).map(|c| (*c).clone()).collect();
        sort(&mut top);
        let mut out = vec![];
        if !top.is_empty() {
            out.push(Section { category: None, channels: top });
        }
        let mut cats: Vec<&Channel> = g.channels.iter().filter_map(|c| self.channels.get(c)).filter(|c| c.kind == channel_type::CATEGORY).collect();
        cats.sort_by_key(|c| (c.position, c.id));
        for cat in cats {
            let mut ch: Vec<Channel> = visible.iter().filter(|c| c.parent_id == Some(cat.id) && c.kind != channel_type::CATEGORY).map(|c| (*c).clone()).collect();
            if ch.is_empty() {
                continue;
            }
            sort(&mut ch);
            out.push(Section { category: Some(cat.clone()), channels: ch });
        }
        out
    }

    /// Active threads under a channel that you've joined or that are known, newest first.
    pub fn threads_of(&self, parent: Id) -> Vec<Channel> {
        let mut t: Vec<Channel> = self.channels.values().filter(|c| c.is_thread() && c.parent_id == Some(parent) && !c.thread_metadata.as_ref().is_some_and(|m| m.archived)).cloned().collect();
        t.sort_by_key(|c| std::cmp::Reverse(c.last_message_id.unwrap_or(c.id)));
        t
    }

    /// Who's in a voice channel.
    pub fn voice_members(&self, channel: Id) -> Vec<VoiceState> {
        let key = self.channels.get(&channel).and_then(|c| c.guild_id).unwrap_or(0);
        self.voice.get(&key).map(|v| v.iter().filter(|x| x.channel_id == Some(channel)).cloned().collect()).unwrap_or_default()
    }

    // ------------------------------------------------------------------ unread and notifications

    fn settings_for(&self, guild: Option<Id>) -> Option<&UserGuildSettings> {
        self.guild_settings.get(&guild)
    }

    fn override_for(&self, guild: Option<Id>, channel: Id) -> Option<&ChannelOverride> {
        self.settings_for(guild)?.channel_overrides.iter().find(|o| o.channel_id == channel)
    }

    pub fn guild_muted(&self, guild: Id) -> bool {
        let now = snowflake::now_ms() as i64;
        self.settings_for(Some(guild)).is_some_and(|s| mute_active(s.muted, &s.mute_config, now))
    }

    /// The channel itself (or its category, or for threads its parent) is muted.
    pub fn channel_muted(&self, channel: Id) -> bool {
        let now = snowflake::now_ms() as i64;
        let Some(c) = self.channels.get(&channel) else { return false };
        let mut chain = vec![channel];
        if let Some(p) = c.parent_id {
            chain.push(p);
            if let Some(pp) = self.channels.get(&p).and_then(|x| x.parent_id) {
                chain.push(pp);
            }
        }
        chain.iter().any(|id| self.override_for(c.guild_id, *id).is_some_and(|o| mute_active(o.muted, &o.mute_config, now)))
    }

    /// Muted by itself, its category or its server.
    pub fn muted(&self, channel: Id) -> bool {
        self.channel_muted(channel) || self.channels.get(&channel).and_then(|c| c.guild_id).is_some_and(|g| self.guild_muted(g))
    }

    /// The notification level in effect: 0 all messages, 1 only mentions, 2 nothing.
    pub fn notify_level(&self, channel: Id) -> u8 {
        let Some(c) = self.channels.get(&channel) else { return 1 };
        let Some(gid) = c.guild_id else { return 0 };
        let mut chain = vec![channel];
        if let Some(p) = c.parent_id {
            chain.push(p);
            if let Some(pp) = self.channels.get(&p).and_then(|x| x.parent_id) {
                chain.push(pp);
            }
        }
        for id in chain {
            if let Some(o) = self.override_for(Some(gid), id) {
                if o.message_notifications != 3 {
                    return o.message_notifications;
                }
            }
        }
        if let Some(s) = self.settings_for(Some(gid)) {
            if s.message_notifications != 3 {
                return s.message_notifications;
            }
        }
        self.guilds.get(&gid).map(|g| g.default_notifications).unwrap_or(1).min(1)
    }

    /// The message mentions you: directly, by a role you have, or @everyone/@here (unless your
    /// settings for the server suppress those).
    pub fn mentions_me(&self, m: &Message) -> bool {
        if m.mentions_user(self.me.id) {
            return true;
        }
        let gid = m.guild_id.or_else(|| self.channels.get(&m.channel_id).and_then(|c| c.guild_id));
        let s = self.settings_for(gid);
        if m.mention_everyone && !s.is_some_and(|s| s.suppress_everyone) {
            return true;
        }
        if let Some(g) = gid {
            if !s.is_some_and(|s| s.suppress_roles) {
                let mine = self.my_roles(g);
                if m.mention_roles.iter().any(|r| mine.contains(r)) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether a new message adds to the channel's mention count (Discord's read state rules).
    fn counts_as_mention(&self, m: &Message) -> bool {
        let private = self.channels.get(&m.channel_id).is_some_and(|c| c.is_private()) || (m.guild_id.is_none() && !self.channels.contains_key(&m.channel_id));
        if private {
            return m.kind != 2 && (!self.channel_muted(m.channel_id) || m.mentions_user(self.me.id));
        }
        self.mentions_me(m)
    }

    /// Whether a new message should notify, by your Discord notification settings.
    pub fn should_notify(&self, m: &Message) -> Notify {
        if m.author.id == self.me.id || self.blocked(m.author.id) || m.flags & message_flags::SUPPRESS_NOTIFICATIONS != 0 {
            return Notify::No;
        }
        // Do Not Disturb silences everything, as on Discord.
        if self.status == "dnd" {
            return Notify::No;
        }
        let ch = self.channels.get(&m.channel_id);
        let private = ch.is_some_and(|c| c.is_private()) || (m.guild_id.is_none() && ch.is_none());
        if private {
            if self.channel_muted(m.channel_id) || self.settings_for(None).is_some_and(|s| mute_active(s.muted, &s.mute_config, snowflake::now_ms() as i64)) {
                return Notify::No;
            }
            // Group calls and joins are system messages: only "call started" notifies (as a call).
            return if m.is_regular() || m.kind == 3 { Notify::Message } else { Notify::No };
        }
        let level = self.notify_level(m.channel_id);
        if level == 2 {
            return Notify::No;
        }
        let mentioned = self.mentions_me(m);
        let thread = ch.is_some_and(|c| c.is_thread());
        if mentioned {
            return Notify::Mention;
        }
        if self.muted(m.channel_id) || thread {
            return Notify::No;
        }
        if level == 0 && m.is_regular() { Notify::Message } else { Notify::No }
    }

    /// The channel has messages you haven't read.
    pub fn unread(&self, channel: Id) -> bool {
        let Some(c) = self.channels.get(&channel) else { return false };
        let Some(last) = c.last_message_id else { return false };
        match self.read_states.get(&channel) {
            Some(rs) => rs.last_message_id.is_none_or(|r| last > r),
            None => {
                if c.is_private() {
                    return false;
                }
                // No read state: what came after you joined counts as unread.
                let joined = c.guild_id.and_then(|g| self.guilds.get(&g)).and_then(|g| g.joined_at.as_deref()).and_then(parse_time_ms).unwrap_or(i64::MAX);
                snowflake::time_ms(last) as i64 > joined
            }
        }
    }

    pub fn mention_count(&self, channel: Id) -> u32 {
        self.read_states.get(&channel).map(|r| r.mention_count).unwrap_or(0)
    }

    /// The last message you've read in a channel.
    pub fn last_read(&self, channel: Id) -> Option<Id> {
        self.read_states.get(&channel).and_then(|r| r.last_message_id)
    }

    /// A server's unread state: (unread, mentions). Muted channels don't count as unread; their
    /// mentions still do.
    pub fn guild_unread(&self, guild: Id) -> (bool, u32) {
        let Some(g) = self.guilds.get(&guild) else { return (false, 0) };
        let gmuted = self.guild_muted(guild);
        let mut unread = false;
        let mut mentions = 0;
        for c in &g.channels {
            let Some(ch) = self.channels.get(c) else { continue };
            if !ch.has_messages() || ch.is_voice() {
                continue;
            }
            if self.perms(*c) & perms::VIEW_CHANNEL == 0 {
                continue;
            }
            mentions += self.mention_count(*c);
            if !gmuted && !self.channel_muted(*c) && self.unread(*c) && self.notify_level(*c) != 2 {
                unread = true;
            }
        }
        (unread, mentions)
    }

    /// Unread DMs and their mentions (every unread message in a DM counts).
    pub fn private_unread(&self) -> u32 {
        self.private.iter().filter(|c| !self.channel_muted(**c)).map(|c| self.mention_count(*c)).sum()
    }

    /// Read-state flags for an ack (guild channel, thread).
    pub fn ack_flags(&self, channel: Id) -> u64 {
        let Some(c) = self.channels.get(&channel) else { return 0 };
        let mut f = 0;
        if c.guild_id.is_some() {
            f |= 1;
        }
        if c.is_thread() {
            f |= 2;
        }
        f
    }

    /// Marks a channel read here (Discord confirms with MESSAGE_ACK).
    pub fn mark_read(&mut self, channel: Id) -> Option<Id> {
        let last = self.channels.get(&channel)?.last_message_id?;
        let rs = self.read_states.entry(channel).or_insert_with(|| ReadState { id: channel, ..Default::default() });
        if rs.last_message_id == Some(last) && rs.mention_count == 0 {
            return None;
        }
        rs.last_message_id = Some(last);
        rs.mention_count = 0;
        Some(last)
    }

    /// Who's typing in a channel now.
    pub fn typing_in(&self, channel: Id) -> Vec<Id> {
        let now = snowflake::now_ms();
        self.typing.get(&channel).map(|l| l.iter().filter(|(_, u)| *u > now).map(|(id, _)| *id).collect()).unwrap_or_default()
    }

    /// Members whose names start with `q` (for mention suggestions), from what's known.
    pub fn find_members(&self, guild: Option<Id>, channel: Id, q: &str, max: usize) -> Vec<Id> {
        let q = q.to_lowercase();
        let mut ids: Vec<Id> = match guild {
            Some(g) => self.members.keys().filter(|(gg, _)| *gg == g).map(|(_, u)| *u).collect(),
            None => self.channels.get(&channel).map(|c| c.recipient_ids.clone()).unwrap_or_default(),
        };
        // People who wrote recently first.
        if let Some(cm) = self.messages.get(&channel) {
            for m in cm.list.iter().rev() {
                if !ids.contains(&m.author.id) {
                    ids.push(m.author.id);
                }
            }
        }
        let mut hits: Vec<(u8, String, Id)> = ids
            .into_iter()
            .filter(|u| *u != 0)
            .filter_map(|u| {
                let name = self.display_name(guild, u).to_lowercase();
                let uname = self.user(u).map(|x| x.username.to_lowercase()).unwrap_or_default();
                let rank = if name.starts_with(&q) || uname.starts_with(&q) {
                    0
                } else if name.contains(&q) || uname.contains(&q) {
                    1
                } else {
                    return None;
                };
                Some((rank, name, u))
            })
            .collect();
        hits.sort();
        hits.dedup_by_key(|h| h.2);
        hits.into_iter().take(max).map(|h| h.2).collect()
    }

    /// Custom emoji you can use here: this server's, and (with Nitro, which CordCtrl can't tell)
    /// only those. Sorted by name.
    pub fn usable_emoji(&self, guild: Option<Id>) -> Vec<(Id, Emoji)> {
        let mut out: Vec<(Id, Emoji)> = vec![];
        if let Some(g) = guild.and_then(|g| self.guilds.get(&g)) {
            let mine = self.my_roles(g.id);
            for e in &g.emojis {
                if e.available == Some(false) || (!e.roles.is_empty() && !e.roles.iter().any(|r| mine.contains(r))) {
                    continue;
                }
                out.push((g.id, e.clone()));
            }
        }
        out.sort_by_key(|(_, e)| e.name.clone().unwrap_or_default().to_lowercase());
        out
    }

    /// Every server's emoji, grouped by server, for the reaction picker.
    pub fn all_emoji(&self) -> Vec<(Id, String, Vec<Emoji>)> {
        let mut out = vec![];
        for e in self.guild_list() {
            let ids = match e {
                GuildEntry::Guild(g) => vec![g],
                GuildEntry::Folder { guilds, .. } => guilds,
            };
            for g in ids {
                if let Some(guild) = self.guilds.get(&g) {
                    let list: Vec<Emoji> = guild.emojis.iter().filter(|e| e.available != Some(false)).cloned().collect();
                    if !list.is_empty() {
                        out.push((g, guild.name.clone(), list));
                    }
                }
            }
        }
        out
    }
}

/// Mention names in one server (or in DMs).
pub struct NamesIn<'a> {
    pub store: &'a Store,
    pub guild: Option<Id>,
}

impl Names for NamesIn<'_> {
    fn user(&self, id: Id) -> String {
        self.store.display_name(self.guild, id)
    }
    fn role(&self, id: Id) -> String {
        self.store.role(self.guild, id).map(|r| r.name.clone()).unwrap_or_else(|| "role".into())
    }
    fn channel(&self, id: Id) -> String {
        self.store.channel_name(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ready() -> Value {
        json!({
            "v": 9,
            "user": { "id": "1", "username": "me" },
            "session_id": "s1",
            "users": [{ "id": "2", "username": "alex", "global_name": "Alex" }, { "id": "3", "username": "sam" }],
            "guilds": [{
                "id": "100",
                "joined_at": "2024-01-01T00:00:00+00:00",
                "properties": { "name": "Test server", "owner_id": "2", "default_message_notifications": 1 },
                "roles": [{ "id": "100", "permissions": "68608" }, { "id": "101", "name": "mods", "color": 255, "position": 2, "permissions": "8192" }],
                "channels": [
                    { "id": "10", "type": 4, "name": "Text", "position": 0 },
                    { "id": "11", "type": 0, "name": "general", "parent_id": "10", "position": 0, "last_message_id": "500" },
                    { "id": "12", "type": 0, "name": "secret", "parent_id": "10", "position": 1, "permission_overwrites": [{ "id": "100", "type": 0, "allow": "0", "deny": "1024" }] },
                    { "id": "13", "type": 2, "name": "Voice", "parent_id": "10", "position": 2 }
                ],
                "threads": [{ "id": "14", "type": 11, "name": "a thread", "parent_id": "11" }],
                "emojis": [{ "id": "900", "name": "blob" }]
            }],
            "merged_members": [[{ "user_id": "1", "roles": ["101"], "nick": "Me!" }]],
            "private_channels": [{ "id": "20", "type": 1, "recipient_ids": ["2"], "last_message_id": "600" }],
            "read_state": { "entries": [{ "id": "11", "last_message_id": "400", "mention_count": 1 }, { "id": "20", "last_message_id": "600" }], "partial": false, "version": 1 },
            "user_guild_settings": { "entries": [{ "guild_id": "100", "message_notifications": 3, "muted": false, "channel_overrides": [] }], "partial": false, "version": 1 },
            "user_settings_proto": proto::encode_settings(&[proto::Folder { id: Some(5), name: Some("Fun".into()), color: None, guild_ids: vec![100] }], "online"),
            "relationships": [{ "id": "3", "type": 2, "user_id": "3" }]
        })
    }

    fn store() -> Store {
        let mut s = Store::new();
        s.apply("READY", &ready());
        s
    }

    #[test]
    fn ready_builds_everything() {
        let s = store();
        assert_eq!(s.me.username, "me");
        assert_eq!(s.guilds[&100].name, "Test server");
        assert_eq!(s.display_name(Some(100), 1), "Me!");
        assert_eq!(s.display_name(None, 2), "Alex");
        assert_eq!(s.channel_name(20), "Alex");
        assert!(matches!(s.guild_list()[0], GuildEntry::Folder { ref name, .. } if name.as_deref() == Some("Fun")));
        // The secret channel is hidden; the voice channel comes after the text one.
        let sec = s.sections(100);
        assert_eq!(sec.len(), 1);
        let names: Vec<_> = sec[0].channels.iter().map(|c| c.name.clone().unwrap()).collect();
        assert_eq!(names, vec!["general", "Voice"]);
        assert_eq!(s.threads_of(11).len(), 1);
        assert!(s.unread(11));
        assert!(!s.unread(20));
        assert_eq!(s.guild_unread(100), (true, 1));
        assert!(s.can_send(11));
        assert!(s.can(11, perms::MANAGE_MESSAGES));
        assert_eq!(s.member_colour(100, 1), 255);
    }

    fn msg(id: u64, channel: u64, author: u64, content: &str, extra: Value) -> Value {
        let mut m = json!({ "id": id.to_string(), "channel_id": channel.to_string(), "author": { "id": author.to_string(), "username": format!("u{author}") }, "content": content, "type": 0, "timestamp": "2024-05-01T00:00:00+00:00", "mentions": [], "mention_roles": [] });
        if let (Some(o), Some(e)) = (m.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                o.insert(k.clone(), v.clone());
            }
        }
        m
    }

    #[test]
    fn notifications_follow_settings() {
        let mut s = store();
        // Server default is "only mentions": a plain message doesn't notify, a mention does.
        let plain: Message = serde_json::from_value(msg(700, 11, 2, "hi", json!({ "guild_id": "100" }))).unwrap();
        assert_eq!(s.should_notify(&plain), Notify::No);
        let mention: Message = serde_json::from_value(msg(701, 11, 2, "<@1>", json!({ "guild_id": "100", "mentions": [{ "id": "1", "username": "me" }] }))).unwrap();
        assert_eq!(s.should_notify(&mention), Notify::Mention);
        // A role mention of your role counts; suppressed roles don't.
        let role: Message = serde_json::from_value(msg(702, 11, 2, "<@&101>", json!({ "guild_id": "100", "mention_roles": ["101"] }))).unwrap();
        assert_eq!(s.should_notify(&role), Notify::Mention);
        // A DM notifies; from a blocked user it doesn't.
        let dm: Message = serde_json::from_value(msg(703, 20, 2, "psst", json!({}))).unwrap();
        assert_eq!(s.should_notify(&dm), Notify::Message);
        let blocked: Message = serde_json::from_value(msg(704, 20, 3, "spam", json!({}))).unwrap();
        assert_eq!(s.should_notify(&blocked), Notify::No);
        // Set the server to "all messages" and mute the channel: plain messages stop, mentions don't.
        s.apply("USER_GUILD_SETTINGS_UPDATE", &json!({ "guild_id": "100", "message_notifications": 0, "suppress_roles": true, "channel_overrides": [{ "channel_id": "11", "muted": true, "message_notifications": 3 }] }));
        assert_eq!(s.should_notify(&plain), Notify::No);
        assert_eq!(s.should_notify(&mention), Notify::Mention);
        assert_eq!(s.should_notify(&role), Notify::No);
        s.apply("USER_GUILD_SETTINGS_UPDATE", &json!({ "guild_id": "100", "message_notifications": 0, "channel_overrides": [] }));
        assert_eq!(s.should_notify(&plain), Notify::Message);
        // @silent messages and Do Not Disturb never notify.
        let silent: Message = serde_json::from_value(msg(705, 20, 2, "shh", json!({ "flags": 4096 }))).unwrap();
        assert_eq!(s.should_notify(&silent), Notify::No);
        s.status = "dnd".into();
        assert_eq!(s.should_notify(&dm), Notify::No);
        // A timed mute that has ended doesn't count.
        assert!(!mute_active(true, &Some(MuteConfig { end_time: Some("2001-01-01T00:00:00+00:00".into()), selected_time_window: None }), snowflake::now_ms() as i64));
    }

    #[test]
    fn messages_reactions_acks() {
        let mut s = store();
        s.add_messages(11, vec![serde_json::from_value(msg(500, 11, 2, "hello", json!({}))).unwrap()], true, false, 50);
        let ch = s.apply("MESSAGE_CREATE", &msg(800, 11, 2, "new <@1>", json!({ "guild_id": "100", "mentions": [{ "id": "1", "username": "me" }] })));
        assert!(ch.contains(&Change::Messages(11, MsgChange::New(800))));
        assert_eq!(s.mention_count(11), 2);
        s.apply("MESSAGE_REACTION_ADD", &json!({ "channel_id": "11", "message_id": "800", "user_id": "1", "emoji": { "name": "👍", "id": null } }));
        s.apply("MESSAGE_REACTION_ADD_MANY", &json!({ "channel_id": "11", "message_id": "800", "reactions": [{ "emoji": { "name": "👍" }, "users": ["2", "3"] }] }));
        let r = &s.message(11, 800).unwrap().reactions[0];
        assert_eq!((r.count, r.me), (3, true));
        s.apply("MESSAGE_REACTION_REMOVE", &json!({ "channel_id": "11", "message_id": "800", "user_id": "1", "emoji": { "name": "👍" } }));
        assert_eq!(s.message(11, 800).unwrap().reactions[0].me, false);
        // A partial edit keeps the author.
        s.apply("MESSAGE_UPDATE", &json!({ "id": "800", "channel_id": "11", "content": "edited", "edited_timestamp": "2024-05-01T00:01:00+00:00" }));
        let m = s.message(11, 800).unwrap();
        assert_eq!((m.content.as_str(), m.author.id), ("edited", 2));
        s.apply("MESSAGE_ACK", &json!({ "channel_id": "11", "message_id": "800", "version": 2 }));
        assert!(!s.unread(11));
        assert_eq!(s.mention_count(11), 0);
        s.apply("MESSAGE_DELETE", &json!({ "id": "800", "channel_id": "11" }));
        assert!(s.message(11, 800).is_none());
        // Our own message with the pending nonce replaces the pending copy.
        let mut pending: Message = serde_json::from_value(msg(0, 11, 1, "sending", json!({ "nonce": "777" }))).unwrap();
        pending.id = 0;
        s.add_pending(pending);
        s.apply("MESSAGE_CREATE", &msg(900, 11, 1, "sending", json!({ "nonce": "777", "guild_id": "100" })));
        let list = &s.messages[&11].list;
        assert_eq!(list.iter().filter(|m| m.content == "sending").count(), 1);
        assert!(!s.unread(11));
        // One that couldn't be sent is kept whole until it is taken away; one that did arrive isn't kept.
        let out = Unsent { text: "again".into(), error: "no".into(), ..Default::default() };
        assert!(!s.keep_unsent(11, "777", out.clone()));
        s.add_pending(Message { channel_id: 11, nonce: Some(json!("778")), ..Default::default() });
        assert!(s.keep_unsent(11, "778", out));
        assert_eq!(s.unsent["778"].text, "again");
        // Neither older messages, nor the list loaded again, nor the background loses it.
        s.add_pending(Message { channel_id: 11, nonce: Some(json!("779")), ..Default::default() });
        let old = |id| serde_json::from_value::<Message>(msg(id, 11, 2, "older", json!({}))).unwrap();
        s.add_messages(11, vec![old(700), old(701)], false, true, 50);
        s.add_messages(11, vec![old(702)], true, false, 50);
        assert_eq!(s.messages[&11].list.iter().map(|m| m.id).collect::<Vec<_>>(), [702, 0, 0]);
        s.trim_messages(&[]);
        assert_eq!(s.messages[&11].list.len(), 2);
        // One that did arrive goes: by its nonce, or by its text when the history doesn't carry that; an older one with the
        // same text is another message, and each stands for one.
        let ms = 1_700_000_000_000;
        let me = s.me.id;
        let sent = |id: u64, extra| serde_json::from_value::<Message>(msg(id, 11, me, "same", extra)).unwrap();
        let mine = |ms: u64| Message { channel_id: 11, content: "same ".into(), nonce: Some(json!(snowflake::from_time_ms(ms).to_string())), ..Default::default() };
        let (a, b, c) = (mine(ms), mine(ms + 5000), mine(ms + 9000));
        let id = |s: u64| snowflake::from_time_ms(s);
        let mut unsent: HashMap<_, _> = [&a, &b, &c].iter().map(|m| (m.nonce_str().unwrap(), std::sync::Arc::new(Unsent { maybe: true, ..Default::default() }))).collect();
        let left = still_waiting(me, vec![a.clone(), b.clone(), c.clone()], &[sent(id(ms - 61_000), json!({})), sent(id(ms - 30_000), json!({})), sent(id(ms + 9001), json!({ "nonce": c.nonce_str() }))], &mut unsent);
        assert_eq!(left.iter().map(|m| m.nonce_str()).collect::<Vec<_>>(), [b.nonce_str()]);
        assert_eq!(unsent.keys().cloned().collect::<Vec<_>>(), [b.nonce_str().unwrap()]);
        // One known as not sent isn't the same text typed again; it goes by its nonce only.
        let mut unsent = HashMap::from([(a.nonce_str().unwrap(), std::sync::Arc::new(Unsent::default()))]);
        assert_eq!(still_waiting(me, vec![a.clone()], &[sent(id(ms + 10), json!({}))], &mut unsent).len(), 1);
        assert_eq!(unsent.len(), 1);
        assert!(still_waiting(me, vec![a.clone()], &[sent(id(ms + 10), json!({ "nonce": a.nonce_str() }))], &mut unsent).is_empty() && unsent.is_empty());
        // Only a file: another one without text says nothing about it.
        let file = Message { content: String::new(), ..a.clone() };
        let other = serde_json::from_value::<Message>(msg(id(ms + 10), 11, me, "", json!({}))).unwrap();
        assert_eq!(still_waiting(me, vec![file], &[other], &mut unsent).len(), 1);
        s.ready(&json!({ "user": { "id": me.to_string(), "username": "you" } }));
        assert_eq!((s.messages[&11].list.len(), s.unsent.len()), (2, 1));
        s.remove_pending(11, "779");
        s.remove_pending(11, "778");
        assert!(s.unsent.is_empty() && s.messages[&11].list.iter().all(|m| m.id != 0));
        // Somebody else signs in: nothing of the first one is left.
        s.add_pending(Message { channel_id: 11, nonce: Some(json!("780")), ..Default::default() });
        s.keep_unsent(11, "780", Unsent::default());
        s.ready(&json!({ "user": { "id": "4242", "username": "other" } }));
        assert!(s.messages.is_empty() && s.unsent.is_empty());
    }

    #[test]
    fn member_list_ops() {
        let mut s = store();
        s.apply(
            "GUILD_MEMBER_LIST_UPDATE",
            &json!({
                "guild_id": "100", "id": "everyone", "member_count": 3, "online_count": 2,
                "groups": [{ "id": "online", "count": 2 }],
                "ops": [{ "op": "SYNC", "range": [0, 99], "items": [
                    { "group": { "id": "online", "count": 2 } },
                    { "member": { "user": { "id": "2", "username": "alex" }, "roles": [], "presence": { "status": "online", "activities": [] } } },
                    { "member": { "user": { "id": "4", "username": "kim" }, "roles": [], "presence": { "status": "idle", "activities": [] } } }
                ]}]
            }),
        );
        s.apply("GUILD_MEMBER_LIST_UPDATE", &json!({ "guild_id": "100", "id": "everyone", "ops": [{ "op": "DELETE", "index": 1 }, { "op": "INSERT", "index": 2, "item": { "member": { "user": { "id": "5", "username": "lou" }, "roles": [] } } }] }));
        let l = s.member_list.as_ref().unwrap();
        let items: Vec<_> = l.items.iter().flatten().cloned().collect();
        assert_eq!(items, vec![ListItem::Group { id: "online".into(), count: 2 }, ListItem::Member(4), ListItem::Member(5)]);
        assert_eq!(s.status_of(4), "idle");
    }

    #[test]
    fn passive_updates_and_typing() {
        let mut s = store();
        s.apply("PASSIVE_UPDATE_V2", &json!({ "guild_id": "100", "updated_channels": [{ "id": "11", "last_message_id": "999" }], "updated_voice_states": [{ "user_id": "2", "channel_id": "13" }], "removed_voice_states": [] }));
        assert_eq!(s.channels[&11].last_message_id, Some(999));
        assert_eq!(s.voice_members(13).len(), 1);
        s.apply("TYPING_START", &json!({ "channel_id": "11", "user_id": "2", "timestamp": 0 }));
        assert_eq!(s.typing_in(11), vec![2]);
    }
}
