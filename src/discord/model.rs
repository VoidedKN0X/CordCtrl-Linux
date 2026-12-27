// SPDX-License-Identifier: GPL-3.0-only
//! Discord's objects, as far as CordCtrl uses them. Every field has a default, so a field Discord
//! adds, drops or nulls never breaks parsing.

use serde::{Deserialize, Serialize};

use super::snowflake::{self, Id};

pub mod channel_type {
    pub const TEXT: u8 = 0;
    pub const DM: u8 = 1;
    pub const VOICE: u8 = 2;
    pub const GROUP_DM: u8 = 3;
    pub const CATEGORY: u8 = 4;
    pub const ANNOUNCEMENT: u8 = 5;
    pub const ANNOUNCEMENT_THREAD: u8 = 10;
    pub const PUBLIC_THREAD: u8 = 11;
    pub const PRIVATE_THREAD: u8 = 12;
    pub const STAGE: u8 = 13;
    pub const DIRECTORY: u8 = 14;
    pub const FORUM: u8 = 15;
    pub const MEDIA: u8 = 16;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct User {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub username: String,
    pub global_name: Option<String>,
    pub discriminator: Option<String>,
    pub avatar: Option<String>,
    pub bot: bool,
    pub system: bool,
    pub banner: Option<String>,
    pub accent_color: Option<u32>,
    pub public_flags: u64,
    pub pronouns: Option<String>,
    pub bio: Option<String>,
}

impl User {
    /// The name people see: the display name, else the username.
    pub fn display_name(&self) -> &str {
        self.global_name.as_deref().filter(|s| !s.is_empty()).unwrap_or(&self.username)
    }
    /// "username", or "username#1234" for the few accounts (bots) that still have a tag.
    pub fn tag(&self) -> String {
        match self.discriminator.as_deref() {
            Some(d) if d != "0" && !d.is_empty() => format!("{}#{d}", self.username),
            _ => self.username.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Member {
    pub user: Option<User>,
    #[serde(with = "snowflake::opt_id")]
    pub user_id: Option<Id>,
    pub nick: Option<String>,
    pub avatar: Option<String>,
    #[serde(with = "snowflake::ids")]
    pub roles: Vec<Id>,
    pub joined_at: Option<String>,
    pub communication_disabled_until: Option<String>,
    pub pending: bool,
}

impl Member {
    pub fn id(&self) -> Id {
        self.user.as_ref().map(|u| u.id).or(self.user_id).unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RoleColors {
    pub primary_color: u32,
    pub secondary_color: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Role {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub name: String,
    pub color: u32,
    pub colors: Option<RoleColors>,
    pub position: i64,
    #[serde(with = "snowflake::bits")]
    pub permissions: u64,
    pub hoist: bool,
    pub managed: bool,
    pub mentionable: bool,
    pub icon: Option<String>,
    pub unicode_emoji: Option<String>,
}

impl Role {
    pub fn colour(&self) -> u32 {
        self.colors.as_ref().map(|c| c.primary_color).filter(|c| *c != 0).unwrap_or(self.color)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Overwrite {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    /// 0 a role, 1 a member.
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(with = "snowflake::bits")]
    pub allow: u64,
    #[serde(with = "snowflake::bits")]
    pub deny: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThreadMetadata {
    pub archived: bool,
    pub locked: bool,
    pub archive_timestamp: Option<String>,
    pub auto_archive_duration: u32,
    pub create_timestamp: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ForumTag {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub name: String,
    #[serde(with = "snowflake::opt_id")]
    pub emoji_id: Option<Id>,
    pub emoji_name: Option<String>,
    pub moderated: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Channel {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(with = "snowflake::opt_id")]
    pub guild_id: Option<Id>,
    pub position: i64,
    pub permission_overwrites: Vec<Overwrite>,
    pub name: Option<String>,
    pub topic: Option<String>,
    pub nsfw: bool,
    #[serde(with = "snowflake::opt_id")]
    pub last_message_id: Option<Id>,
    #[serde(with = "snowflake::opt_id")]
    pub parent_id: Option<Id>,
    #[serde(with = "snowflake::ids")]
    pub recipient_ids: Vec<Id>,
    pub recipients: Vec<User>,
    pub icon: Option<String>,
    #[serde(with = "snowflake::opt_id")]
    pub owner_id: Option<Id>,
    pub last_pin_timestamp: Option<String>,
    pub rate_limit_per_user: u32,
    pub thread_metadata: Option<ThreadMetadata>,
    pub member_count: u32,
    pub message_count: u32,
    pub available_tags: Vec<ForumTag>,
    #[serde(with = "snowflake::ids")]
    pub applied_tags: Vec<Id>,
    pub flags: u64,
    pub bitrate: u32,
    pub user_limit: u32,
}

impl Channel {
    pub fn is_thread(&self) -> bool {
        matches!(self.kind, channel_type::ANNOUNCEMENT_THREAD | channel_type::PUBLIC_THREAD | channel_type::PRIVATE_THREAD)
    }
    pub fn is_private(&self) -> bool {
        matches!(self.kind, channel_type::DM | channel_type::GROUP_DM)
    }
    pub fn is_voice(&self) -> bool {
        matches!(self.kind, channel_type::VOICE | channel_type::STAGE)
    }
    /// Forum and media channels: only threads ("posts") inside.
    pub fn is_thread_only(&self) -> bool {
        matches!(self.kind, channel_type::FORUM | channel_type::MEDIA)
    }
    /// Messages can be read here (text, announcements, threads, DMs; voice channels' text chat).
    pub fn has_messages(&self) -> bool {
        !matches!(self.kind, channel_type::CATEGORY | channel_type::FORUM | channel_type::MEDIA | channel_type::DIRECTORY)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Emoji {
    #[serde(with = "snowflake::opt_id")]
    pub id: Option<Id>,
    pub name: Option<String>,
    pub animated: bool,
    pub available: Option<bool>,
    #[serde(with = "snowflake::ids")]
    pub roles: Vec<Id>,
}

impl Emoji {
    /// The form used in reaction URLs: "name:id" for custom emoji, the character itself otherwise.
    pub fn api_name(&self) -> String {
        match self.id {
            Some(id) => format!("{}:{id}", self.name.as_deref().unwrap_or("_")),
            None => self.name.clone().unwrap_or_default(),
        }
    }
    /// The form used in messages: <:name:id> or <a:name:id>, or the character.
    pub fn message_form(&self) -> String {
        match self.id {
            Some(id) => format!("<{}:{}:{id}>", if self.animated { "a" } else { "" }, self.name.as_deref().unwrap_or("_")),
            None => self.name.clone().unwrap_or_default(),
        }
    }
    pub fn same(&self, o: &Emoji) -> bool {
        match (self.id, o.id) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.name == o.name,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StickerItem {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub name: String,
    /// 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    pub format_type: u8,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Attachment {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub filename: String,
    pub size: u64,
    pub url: String,
    pub proxy_url: String,
    pub content_type: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub description: Option<String>,
    pub duration_secs: Option<f64>,
    pub waveform: Option<String>,
    pub flags: u64,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        self.content_type.as_deref().is_some_and(|c| c.starts_with("image/")) || (self.width.is_some() && !self.is_video())
    }
    pub fn is_video(&self) -> bool {
        self.content_type.as_deref().is_some_and(|c| c.starts_with("video/"))
    }
    pub fn is_audio(&self) -> bool {
        self.content_type.as_deref().is_some_and(|c| c.starts_with("audio/"))
    }
    pub fn is_spoiler(&self) -> bool {
        self.filename.starts_with("SPOILER_") || self.flags & (1 << 3) != 0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmbedMedia {
    pub url: String,
    pub proxy_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmbedFooter {
    pub text: String,
    pub icon_url: Option<String>,
    pub proxy_icon_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmbedAuthor {
    pub name: String,
    pub url: Option<String>,
    pub icon_url: Option<String>,
    pub proxy_icon_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmbedProvider {
    pub name: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmbedField {
    pub name: String,
    pub value: String,
    pub inline: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Embed {
    pub title: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub timestamp: Option<String>,
    pub color: Option<u32>,
    pub footer: Option<EmbedFooter>,
    pub image: Option<EmbedMedia>,
    pub thumbnail: Option<EmbedMedia>,
    pub video: Option<EmbedMedia>,
    pub provider: Option<EmbedProvider>,
    pub author: Option<EmbedAuthor>,
    pub fields: Vec<EmbedField>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReactionCounts {
    pub burst: u32,
    pub normal: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Reaction {
    pub count: u32,
    pub count_details: ReactionCounts,
    pub me: bool,
    pub me_burst: bool,
    pub emoji: Emoji,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MessageReference {
    /// 0 a reply, 1 a forward.
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(with = "snowflake::opt_id")]
    pub message_id: Option<Id>,
    #[serde(with = "snowflake::opt_id")]
    pub channel_id: Option<Id>,
    #[serde(with = "snowflake::opt_id")]
    pub guild_id: Option<Id>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InteractionInfo {
    pub name: Option<String>,
    pub user: Option<User>,
    #[serde(rename = "type")]
    pub kind: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PollMedia {
    pub text: Option<String>,
    pub emoji: Option<Emoji>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PollAnswer {
    pub answer_id: u32,
    pub poll_media: PollMedia,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PollCount {
    pub id: u32,
    pub count: u32,
    pub me_voted: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PollResults {
    pub is_finalized: bool,
    pub answer_counts: Vec<PollCount>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Poll {
    pub question: PollMedia,
    pub answers: Vec<PollAnswer>,
    pub expiry: Option<String>,
    pub allow_multiselect: bool,
    pub results: Option<PollResults>,
}

/// A forwarded message's copy.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Snapshot {
    pub message: SnapshotMessage,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SnapshotMessage {
    pub content: String,
    pub timestamp: String,
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
    pub sticker_items: Vec<StickerItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Message {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    #[serde(with = "snowflake::id")]
    pub channel_id: Id,
    #[serde(with = "snowflake::opt_id")]
    pub guild_id: Option<Id>,
    pub author: User,
    pub member: Option<Member>,
    pub content: String,
    pub timestamp: String,
    pub edited_timestamp: Option<String>,
    pub tts: bool,
    pub mention_everyone: bool,
    pub mentions: Vec<User>,
    #[serde(with = "snowflake::ids")]
    pub mention_roles: Vec<Id>,
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
    pub reactions: Vec<Reaction>,
    pub pinned: bool,
    #[serde(rename = "type")]
    pub kind: u32,
    pub flags: u64,
    pub message_reference: Option<MessageReference>,
    pub referenced_message: Option<Box<Message>>,
    pub sticker_items: Vec<StickerItem>,
    pub components: Vec<serde_json::Value>,
    pub interaction_metadata: Option<InteractionInfo>,
    pub interaction: Option<InteractionInfo>,
    pub thread: Option<Channel>,
    pub poll: Option<Poll>,
    #[serde(with = "snowflake::opt_id")]
    pub webhook_id: Option<Id>,
    #[serde(with = "snowflake::opt_id")]
    pub application_id: Option<Id>,
    pub nonce: Option<serde_json::Value>,
    pub message_snapshots: Vec<Snapshot>,
    pub call: Option<serde_json::Value>,
}

pub mod message_flags {
    pub const CROSSPOSTED: u64 = 1 << 0;
    pub const SUPPRESS_EMBEDS: u64 = 1 << 2;
    pub const EPHEMERAL: u64 = 1 << 6;
    pub const LOADING: u64 = 1 << 7;
    pub const SUPPRESS_NOTIFICATIONS: u64 = 1 << 12;
    pub const VOICE_MESSAGE: u64 = 1 << 13;
    pub const COMPONENTS_V2: u64 = 1 << 15;
}

impl Message {
    /// When it was sent. (One that isn't on Discord yet has no ID: its nonce is made from the time it was written.)
    pub fn time_ms(&self) -> u64 {
        let id = if self.id == 0 { self.nonce_str().and_then(|n| n.parse().ok()).unwrap_or_else(|| snowflake::from_time_ms(snowflake::now_ms())) } else { self.id };
        snowflake::time_ms(id)
    }
    /// The nonce as text (it comes back as a string or a number).
    pub fn nonce_str(&self) -> Option<String> {
        match &self.nonce {
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(serde_json::Value::Number(n)) => Some(n.to_string()),
            _ => None,
        }
    }
    /// Plain messages and replies (the rest are system messages: joins, pins, calls, boosts…).
    pub fn is_regular(&self) -> bool {
        matches!(self.kind, 0 | 19 | 20 | 23)
    }
    pub fn mentions_user(&self, id: Id) -> bool {
        self.mentions.iter().any(|u| u.id == id)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReadState {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub read_state_type: u8,
    #[serde(with = "snowflake::opt_id")]
    pub last_message_id: Option<Id>,
    pub mention_count: u32,
    pub last_pin_timestamp: Option<String>,
    pub flags: u64,
    pub last_viewed: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MuteConfig {
    pub end_time: Option<String>,
    pub selected_time_window: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ChannelOverride {
    #[serde(with = "snowflake::id")]
    pub channel_id: Id,
    pub collapsed: bool,
    /// 0 all messages, 1 only mentions, 2 nothing, 3 the server's default.
    pub message_notifications: u8,
    pub muted: bool,
    pub mute_config: Option<MuteConfig>,
    pub flags: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UserGuildSettings {
    /// None: the settings for DMs.
    #[serde(with = "snowflake::opt_id")]
    pub guild_id: Option<Id>,
    /// 0 all messages, 1 only mentions, 2 nothing, 3 the server's default.
    pub message_notifications: u8,
    pub muted: bool,
    pub mute_config: Option<MuteConfig>,
    pub suppress_everyone: bool,
    pub suppress_roles: bool,
    pub mobile_push: bool,
    pub hide_muted_channels: bool,
    pub mute_scheduled_events: bool,
    pub notify_highlights: u8,
    pub flags: u64,
    pub channel_overrides: Vec<ChannelOverride>,
    pub version: u64,
}

impl Default for UserGuildSettings {
    fn default() -> Self {
        Self {
            guild_id: None,
            message_notifications: 3,
            muted: false,
            mute_config: None,
            suppress_everyone: false,
            suppress_roles: false,
            mobile_push: true,
            hide_muted_channels: false,
            mute_scheduled_events: false,
            notify_highlights: 0,
            flags: 0,
            channel_overrides: vec![],
            version: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Activity {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: u8,
    pub state: Option<String>,
    pub details: Option<String>,
    pub emoji: Option<Emoji>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Presence {
    pub status: String,
    pub activities: Vec<Activity>,
    pub client_status: serde_json::Value,
}

impl Presence {
    /// The custom status text (an activity of type 4).
    pub fn custom_status(&self) -> Option<&Activity> {
        self.activities.iter().find(|a| a.kind == 4)
    }
    /// What they're doing, in short ("Playing X", "Listening to Y") without the custom status.
    pub fn activity(&self) -> Option<&Activity> {
        self.activities.iter().find(|a| a.kind != 4)
    }
    pub fn on_mobile(&self) -> bool {
        self.client_status.get("mobile").is_some()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Relationship {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    /// 1 friend, 2 blocked, 3 incoming request, 4 outgoing request, 5 implicit.
    #[serde(rename = "type")]
    pub kind: u8,
    pub user: Option<User>,
    #[serde(with = "snowflake::opt_id")]
    pub user_id: Option<Id>,
    pub nickname: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VoiceState {
    #[serde(with = "snowflake::opt_id")]
    pub channel_id: Option<Id>,
    #[serde(with = "snowflake::id")]
    pub user_id: Id,
    #[serde(with = "snowflake::opt_id")]
    pub guild_id: Option<Id>,
    pub self_mute: bool,
    pub self_deaf: bool,
    pub self_video: bool,
    pub self_stream: Option<bool>,
}

/// A slash command, as the application command index lists it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Command {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    #[serde(with = "snowflake::id")]
    pub application_id: Id,
    #[serde(with = "snowflake::id")]
    pub version: Id,
    #[serde(rename = "type")]
    pub kind: u8,
    pub name: String,
    pub description: String,
    pub options: Vec<CommandOption>,
    pub dm_permission: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CommandOption {
    /// 1 sub command, 2 group, 3 string, 4 integer, 5 boolean, 6 user, 7 channel, 8 role,
    /// 9 mentionable, 10 number, 11 attachment.
    #[serde(rename = "type")]
    pub kind: u8,
    pub name: String,
    pub description: String,
    pub required: bool,
    pub choices: Vec<CommandChoice>,
    pub options: Vec<CommandOption>,
    pub autocomplete: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CommandChoice {
    pub name: String,
    pub value: serde_json::Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Application {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CommandIndex {
    pub application_commands: Vec<Command>,
    pub applications: Vec<Application>,
}

/// A user's profile (GET /users/{id}/profile).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub user: User,
    pub user_profile: Option<ProfileExtra>,
    pub guild_member: Option<Member>,
    pub guild_member_profile: Option<ProfileExtra>,
    pub mutual_guilds: Vec<MutualGuild>,
    pub premium_since: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProfileExtra {
    pub bio: Option<String>,
    pub pronouns: Option<String>,
    pub accent_color: Option<u32>,
    pub banner: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MutualGuild {
    #[serde(with = "snowflake::id")]
    pub id: Id,
    pub nick: Option<String>,
}

/// Parses a Discord ISO 8601 time ("2024-01-02T03:04:05.678000+00:00") to Unix milliseconds.
pub fn parse_time_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, l: usize| -> Option<i64> { s.get(a..a + l)?.parse().ok() };
    let (y, mo, d, h, mi, se) = (num(0, 4)?, num(5, 2)?, num(8, 2)?, num(11, 2)?, num(14, 2)?, num(17, 2)?);
    let mut rest = &s[19..];
    let mut ms = 0i64;
    if let Some(r) = rest.strip_prefix('.') {
        let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        let frac = format!("{digits:0<3}");
        ms = frac[..3].parse().unwrap_or(0);
        rest = &r[digits.len()..];
    }
    let mut offset = 0i64;
    if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        let oh: i64 = rest.get(1..3).and_then(|x| x.parse().ok()).unwrap_or(0);
        let om: i64 = rest.get(4..6).and_then(|x| x.parse().ok()).unwrap_or(0);
        offset = (oh * 60 + om) * 60 * if sign == '-' { -1 } else { 1 };
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let (yy, mm) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 86400 + h * 3600 + mi * 60 + se) - offset) * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time_ms("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(parse_time_ms("2016-04-30T11:18:25.796000+00:00"), Some(1462015105796));
        assert_eq!(parse_time_ms("2016-04-30T13:18:25.796+02:00"), Some(1462015105796));
        assert_eq!(parse_time_ms("nonsense"), None);
    }

    #[test]
    fn unsent_time() {
        // One that isn't on Discord yet has the time of its nonce, not the first second of Discord.
        let ms = 1462015105796;
        let m = Message { nonce: Some(serde_json::Value::String(snowflake::from_time_ms(ms).to_string())), ..Default::default() };
        assert_eq!(m.time_ms(), ms);
        assert!(Message::default().time_ms() > ms);
        assert_eq!(Message { id: snowflake::from_time_ms(ms), ..Default::default() }.time_ms(), ms);
    }

    #[test]
    fn lenient_message() {
        let m: Message = serde_json::from_str(r#"{"id":"5","channel_id":"6","author":{"id":"7","username":"alex","global_name":null},"content":"hi","type":0,"nonce":123,"unknown_field":[1,2]}"#).unwrap();
        assert_eq!(m.author.display_name(), "alex");
        assert_eq!(m.nonce_str().as_deref(), Some("123"));
        assert!(m.is_regular());
    }

    #[test]
    fn emoji_forms() {
        let e = Emoji { id: Some(9), name: Some("blob".into()), animated: true, ..Default::default() };
        assert_eq!(e.api_name(), "blob:9");
        assert_eq!(e.message_form(), "<a:blob:9>");
        let u = Emoji { name: Some("👍".into()), ..Default::default() };
        assert_eq!(u.api_name(), "👍");
    }
}
