// SPDX-License-Identifier: GPL-3.0-only
//! The Gateway connection: one WebSocket with zlib-stream compression, heartbeats at Discord's
//! interval (the only regular wake-up), identify with the web client's capabilities and
//! properties, resume after drops, and Discord's close codes honoured (a bad token stops it).

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as Ws;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use super::props::ClientInfo;
use super::zlib::Inflater;

/// The web client's Gateway capabilities (the documented ones it enables): lazy notes, versioned
/// read states and guild settings, deduplicated users, the prioritized READY payload, multiple
/// experiment populations, non-channel read states, auth token refresh, settings as protobuf,
/// client state v2, auto call connect, debounced reactions and passive guild updates v2.
pub const CAPABILITIES: u64 = 30717;

pub const API_VERSION: u8 = 9;

#[derive(Clone, Debug, PartialEq)]
pub enum ConnState {
    Connecting,
    Connected,
    /// Waiting this many seconds before trying again.
    Waiting(u64),
    /// The token was refused (4004): sign in again.
    AuthFailed,
    Stopped,
}

#[derive(Debug)]
pub enum Event {
    Dispatch { name: String, data: Value },
    State(ConnState),
}

enum Cmd {
    Send(Value),
    /// Heartbeat now and reconnect unless Discord answers within a few seconds (after the network
    /// changed or the phone woke up).
    Check,
    Stop,
}

#[derive(Clone)]
pub struct Gateway {
    tx: mpsc::UnboundedSender<Cmd>,
}

pub struct Config {
    /// wss://gateway.discord.gg (no query).
    pub url: String,
    pub token: String,
    pub info: Arc<ClientInfo>,
    /// https://discord.com (the Origin header, like a browser's WebSocket).
    pub origin: String,
    pub compress: bool,
}

enum Outcome {
    Resume,
    Identify,
    AuthFailed,
    Stop,
}

impl Gateway {
    /// Starts connecting on the current Tokio runtime; events come out of the receiver.
    pub fn start(cfg: Config) -> (Gateway, async_channel::Receiver<Event>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (etx, erx) = async_channel::unbounded();
        tokio::spawn(run(cfg, rx, etx));
        (Gateway { tx }, erx)
    }

    /// Sends a Gateway command (`op` with data `d`).
    pub fn send(&self, op: u8, d: Value) {
        let _ = self.tx.send(Cmd::Send(json!({ "op": op, "d": d })));
    }

    pub fn check(&self) {
        let _ = self.tx.send(Cmd::Check);
    }

    /// Closes the session (Discord shows you offline here at once).
    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn is_running(&self) -> bool {
        !self.tx.is_closed()
    }
}

struct Session {
    id: String,
    resume_url: String,
    seq: Option<u64>,
}

async fn run(cfg: Config, mut cmds: mpsc::UnboundedReceiver<Cmd>, out: async_channel::Sender<Event>) {
    let mut session: Option<Session> = None;
    let mut backoff: u64 = 1;
    loop {
        let _ = out.send(Event::State(ConnState::Connecting)).await;
        let base = session.as_ref().map(|s| s.resume_url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| cfg.url.clone());
        let compress = if cfg.compress { "&compress=zlib-stream" } else { "" };
        let url = format!("{}/?encoding=json&v={API_VERSION}{compress}", base.trim_end_matches('/'));
        let outcome = match url.as_str().into_client_request() {
            Ok(mut req) => {
                let h = req.headers_mut();
                if let Ok(v) = cfg.info.user_agent.parse() {
                    h.insert("User-Agent", v);
                }
                if let Ok(v) = cfg.origin.parse() {
                    h.insert("Origin", v);
                }
                match tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(req)).await {
                    Ok(Ok((ws, _))) => {
                        let o = connection(&cfg, ws, &mut session, &mut cmds, &out, &mut backoff).await;
                        Some(o)
                    }
                    _ => None,
                }
            }
            Err(_) => None,
        };
        match outcome {
            Some(Outcome::Stop) => {
                let _ = out.send(Event::State(ConnState::Stopped)).await;
                return;
            }
            Some(Outcome::AuthFailed) => {
                let _ = out.send(Event::State(ConnState::AuthFailed)).await;
                return;
            }
            Some(Outcome::Identify) => {
                session = None;
            }
            Some(Outcome::Resume) | None => {}
        }
        // What came while connecting: however often "try now" was asked, that is one more try, at once.
        let mut again = false;
        while let Ok(c) = cmds.try_recv() {
            match c {
                Cmd::Stop => {
                    let _ = out.send(Event::State(ConnState::Stopped)).await;
                    return;
                }
                Cmd::Check => again = true,
                Cmd::Send(_) => {}
            }
        }
        if again {
            backoff = 1;
            continue;
        }
        // Wait before the next try (doubling up to a minute, with jitter), unless told to stop.
        let wait = backoff + rand::random::<u64>() % (backoff.max(2));
        backoff = (backoff * 2).min(60);
        let _ = out.send(Event::State(ConnState::Waiting(wait))).await;
        let sleep = tokio::time::sleep(Duration::from_secs(wait));
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                c = cmds.recv() => match c {
                    None | Some(Cmd::Stop) => {
                        let _ = out.send(Event::State(ConnState::Stopped)).await;
                        return;
                    }
                    // The network came back, or "Retry": try at once, and don't wait longer for it afterwards.
                    Some(Cmd::Check) => {
                        backoff = 1;
                        break;
                    }
                    Some(Cmd::Send(_)) => {}
                }
            }
        }
    }
}

type WsStream = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connection(cfg: &Config, ws: WsStream, session: &mut Option<Session>, cmds: &mut mpsc::UnboundedReceiver<Cmd>, out: &async_channel::Sender<Event>, backoff: &mut u64) -> Outcome {
    let (mut sink, mut stream) = ws.split();
    let mut inflater = Inflater::new();
    let mut interval: Option<tokio::time::Interval> = None;
    let mut acked = true;
    let mut check_deadline: Option<tokio::time::Instant> = None;
    // Outgoing commands: at most 120 a minute (Discord's limit), kept well under.
    let mut sent: std::collections::VecDeque<tokio::time::Instant> = Default::default();
    let close = |code: u16| Ws::Close(Some(CloseFrame { code: CloseCode::from(code), reason: "".into() }));
    loop {
        tokio::select! {
            msg = stream.next() => {
                let text = match msg {
                    Some(Ok(Ws::Binary(b))) => match inflater.push(&b) {
                        Some(Ok(t)) => t,
                        Some(Err(_)) => return Outcome::Resume,
                        None => continue,
                    },
                    Some(Ok(Ws::Text(t))) => t.to_string(),
                    Some(Ok(Ws::Close(frame))) => {
                        let code: u16 = frame.map(|f| f.code.into()).unwrap_or(1006);
                        return match code {
                            4004 => Outcome::AuthFailed,
                            4010..=4014 => Outcome::Stop,
                            4007 | 4009 => Outcome::Identify,
                            _ => Outcome::Resume,
                        };
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(_)) | None => return Outcome::Resume,
                };
                let Ok(p) = serde_json::from_str::<Value>(&text) else { continue };
                let op = p.get("op").and_then(|o| o.as_u64()).unwrap_or(99);
                match op {
                    10 => {
                        let ms = p["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250).max(1000);
                        // The first heartbeat after a random part of the interval, then every interval.
                        let first = tokio::time::Instant::now() + Duration::from_millis(rand::random::<u64>() % ms);
                        let mut i = tokio::time::interval_at(first, Duration::from_millis(ms));
                        i.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        interval = Some(i);
                        acked = true;
                        let hello = match session.as_ref() {
                            Some(s) => json!({ "op": 6, "d": { "token": cfg.token, "session_id": s.id, "seq": s.seq } }),
                            None => identify(cfg),
                        };
                        if sink.send(Ws::Text(hello.to_string().into())).await.is_err() {
                            return Outcome::Resume;
                        }
                    }
                    11 => {
                        acked = true;
                        check_deadline = None;
                    }
                    1 => {
                        let seq = session.as_ref().and_then(|s| s.seq);
                        if sink.send(Ws::Text(json!({ "op": 1, "d": seq }).to_string().into())).await.is_err() {
                            return Outcome::Resume;
                        }
                    }
                    7 => {
                        let _ = sink.send(close(4000)).await;
                        return Outcome::Resume;
                    }
                    9 => {
                        let resumable = p["d"].as_bool().unwrap_or(false);
                        tokio::time::sleep(Duration::from_millis(1000 + rand::random::<u64>() % 4000)).await;
                        let _ = sink.send(close(4000)).await;
                        return if resumable { Outcome::Resume } else { Outcome::Identify };
                    }
                    0 => {
                        let name = p.get("t").and_then(|t| t.as_str()).unwrap_or_default().to_string();
                        let seq = p.get("s").and_then(|s| s.as_u64());
                        let data = p.get("d").cloned().unwrap_or(Value::Null);
                        if name == "READY" {
                            *session = Some(Session {
                                id: data.get("session_id").and_then(|s| s.as_str()).unwrap_or_default().to_string(),
                                resume_url: data.get("resume_gateway_url").and_then(|s| s.as_str()).unwrap_or_default().to_string(),
                                seq,
                            });
                        }
                        if let (Some(s), Some(n)) = (session.as_mut(), seq) {
                            s.seq = Some(n);
                        }
                        if name == "READY" || name == "RESUMED" {
                            *backoff = 1;
                            let _ = out.send(Event::State(ConnState::Connected)).await;
                        }
                        if out.send(Event::Dispatch { name, data }).await.is_err() {
                            let _ = sink.send(close(1000)).await;
                            return Outcome::Stop;
                        }
                    }
                    _ => {}
                }
            }
            _ = async { if let Some(i) = interval.as_mut() { i.tick().await; } }, if interval.is_some() => {
                if !acked {
                    // No answer to the last heartbeat: a dead ("zombied") connection.
                    let _ = sink.send(close(4000)).await;
                    return Outcome::Resume;
                }
                acked = false;
                let seq = session.as_ref().and_then(|s| s.seq);
                if sink.send(Ws::Text(json!({ "op": 1, "d": seq }).to_string().into())).await.is_err() {
                    return Outcome::Resume;
                }
            }
            _ = async { if let Some(d) = check_deadline { tokio::time::sleep_until(d).await } }, if check_deadline.is_some() => {
                let _ = sink.send(close(4000)).await;
                return Outcome::Resume;
            }
            c = cmds.recv() => match c {
                None | Some(Cmd::Stop) => {
                    let _ = sink.send(close(1000)).await;
                    return Outcome::Stop;
                }
                Some(Cmd::Check) => {
                    if interval.is_some() {
                        let seq = session.as_ref().and_then(|s| s.seq);
                        if sink.send(Ws::Text(json!({ "op": 1, "d": seq }).to_string().into())).await.is_err() {
                            return Outcome::Resume;
                        }
                        check_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(6));
                    }
                }
                Some(Cmd::Send(v)) => {
                    let now = tokio::time::Instant::now();
                    while sent.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60)) {
                        sent.pop_front();
                    }
                    if sent.len() >= 100 {
                        // Over the budget: drop it rather than be disconnected (subscriptions are re-sent).
                        continue;
                    }
                    sent.push_back(now);
                    if sink.send(Ws::Text(v.to_string().into())).await.is_err() {
                        return Outcome::Resume;
                    }
                }
            }
        }
    }
}

fn identify(cfg: &Config) -> Value {
    json!({
        "op": 2,
        "d": {
            "token": cfg.token,
            "capabilities": CAPABILITIES,
            "properties": cfg.info.properties(),
            "presence": { "status": "unknown", "since": 0, "activities": [], "afk": false },
            "compress": false,
            "client_state": { "guild_versions": {} },
        }
    })
}

/// Op 37: what to follow in which servers (typing, activities, threads, a channel's member list).
pub fn subscriptions(guild: super::Id, channel: Option<(super::Id, u32)>) -> Value {
    let mut sub = json!({ "typing": true, "activities": true, "threads": true });
    if let Some((c, pages)) = channel {
        let ranges: Vec<[u32; 2]> = (0..pages.max(1)).map(|p| [p * 100, p * 100 + 99]).collect();
        sub["channels"] = json!({ c.to_string(): ranges });
    }
    json!({ "subscriptions": { guild.to_string(): sub } })
}

/// Op 8: members whose name starts with `query` (mention suggestions), with presences.
pub fn request_members(guild: super::Id, query: &str, nonce: &str) -> Value {
    json!({ "guild_id": [guild.to_string()], "query": query, "limit": 10, "presences": true, "nonce": nonce })
}

/// Op 8: these members (authors of shown messages that aren't known yet).
pub fn request_member_ids(guild: super::Id, ids: &[super::Id]) -> Value {
    json!({ "guild_id": [guild.to_string()], "user_ids": ids.iter().map(|i| i.to_string()).collect::<Vec<_>>(), "presences": false })
}

/// What others see while the app has been out of sight for a while: only "online" turns into "idle"; who is invisible,
/// busy or idle by choice stays that.
pub fn shown(own: &str, idle: bool) -> (&str, bool) {
    if idle && own == "online" { ("idle", true) } else { (own, false) }
}

/// Op 3: your status.
pub fn presence(status: &str, afk: bool, since: u64, custom: Option<Value>) -> Value {
    let activities: Vec<Value> = custom.into_iter().collect();
    json!({ "status": status, "since": since, "activities": activities, "afk": afk })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_online_turns_into_idle() {
        for own in ["invisible", "dnd", "idle"] {
            assert_eq!((shown(own, true), shown(own, false)), ((own, false), (own, false)));
        }
        assert_eq!(shown("online", true), ("idle", true));
        assert_eq!(shown("online", false), ("online", false));
    }
}
