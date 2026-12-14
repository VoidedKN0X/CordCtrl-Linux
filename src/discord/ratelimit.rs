// SPDX-License-Identifier: GPL-3.0-only
//! Discord's HTTP rate limits, handled as the official clients do: every route maps to a bucket
//! (X-RateLimit-Bucket); a bucket with no requests left waits until it resets; a 429 waits for
//! `retry_after` (for everything when it's global). Pure logic with the clock passed in, so it can
//! be tested without waiting.

use std::collections::HashMap;

/// The headers that matter, from a response.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub status: u16,
    pub bucket: Option<String>,
    pub limit: Option<u32>,
    pub remaining: Option<u32>,
    /// Seconds until the bucket resets.
    pub reset_after: Option<f64>,
    /// Seconds to wait (429).
    pub retry_after: Option<f64>,
    pub global: bool,
}

#[derive(Clone, Debug)]
struct Bucket {
    remaining: u32,
    reset_at: u64,
}

#[derive(Default, Debug)]
pub struct Limiter {
    /// Route → bucket hash (from responses).
    routes: HashMap<String, String>,
    buckets: HashMap<String, Bucket>,
    /// Routes without a known bucket yet: limits by route.
    global_until: u64,
}

/// A route's key: the method and the path with IDs replaced, except the "major" ones (channel,
/// guild, webhook) that have buckets of their own.
pub fn route_key(method: &str, path: &str) -> String {
    let path = path.split('?').next().unwrap_or(path);
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let mut out = String::from(method);
    let mut i = 0;
    while i < segs.len() {
        let s = segs[i];
        out.push('/');
        let prev = if i > 0 { segs[i - 1] } else { "" };
        let major = matches!(prev, "channels" | "guilds" | "webhooks");
        if prev == "reactions" {
            out.push_str(":emoji");
        } else if s.chars().all(|c| c.is_ascii_digit()) && !s.is_empty() && !major {
            out.push_str(":id");
        } else {
            out.push_str(s);
        }
        i += 1;
    }
    out
}

impl Limiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// How long (ms) to wait before sending on `route` at `now` (ms); 0 to go now. When it says 0
    /// the request is counted against its bucket.
    pub fn acquire(&mut self, route: &str, now: u64) -> u64 {
        if self.global_until > now {
            return self.global_until - now;
        }
        let Some(hash) = self.routes.get(route) else { return 0 };
        let Some(b) = self.buckets.get_mut(hash) else { return 0 };
        if b.reset_at <= now {
            // Reset passed: unknown until the next answer, let one through.
            b.reset_at = now + 1000;
            b.remaining = 0;
            return 0;
        }
        if b.remaining == 0 {
            return b.reset_at - now;
        }
        b.remaining -= 1;
        0
    }

    /// Learns from a response to a request on `route` answered at `now`. Returns how long to
    /// wait before retrying (ms) when it was a 429.
    pub fn update(&mut self, route: &str, info: &Info, now: u64) -> Option<u64> {
        if let Some(hash) = &info.bucket {
            self.routes.insert(route.to_string(), hash.clone());
            if let (Some(rem), Some(after)) = (info.remaining, info.reset_after) {
                self.buckets.insert(hash.clone(), Bucket { remaining: rem, reset_at: now + (after * 1000.0).ceil() as u64 });
            }
        }
        if info.status != 429 {
            return None;
        }
        let wait = (info.retry_after.or(info.reset_after).unwrap_or(1.0).max(0.0) * 1000.0).ceil() as u64;
        // Never hammer: at least a quarter second between retries.
        let wait = wait.max(250);
        if info.global {
            self.global_until = now + wait;
        } else if let Some(hash) = info.bucket.as_ref().or_else(|| self.routes.get(route)) {
            self.buckets.insert(hash.clone(), Bucket { remaining: 0, reset_at: now + wait });
        }
        Some(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_keys() {
        assert_eq!(route_key("POST", "/channels/123/messages"), "POST/channels/123/messages");
        assert_eq!(route_key("PATCH", "/channels/123/messages/456"), "PATCH/channels/123/messages/:id");
        assert_eq!(route_key("PUT", "/channels/1/messages/2/reactions/%F0%9F%91%8D/@me?location=x"), "PUT/channels/1/messages/:id/reactions/:emoji/@me");
        assert_eq!(route_key("GET", "/users/42/profile"), "GET/users/:id/profile");
        assert_eq!(route_key("GET", "/guilds/9/messages/search"), "GET/guilds/9/messages/search");
    }

    #[test]
    fn bucket_runs_dry_and_resets() {
        let mut l = Limiter::new();
        let r = "POST/channels/1/messages";
        assert_eq!(l.acquire(r, 0), 0);
        l.update(r, &Info { status: 200, bucket: Some("b1".into()), limit: Some(5), remaining: Some(1), reset_after: Some(2.5), ..Default::default() }, 0);
        assert_eq!(l.acquire(r, 10), 0); // the last one
        assert_eq!(l.acquire(r, 20), 2480); // dry: wait for the reset
        assert_eq!(l.acquire(r, 2500), 0); // reset passed: one goes
    }

    #[test]
    fn shared_bucket_between_routes() {
        let mut l = Limiter::new();
        let info = Info { status: 200, bucket: Some("shared".into()), remaining: Some(0), reset_after: Some(1.0), ..Default::default() };
        l.update("PATCH/channels/1/messages/:id", &info, 0);
        l.update("DELETE/channels/1/messages/:id", &info, 0);
        assert!(l.acquire("DELETE/channels/1/messages/:id", 100) > 0);
    }

    #[test]
    fn too_many_requests() {
        let mut l = Limiter::new();
        let r = "PUT/channels/1/messages/:id/reactions/:emoji/@me";
        let wait = l.update(r, &Info { status: 429, bucket: Some("rx".into()), retry_after: Some(0.3), ..Default::default() }, 1000);
        assert_eq!(wait, Some(300));
        assert_eq!(l.acquire(r, 1100), 200);
        // A global limit stops every route.
        let wait = l.update(r, &Info { status: 429, retry_after: Some(2.0), global: true, ..Default::default() }, 2000);
        assert_eq!(wait, Some(2000));
        assert_eq!(l.acquire("GET/users/@me", 2500), 1500);
        assert_eq!(l.acquire("GET/users/@me", 4000), 0);
    }
}
