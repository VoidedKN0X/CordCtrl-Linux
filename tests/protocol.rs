// SPDX-License-Identifier: GPL-3.0-only
//! CordCtrl's Discord protocol against the local mock (tests/mock): REST with the web client's
//! headers, rate limits, CAPTCHA hand-off, cloud uploads, the Gateway (zlib-stream, identify,
//! READY into the state, events, resume after a drop, op 37 and op 8, a refused token) and QR
//! sign-in. No Discord account and no network beyond 127.0.0.1.

mod mock;

use std::sync::Arc;
use std::time::{Duration, Instant};

use cordcore::discord::api::{Around, ReplyTo, Upload};
use cordcore::discord::gateway::{self, ConnState, Event, Gateway};
use cordcore::discord::model::Emoji;
use cordcore::discord::props::ClientInfo;
use cordcore::discord::rest::{ApiError, CaptchaAnswer, Rest};
use cordcore::discord::state::{Change, Store};
use cordcore::discord::{Endpoints, remote_auth};
use serde_json::json;

fn rest(base: &str, token: &str) -> Arc<Rest> {
    let info = Arc::new(ClientInfo::new("", "en-US", 1234));
    Arc::new(Rest::new(Endpoints::local(base), info, token, "en-US"))
}

async fn next_event(rx: &async_channel::Receiver<Event>, want: &str) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Ok(Event::Dispatch { name, data })) if name == want => return data,
            Ok(Ok(_)) => continue,
            _ => panic!("no {want} event"),
        }
    }
}

async fn next_state(rx: &async_channel::Receiver<Event>, want: ConnState) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Ok(Event::State(s))) if s == want => return,
            Ok(Ok(_)) => continue,
            _ => panic!("no state {want:?}"),
        }
    }
}

fn start_gateway(r: &Rest, token: &str) -> (Gateway, async_channel::Receiver<Event>) {
    Gateway::start(gateway::Config { url: r.ep.gateway.clone(), token: token.into(), info: r.info.clone(), origin: r.ep.web.clone(), compress: true })
}

#[tokio::test]
async fn rest_and_gateway() {
    let m = mock::start(mock::Options { heartbeat_ms: 800, ..Default::default() }).await;
    let r = rest(&m.base, mock::TOKEN);

    // REST with the web client's headers.
    let me = r.me().await.unwrap();
    assert_eq!(me.username, "you");
    {
        let st = m.state.lock().unwrap();
        let (_, _, h) = st.requests.last().unwrap();
        assert_eq!(h.get("authorization").map(String::as_str), Some(mock::TOKEN));
        assert!(h.get("x-super-properties").is_some());
        assert_eq!(h.get("x-discord-locale").map(String::as_str), Some("en-US"));
        assert!(h.get("user-agent").unwrap().contains("AppleWebKit"));
        assert_eq!(h.get("origin").map(String::as_str), Some(m.base.as_str()));
    }

    // The Gateway: READY (zlib-stream compressed) builds the state.
    let (gw, rx) = start_gateway(&r, mock::TOKEN);
    let ready = next_event(&rx, "READY").await;
    let mut store = Store::new();
    store.apply("READY", &ready);
    let sup = next_event(&rx, "READY_SUPPLEMENTAL").await;
    store.apply("READY_SUPPLEMENTAL", &sup);
    assert_eq!(store.guilds.len(), 3);
    assert_eq!(store.private_list().len(), 2);
    assert!(store.unread(mock::C_GENERAL));
    assert!(store.guild_unread(mock::G_MAIN).1 >= 1);
    assert!(store.sections(mock::G_MAIN).iter().all(|s| s.channels.iter().all(|c| c.id != mock::C_STAFF)), "hidden channel shown");
    assert_eq!(store.status_of(mock::KIM), "dnd");
    assert_eq!(store.voice_members(mock::C_VOICE).len(), 1);

    // Messages: fetch, send (with a reply and a file), edit, react (rate limited first), delete.
    let list = r.messages(mock::C_GENERAL, Around::Latest, 50).await.unwrap();
    assert!(list.len() > 10);
    assert!(list[0].id > list[1].id, "newest first");
    store.add_messages(mock::C_GENERAL, list.clone(), true, false, 50);
    let reply = ReplyTo { message_id: list[0].id, channel_id: mock::C_GENERAL, guild_id: Some(mock::G_MAIN), mention: false };
    let nonce = cordcore::discord::snowflake::nonce();
    let file = Upload { filename: "note.txt".into(), data: b"hello from a test".to_vec(), spoiler: true, description: None };
    let sent = r.send(mock::C_GENERAL, "**hi** from the test", Some(&reply), &[file], &[], false, &nonce).await.unwrap();
    assert_eq!(sent.attachments.len(), 1);
    assert!(sent.attachments[0].filename.starts_with("SPOILER_"));
    assert!(m.state.lock().unwrap().uploads.values().any(|b| b == b"hello from a test"));
    let created = next_event(&rx, "MESSAGE_CREATE").await;
    assert_eq!(created["nonce"], json!(nonce));
    let ch = store.apply("MESSAGE_CREATE", &created);
    assert!(ch.contains(&Change::Messages(mock::C_GENERAL, cordcore::discord::state::MsgChange::New(sent.id))));
    assert!(!store.unread(mock::C_GENERAL), "own message marks the channel read");

    r.edit(mock::C_GENERAL, sent.id, "edited").await.unwrap();
    let up = next_event(&rx, "MESSAGE_UPDATE").await;
    store.apply("MESSAGE_UPDATE", &up);
    assert_eq!(store.message(mock::C_GENERAL, sent.id).unwrap().content, "edited");

    let t0 = Instant::now();
    let thumbs = Emoji { name: Some("👍".into()), ..Default::default() };
    r.react(mock::C_GENERAL, sent.id, &thumbs, true).await.unwrap();
    assert!(t0.elapsed() >= Duration::from_millis(400), "waited for the 429's retry_after");
    let ra = next_event(&rx, "MESSAGE_REACTION_ADD").await;
    store.apply("MESSAGE_REACTION_ADD", &ra);
    assert!(store.message(mock::C_GENERAL, sent.id).unwrap().reactions[0].me);
    let custom = Emoji { id: Some(mock::EMOJI_BLOB), name: Some("blob".into()), ..Default::default() };
    r.react(mock::C_GENERAL, sent.id, &custom, true).await.unwrap();
    assert!(m.state.lock().unwrap().requests.iter().any(|(_, p, _)| p.contains("/reactions/blob:6000000000000000001/@me")));

    r.ack(mock::C_GENERAL, sent.id, Some(1)).await.unwrap();
    let ack = next_event(&rx, "MESSAGE_ACK").await;
    assert_eq!(ack["message_id"], json!(sent.id.to_string()));

    r.delete_message(mock::C_GENERAL, sent.id).await.unwrap();
    let del = next_event(&rx, "MESSAGE_DELETE").await;
    store.apply("MESSAGE_DELETE", &del);
    assert!(store.message(mock::C_GENERAL, sent.id).is_none());

    // Pins, search, mentions, profile, forum posts, slash commands, polls.
    assert!(!r.pins(mock::C_GENERAL).await.unwrap().is_empty());
    assert!(r.search(Some(mock::G_MAIN), None, "markdown", 0).await.unwrap().total >= 1);
    assert!(!r.mentions(None).await.unwrap().is_empty());
    let prof = r.profile(mock::ALEX, Some(mock::G_MAIN)).await.unwrap();
    assert_eq!(prof.user.username, "alex");
    assert_eq!(prof.mutual_guilds.len(), 2);
    let posts = r.threads(mock::C_FORUM, false, 0).await.unwrap();
    assert_eq!(posts.threads.len(), 2);
    let idx = r.command_index(Some(mock::G_MAIN), mock::C_GENERAL).await.unwrap();
    assert_eq!(idx.application_commands[0].name, "roll");
    r.interact(json!({ "type": 2, "application_id": mock::BOT.to_string(), "channel_id": mock::C_GENERAL.to_string(), "guild_id": mock::G_MAIN.to_string(), "session_id": store.session_id, "data": { "name": "roll", "type": 1, "options": [] }, "nonce": "1" })).await.unwrap();
    let bot = next_event(&rx, "MESSAGE_CREATE").await;
    assert_eq!(bot["author"]["bot"], json!(true));

    // Notification settings and status (settings protobuf).
    let s = r.guild_settings(Some(mock::G_MAIN), json!({ "message_notifications": 0, "channel_overrides": { mock::C_NEWS.to_string(): { "muted": true, "message_notifications": 3 } } })).await.unwrap();
    assert_eq!(s.message_notifications, 0);
    let ev = next_event(&rx, "USER_GUILD_SETTINGS_UPDATE").await;
    store.apply("USER_GUILD_SETTINGS_UPDATE", &ev);
    assert!(store.channel_muted(mock::C_NEWS));
    let b64 = cordcore::discord::proto::encode_status(&store.settings.raw_status, "idle", None);
    r.settings_proto(&b64).await.unwrap();
    let ev = next_event(&rx, "USER_SETTINGS_PROTO_UPDATE").await;
    store.apply("USER_SETTINGS_PROTO_UPDATE", &ev);
    assert_eq!(store.status, "idle");
    assert_eq!(store.settings.folders.len(), 2, "a partial update keeps the folders");

    // Op 37 and op 8.
    gw.send(37, gateway::subscriptions(mock::G_MAIN, Some((mock::C_GENERAL, 1))));
    let ml = next_event(&rx, "GUILD_MEMBER_LIST_UPDATE").await;
    store.apply("GUILD_MEMBER_LIST_UPDATE", &ml);
    assert_eq!(store.member_list.as_ref().unwrap().online_count, 4);
    gw.send(8, gateway::request_members(mock::G_MAIN, "ki", "n1"));
    let chunk = next_event(&rx, "GUILD_MEMBERS_CHUNK").await;
    assert_eq!(chunk["members"][0]["user"]["username"], json!("kim"));

    // A dropped connection resumes (no new READY).
    m.drop_connections();
    next_state(&rx, ConnState::Connected).await;
    let mut saw_ready = false;
    let resumed = loop {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
            Ok(Ok(Event::Dispatch { name, .. })) if name == "RESUMED" => break true,
            Ok(Ok(Event::Dispatch { name, .. })) if name == "READY" => saw_ready = true,
            Ok(Ok(_)) => {}
            _ => break false,
        }
    };
    assert!(resumed && !saw_ready, "resumed after the drop");

    // Heartbeats keep it alive (mock interval 0.8 s).
    tokio::time::sleep(Duration::from_secs(2)).await;
    m.emit("TYPING_START", json!({ "channel_id": mock::C_GENERAL.to_string(), "user_id": mock::ALEX.to_string(), "timestamp": 0 }));
    let ty = next_event(&rx, "TYPING_START").await;
    store.apply("TYPING_START", &ty);
    assert_eq!(store.typing_in(mock::C_GENERAL), vec![mock::ALEX]);

    gw.stop();
    next_state(&rx, ConnState::Stopped).await;
}

#[tokio::test]
async fn captcha_and_unauthorized() {
    let m = mock::start(mock::Options::default()).await;
    let r = rest(&m.base, mock::TOKEN);
    // No one to solve it: the error says so.
    let e = r.send(mock::C_CAPTCHA, "hi", None, &[], &[], false, "1").await.unwrap_err();
    assert!(matches!(e, ApiError::Captcha));
    // Solved: retried once with the answer and Discord's rqtoken.
    let asked = Arc::new(std::sync::Mutex::new(None));
    let a2 = asked.clone();
    r.set_captcha_hook(Arc::new(move |c| {
        *a2.lock().unwrap() = Some(c.sitekey.clone());
        Box::pin(async { Some(CaptchaAnswer { key: "P1_solved".into() }) })
    }));
    r.send(mock::C_CAPTCHA, "hi", None, &[], &[], false, "2").await.unwrap();
    assert_eq!(asked.lock().unwrap().as_deref(), Some("10000000-ffff-ffff-ffff-000000000001"));
    // Sign out revokes the token; the next request reports it.
    let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let f2 = fired.clone();
    r.set_unauthorized_hook(Arc::new(move || f2.store(true, std::sync::atomic::Ordering::SeqCst)));
    r.logout().await.unwrap();
    assert!(matches!(r.me().await, Err(ApiError::Unauthorized)));
    assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn refused_token_stops_the_gateway() {
    let m = mock::start(mock::Options::default()).await;
    let r = rest(&m.base, "wrong");
    let (_gw, rx) = start_gateway(&r, "wrong");
    next_state(&rx, ConnState::AuthFailed).await;
}

#[tokio::test]
async fn qr_sign_in() {
    let m = mock::start(mock::Options::default()).await;
    let r = rest(&m.base, "");
    let rx = remote_auth::start(r.clone());
    let mut steps = vec![];
    while let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(30), rx.recv()).await {
        let done = matches!(s, remote_auth::Step::Token(_) | remote_auth::Step::Failed(_) | remote_auth::Step::Cancelled);
        steps.push(s);
        if done {
            break;
        }
    }
    assert!(matches!(&steps[0], remote_auth::Step::Qr(u) if u.contains("/ra/")), "{steps:?}");
    assert!(matches!(&steps[1], remote_auth::Step::Scanned { username, .. } if username == "you"));
    assert_eq!(steps.last(), Some(&remote_auth::Step::Token(mock::TOKEN.into())));
}

#[tokio::test]
async fn build_number_from_the_app_page() {
    let m = mock::start(mock::Options::default()).await;
    let r = rest(&m.base, "");
    let n = cordcore::discord::build::discover(r.client(), &m.base, &r.info.user_agent).await;
    assert_eq!(n, Some(423456));
}
