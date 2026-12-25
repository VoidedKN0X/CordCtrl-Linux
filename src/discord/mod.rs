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
pub mod sent_on;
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
    /// True when `url` is served by Discord itself (its CDN, media proxy, external-image proxy or
    /// web host; for a test instance, the mock). Pictures are only ever loaded by themselves from
    /// these: a link's own host never learns your address or that you read the message.
    pub fn serves(&self, url: &str) -> bool {
        let Ok(u) = url::Url::parse(url) else { return false };
        let Some(host) = u.host_str().map(|h| h.to_ascii_lowercase()) else { return false };
        for own in [&self.cdn, &self.media, &self.web] {
            if let Ok(o) = url::Url::parse(own) {
                if o.host_str().map(|h| h.to_ascii_lowercase()).as_deref() == Some(host.as_str()) && o.scheme() == u.scheme() && o.port_or_known_default() == u.port_or_known_default() {
                    return true;
                }
            }
        }
        u.scheme() == "https" && ["discordapp.net", "discordapp.com", "discord.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
    }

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

#[cfg(test)]
mod endpoint_tests {
    use super::Endpoints;

    #[test]
    fn only_discord_serves_pictures() {
        let e = Endpoints::default();
        for ok in ["https://cdn.discordapp.com/avatars/1/a.png", "https://media.discordapp.net/attachments/1/2/x.jpg?width=10", "https://images-ext-1.discordapp.net/external/abc/https/example.org/a.png", "https://discord.com/assets/x.svg"] {
            assert!(e.serves(ok), "{ok}");
        }
        for no in ["https://example.org/a.png", "http://cdn.discordapp.com/a.png", "https://discordapp.net.example.org/a.png", "https://evildiscordapp.net/a.png", "https://example.org/?u=https://cdn.discordapp.com/a.png", "not a url", ""] {
            assert!(!e.serves(no), "{no}");
        }
        // A test instance: the mock's own address, nothing else.
        let m = Endpoints::local("http://127.0.0.1:4455");
        assert!(m.serves("http://127.0.0.1:4455/media/a.png"));
        assert!(!m.serves("http://127.0.0.1:4456/a.png"));
        assert!(!m.serves("http://192.0.2.1/a.png"));
    }
}
