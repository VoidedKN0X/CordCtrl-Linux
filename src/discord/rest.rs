// SPDX-License-Identifier: GPL-3.0-only
//! Requests to Discord's REST API with the web client's headers, waiting for rate limits instead of
//! running into them, and handing CAPTCHA challenges to the app (the person solves them in a
//! browser view) before retrying once.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};

use serde_json::Value;

use super::Endpoints;
use super::props::ClientInfo;
use super::sent_on;
use super::ratelimit::{self, Limiter};
use super::snowflake::now_ms;

/// A CAPTCHA Discord wants solved before it does what was asked.
#[derive(Clone, Debug, Default)]
pub struct Captcha {
    pub service: String,
    pub sitekey: String,
    pub rqdata: Option<String>,
    pub rqtoken: Option<String>,
    pub session_id: Option<String>,
}

/// The solved CAPTCHA: the token from the widget.
#[derive(Clone, Debug)]
pub struct CaptchaAnswer {
    pub key: String,
}

pub type CaptchaHook = Arc<dyn Fn(Captcha) -> Pin<Box<dyn Future<Output = Option<CaptchaAnswer>> + Send>> + Send + Sync>;

#[derive(Debug)]
pub enum ApiError {
    /// The token isn't valid any more (signed out elsewhere, changed password).
    Unauthorized,
    /// Discord answered with an error: status, Discord's error code and message.
    Http { status: u16, code: i64, message: String },
    /// A CAPTCHA was needed and wasn't solved.
    Captcha,
    /// Too many retries after rate limits.
    RateLimited,
    /// A change that would have gone on as a GET or to another server: its host ([sent_on]).
    SentOn(String),
    Network(String),
    /// A change went out and no answer came: Discord may have carried it out.
    NoAnswer,
    Decode(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Unauthorized => f.write_str("signed out: sign in again"),
            ApiError::Http { status, code, message } => {
                if message.is_empty() {
                    write!(f, "Discord answered {status}")
                } else if *code != 0 {
                    write!(f, "{message} ({code})")
                } else {
                    f.write_str(message)
                }
            }
            ApiError::Captcha => f.write_str("the CAPTCHA wasn't solved"),
            ApiError::RateLimited => f.write_str("Discord is rate limiting: try again in a moment"),
            ApiError::SentOn(host) => write!(f, "the change was sent on to another address ({host}), so it wasn't carried out"),
            ApiError::Network(e) => write!(f, "couldn't reach Discord ({e})"),
            ApiError::NoAnswer => f.write_str("no answer"),
            ApiError::Decode(e) => write!(f, "Discord sent something unexpected ({e})"),
        }
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn code(&self) -> i64 {
        match self {
            ApiError::Http { code, .. } => *code,
            _ => 0,
        }
    }
    pub fn status(&self) -> u16 {
        match self {
            ApiError::Http { status, .. } => *status,
            ApiError::Unauthorized => 401,
            _ => 0,
        }
    }
}

pub type Result<T> = std::result::Result<T, ApiError>;

/// A request body.
pub enum Body {
    None,
    Json(Value),
    /// multipart/form-data with one `payload_json` part (how the web client sends interactions).
    PayloadJson(Value),
}

pub struct Rest {
    client: reqwest::Client,
    /// For everything that isn't a GET; with the same cookies.
    changes: reqwest::Client,
    pub ep: Endpoints,
    token: RwLock<String>,
    pub info: Arc<ClientInfo>,
    limiter: Mutex<Limiter>,
    captcha: RwLock<Option<CaptchaHook>>,
    /// The page the person is on (Referer), like the web app's address bar.
    referer: Mutex<String>,
    locale: String,
    timezone: String,
    /// Called once when Discord says the token is no longer valid.
    on_unauthorized: RwLock<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// The local time zone's name (Europe/Brussels), as the browser reports it.
pub fn timezone() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':');
        if tz.contains('/') && !tz.starts_with('/') {
            return tz.to_string();
        }
    }
    if let Ok(link) = std::fs::read_link("/etc/localtime") {
        let s = link.to_string_lossy();
        if let Some(i) = s.find("zoneinfo/") {
            return s[i + 9..].to_string();
        }
    }
    std::fs::read_to_string("/etc/timezone").map(|s| s.trim().to_string()).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "UTC".into())
}

impl Rest {
    pub fn new(ep: Endpoints, info: Arc<ClientInfo>, token: &str, locale: &str) -> Self {
        let jar = Arc::new(reqwest::cookie::Jar::default());
        let build = |policy| {
            reqwest::Client::builder().referer(false)
                .cookie_provider(jar.clone())
                .connect_timeout(std::time::Duration::from_secs(15))
                .timeout(std::time::Duration::from_secs(60))
                .redirect(policy)
                .build()
                .expect("http client")
        };
        let client = build(reqwest::redirect::Policy::default());
        let changes = build(reqwest::redirect::Policy::custom(|a| {
            let same = a.previous().first().is_some_and(|p| p.origin() == a.url().origin());
            match sent_on::refuse(&a) {
                Some(e) => a.error(e),
                None if !same => {
                    let host = a.url().host_str().unwrap_or("").to_string();
                    a.error(sent_on::SentOn(host))
                }
                None if a.previous().len() > 5 => a.stop(),
                None => a.follow(),
            }
        }));
        let web = ep.web.clone();
        Self {
            client,
            changes,
            ep,
            token: RwLock::new(token.to_string()),
            info,
            limiter: Mutex::new(Limiter::new()),
            captcha: RwLock::new(None),
            referer: Mutex::new(format!("{web}/channels/@me")),
            locale: locale.to_string(),
            timezone: timezone(),
            on_unauthorized: RwLock::new(None),
        }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn token(&self) -> String {
        self.token.read().map(|t| t.clone()).unwrap_or_default()
    }

    pub fn set_token(&self, t: &str) {
        if let Ok(mut g) = self.token.write() {
            *g = t.to_string();
        }
    }

    pub fn set_captcha_hook(&self, h: CaptchaHook) {
        if let Ok(mut g) = self.captcha.write() {
            *g = Some(h);
        }
    }

    pub fn set_unauthorized_hook(&self, h: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut g) = self.on_unauthorized.write() {
            *g = Some(h);
        }
    }

    /// The page being looked at: "/channels/<guild or @me>/<channel>".
    pub fn set_page(&self, path: &str) {
        if let Ok(mut r) = self.referer.lock() {
            *r = format!("{}{path}", self.ep.web);
        }
    }

    fn headers(&self, b: reqwest::RequestBuilder, auth: bool) -> reqwest::RequestBuilder {
        let referer = self.referer.lock().map(|r| r.clone()).unwrap_or_default();
        let lang = if self.locale.starts_with("en") { "en-US,en;q=0.9".to_string() } else { format!("{},en-US;q=0.9,en;q=0.8", self.locale) };
        let mut b = b
            .header("User-Agent", &self.info.user_agent)
            .header("Accept", "*/*")
            .header("Accept-Language", lang)
            .header("Origin", &self.ep.web)
            .header("Referer", referer)
            .header("X-Super-Properties", self.info.header())
            .header("X-Discord-Locale", &self.locale)
            .header("X-Discord-Timezone", &self.timezone)
            .header("X-Debug-Options", "bugReporterEnabled");
        if auth {
            let t = self.token();
            if !t.is_empty() {
                b = b.header("Authorization", t);
            }
        }
        b
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        self.request(reqwest::Method::GET, path, Body::None).await
    }
    pub async fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.request(reqwest::Method::POST, path, Body::Json(body)).await
    }
    pub async fn patch(&self, path: &str, body: Value) -> Result<Value> {
        self.request(reqwest::Method::PATCH, path, Body::Json(body)).await
    }
    pub async fn put(&self, path: &str, body: Option<Value>) -> Result<Value> {
        self.request(reqwest::Method::PUT, path, body.map(Body::Json).unwrap_or(Body::None)).await
    }
    pub async fn delete(&self, path: &str) -> Result<Value> {
        self.request(reqwest::Method::DELETE, path, Body::None).await
    }

    /// One API request: waits for its rate-limit bucket, retries after a 429 (up to 3 times) and
    /// once after a solved CAPTCHA.
    pub async fn request(&self, method: reqwest::Method, path: &str, body: Body) -> Result<Value> {
        let route = ratelimit::route_key(method.as_str(), path);
        let url = format!("{}{}", self.ep.api, path);
        let mut captcha_answer: Option<(CaptchaAnswer, Captcha)> = None;
        let mut tries_429 = 0;
        loop {
            loop {
                let wait = self.limiter.lock().map(|mut l| l.acquire(&route, now_ms())).unwrap_or(0);
                if wait == 0 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(wait.min(60_000))).await;
            }
            let http = if method == reqwest::Method::GET { &self.client } else { &self.changes };
            let mut b = self.headers(http.request(method.clone(), &url), true);
            match &body {
                Body::None => {}
                Body::Json(v) => b = b.json(v),
                Body::PayloadJson(v) => {
                    let boundary = format!("----WebKitFormBoundary{}", &super::props::uuid().replace('-', "")[..16]);
                    let text = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\r\n{v}\r\n--{boundary}--\r\n");
                    b = b.header("Content-Type", format!("multipart/form-data; boundary={boundary}")).body(text);
                }
            }
            if let Some((a, c)) = &captcha_answer {
                b = b.header("X-Captcha-Key", &a.key);
                if let Some(t) = &c.rqtoken {
                    b = b.header("X-Captcha-Rqtoken", t);
                }
                if let Some(s) = &c.session_id {
                    b = b.header("X-Captcha-Session-Id", s);
                }
            }
            let change = method != reqwest::Method::GET && may_be_done(path);
            let resp = b.send().await.map_err(|e| match failed(&e) {
                // (No connection at all: it never left.)
                ApiError::Network(_) if change && !e.is_connect() && !e.is_builder() => ApiError::NoAnswer,
                why => why,
            })?;
            let status = resp.status().as_u16();
            let h = resp.headers();
            let hs = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
            let mut info = ratelimit::Info {
                status,
                bucket: hs("x-ratelimit-bucket"),
                limit: hs("x-ratelimit-limit").and_then(|v| v.parse().ok()),
                remaining: hs("x-ratelimit-remaining").and_then(|v| v.parse().ok()),
                reset_after: hs("x-ratelimit-reset-after").and_then(|v| v.parse().ok()),
                retry_after: hs("retry-after").and_then(|v| v.parse().ok()),
                global: hs("x-ratelimit-global").is_some_and(|v| v == "true"),
            };
            let bytes = resp.bytes().await.map_err(|e| if change { ApiError::NoAnswer } else { ApiError::Network(short(&e)) })?;
            let json: Value = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
            if status == 429 {
                if let Some(r) = json.get("retry_after").and_then(|v| v.as_f64()) {
                    info.retry_after = Some(r);
                }
                if json.get("global").and_then(|v| v.as_bool()) == Some(true) {
                    info.global = true;
                }
            }
            let wait = self.limiter.lock().ok().and_then(|mut l| l.update(&route, &info, now_ms()));
            if status == 429 {
                tries_429 += 1;
                if tries_429 > 3 {
                    return Err(ApiError::RateLimited);
                }
                tokio::time::sleep(std::time::Duration::from_millis(wait.unwrap_or(1000).min(60_000))).await;
                continue;
            }
            if (200..300).contains(&status) {
                return Ok(json);
            }
            if status == 401 && token_refused(&json) {
                if let Some(h) = self.on_unauthorized.read().ok().and_then(|g| g.clone()) {
                    h();
                }
                return Err(ApiError::Unauthorized);
            }
            if status == 400 && json.get("captcha_key").is_some() {
                if captcha_answer.is_some() {
                    return Err(ApiError::Captcha);
                }
                let c = Captcha {
                    service: json.get("captcha_service").and_then(|v| v.as_str()).unwrap_or("hcaptcha").to_string(),
                    sitekey: json.get("captcha_sitekey").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    rqdata: json.get("captcha_rqdata").and_then(|v| v.as_str()).map(str::to_string),
                    rqtoken: json.get("captcha_rqtoken").and_then(|v| v.as_str()).map(str::to_string),
                    session_id: json.get("captcha_session_id").and_then(|v| v.as_str()).map(str::to_string),
                };
                let hook = self.captcha.read().ok().and_then(|g| g.clone());
                let answer = match hook {
                    Some(h) => h(c.clone()).await,
                    None => None,
                };
                match answer {
                    Some(a) => {
                        captcha_answer = Some((a, c));
                        continue;
                    }
                    None => return Err(ApiError::Captcha),
                }
            }
            return Err(ApiError::Http {
                status,
                code: json.get("code").and_then(|v| v.as_i64()).unwrap_or(0),
                message: json.get("message").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
            });
        }
    }

    /// Downloads a file (CDN, media proxy, attachments) with the browser's user agent, no token.
    pub async fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        let r = self.client.get(url).header("User-Agent", &self.info.user_agent).header("Accept", "image/webp,image/png,image/*;q=0.8,*/*;q=0.5").send().await.map_err(|e| ApiError::Network(short(&e)))?;
        let status = r.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(ApiError::Http { status, code: 0, message: String::new() });
        }
        Ok(r.bytes().await.map_err(|e| ApiError::Network(short(&e)))?.to_vec())
    }

    /// Uploads `data` to a cloud upload address (no Discord headers: it's the storage bucket).
    pub async fn put_upload(&self, url: &str, data: Vec<u8>) -> Result<()> {
        let r = self
            .changes
            .put(url)
            .header("User-Agent", &self.info.user_agent)
            .header("Content-Type", "application/octet-stream")
            .header("Origin", &self.ep.web)
            .body(data)
            .timeout(std::time::Duration::from_secs(600))
            .send()
            .await
            .map_err(|e| failed(&e))?;
        let status = r.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(ApiError::Http { status, code: 0, message: "upload failed".into() });
        }
        Ok(())
    }
}

/// Discord itself refused the token: "401: Unauthorized" with code 0, or 40001. Its other 401s want something else (a second
/// factor), and the page of a proxy or VPN in between says nothing about the token: neither signs out.
fn token_refused(answer: &Value) -> bool {
    answer.get("message").is_some_and(|m| m.is_string()) && matches!(answer.get("code").and_then(|c| c.as_i64()), Some(0 | 40001))
}

/// Whether an unanswered change may have been carried out: not a sign-in, nor the address for an upload.
fn may_be_done(path: &str) -> bool {
    !path.starts_with("/auth/") && !path.contains("/remote-auth/") && !path.ends_with("/attachments")
}

/// Why sending failed.
fn failed(e: &reqwest::Error) -> ApiError {
    sent_on::host(e).map_or_else(|| ApiError::Network(short(e)), ApiError::SentOn)
}

/// A network error without addresses (they'd be long and carry signatures).
fn short(e: &reqwest::Error) -> String {
    let text = format!("{e}");
    let text = text.split(" for url").next().unwrap_or(&text).to_string();
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        text
    }
}

#[cfg(test)]
mod redirect_tests {
    use super::*;

    async fn send(base: &str, m: reqwest::Method) -> std::result::Result<(), String> {
        let ep = Endpoints { api: base.to_string(), ..Default::default() };
        let r = Rest::new(ep, Arc::new(ClientInfo::new("", "en-US", 1)), "t", "en-US");
        r.request(m, "/old", Body::None).await.map(|_| ()).map_err(|e| e.to_string())
    }

    #[tokio::test]
    async fn a_change_that_would_go_on_as_a_get_isnt_done() {
        use reqwest::Method;
        for status in [301, 302, 303] {
            for m in [Method::DELETE, Method::POST, Method::PUT, Method::PATCH] {
                let (base, seen) = sent_on::server(status, "/new", "{}");
                let e = send(&base, m.clone()).await.unwrap_err();
                assert!(e.contains("(127.0.0.1), so it wasn't carried out"), "{status} {m}: {e}");
                // Sent once, and nothing went on.
                let seen = seen.lock().unwrap();
                assert!(seen.len() == 1 && seen[0].ends_with("/old"), "{seen:?}");
            }
        }
        // With 307 and 308 the change itself goes on, and what is only read may always go on.
        for (status, m) in [(307, Method::DELETE), (308, Method::POST), (302, Method::GET)] {
            let (base, seen) = sent_on::server(status, "/new", "{}");
            send(&base, m.clone()).await.unwrap();
            let seen = seen.lock().unwrap();
            assert!(seen.len() == 2 && seen[1] == format!("{m} /new"), "{seen:?}");
        }
        // To another server never, whatever the status.
        for status in [301, 302, 303, 307, 308] {
            let (other, there) = sent_on::server(200, "", "{}");
            let (base, seen) = sent_on::server(status, &format!("{other}/new"), "{}");
            assert!(send(&base, Method::POST).await.is_err());
            assert!(seen.lock().unwrap().len() == 1 && there.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn only_discords_own_no_signs_out() {
        assert!(token_refused(&serde_json::json!({"message": "401: Unauthorized", "code": 0})));
        assert!(token_refused(&serde_json::json!({"message": "Unauthorized", "code": 40001})));
        assert!(!token_refused(&serde_json::json!({"message": "Two factor is required for this operation", "code": 60003})));
        assert!(!token_refused(&serde_json::json!({"error": "login_required"})));
        assert!(!token_refused(&Value::Null));
    }
}
