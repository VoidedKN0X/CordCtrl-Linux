// SPDX-License-Identifier: GPL-3.0-only
//! The REST endpoints CordCtrl uses, each with the body and query the web client sends.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

use super::model::*;
use super::rest::{ApiError, Body, Rest, Result};
use super::snowflake::{self, Id};

const PATH: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

pub fn enc(s: &str) -> String {
    utf8_percent_encode(s, PATH).to_string()
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| ApiError::Decode(e.to_string()))
}

/// Which messages to fetch.
#[derive(Clone, Copy, Debug)]
pub enum Around {
    Latest,
    Before(Id),
    After(Id),
    Around(Id),
}

/// A file to send: its name and bytes, and whether it's a spoiler.
#[derive(Clone, Debug)]
pub struct Upload {
    pub filename: String,
    pub data: Vec<u8>,
    pub spoiler: bool,
    pub description: Option<String>,
}

/// What a new message replies to.
#[derive(Clone, Debug)]
pub struct ReplyTo {
    pub message_id: Id,
    pub channel_id: Id,
    pub guild_id: Option<Id>,
    /// Ping the author of the message replied to.
    pub mention: bool,
}

/// A message of ours that couldn't be sent.
#[derive(Clone, Debug, Default)]
pub struct Unsent {
    pub guild: Option<Id>,
    pub text: String,
    pub reply: Option<ReplyTo>,
    pub files: Vec<Upload>,
    pub silent: bool,
    /// Why.
    pub error: String,
    /// No answer came: it may be on Discord after all.
    pub maybe: bool,
}

/// One page of search results.
#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    pub total: u64,
    pub messages: Vec<Message>,
}

/// A page of a channel's threads (forum posts).
#[derive(Clone, Debug, Default)]
pub struct ThreadPage {
    pub threads: Vec<Channel>,
    pub first_messages: Vec<Message>,
    pub has_more: bool,
    pub total: u64,
}

/// A pinned message.
#[derive(Clone, Debug)]
pub struct Pin {
    pub message: Message,
    pub pinned_at: Option<String>,
}

impl Rest {
    pub async fn me(&self) -> Result<User> {
        parse(self.get("/users/@me").await?)
    }

    pub async fn messages(&self, channel: Id, at: Around, limit: u32) -> Result<Vec<Message>> {
        let q = match at {
            Around::Latest => String::new(),
            Around::Before(id) => format!("&before={id}"),
            Around::After(id) => format!("&after={id}"),
            Around::Around(id) => format!("&around={id}"),
        };
        parse(self.get(&format!("/channels/{channel}/messages?limit={limit}{q}")).await?)
    }

    /// Uploads files to Discord's storage first (the web client's cloud upload), returning the
    /// attachment entries for the message.
    pub async fn upload(&self, channel: Id, files: &[Upload]) -> Result<Vec<Value>> {
        if files.is_empty() {
            return Ok(vec![]);
        }
        let list: Vec<Value> = files
            .iter()
            .enumerate()
            .map(|(i, f)| json!({ "filename": upload_name(f), "file_size": f.data.len(), "id": i.to_string(), "is_clip": false }))
            .collect();
        let r = self.post(&format!("/channels/{channel}/attachments"), json!({ "files": list })).await?;
        let slots = r.get("attachments").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        let mut out = vec![];
        for (i, f) in files.iter().enumerate() {
            let slot = slots.iter().find(|s| s.get("id").and_then(snowflake_or_str).as_deref() == Some(&i.to_string())).or(slots.get(i)).ok_or_else(|| ApiError::Decode("no upload address".into()))?;
            let url = slot.get("upload_url").and_then(|v| v.as_str()).unwrap_or_default();
            let name = slot.get("upload_filename").and_then(|v| v.as_str()).unwrap_or_default().to_string();
            self.put_upload(url, f.data.clone()).await?;
            let mut a = json!({ "id": i.to_string(), "filename": upload_name(f), "uploaded_filename": name });
            if let Some(d) = &f.description {
                a["description"] = json!(d);
            }
            out.push(a);
        }
        Ok(out)
    }

    /// Sends a message (what the web client sends: content, nonce, flags, the reply, uploads).
    pub async fn send(&self, channel: Id, content: &str, reply: Option<&ReplyTo>, files: &[Upload], sticker_ids: &[Id], silent: bool, nonce: &str) -> Result<Message> {
        let attachments = self.upload(channel, files).await?;
        let mut body = json!({
            "mobile_network_type": "unknown",
            "content": content,
            "nonce": nonce,
            "tts": false,
            "flags": if silent { message_flags::SUPPRESS_NOTIFICATIONS } else { 0 },
        });
        if let Some(r) = reply {
            let mut mr = json!({ "channel_id": r.channel_id.to_string(), "message_id": r.message_id.to_string() });
            if let Some(g) = r.guild_id {
                mr["guild_id"] = json!(g.to_string());
            }
            body["message_reference"] = mr;
            if !r.mention {
                body["allowed_mentions"] = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
            }
        }
        if !attachments.is_empty() {
            body["attachments"] = Value::Array(attachments);
            body["channel_id"] = json!(channel.to_string());
            body["type"] = json!(0);
            body["sticker_ids"] = json!([]);
        }
        if !sticker_ids.is_empty() {
            body["sticker_ids"] = json!(sticker_ids.iter().map(|i| i.to_string()).collect::<Vec<_>>());
        }
        parse(self.post(&format!("/channels/{channel}/messages"), body).await?)
    }

    pub async fn edit(&self, channel: Id, message: Id, content: &str) -> Result<Message> {
        parse(self.patch(&format!("/channels/{channel}/messages/{message}"), json!({ "content": content })).await?)
    }

    pub async fn delete_message(&self, channel: Id, message: Id) -> Result<()> {
        self.delete(&format!("/channels/{channel}/messages/{message}")).await.map(|_| ())
    }

    pub async fn react(&self, channel: Id, message: Id, emoji: &Emoji, add: bool) -> Result<()> {
        let e = enc(&emoji.api_name());
        if add {
            self.put(&format!("/channels/{channel}/messages/{message}/reactions/{e}/@me?location=Message%20Reaction%20Picker&type=0"), None).await.map(|_| ())
        } else {
            self.delete(&format!("/channels/{channel}/messages/{message}/reactions/{e}/0/@me?location=Message&burst=false")).await.map(|_| ())
        }
    }

    /// Who reacted with `emoji` (the first 100).
    pub async fn reactions(&self, channel: Id, message: Id, emoji: &Emoji) -> Result<Vec<User>> {
        parse(self.get(&format!("/channels/{channel}/messages/{message}/reactions/{}?limit=100&type=0", enc(&emoji.api_name()))).await?)
    }

    pub async fn typing(&self, channel: Id) -> Result<()> {
        self.post(&format!("/channels/{channel}/typing"), Value::Null).await.map(|_| ())
    }

    /// Marks `channel` read up to `message`.
    pub async fn ack(&self, channel: Id, message: Id, flags: Option<u64>) -> Result<()> {
        let mut body = json!({ "token": Value::Null, "last_viewed": snowflake::days_since_epoch() });
        if let Some(f) = flags {
            body["flags"] = json!(f);
        }
        self.post(&format!("/channels/{channel}/messages/{message}/ack"), body).await.map(|_| ())
    }

    /// Marks it unread from `message` on (the message before it is the last read one).
    pub async fn mark_unread(&self, channel: Id, before: Id, mentions: u32) -> Result<()> {
        let body = json!({ "token": Value::Null, "manual": true, "mention_count": mentions, "last_viewed": snowflake::days_since_epoch() });
        self.post(&format!("/channels/{channel}/messages/{before}/ack"), body).await.map(|_| ())
    }

    pub async fn pins(&self, channel: Id) -> Result<Vec<Pin>> {
        match self.get(&format!("/channels/{channel}/messages/pins?limit=50")).await {
            Ok(v) => {
                let items = v.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default();
                Ok(items
                    .into_iter()
                    .filter_map(|i| {
                        let m: Message = serde_json::from_value(i.get("message")?.clone()).ok()?;
                        Some(Pin { message: m, pinned_at: i.get("pinned_at").and_then(|p| p.as_str()).map(str::to_string) })
                    })
                    .collect())
            }
            Err(ApiError::Http { status: 404, .. }) => {
                let list: Vec<Message> = parse(self.get(&format!("/channels/{channel}/pins")).await?)?;
                Ok(list.into_iter().map(|m| Pin { message: m, pinned_at: None }).collect())
            }
            Err(e) => Err(e),
        }
    }

    pub async fn set_pinned(&self, channel: Id, message: Id, pinned: bool) -> Result<()> {
        let p = format!("/channels/{channel}/messages/pins/{message}");
        if pinned { self.put(&p, None).await.map(|_| ()) } else { self.delete(&p).await.map(|_| ()) }
    }

    /// Searches a server (or one DM when `guild` is None) for `query`. Discord may answer 202
    /// while it indexes; that comes back as an empty page.
    pub async fn search(&self, guild: Option<Id>, channel: Option<Id>, query: &str, offset: u32) -> Result<SearchPage> {
        let mut q = format!("?content={}", enc(query));
        if offset > 0 {
            q.push_str(&format!("&offset={offset}"));
        }
        let path = match guild {
            Some(g) => {
                if let Some(c) = channel {
                    q.push_str(&format!("&channel_id={c}"));
                }
                format!("/guilds/{g}/messages/search{q}")
            }
            None => format!("/channels/{}/messages/search{q}", channel.unwrap_or(0)),
        };
        let v = self.get(&path).await?;
        let total = v.get("total_results").and_then(|t| t.as_u64()).unwrap_or(0);
        let mut messages = vec![];
        for group in v.get("messages").and_then(|m| m.as_array()).cloned().unwrap_or_default() {
            // Each hit comes as a list with the hit first.
            let first = group.as_array().and_then(|g| g.first().cloned()).unwrap_or(group);
            if let Ok(m) = serde_json::from_value::<Message>(first) {
                messages.push(m);
            }
        }
        Ok(SearchPage { total, messages })
    }

    /// Recent messages that mention you (the inbox).
    pub async fn mentions(&self, before: Option<Id>) -> Result<Vec<Message>> {
        let b = before.map(|b| format!("&before={b}")).unwrap_or_default();
        parse(self.get(&format!("/users/@me/mentions?limit=25&roles=true&everyone=true{b}")).await?)
    }

    pub async fn profile(&self, user: Id, guild: Option<Id>) -> Result<Profile> {
        let g = guild.map(|g| format!("&guild_id={g}")).unwrap_or_default();
        parse(self.get(&format!("/users/{user}/profile?type=popout&with_mutual_guilds=true&with_mutual_friends=false&with_mutual_friends_count=false{g}")).await?)
    }

    /// Opens (or finds) the DM with `user`.
    pub async fn open_dm(&self, user: Id) -> Result<Channel> {
        parse(self.post("/users/@me/channels", json!({ "recipients": [user.to_string()] })).await?)
    }

    /// Threads (posts) of a channel, newest activity first.
    pub async fn threads(&self, channel: Id, archived: bool, offset: u32) -> Result<ThreadPage> {
        let v = self.get(&format!("/channels/{channel}/threads/search?archived={archived}&sort_by=last_message_time&sort_order=desc&limit=25&tag_setting=match_some&offset={offset}")).await?;
        Ok(ThreadPage {
            threads: v.get("threads").cloned().map(parse).transpose()?.unwrap_or_default(),
            first_messages: v.get("first_messages").cloned().map(parse).transpose()?.unwrap_or_default(),
            has_more: v.get("has_more").and_then(|h| h.as_bool()).unwrap_or(false),
            total: v.get("total_results").and_then(|t| t.as_u64()).unwrap_or(0),
        })
    }

    /// A new forum post (a thread with its first message).
    pub async fn new_post(&self, forum: Id, title: &str, content: &str, tags: &[Id]) -> Result<Channel> {
        let body = json!({
            "name": title,
            "auto_archive_duration": 4320,
            "applied_tags": tags.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
            "message": { "content": content },
        });
        parse(self.post(&format!("/channels/{forum}/threads?use_nested_fields=true"), body).await?)
    }

    pub async fn channel(&self, id: Id) -> Result<Channel> {
        parse(self.get(&format!("/channels/{id}")).await?)
    }

    /// Changes your notification settings for a server (None: for DMs).
    pub async fn guild_settings(&self, guild: Option<Id>, body: Value) -> Result<UserGuildSettings> {
        let g = guild.map(|g| g.to_string()).unwrap_or_else(|| "@me".into());
        parse(self.patch(&format!("/users/@me/guilds/{g}/settings"), body).await?)
    }

    /// Saves (part of) the preloaded settings protobuf, base64-encoded.
    pub async fn settings_proto(&self, settings_b64: &str) -> Result<Value> {
        self.patch("/users/@me/settings-proto/1", json!({ "settings": settings_b64 })).await
    }

    /// Signs this session out: Discord revokes the token.
    pub async fn logout(&self) -> Result<()> {
        self.post("/auth/logout", json!({ "provider": Value::Null, "voip_provider": Value::Null })).await.map(|_| ())
    }

    /// The slash commands usable here.
    pub async fn command_index(&self, guild: Option<Id>, channel: Id) -> Result<CommandIndex> {
        let path = match guild {
            Some(g) => format!("/guilds/{g}/application-command-index"),
            None => format!("/channels/{channel}/application-command-index"),
        };
        parse(self.get(&path).await?)
    }

    /// Runs a slash command (type 2) or presses a button / picks in a menu (type 3), as the web
    /// client does (multipart with payload_json).
    pub async fn interact(&self, payload: Value) -> Result<()> {
        self.request(reqwest::Method::POST, "/interactions", Body::PayloadJson(payload)).await.map(|_| ())
    }

    pub async fn vote(&self, channel: Id, message: Id, answers: &[u32]) -> Result<()> {
        let ids: Vec<String> = answers.iter().map(|a| a.to_string()).collect();
        self.put(&format!("/channels/{channel}/polls/{message}/answers/@me"), Some(json!({ "answer_ids": ids }))).await.map(|_| ())
    }

    /// QR sign-in: trades the ticket for the encrypted token.
    pub async fn remote_auth_login(&self, ticket: &str) -> Result<String> {
        let v = self.post("/users/@me/remote-auth/login", json!({ "ticket": ticket })).await?;
        v.get("encrypted_token").and_then(|t| t.as_str()).map(str::to_string).ok_or_else(|| ApiError::Decode("no token in the answer".into()))
    }

    /// The Gateway's address.
    pub async fn gateway_url(&self) -> Result<String> {
        let v = self.get("/gateway").await?;
        v.get("url").and_then(|u| u.as_str()).map(str::to_string).ok_or_else(|| ApiError::Decode("no gateway url".into()))
    }
}

fn upload_name(f: &Upload) -> String {
    if f.spoiler && !f.filename.starts_with("SPOILER_") { format!("SPOILER_{}", f.filename) } else { f.filename.clone() }
}

fn snowflake_or_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// An avatar, icon or emoji address on the CDN, `size` pixels, as PNG (the phone's GTK reads it
/// without extra image loaders).
pub fn cdn(ep: &super::Endpoints, path: &str, size: u32) -> String {
    format!("{}/{path}.png?size={size}", ep.cdn)
}

pub fn avatar_url(ep: &super::Endpoints, user: &User, size: u32) -> String {
    match &user.avatar {
        Some(h) => cdn(ep, &format!("avatars/{}/{h}", user.id), size),
        None => {
            // The default avatars: by the new-username rule (id >> 22) % 6, or the old tag % 5.
            let idx = match user.discriminator.as_deref().and_then(|d| d.parse::<u64>().ok()).filter(|d| *d != 0) {
                Some(d) => d % 5,
                None => (user.id >> 22) % 6,
            };
            format!("{}/embed/avatars/{idx}.png", ep.cdn)
        }
    }
}

pub fn guild_icon_url(ep: &super::Endpoints, guild: Id, hash: &str, size: u32) -> String {
    cdn(ep, &format!("icons/{guild}/{hash}"), size)
}

pub fn channel_icon_url(ep: &super::Endpoints, channel: Id, hash: &str, size: u32) -> String {
    cdn(ep, &format!("channel-icons/{channel}/{hash}"), size)
}

pub fn emoji_url(ep: &super::Endpoints, id: Id, size: u32) -> String {
    format!("{}/emojis/{id}.png?size={size}&quality=lossless", ep.cdn)
}

pub fn sticker_url(ep: &super::Endpoints, s: &StickerItem) -> String {
    let ext = if s.format_type == 4 { "gif" } else { "png" };
    format!("{}/stickers/{}.{ext}?size=160", ep.media, s.id)
}

pub fn banner_url(ep: &super::Endpoints, user: Id, hash: &str) -> String {
    cdn(ep, &format!("banners/{user}/{hash}"), 600)
}

/// A preview of an image from the media proxy, at most `w`×`h`, as PNG or JPEG.
pub fn preview_url(proxy_url: &str, w: u32, h: u32) -> String {
    let sep = if proxy_url.contains('?') { '&' } else { '?' };
    let lower = proxy_url.to_lowercase();
    let format = if lower.contains(".jpg") || lower.contains(".jpeg") { "jpeg" } else { "png" };
    format!("{proxy_url}{sep}format={format}&width={w}&height={h}")
}

/// A video's first frame from the media proxy.
pub fn video_thumb_url(proxy_url: &str) -> String {
    let sep = if proxy_url.contains('?') { '&' } else { '?' };
    format!("{proxy_url}{sep}format=jpeg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let ep = crate::discord::Endpoints::default();
        let u = User { id: 175928847299117063, username: "alex".into(), discriminator: Some("0".into()), ..Default::default() };
        assert_eq!(avatar_url(&ep, &u, 64), format!("https://cdn.discordapp.com/embed/avatars/{}.png", (175928847299117063u64 >> 22) % 6));
        assert_eq!(enc("👍"), "%F0%9F%91%8D");
        assert_eq!(enc("blob:12"), "blob%3A12");
        assert_eq!(preview_url("https://media.discordapp.net/attachments/1/2/a.webp?ex=1", 400, 300), "https://media.discordapp.net/attachments/1/2/a.webp?ex=1&format=png&width=400&height=300");
    }
}
