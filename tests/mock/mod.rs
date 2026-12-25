// SPDX-License-Identifier: GPL-3.0-only
//! A local stand-in for Discord, for tests and for trying CordCtrl on a phone without an account:
//! the REST endpoints CordCtrl uses, the Gateway (zlib-stream, heartbeats, identify, resume, op 37
//! member lists, op 8 member requests), cloud uploads, the CDN (made-up PNG pictures) and the QR
//! remote auth Gateway. Everything is synthetic, written from Discord's public API documentation:
//! made-up people (Alex, Sam, Kim, Lou), servers and messages. Bound to 127.0.0.1 only.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use cordcore::discord::proto;
use cordcore::discord::zlib::Deflater;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message as Ws;

pub const TOKEN: &str = "mock-token.for-tests-only.0000";
pub const ME: u64 = 1_000_000_000_000_000_001;
pub const ALEX: u64 = 1_000_000_000_000_000_002;
pub const SAM: u64 = 1_000_000_000_000_000_003;
pub const KIM: u64 = 1_000_000_000_000_000_004;
pub const LOU: u64 = 1_000_000_000_000_000_005;
pub const BOT: u64 = 1_000_000_000_000_000_006;
pub const G_MAIN: u64 = 2_000_000_000_000_000_001;
pub const G_GAMES: u64 = 2_000_000_000_000_000_002;
pub const G_ART: u64 = 2_000_000_000_000_000_003;
pub const C_GENERAL: u64 = 3_000_000_000_000_000_001;
pub const C_RANDOM: u64 = 3_000_000_000_000_000_002;
pub const C_NEWS: u64 = 3_000_000_000_000_000_003;
pub const C_FORUM: u64 = 3_000_000_000_000_000_004;
pub const C_VOICE: u64 = 3_000_000_000_000_000_005;
pub const C_CAT: u64 = 3_000_000_000_000_000_006;
pub const C_STAFF: u64 = 3_000_000_000_000_000_007;
pub const C_THREAD: u64 = 3_000_000_000_000_000_008;
pub const C_POST1: u64 = 3_000_000_000_000_000_009;
pub const C_POST2: u64 = 3_000_000_000_000_000_010;
pub const C_GAMES: u64 = 3_000_000_000_000_000_020;
pub const C_ART: u64 = 3_000_000_000_000_000_030;
pub const C_CAPTCHA: u64 = 3_000_000_000_000_000_040;
pub const DM_ALEX: u64 = 4_000_000_000_000_000_001;
pub const DM_GROUP: u64 = 4_000_000_000_000_000_002;
pub const ROLE_MODS: u64 = 5_000_000_000_000_000_001;
pub const EMOJI_BLOB: u64 = 6_000_000_000_000_000_001;
pub const EMOJI_PARTY: u64 = 6_000_000_000_000_000_002;
pub const CMD_ROLL: u64 = 7_000_000_000_000_000_001;

const EPOCH: u64 = 1_420_070_400_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

fn sf(ms: u64, n: u64) -> u64 {
    ((ms - EPOCH) << 22) | (n & 0x3FFFFF)
}

fn iso(ms: u64) -> String {
    // A plain UTC ISO time.
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}000+00:00", rem / 3600, (rem % 3600) / 60, rem % 60, ms % 1000)
}

// ------------------------------------------------------------------ pictures

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A PNG of `w`×`h` drawn by `px(x, y) -> (r, g, b, a)`.
pub fn png(w: u32, h: u32, px: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((w * 4 + 1) * h) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend_from_slice(&px(x, y));
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut z, &raw).unwrap();
    let idat = z.finish().unwrap();
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let chunk = |out: &mut Vec<u8>, kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn hue_rgb(seed: u64) -> [u8; 3] {
    let palette = [[0x5B, 0x8D, 0xEF], [0xEF, 0x8F, 0x5B], [0x4C, 0xC2, 0x8A], [0xC2, 0x5B, 0xEF], [0xEF, 0x5B, 0x8F], [0xD9, 0xB8, 0x3C]];
    palette[(seed % palette.len() as u64) as usize]
}

/// A picture for a CDN path: avatars and icons a coloured square with a lighter circle, emoji a
/// round face, attachments a landscape.
fn picture(path: &str) -> Vec<u8> {
    let seed = path.bytes().fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64));
    if path.contains("attachments") || path.contains("landscape") {
        return png(480, 300, |x, y| {
            let sky = y < 180;
            let hill = (y as f32) > 200.0 + 30.0 * ((x as f32) / 60.0).sin();
            if hill {
                [0x3E, 0x8E + (y % 20) as u8, 0x4A, 255]
            } else if sky {
                let t = y as f32 / 180.0;
                [(0x87 as f32 * (1.0 - t) + 0xF6 as f32 * t) as u8, (0xC5 as f32 * (1.0 - t) + 0xD3 as f32 * t) as u8, (0xF5 as f32 * (1.0 - t) + 0xA0 as f32 * t) as u8, 255]
            } else {
                [0x6B, 0xA3, 0x5E, 255]
            }
        });
    }
    let [r, g, b] = hue_rgb(seed);
    let round = path.contains("emoji") || path.contains("stickers");
    png(96, 96, move |x, y| {
        let (dx, dy) = (x as i32 - 48, y as i32 - 44);
        let d2 = dx * dx + dy * dy;
        if round {
            if d2 > 44 * 44 {
                return [0, 0, 0, 0];
            }
            let eye = ((x as i32 - 34).pow(2) + (y as i32 - 36).pow(2) < 30) || ((x as i32 - 62).pow(2) + (y as i32 - 36).pow(2) < 30);
            let mouth = (60..64).contains(&y) && (32..64).contains(&x);
            if eye || mouth {
                return [0x22, 0x22, 0x22, 255];
            }
            return [0xFF, 0xCC, 0x4D, 255];
        }
        if d2 < 22 * 22 {
            [r.saturating_add(70), g.saturating_add(70), b.saturating_add(70), 255]
        } else if (y as i32) > 72 && dx.abs() < 34 {
            [r.saturating_add(50), g.saturating_add(50), b.saturating_add(50), 255]
        } else {
            [r, g, b, 255]
        }
    })
}

// ------------------------------------------------------------------ data

fn user(id: u64, name: &str, display: Option<&str>) -> Value {
    json!({ "id": id.to_string(), "username": name, "global_name": display, "discriminator": "0", "avatar": if id == SAM { Value::Null } else { json!(format!("a{id:x}")) }, "public_flags": 0 })
}

fn users() -> Vec<Value> {
    vec![
        user(ME, "you", Some("You")),
        user(ALEX, "alex", Some("Alex")),
        user(SAM, "sam", Some("Sam")),
        user(KIM, "kim", Some("Kim")),
        user(LOU, "lou", Some("Lou")),
        json!({ "id": BOT.to_string(), "username": "Dice", "global_name": null, "discriminator": "4242", "avatar": "bot", "bot": true }),
    ]
}

fn find_user(id: u64) -> Value {
    users().into_iter().find(|u| u["id"] == id.to_string()).unwrap_or_else(|| user(id, "someone", None))
}

pub struct State {
    pub messages: HashMap<u64, Vec<Value>>,
    pub uploads: HashMap<String, Vec<u8>>,
    pub counter: u64,
    pub reaction_puts: u32,
    pub pins: HashMap<u64, Vec<u64>>,
    pub read_states: HashMap<u64, Value>,
    pub guild_settings: HashMap<String, Value>,
    pub settings_status: String,
    pub logged_out: bool,
    pub requests: Vec<(String, String, HashMap<String, String>)>,
    pub tx: broadcast::Sender<(String, Value)>,
    /// Remote auth: a pending login to complete for each connection.
    pub ra_tickets: HashMap<String, Vec<u8>>,
    /// Drops every Gateway connection (tests of resume).
    pub drop_tx: broadcast::Sender<()>,
}

pub type Shared = Arc<Mutex<State>>;

impl State {
    fn next_id(&mut self) -> u64 {
        self.counter += 1;
        sf(now_ms(), self.counter)
    }
}

fn msg(id: u64, channel: u64, guild: Option<u64>, author: u64, content: &str, extra: Value) -> Value {
    let mut m = json!({
        "id": id.to_string(), "channel_id": channel.to_string(), "author": find_user(author), "content": content,
        "timestamp": iso(((id >> 22) + EPOCH) as u64), "edited_timestamp": null, "tts": false, "mention_everyone": false,
        "mentions": [], "mention_roles": [], "attachments": [], "embeds": [], "pinned": false, "type": 0, "flags": 0, "components": []
    });
    if let Some(g) = guild {
        m["guild_id"] = json!(g.to_string());
        m["member"] = json!({ "roles": if author == ALEX { json!([ROLE_MODS.to_string()]) } else { json!([]) }, "nick": if author == KIM { json!("Kimmy") } else { Value::Null }, "joined_at": "2024-01-01T00:00:00+00:00" });
    }
    if let (Some(o), Some(e)) = (m.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    m
}

fn history(base: &str) -> HashMap<u64, Vec<Value>> {
    let t0 = now_ms() - 3 * 3600 * 1000;
    let mut n = 0u64;
    let mut id = |mins: u64| {
        n += 1;
        sf(t0 + mins * 60_000, n)
    };
    let g = Some(G_MAIN);
    let mut general = vec![];
    let first = id(0);
    general.push(msg(first, C_GENERAL, g, ALEX, "Welcome to the **test server**! Read the rules in <#3000000000000000003> and say hi :wave:", json!({ "pinned": true })));
    general.push(msg(id(1), C_GENERAL, g, SAM, "hi everyone 👋", json!({ "reactions": [{ "emoji": { "id": null, "name": "👋" }, "count": 3, "count_details": { "burst": 0, "normal": 3 }, "me": true, "me_burst": false, "burst_colors": [] }] })));
    general.push(msg(id(2), C_GENERAL, g, KIM, "Markdown check: *italics*, __underline__, ~~struck~~, `inline code`, ||a spoiler|| and a [masked link](https://example.org).\n> a quote\n> on two lines\n-# small print", json!({})));
    general.push(msg(id(3), C_GENERAL, g, KIM, "```rust\nfn main() {\n    println!(\"Hello, phone!\");\n}\n```", json!({})));
    general.push(msg(id(5), C_GENERAL, g, LOU, "# Heading\n## Smaller\n- one\n- two\n  - nested\n1. first\n2. second\nThe meeting is <t:1767225600:F> (<t:1767225600:R>)", json!({})));
    general.push(msg(id(7), C_GENERAL, g, ALEX, "Look at this view", json!({
        "attachments": [{ "id": "8000000000000000001", "filename": "landscape.png", "size": 52344, "url": format!("{base}/cdn/attachments/1/2/landscape.png"), "proxy_url": format!("{base}/media/attachments/1/2/landscape.png"), "content_type": "image/png", "width": 480, "height": 300 }],
        "reactions": [{ "emoji": { "id": EMOJI_BLOB.to_string(), "name": "blob" }, "count": 2, "count_details": { "burst": 0, "normal": 2 }, "me": false, "me_burst": false, "burst_colors": [] }, { "emoji": { "id": null, "name": "😍" }, "count": 1, "count_details": { "burst": 0, "normal": 1 }, "me": false, "me_burst": false, "burst_colors": [] }]
    })));
    let replied = msg(id(8), C_GENERAL, g, SAM, "Where was that taken?", json!({}));
    general.push(replied.clone());
    general.push(msg(id(9), C_GENERAL, g, ALEX, "In the hills, <@1000000000000000003>. <:blob:6000000000000000001>", json!({
        "type": 19, "message_reference": { "message_id": replied["id"], "channel_id": C_GENERAL.to_string(), "guild_id": G_MAIN.to_string() }, "referenced_message": replied,
        "mentions": [find_user(SAM)]
    })));
    general.push(msg(id(11), C_GENERAL, g, LOU, "https://example.org/article", json!({
        "embeds": [{ "type": "article", "url": "https://example.org/article", "title": "An example article", "description": "A short description of a page, with **markdown** in it.", "color": 5793266, "provider": { "name": "Example" }, "thumbnail": { "url": format!("{base}/cdn/attachments/thumb/landscape.png"), "proxy_url": format!("{base}/media/attachments/thumb/landscape.png"), "width": 480, "height": 300 } }]
    })));
    general.push(msg(id(12), C_GENERAL, g, BOT, "", json!({
        "embeds": [{ "type": "rich", "title": "Dice roll", "description": "You rolled a **6**", "color": 15548997, "author": { "name": "Dice", "icon_url": format!("{base}/cdn/avatars/bot.png") }, "fields": [{ "name": "Die", "value": "d6", "inline": true }, { "name": "Result", "value": "6", "inline": true }], "footer": { "text": "Rolled fairly" }, "timestamp": iso(t0) }],
        "interaction_metadata": { "type": 2, "name": "roll", "user": find_user(KIM) }, "type": 20, "application_id": BOT.to_string(),
        "components": [{ "type": 1, "components": [{ "type": 2, "style": 1, "label": "Roll again", "custom_id": "reroll" }, { "type": 2, "style": 5, "label": "Rules", "url": "https://example.org/dice" }] }]
    })));
    general.push(msg(id(14), C_GENERAL, g, SAM, "", json!({ "sticker_items": [{ "id": "9000000000000000001", "name": "Wave", "format_type": 1 }] })));
    general.push(msg(id(15), C_GENERAL, g, KIM, "Lunch?", json!({ "poll": { "question": { "text": "Where shall we eat?" }, "answers": [{ "answer_id": 1, "poll_media": { "text": "Pizza", "emoji": { "name": "🍕" } } }, { "answer_id": 2, "poll_media": { "text": "Noodles", "emoji": { "name": "🍜" } } }], "expiry": iso(now_ms() + 86_400_000), "allow_multiselect": false, "results": { "is_finalized": false, "answer_counts": [{ "id": 1, "count": 2, "me_voted": false }, { "id": 2, "count": 1, "me_voted": false }] } } })));
    general.push(msg(id(16), C_GENERAL, g, ALEX, "", json!({ "message_reference": { "type": 1, "channel_id": C_NEWS.to_string(), "message_id": "1" }, "message_snapshots": [{ "message": { "content": "Forwarded: the server opens on Friday", "timestamp": iso(t0), "attachments": [], "embeds": [] } }] })));
    general.push(msg(id(17), C_GENERAL, g, LOU, "", json!({ "type": 7 })));
    general.push(msg(id(18), C_GENERAL, g, ALEX, "<@1000000000000000001> can you check the new channel? @everyone", json!({ "mentions": [find_user(ME)], "mention_everyone": true, "thread": { "id": C_THREAD.to_string(), "type": 11, "name": "Planning", "parent_id": C_GENERAL.to_string(), "guild_id": G_MAIN.to_string(), "message_count": 2, "thread_metadata": { "archived": false, "locked": false, "auto_archive_duration": 1440 } } })));
    let mut map = HashMap::new();
    // CORDMOCK_FILM=<file>: a video as the newest message.
    if std::env::var("CORDMOCK_FILM").is_ok() {
        general.push(msg(id(90), C_GENERAL, g, ALEX, "The river", json!({
            "attachments": [{ "id": "8000000000000000090", "filename": "river.mp4", "size": 500000, "url": format!("{base}/cdn/attachments/1/2/river.mp4"), "proxy_url": format!("{base}/media/attachments/1/2/river.mp4"), "content_type": "video/mp4", "width": 640, "height": 360 }]
        })));
    }
    map.insert(C_GENERAL, general);
    map.insert(C_RANDOM, vec![msg(id(20), C_RANDOM, g, SAM, "random thoughts go here", json!({}))]);
    map.insert(C_NEWS, vec![msg(id(21), C_NEWS, g, ALEX, "**Rules**\n1. Be kind\n2. No spam", json!({}))]);
    map.insert(C_THREAD, vec![msg(id(22), C_THREAD, g, ALEX, "Thread starts here", json!({})), msg(id(23), C_THREAD, g, KIM, "Sounds good", json!({}))]);
    map.insert(C_POST1, vec![msg(id(24), C_POST1, g, LOU, "How do I set up notifications per channel?", json!({}))]);
    map.insert(C_POST2, vec![msg(id(25), C_POST2, g, SAM, "Share your desk setups!", json!({ "attachments": [{ "id": "8000000000000000002", "filename": "desk.png", "size": 1000, "url": format!("{base}/cdn/attachments/3/4/landscape.png"), "proxy_url": format!("{base}/media/attachments/3/4/landscape.png"), "content_type": "image/png", "width": 480, "height": 300 }] }))]);
    map.insert(C_GAMES, vec![msg(id(26), C_GAMES, Some(G_GAMES), KIM, "Anyone up for a round tonight?", json!({}))]);
    map.insert(C_ART, vec![msg(id(27), C_ART, Some(G_ART), LOU, "New sketch is up", json!({}))]);
    map.insert(DM_ALEX, vec![msg(id(30), DM_ALEX, None, ALEX, "Hey! Are you coming on Saturday?", json!({})), msg(id(31), DM_ALEX, None, ME, "Yes, see you there", json!({})), msg(id(32), DM_ALEX, None, ALEX, "Great 🎉", json!({}))]);
    map.insert(DM_GROUP, vec![msg(id(33), DM_GROUP, None, SAM, "Group chat for the trip", json!({})), msg(id(34), DM_GROUP, None, KIM, "", json!({ "type": 3, "call": { "participants": [KIM.to_string()], "ended_timestamp": iso(t0) } }))]);
    map
}

fn channel(id: u64, kind: u8, name: &str, parent: Option<u64>, pos: i64, last: Option<&Vec<Value>>, extra: Value) -> Value {
    let mut c = json!({ "id": id.to_string(), "type": kind, "name": name, "position": pos, "parent_id": parent.map(|p| p.to_string()), "permission_overwrites": [], "nsfw": false, "flags": 0 });
    if let Some(l) = last.and_then(|l| l.last()) {
        c["last_message_id"] = l["id"].clone();
    }
    if let (Some(o), Some(e)) = (c.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    c
}

fn ready(st: &State) -> Value {
    let h = &st.messages;
    let everyone_perms = (1u64 << 10 | 1 << 11 | 1 << 6 | 1 << 14 | 1 << 15 | 1 << 16 | 1 << 18 | 1 << 31 | 1 << 38).to_string();
    let main = json!({
        "id": G_MAIN.to_string(), "joined_at": "2024-01-01T00:00:00+00:00", "large": false, "member_count": 5, "data_mode": "full",
        "properties": { "id": G_MAIN.to_string(), "name": "Linux Phones", "icon": "main", "owner_id": ALEX.to_string(), "default_message_notifications": 1, "description": "A made-up server for trying CordCtrl" },
        "roles": [
            { "id": G_MAIN.to_string(), "name": "@everyone", "permissions": everyone_perms, "position": 0, "color": 0 },
            { "id": ROLE_MODS.to_string(), "name": "Moderators", "permissions": (1u64 << 13).to_string(), "position": 1, "color": 0x2ECC71, "hoist": true }
        ],
        "emojis": [{ "id": EMOJI_BLOB.to_string(), "name": "blob", "animated": false, "available": true, "roles": [] }, { "id": EMOJI_PARTY.to_string(), "name": "partyblob", "animated": false, "available": true, "roles": [] }],
        "stickers": [{ "id": "9000000000000000001", "name": "Wave", "format_type": 1 }],
        "channels": [
            channel(C_GENERAL, 0, "general", None, 0, h.get(&C_GENERAL), json!({ "topic": "Talk about anything" })),
            channel(C_NEWS, 5, "rules-and-news", None, 1, h.get(&C_NEWS), json!({})),
            channel(C_CAT, 4, "Hangout", None, 2, None, json!({})),
            channel(C_RANDOM, 0, "random", Some(C_CAT), 0, h.get(&C_RANDOM), json!({})),
            channel(C_FORUM, 15, "help-forum", Some(C_CAT), 1, None, json!({ "last_message_id": h.get(&C_POST2).and_then(|l| l.last()).map(|m| m["id"].clone()), "available_tags": [{ "id": "11", "name": "Question", "emoji_name": "❓" }, { "id": "12", "name": "Show-off", "emoji_name": "✨" }] })),
            channel(C_VOICE, 2, "Lounge", Some(C_CAT), 2, None, json!({ "bitrate": 64000, "user_limit": 0 })),
            channel(C_STAFF, 0, "staff-only", Some(C_CAT), 3, None, json!({ "permission_overwrites": [{ "id": G_MAIN.to_string(), "type": 0, "allow": "0", "deny": "1024" }] })),
            channel(C_CAPTCHA, 0, "bot-commands", Some(C_CAT), 4, None, json!({})),
        ],
        "threads": [channel(C_THREAD, 11, "Planning", Some(C_GENERAL), 0, h.get(&C_THREAD), json!({ "guild_id": G_MAIN.to_string(), "thread_metadata": { "archived": false, "locked": false, "auto_archive_duration": 1440 }, "message_count": 2, "member_count": 3 }))],
    });
    let games = json!({
        "id": G_GAMES.to_string(), "joined_at": "2024-02-01T00:00:00+00:00", "member_count": 3,
        "properties": { "name": "Game Night", "icon": "games", "owner_id": KIM.to_string(), "default_message_notifications": 0 },
        "roles": [{ "id": G_GAMES.to_string(), "permissions": everyone_perms }], "emojis": [], "stickers": [],
        "channels": [channel(C_GAMES, 0, "lobby", None, 0, h.get(&C_GAMES), json!({}))], "threads": []
    });
    let art = json!({
        "id": G_ART.to_string(), "joined_at": "2024-03-01T00:00:00+00:00", "member_count": 2,
        "properties": { "name": "Sketch Club", "icon": Value::Null, "owner_id": LOU.to_string(), "default_message_notifications": 1 },
        "roles": [{ "id": G_ART.to_string(), "permissions": everyone_perms }], "emojis": [], "stickers": [],
        "channels": [channel(C_ART, 0, "sketches", None, 0, h.get(&C_ART), json!({}))], "threads": []
    });
    let folders = vec![proto::Folder { id: Some(42), name: Some("Hobbies".into()), color: Some(0x5865F2), guild_ids: vec![G_GAMES, G_ART] }, proto::Folder { id: None, name: None, color: None, guild_ids: vec![G_MAIN] }];
    let mut gs: Vec<Value> = st.guild_settings.values().cloned().collect();
    if !st.guild_settings.contains_key(&G_MAIN.to_string()) {
        gs.push(json!({ "guild_id": G_MAIN.to_string(), "message_notifications": 3, "muted": false, "suppress_everyone": false, "suppress_roles": false, "channel_overrides": [{ "channel_id": C_RANDOM.to_string(), "muted": true, "message_notifications": 3, "mute_config": null, "collapsed": false }], "version": 1 }));
    }
    let mut reads = vec![
        json!({ "id": C_GENERAL.to_string(), "last_message_id": h[&C_GENERAL][4]["id"], "mention_count": 1 }),
        json!({ "id": DM_ALEX.to_string(), "last_message_id": h[&DM_ALEX][1]["id"], "mention_count": 1 }),
        json!({ "id": C_NEWS.to_string(), "last_message_id": h[&C_NEWS][0]["id"], "mention_count": 0 }),
        json!({ "id": C_ART.to_string(), "last_message_id": h[&C_ART][0]["id"], "mention_count": 0 }),
    ];
    for v in st.read_states.values() {
        reads.retain(|r| r["id"] != v["id"]);
        reads.push(v.clone());
    }
    let mut out = json!({
        "v": 9,
        "user": { "id": ME.to_string(), "username": "you", "global_name": "You", "discriminator": "0", "avatar": "me", "email": null, "verified": true, "mfa_enabled": false, "premium_type": 0 },
        "users": users(),
        "guilds": [main, games, art],
        "merged_members": [[{ "user_id": ME.to_string(), "roles": [], "joined_at": "2024-01-01T00:00:00+00:00", "nick": null }], [{ "user_id": ME.to_string(), "roles": [] }], [{ "user_id": ME.to_string(), "roles": [] }]],
        "private_channels": [
            { "id": DM_ALEX.to_string(), "type": 1, "recipient_ids": [ALEX.to_string()], "last_message_id": h[&DM_ALEX].last().unwrap()["id"] },
            { "id": DM_GROUP.to_string(), "type": 3, "recipient_ids": [SAM.to_string(), KIM.to_string()], "name": "Trip planning", "icon": null, "owner_id": SAM.to_string(), "last_message_id": h[&DM_GROUP].last().unwrap()["id"] }
        ],
        "read_state": { "entries": reads, "partial": false, "version": 3 },
        "user_guild_settings": { "entries": gs, "partial": false, "version": 2 },
        "user_settings_proto": proto::encode_settings(&folders, &st.settings_status),
        "relationships": [{ "id": ALEX.to_string(), "type": 1, "user_id": ALEX.to_string(), "nickname": null }, { "id": SAM.to_string(), "type": 1, "user_id": SAM.to_string() }],
        "sessions": [{ "session_id": "all", "status": st.settings_status, "activities": [] }],
        "session_id": "mock-session-1",
        "resume_gateway_url": "",
        "session_type": "normal",
        "country_code": "BE",
        "auth_session_id_hash": "x",
        "analytics_token": "x",
        "api_code_version": 1
    });
    // CORDMOCK_ROWS=<n>: n more group chats and n more servers, so every list is longer than a screen
    // (for checks that need a list to scroll).
    if let Some(n) = std::env::var("CORDMOCK_ROWS").ok().and_then(|v| v.parse::<u64>().ok()) {
        for i in 0..n {
            let (dm, g) = (7_700_000_000_000_000_000 + i, 7_800_000_000_000_000_000 + i);
            out["private_channels"].as_array_mut().unwrap().push(json!({ "id": dm.to_string(), "type": 3, "recipient_ids": [SAM.to_string()], "name": format!("Walking group {}", i + 1), "icon": null, "owner_id": SAM.to_string(), "last_message_id": null }));
            out["guilds"].as_array_mut().unwrap().push(json!({
                "id": g.to_string(), "joined_at": "2024-04-01T00:00:00+00:00", "member_count": 2,
                "properties": { "name": format!("Reading circle {}", i + 1), "icon": Value::Null, "owner_id": LOU.to_string(), "default_message_notifications": 1 },
                "roles": [{ "id": g.to_string(), "permissions": everyone_perms }], "emojis": [], "stickers": [],
                "channels": [channel(g + 500, 0, "books", None, 0, None, json!({}))], "threads": []
            }));
            out["merged_members"].as_array_mut().unwrap().push(json!([{ "user_id": ME.to_string(), "roles": [] }]));
        }
    }
    out
}

fn supplemental() -> Value {
    json!({
        "guilds": [{ "id": G_MAIN.to_string(), "voice_states": [{ "user_id": LOU.to_string(), "channel_id": C_VOICE.to_string(), "self_mute": false, "self_deaf": false }], "activity_instances": [] }, { "id": G_GAMES.to_string(), "voice_states": [] }, { "id": G_ART.to_string(), "voice_states": [] }],
        "merged_members": [[{ "user_id": ALEX.to_string(), "roles": [ROLE_MODS.to_string()] }, { "user_id": KIM.to_string(), "roles": [], "nick": "Kimmy" }, { "user_id": SAM.to_string(), "roles": [] }, { "user_id": LOU.to_string(), "roles": [] }], [], []],
        "merged_presences": { "friends": [
            { "user_id": ALEX.to_string(), "status": "online", "activities": [{ "type": 4, "name": "Custom Status", "state": "Baking bread", "emoji": { "name": "🍞" } }], "client_status": { "mobile": "online" } },
            { "user_id": SAM.to_string(), "status": "idle", "activities": [{ "type": 0, "name": "Chess" }], "client_status": { "desktop": "idle" } }
        ], "guilds": [[{ "user_id": KIM.to_string(), "status": "dnd", "activities": [], "client_status": { "web": "dnd" } }], [], []] },
        "lazy_private_channels": [],
        "disclose": []
    })
}

// ------------------------------------------------------------------ HTTP

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn json(&self) -> Value {
        if let Some(ct) = self.headers.get("content-type") {
            if ct.starts_with("multipart/form-data") {
                let text = String::from_utf8_lossy(&self.body);
                if let Some(i) = text.find("\r\n\r\n") {
                    let rest = &text[i + 4..];
                    let end = rest.find("\r\n--").unwrap_or(rest.len());
                    return serde_json::from_str(&rest[..end]).unwrap_or(Value::Null);
                }
            }
        }
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

async fn read_request(r: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Option<Request> {
    let mut line = String::new();
    if r.read_line(&mut line).await.ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).await.ok()?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await.ok()?;
    let (path, q) = target.split_once('?').unwrap_or((&target, ""));
    let query = q.split('&').filter(|x| !x.is_empty()).map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (k.to_string(), pct_decode(v))
    }).collect();
    Some(Request { method, path: pct_decode(path), query, headers, body })
}

struct Response {
    status: u16,
    body: Vec<u8>,
    ctype: &'static str,
    headers: Vec<(String, String)>,
}

fn ok(v: Value) -> Response {
    Response { status: 200, body: v.to_string().into_bytes(), ctype: "application/json", headers: vec![] }
}

fn status(code: u16, v: Value) -> Response {
    Response { status: code, body: v.to_string().into_bytes(), ctype: "application/json", headers: vec![] }
}

fn empty() -> Response {
    Response { status: 204, body: vec![], ctype: "application/json", headers: vec![] }
}

fn emit(st: &State, t: &str, d: Value) {
    let _ = st.tx.send((t.to_string(), d));
}

fn route(state: &Shared, base: &str, req: &Request) -> Response {
    let mut st = state.lock().unwrap();
    st.requests.push((req.method.clone(), req.path.clone(), req.headers.clone()));
    // Files.
    if let Some(p) = req.path.strip_prefix("/cdn/").or_else(|| req.path.strip_prefix("/media/")) {
        if let Some(film) = std::env::var("CORDMOCK_FILM").ok().filter(|_| p.ends_with("river.mp4")) {
            return Response { status: 200, body: std::fs::read(film).unwrap_or_default(), ctype: "video/mp4", headers: vec![] };
        }
        return Response { status: 200, body: picture(p), ctype: "image/png", headers: vec![] };
    }
    if req.path.starts_with("/upload/") {
        st.uploads.insert(req.path.trim_start_matches("/upload/").to_string(), req.body.clone());
        return empty();
    }
    if req.path == "/app" {
        return Response { status: 200, body: b"<html><script src=\"/assets/web.js\"></script></html>".to_vec(), ctype: "text/html", headers: vec![] };
    }
    if req.path == "/assets/web.js" {
        return Response { status: 200, body: b"window.x={buildNumber:\"423456\"};".to_vec(), ctype: "text/javascript", headers: vec![] };
    }
    let Some(p) = req.path.strip_prefix("/api/v9") else { return status(404, json!({ "message": "404: Not Found", "code": 0 })) };
    if p == "/users/@me/remote-auth/login" && req.method == "POST" {
        let ticket = req.json()["ticket"].as_str().unwrap_or_default().to_string();
        return match st.ra_tickets.remove(&ticket) {
            Some(enc) => ok(json!({ "encrypted_token": base64::engine::general_purpose::STANDARD.encode(enc) })),
            None => status(400, json!({ "message": "Invalid ticket", "code": 50035 })),
        };
    }
    if req.headers.get("authorization").map(String::as_str) != Some(TOKEN) || st.logged_out {
        return status(401, json!({ "message": "401: Unauthorized", "code": 0 }));
    }
    let seg: Vec<&str> = p.trim_start_matches('/').split('/').collect();
    let id = |i: usize| seg.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let rl = |mut r: Response, bucket: &str, remaining: u32| {
        r.headers.push(("X-RateLimit-Bucket".into(), bucket.into()));
        r.headers.push(("X-RateLimit-Limit".into(), "5".into()));
        r.headers.push(("X-RateLimit-Remaining".into(), remaining.to_string()));
        r.headers.push(("X-RateLimit-Reset-After".into(), "1.000".into()));
        r
    };
    match (req.method.as_str(), seg.as_slice()) {
        ("GET", ["users", "@me"]) => ok(find_user(ME)),
        ("GET", ["gateway"]) => ok(json!({ "url": format!("{}/gateway", base.replacen("http", "ws", 1)) })),
        ("GET", ["channels", _, "messages"]) => {
            let c = id(1);
            let limit: usize = req.query.get("limit").and_then(|l| l.parse().ok()).unwrap_or(50);
            let mut list: Vec<Value> = st.messages.get(&c).cloned().unwrap_or_default();
            let idof = |m: &Value| m["id"].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            if let Some(b) = req.query.get("before").and_then(|b| b.parse::<u64>().ok()) {
                list.retain(|m| idof(m) < b);
            }
            if let Some(a) = req.query.get("after").and_then(|b| b.parse::<u64>().ok()) {
                list.retain(|m| idof(m) > a);
            }
            if let Some(a) = req.query.get("around").and_then(|b| b.parse::<u64>().ok()) {
                let pos = list.iter().position(|m| idof(m) >= a).unwrap_or(0);
                let start = pos.saturating_sub(limit / 2);
                list = list.into_iter().skip(start).take(limit).collect();
            }
            let n = list.len();
            let mut out: Vec<Value> = list.into_iter().skip(n.saturating_sub(limit)).collect();
            out.reverse();
            rl(ok(json!(out)), "messages-get", 4)
        }
        ("POST", ["channels", _, "attachments"]) => {
            let files = req.json()["files"].as_array().cloned().unwrap_or_default();
            let out: Vec<Value> = files.iter().map(|f| {
                let name = format!("{}/{}", st.counter + 1, f["filename"].as_str().unwrap_or("file"));
                json!({ "id": f["id"], "upload_url": format!("{base}/upload/{name}"), "upload_filename": name })
            }).collect();
            st.counter += 1;
            ok(json!({ "attachments": out }))
        }
        ("POST", ["channels", _, "messages"]) => {
            let c = id(1);
            let body = req.json();
            if c == C_CAPTCHA && !req.headers.contains_key("x-captcha-key") {
                return status(400, json!({ "captcha_key": ["captcha-required"], "captcha_sitekey": "10000000-ffff-ffff-ffff-000000000001", "captcha_service": "hcaptcha", "captcha_rqdata": "rq", "captcha_rqtoken": "rqtoken" }));
            }
            if c == C_CAPTCHA && req.headers.get("x-captcha-rqtoken").map(String::as_str) != Some("rqtoken") {
                return status(400, json!({ "message": "bad captcha", "code": 0 }));
            }
            let mid = st.next_id();
            let guild = if c == DM_ALEX || c == DM_GROUP { None } else if c == C_GAMES { Some(G_GAMES) } else if c == C_ART { Some(G_ART) } else { Some(G_MAIN) };
            let mut attachments = vec![];
            for a in body["attachments"].as_array().cloned().unwrap_or_default() {
                let up = a["uploaded_filename"].as_str().unwrap_or_default().to_string();
                let size = st.uploads.get(&up).map(|b| b.len()).unwrap_or(0);
                let name = a["filename"].as_str().unwrap_or("file").to_string();
                let image = name.ends_with(".png") || name.ends_with(".jpg");
                attachments.push(json!({ "id": st.next_id().to_string(), "filename": name, "size": size, "url": format!("{base}/cdn/attachments/{up}"), "proxy_url": format!("{base}/media/attachments/{up}"), "content_type": if image { "image/png" } else { "application/octet-stream" }, "width": if image { json!(480) } else { Value::Null }, "height": if image { json!(300) } else { Value::Null } }));
            }
            let mut extra = json!({ "nonce": body["nonce"], "attachments": attachments, "flags": body["flags"] });
            if let Some(r) = body.get("message_reference") {
                extra["type"] = json!(19);
                extra["message_reference"] = r.clone();
                let rid = r["message_id"].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                if let Some(orig) = st.messages.get(&c).and_then(|l| l.iter().find(|m| m["id"] == rid.to_string())) {
                    extra["referenced_message"] = orig.clone();
                }
            }
            let content = body["content"].as_str().unwrap_or_default().to_string();
            let m = msg(mid, c, guild, ME, &content, extra);
            st.messages.entry(c).or_default().push(m.clone());
            emit(&st, "MESSAGE_CREATE", m.clone());
            rl(ok(m), "messages-post", 4)
        }
        ("PATCH", ["channels", _, "messages", _]) => {
            let (c, mid) = (id(1), id(3));
            let content = req.json()["content"].as_str().unwrap_or_default().to_string();
            let Some(m) = st.messages.get_mut(&c).and_then(|l| l.iter_mut().find(|m| m["id"] == mid.to_string())) else { return status(404, json!({ "message": "Unknown Message", "code": 10008 })) };
            m["content"] = json!(content);
            m["edited_timestamp"] = json!(iso(now_ms()));
            let m = m.clone();
            emit(&st, "MESSAGE_UPDATE", m.clone());
            ok(m)
        }
        ("DELETE", ["channels", _, "messages", _]) => {
            let (c, mid) = (id(1), id(3));
            if let Some(l) = st.messages.get_mut(&c) {
                l.retain(|m| m["id"] != mid.to_string());
            }
            emit(&st, "MESSAGE_DELETE", json!({ "id": mid.to_string(), "channel_id": c.to_string() }));
            empty()
        }
        ("PUT", ["channels", _, "messages", _, "reactions", e, "@me"]) => {
            st.reaction_puts += 1;
            // The first reaction runs into a rate limit, as a test of waiting and retrying.
            if st.reaction_puts == 1 {
                let mut r = status(429, json!({ "message": "You are being rate limited.", "retry_after": 0.4, "global": false }));
                r.headers.push(("X-RateLimit-Bucket".into(), "reactions".into()));
                r.headers.push(("Retry-After".into(), "1".into()));
                return r;
            }
            let (c, mid) = (id(1), id(3));
            let emoji = if let Some((n, i)) = e.split_once(':') { json!({ "name": n, "id": i }) } else { json!({ "name": e, "id": null }) };
            if let Some(m) = st.messages.get_mut(&c).and_then(|l| l.iter_mut().find(|m| m["id"] == mid.to_string())) {
                let list = m["reactions"].as_array().cloned().unwrap_or_default();
                let mut found = false;
                let mut out = vec![];
                for mut r in list {
                    if r["emoji"]["name"] == emoji["name"] {
                        found = true;
                        r["count"] = json!(r["count"].as_u64().unwrap_or(0) + 1);
                        r["me"] = json!(true);
                    }
                    out.push(r);
                }
                if !found {
                    out.push(json!({ "emoji": emoji, "count": 1, "count_details": { "burst": 0, "normal": 1 }, "me": true }));
                }
                m["reactions"] = json!(out);
            }
            emit(&st, "MESSAGE_REACTION_ADD", json!({ "user_id": ME.to_string(), "channel_id": c.to_string(), "message_id": mid.to_string(), "emoji": emoji, "burst": false, "type": 0 }));
            rl(empty(), "reactions", 3)
        }
        ("DELETE", ["channels", _, "messages", _, "reactions", e, _, "@me"]) => {
            let (c, mid) = (id(1), id(3));
            let emoji = if let Some((n, i)) = e.split_once(':') { json!({ "name": n, "id": i }) } else { json!({ "name": e, "id": null }) };
            emit(&st, "MESSAGE_REACTION_REMOVE", json!({ "user_id": ME.to_string(), "channel_id": c.to_string(), "message_id": mid.to_string(), "emoji": emoji, "burst": false, "type": 0 }));
            empty()
        }
        ("GET", ["channels", _, "messages", _, "reactions", _]) => ok(json!([find_user(ALEX), find_user(SAM)])),
        ("POST", ["channels", _, "typing"]) => empty(),
        ("POST", ["channels", _, "messages", _, "ack"]) => {
            let (c, mid) = (id(1), id(3));
            st.read_states.insert(c, json!({ "id": c.to_string(), "last_message_id": mid.to_string(), "mention_count": 0 }));
            emit(&st, "MESSAGE_ACK", json!({ "channel_id": c.to_string(), "message_id": mid.to_string(), "version": 5, "ack_type": 0 }));
            ok(json!({ "token": null }))
        }
        ("GET", ["channels", _, "messages", "pins"]) => {
            let c = id(1);
            let ids = st.pins.get(&c).cloned().unwrap_or_default();
            let mut items: Vec<Value> = st.messages.get(&c).map(|l| l.iter().filter(|m| m["pinned"] == true || ids.iter().any(|i| m["id"] == i.to_string())).map(|m| json!({ "message": m, "pinned_at": m["timestamp"] })).collect()).unwrap_or_default();
            items.reverse();
            ok(json!({ "items": items, "has_more": false }))
        }
        ("PUT", ["channels", _, "messages", "pins", _]) => {
            let (c, mid) = (id(1), id(4));
            st.pins.entry(c).or_default().push(mid);
            empty()
        }
        ("DELETE", ["channels", _, "messages", "pins", _]) => empty(),
        ("GET", ["guilds", _, "messages", "search"]) | ("GET", ["channels", _, "messages", "search"]) => {
            let q = req.query.get("content").cloned().unwrap_or_default().to_lowercase();
            let mut hits: Vec<Value> = st.messages.values().flatten().filter(|m| m["content"].as_str().unwrap_or_default().to_lowercase().contains(&q) && !q.is_empty()).map(|m| json!([m])).collect();
            hits.truncate(25);
            ok(json!({ "total_results": hits.len(), "messages": hits }))
        }
        ("GET", ["users", "@me", "mentions"]) => {
            let mut out: Vec<Value> = st.messages.values().flatten().filter(|m| m["mentions"].as_array().is_some_and(|a| a.iter().any(|u| u["id"] == ME.to_string())) || m["mention_everyone"] == true).cloned().collect();
            // CORDMOCK_ROWS=<n>: n more mentions, so this list too is longer than a screen.
            if let Some(n) = std::env::var("CORDMOCK_ROWS").ok().and_then(|v| v.parse::<u64>().ok()) {
                let first = out.first().and_then(|m| m["id"].as_str().and_then(|i| i.parse::<u64>().ok())).unwrap_or(1 << 40);
                for i in 0..n {
                    let text = format!("<@{ME}> reminder {}: the reading circle meets on Thursday", i + 1);
                    out.push(msg(first - ((i + 1) << 30), C_GENERAL, Some(G_MAIN), if i % 2 == 0 { SAM } else { KIM }, &text, json!({ "mentions": [find_user(ME)] })));
                }
            }
            out.sort_by_key(|m| std::cmp::Reverse(m["id"].as_str().unwrap_or("0").parse::<u64>().unwrap_or(0)));
            ok(json!(out))
        }
        ("GET", ["users", _, "profile"]) => {
            let u = id(1);
            let u = if u == 0 { ME } else { u };
            ok(json!({
                "user": find_user(u),
                "user_profile": { "bio": "Made-up person for testing. Likes **bread** and <:blob:6000000000000000001>", "pronouns": "they/them", "accent_color": 5793266 },
                "guild_member": { "user": find_user(u), "roles": if u == ALEX { json!([ROLE_MODS.to_string()]) } else { json!([]) }, "joined_at": "2024-01-02T00:00:00+00:00" },
                "mutual_guilds": [{ "id": G_MAIN.to_string(), "nick": null }, { "id": G_GAMES.to_string() }],
                "premium_since": null
            }))
        }
        ("POST", ["users", "@me", "channels"]) => {
            let r = req.json()["recipients"][0].as_str().unwrap_or_default().parse::<u64>().unwrap_or(0);
            if r == ALEX {
                return ok(json!({ "id": DM_ALEX.to_string(), "type": 1, "recipients": [find_user(ALEX)], "last_message_id": null }));
            }
            let cid = st.next_id();
            let ch = json!({ "id": cid.to_string(), "type": 1, "recipients": [find_user(r)], "last_message_id": null });
            emit(&st, "CHANNEL_CREATE", ch.clone());
            ok(ch)
        }
        ("GET", ["channels", _, "threads", "search"]) => {
            let c = id(1);
            if c != C_FORUM {
                return ok(json!({ "threads": [], "members": [], "has_more": false, "total_results": 0, "first_messages": [] }));
            }
            let mk = |tid: u64, name: &str, owner: u64, tags: Value, count: u32| {
                let last = st.messages.get(&tid).and_then(|l| l.last()).map(|m| m["id"].clone()).unwrap_or(Value::Null);
                json!({ "id": tid.to_string(), "type": 11, "name": name, "parent_id": C_FORUM.to_string(), "guild_id": G_MAIN.to_string(), "owner_id": owner.to_string(), "applied_tags": tags, "message_count": count, "member_count": 2, "last_message_id": last, "thread_metadata": { "archived": false, "locked": false, "auto_archive_duration": 4320, "create_timestamp": iso(now_ms() - 3_600_000) } })
            };
            let threads = vec![mk(C_POST2, "Desk setups", SAM, json!(["12"]), 4), mk(C_POST1, "Notifications per channel?", LOU, json!(["11"]), 1)];
            let firsts: Vec<Value> = [C_POST2, C_POST1].iter().filter_map(|t| st.messages.get(t).and_then(|l| l.first()).cloned()).collect();
            ok(json!({ "threads": threads, "members": [], "has_more": false, "total_results": 2, "first_messages": firsts }))
        }
        ("POST", ["channels", _, "threads"]) => {
            let body = req.json();
            let tid = st.next_id();
            let t = json!({ "id": tid.to_string(), "type": 11, "name": body["name"], "parent_id": id(1).to_string(), "guild_id": G_MAIN.to_string(), "owner_id": ME.to_string(), "applied_tags": body["applied_tags"], "message_count": 1, "thread_metadata": { "archived": false, "locked": false, "auto_archive_duration": 4320 } });
            let m = msg(st.next_id(), tid, Some(G_MAIN), ME, body["message"]["content"].as_str().unwrap_or_default(), json!({}));
            st.messages.insert(tid, vec![m]);
            emit(&st, "THREAD_CREATE", t.clone());
            ok(t)
        }
        ("GET", ["channels", _]) => {
            let c = id(1);
            ok(json!({ "id": c.to_string(), "type": 11, "name": "Planning", "guild_id": G_MAIN.to_string(), "parent_id": C_GENERAL.to_string() }))
        }
        ("PATCH", ["users", "@me", "guilds", g, "settings"]) => {
            let mut body = req.json();
            let key = if *g == "@me" { "null".to_string() } else { g.to_string() };
            let mut cur = st.guild_settings.get(&key).cloned().unwrap_or_else(|| json!({ "guild_id": if *g == "@me" { Value::Null } else { json!(g) }, "message_notifications": 3, "muted": false, "channel_overrides": [] }));
            // Channel overrides come as a map; Discord answers with a list.
            if let Some(map) = body.get("channel_overrides").and_then(|m| m.as_object()).cloned() {
                let mut list = cur["channel_overrides"].as_array().cloned().unwrap_or_default();
                for (cid, ov) in map {
                    list.retain(|o| o["channel_id"] != cid);
                    let mut o = ov.clone();
                    o["channel_id"] = json!(cid);
                    list.push(o);
                }
                cur["channel_overrides"] = json!(list);
                body.as_object_mut().map(|o| o.remove("channel_overrides"));
            }
            if let (Some(o), Some(b)) = (cur.as_object_mut(), body.as_object()) {
                for (k, v) in b {
                    o.insert(k.clone(), v.clone());
                }
            }
            st.guild_settings.insert(key, cur.clone());
            emit(&st, "USER_GUILD_SETTINGS_UPDATE", cur.clone());
            ok(cur)
        }
        ("PATCH", ["users", "@me", "settings-proto", "1"]) => {
            let b64 = req.json()["settings"].as_str().unwrap_or_default().to_string();
            if let Some(s) = proto::decode_b64(&b64) {
                if let Some(status) = s.status {
                    st.settings_status = status;
                }
            }
            emit(&st, "USER_SETTINGS_PROTO_UPDATE", json!({ "settings": { "type": 1, "proto": b64 }, "partial": true }));
            emit(&st, "SESSIONS_REPLACE", json!([{ "session_id": "all", "status": st.settings_status, "activities": [] }]));
            ok(json!({ "settings": b64 }))
        }
        ("POST", ["auth", "logout"]) => {
            st.logged_out = true;
            empty()
        }
        ("GET", ["guilds", _, "application-command-index"]) | ("GET", ["channels", _, "application-command-index"]) => ok(json!({
            "applications": [{ "id": BOT.to_string(), "name": "Dice", "icon": "bot" }],
            "application_commands": [
                { "id": CMD_ROLL.to_string(), "application_id": BOT.to_string(), "version": "1", "type": 1, "name": "roll", "description": "Roll a die", "options": [{ "type": 4, "name": "sides", "description": "How many sides", "required": false, "choices": [{ "name": "d6", "value": 6 }, { "name": "d20", "value": 20 }] }, { "type": 3, "name": "label", "description": "What it's for", "required": false }] },
                { "id": (CMD_ROLL + 1).to_string(), "application_id": BOT.to_string(), "version": "1", "type": 1, "name": "coin", "description": "Flip a coin", "options": [] }
            ]
        })),
        ("POST", ["interactions"]) => {
            let body = req.json();
            let c = body["channel_id"].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(C_GENERAL);
            let name = body["data"]["name"].as_str().unwrap_or("button").to_string();
            let text = if body["type"] == 3 { "You pressed **Roll again**: 4".to_string() } else { format!("Result of /{name}: **{}**", 3) };
            let mid = st.next_id();
            let m = msg(mid, c, Some(G_MAIN), BOT, &text, json!({ "type": 20, "interaction_metadata": { "type": 2, "name": name, "user": find_user(ME) }, "application_id": BOT.to_string() }));
            st.messages.entry(c).or_default().push(m.clone());
            emit(&st, "INTERACTION_CREATE", json!({ "id": "1", "nonce": body["nonce"] }));
            emit(&st, "MESSAGE_CREATE", m);
            empty()
        }
        ("PUT", ["channels", _, "polls", _, "answers", "@me"]) => {
            let (c, mid) = (id(1), id(3));
            for a in req.json()["answer_ids"].as_array().cloned().unwrap_or_default() {
                let aid: u64 = a.as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                emit(&st, "MESSAGE_POLL_VOTE_ADD", json!({ "user_id": ME.to_string(), "channel_id": c.to_string(), "message_id": mid.to_string(), "answer_id": aid }));
            }
            empty()
        }
        _ => status(404, json!({ "message": format!("mock: no route for {} {}", req.method, p), "code": 0 })),
    }
}

async fn serve_http(state: Shared, base: String, stream: TcpStream) {
    let (r, mut w) = stream.into_split();
    let mut r = BufReader::new(r);
    while let Some(req) = read_request(&mut r).await {
        let resp = route(&state, &base, &req);
        let reason = match resp.status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            401 => "Unauthorized",
            404 => "Not Found",
            429 => "Too Many Requests",
            _ => "Status",
        };
        let mut head = format!("HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n", resp.status, resp.ctype, resp.body.len());
        for (k, v) in &resp.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        if w.write_all(head.as_bytes()).await.is_err() || w.write_all(&resp.body).await.is_err() {
            return;
        }
    }
}

// ------------------------------------------------------------------ Gateways

async fn serve_gateway(state: Shared, stream: TcpStream, compress: bool, heartbeat_ms: u64) {
    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else { return };
    let (mut sink, mut source) = ws.split();
    let mut def = Deflater::new();
    let mut seq = 0u64;
    let (mut rx, mut drop_rx) = {
        let st = state.lock().unwrap();
        (st.tx.subscribe(), st.drop_tx.subscribe())
    };
    let mut identified = false;
    macro_rules! send {
        ($v:expr) => {{
            let text = $v.to_string();
            let m = if compress { Ws::Binary(def.compress(&text).into()) } else { Ws::Text(text.into()) };
            if sink.send(m).await.is_err() {
                return;
            }
        }};
    }
    send!(json!({ "op": 10, "d": { "heartbeat_interval": heartbeat_ms, "_trace": ["mock"] } }));
    loop {
        tokio::select! {
            m = source.next() => {
                let Some(Ok(m)) = m else { return };
                let Ws::Text(t) = m else { if matches!(m, Ws::Close(_)) { return } continue };
                let Ok(p) = serde_json::from_str::<Value>(&t) else { continue };
                match p["op"].as_u64().unwrap_or(99) {
                    1 => send!(json!({ "op": 11, "d": null })),
                    2 => {
                        if p["d"]["token"] != TOKEN || state.lock().unwrap().logged_out {
                            let _ = sink.send(Ws::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame { code: 4004u16.into(), reason: "Authentication failed.".into() }))).await;
                            return;
                        }
                        identified = true;
                        let r = ready(&state.lock().unwrap());
                        seq += 1;
                        send!(json!({ "op": 0, "t": "READY", "s": seq, "d": r }));
                        seq += 1;
                        send!(json!({ "op": 0, "t": "READY_SUPPLEMENTAL", "s": seq, "d": supplemental() }));
                    }
                    6 => {
                        if p["d"]["token"] != TOKEN {
                            send!(json!({ "op": 9, "d": false }));
                            continue;
                        }
                        identified = true;
                        seq = p["d"]["seq"].as_u64().unwrap_or(seq);
                        seq += 1;
                        send!(json!({ "op": 0, "t": "RESUMED", "s": seq, "d": { "_trace": ["mock"] } }));
                    }
                    37 => {
                        for (gid, sub) in p["d"]["subscriptions"].as_object().cloned().unwrap_or_default() {
                            if sub.get("channels").and_then(|c| c.as_object()).is_some_and(|c| !c.is_empty()) {
                                let member = |u: u64, status: &str, roles: Value| json!({ "member": { "user": find_user(u), "roles": roles, "nick": if u == KIM { json!("Kimmy") } else { Value::Null }, "presence": { "user": { "id": u.to_string() }, "status": status, "activities": if u == ALEX { json!([{ "type": 4, "name": "Custom Status", "state": "Baking bread" }]) } else { json!([]) }, "client_status": {} } } });
                                let items = json!([
                                    { "group": { "id": ROLE_MODS.to_string(), "count": 1 } }, member(ALEX, "online", json!([ROLE_MODS.to_string()])),
                                    { "group": { "id": "online", "count": 3 } }, member(ME, "online", json!([])), member(SAM, "idle", json!([])), member(KIM, "dnd", json!([])),
                                    { "group": { "id": "offline", "count": 1 } }, member(LOU, "offline", json!([]))
                                ]);
                                seq += 1;
                                send!(json!({ "op": 0, "t": "GUILD_MEMBER_LIST_UPDATE", "s": seq, "d": {
                                    "guild_id": gid, "id": "everyone", "member_count": 5, "online_count": 4,
                                    "groups": [{ "id": ROLE_MODS.to_string(), "count": 1 }, { "id": "online", "count": 3 }, { "id": "offline", "count": 1 }],
                                    "ops": [{ "op": "SYNC", "range": [0, 99], "items": items }]
                                } }));
                            }
                        }
                    }
                    8 => {
                        let gid = p["d"]["guild_id"][0].clone();
                        let q = p["d"]["query"].as_str().unwrap_or_default().to_lowercase();
                        let members: Vec<Value> = users().into_iter().filter(|u| u["username"].as_str().unwrap_or_default().starts_with(&q)).map(|u| json!({ "user": u, "roles": [] })).collect();
                        seq += 1;
                        send!(json!({ "op": 0, "t": "GUILD_MEMBERS_CHUNK", "s": seq, "d": { "guild_id": gid, "members": members, "chunk_index": 0, "chunk_count": 1, "nonce": p["d"]["nonce"] } }));
                    }
                    3 => {
                        let status = p["d"]["status"].as_str().unwrap_or("online").to_string();
                        seq += 1;
                        send!(json!({ "op": 0, "t": "SESSIONS_REPLACE", "s": seq, "d": [{ "session_id": "all", "status": status, "activities": p["d"]["activities"] }] }));
                    }
                    _ => {}
                }
            }
            e = rx.recv() => {
                let Ok((t, d)) = e else { continue };
                if identified {
                    seq += 1;
                    send!(json!({ "op": 0, "t": t, "s": seq, "d": d }));
                }
            }
            _ = drop_rx.recv() => {
                // Gone without a close frame, like a dropped mobile connection.
                return;
            }
        }
    }
}

async fn serve_remote_auth(state: Shared, stream: TcpStream, approve_after: Duration) {
    use rsa::pkcs8::DecodePublicKey;
    use sha2::Digest;
    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else { return };
    let (mut sink, mut source) = ws.split();
    let b64 = base64::engine::general_purpose::STANDARD;
    let _ = sink.send(Ws::Text(json!({ "op": "hello", "heartbeat_interval": 41250, "timeout_ms": 120000 }).to_string().into())).await;
    let mut key: Option<rsa::PublicKey> = None;
    let mut nonce = vec![];
    while let Some(Ok(Ws::Text(t))) = source.next().await {
        let p: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
        match p["op"].as_str().unwrap_or_default() {
            "init" => {
                let der = b64.decode(p["encoded_public_key"].as_str().unwrap_or_default()).unwrap_or_default();
                let Ok(k) = rsa::PublicKey::from_public_key_der(&der) else { return };
                nonce = (0..32).map(|_| rand::random::<u8>()).collect();
                let enc = k.oaep_encrypt::<rsa::sha2::Sha256>(&nonce).unwrap();
                let fp = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(&der));
                key = Some(k);
                let _ = sink.send(Ws::Text(json!({ "op": "nonce_proof", "encrypted_nonce": b64.encode(enc) }).to_string().into())).await;
                // Remembered for after the proof.
                let _ = &fp;
                state.lock().unwrap().ra_tickets.insert(format!("fp:{fp}"), vec![]);
            }
            "nonce_proof" => {
                let proof = p["nonce"].as_str().unwrap_or_default();
                if proof != base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&nonce) {
                    let _ = sink.send(Ws::Close(None)).await;
                    return;
                }
                let Some(k) = key.clone() else { return };
                let der = rsa::pkcs8::EncodePublicKey::to_public_key_der(&k).unwrap();
                let fp = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(der.as_bytes()));
                let _ = sink.send(Ws::Text(json!({ "op": "pending_remote_init", "fingerprint": fp }).to_string().into())).await;
                // "Scanned" after a moment, then "approved".
                tokio::time::sleep(approve_after).await;
                let user = format!("{ME}:0:me:you");
                let enc = k.oaep_encrypt::<rsa::sha2::Sha256>(user.as_bytes()).unwrap();
                let _ = sink.send(Ws::Text(json!({ "op": "pending_ticket", "encrypted_user_payload": b64.encode(enc) }).to_string().into())).await;
                tokio::time::sleep(approve_after).await;
                let ticket = format!("ticket-{}", rand::random::<u32>());
                let enc_token = k.oaep_encrypt::<rsa::sha2::Sha256>(TOKEN.as_bytes()).unwrap();
                state.lock().unwrap().ra_tickets.insert(ticket.clone(), enc_token);
                let _ = sink.send(Ws::Text(json!({ "op": "pending_login", "ticket": ticket }).to_string().into())).await;
                let _ = sink.send(Ws::Close(None)).await;
                return;
            }
            "heartbeat" => {
                let _ = sink.send(Ws::Text(json!({ "op": "heartbeat_ack" }).to_string().into())).await;
            }
            _ => {}
        }
    }
}

pub struct Options {
    pub port: u16,
    pub heartbeat_ms: u64,
    /// Others chat now and then (and mention you, and send DMs), for trying notifications.
    pub chatter: bool,
    pub approve_after: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { port: 0, heartbeat_ms: 41_250, chatter: false, approve_after: Duration::from_millis(300) }
    }
}

pub struct Mock {
    pub base: String,
    pub state: Shared,
}

/// Starts the mock on 127.0.0.1 (port 0: any free one).
pub async fn start(opts: Options) -> Mock {
    let listener = TcpListener::bind(("127.0.0.1", opts.port)).await.expect("bind 127.0.0.1");
    let port = listener.local_addr().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let (tx, _) = broadcast::channel(256);
    let (drop_tx, _) = broadcast::channel(4);
    let state: Shared = Arc::new(Mutex::new(State {
        messages: history(&base),
        uploads: HashMap::new(),
        counter: 1000,
        reaction_puts: 0,
        pins: HashMap::new(),
        read_states: HashMap::new(),
        guild_settings: HashMap::new(),
        settings_status: "online".into(),
        logged_out: false,
        requests: vec![],
        tx,
        ra_tickets: HashMap::new(),
        drop_tx,
    }));
    let (st, b) = (state.clone(), base.clone());
    let hb = opts.heartbeat_ms;
    let approve = opts.approve_after;
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { continue };
            let (st, b) = (st.clone(), b.clone());
            tokio::spawn(async move {
                let mut head = [0u8; 256];
                let n = stream.peek(&mut head).await.unwrap_or(0);
                let first = String::from_utf8_lossy(&head[..n]).to_string();
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                if path.starts_with("/gateway") {
                    serve_gateway(st, stream, path.contains("compress=zlib-stream"), hb).await;
                } else if path.starts_with("/remote-auth") {
                    serve_remote_auth(st, stream, approve).await;
                } else {
                    serve_http(st, b, stream).await;
                }
            });
        }
    });
    if opts.chatter {
        let st = state.clone();
        tokio::spawn(async move {
            let lines = [
                (C_GENERAL, ALEX, "Anyone seen the new update?", false),
                (DM_ALEX, ALEX, "Did you get my message?", false),
                (C_GENERAL, SAM, "<@1000000000000000001> lunch at noon?", true),
                (C_GAMES, KIM, "Game starts in 10 minutes", false),
                (C_RANDOM, LOU, "This channel is muted, no notification expected", false),
            ];
            let mut i = 0;
            loop {
                tokio::time::sleep(Duration::from_secs(12)).await;
                let (c, a, text, mention) = lines[i % lines.len()];
                i += 1;
                let mut s = st.lock().unwrap();
                emit(&s, "TYPING_START", json!({ "channel_id": c.to_string(), "user_id": a.to_string(), "timestamp": now_ms() / 1000, "guild_id": if c == DM_ALEX { Value::Null } else { json!(G_MAIN.to_string()) } }));
                let mid = s.next_id();
                let guild = if c == DM_ALEX { None } else if c == C_GAMES { Some(G_GAMES) } else { Some(G_MAIN) };
                let m = msg(mid, c, guild, a, text, json!({ "mentions": if mention { json!([find_user(ME)]) } else { json!([]) } }));
                s.messages.entry(c).or_default().push(m.clone());
                emit(&s, "MESSAGE_CREATE", m);
            }
        });
    }
    Mock { base, state }
}

impl Mock {
    /// Sends an event to every connected Gateway client.
    pub fn emit(&self, t: &str, d: Value) {
        emit(&self.state.lock().unwrap(), t, d);
    }
    /// Drops every Gateway connection without a close frame.
    pub fn drop_connections(&self) {
        let _ = self.state.lock().unwrap().drop_tx.send(());
    }
}
