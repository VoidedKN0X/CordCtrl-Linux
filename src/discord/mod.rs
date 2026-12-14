// SPDX-License-Identifier: GPL-3.0-only
//! Discord, spoken the way the official web client speaks it: the same REST endpoints, headers and
//! client properties ("super properties"), the same Gateway capabilities and payloads, and the same
//! rate-limit handling. Nothing here automates an account: every request follows something the
//! user did, or keeps the connection alive as the web client does.

pub mod api;
pub mod build;
pub mod gateway;
pub mod markdown;
pub mod model;
pub mod perms;
pub mod props;
pub mod proto;
pub mod ratelimit;
pub mod remote_auth;
pub mod rest;
pub mod snowflake;
pub mod state;
pub mod zlib;

pub use snowflake::Id;

/// Where Discord lives. The defaults are Discord's own; a test instance points all of them at a
/// local mock (see the test env variables in the app).
#[derive(Clone, Debug)]
pub struct Endpoints {
    /// The REST API, with the version: https://discord.com/api/v9
    pub api: String,
    /// The Gateway, without query: wss://gateway.discord.gg
    pub gateway: String,
    /// Static files (avatars, icons, emoji): https://cdn.discordapp.com
    pub cdn: String,
    /// The media proxy (resized attachments, stickers): https://media.discordapp.net
    pub media: String,
    /// The QR sign-in Gateway: wss://remote-auth-gateway.discord.gg
    pub remote_auth: String,
    /// The web app (Origin and Referer headers, links): https://discord.com
    pub web: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api: "https://discord.com/api/v9".into(),
            gateway: "wss://gateway.discord.gg".into(),
            cdn: "https://cdn.discordapp.com".into(),
            media: "https://media.discordapp.net".into(),
            remote_auth: "wss://remote-auth-gateway.discord.gg".into(),
            web: "https://discord.com".into(),
        }
    }
}

impl Endpoints {
    /// Everything at one local address (the mock): http://127.0.0.1:PORT for REST and files,
    /// ws://127.0.0.1:PORT for the Gateways.
    pub fn local(base: &str) -> Self {
        let b = base.trim_end_matches('/');
        let ws = b.replacen("http://", "ws://", 1);
        Self {
            api: format!("{b}/api/v9"),
            gateway: format!("{ws}/gateway"),
            cdn: format!("{b}/cdn"),
            media: format!("{b}/media"),
            remote_auth: format!("{ws}/remote-auth"),
            web: b.to_string(),
        }
    }
}
