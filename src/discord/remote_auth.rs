// SPDX-License-Identifier: GPL-3.0-only
//! QR sign-in, as on Discord's own login page: the remote auth Gateway hands out a fingerprint
//! for a QR code; scanning it with the Discord app on another phone (signed in) and confirming
//! there sends back a ticket, traded for this device's token. Everything in between is encrypted
//! to a fresh RSA-OAEP key that only lives in memory.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use rsa::pkcs8::EncodePublicKey;
use rsa::PrivateKey as RsaPrivateKey;
use serde_json::{Value, json};
use sha2::Digest;
use tokio_tungstenite::tungstenite::Message as Ws;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use super::rest::Rest;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Show this as a QR code.
    Qr(String),
    /// Scanned: who is signing in (ID, username, avatar hash).
    Scanned { id: String, username: String, avatar: Option<String> },
    /// Confirmed on the phone: the token.
    Token(String),
    /// Cancelled on the phone.
    Cancelled,
    /// Timed out or failed; show a new code to try again.
    Failed(String),
}

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Starts a QR sign-in; steps come out of the receiver until a token, cancel or failure.
/// Dropping the receiver ends it.
pub fn start(rest: Arc<Rest>) -> async_channel::Receiver<Step> {
    let (tx, rx) = async_channel::unbounded();
    tokio::spawn(async move {
        let r = run(rest, &tx).await;
        if let Err(e) = r {
            let _ = tx.send(Step::Failed(e.to_string())).await;
        }
    });
    rx
}

fn decrypt(key: &RsaPrivateKey, b64: &str) -> anyhow::Result<Vec<u8>> {
    let data = base64::engine::general_purpose::STANDARD.decode(b64)?;
    Ok(key.oaep_decrypt::<rsa::sha2::Sha256>(&data)?)
}

async fn run(rest: Arc<Rest>, tx: &async_channel::Sender<Step>) -> anyhow::Result<()> {
    // A 2048-bit key takes a moment on a phone: made off the async threads.
    let key = tokio::task::spawn_blocking(|| RsaPrivateKey::new(&mut getrandom::SysRng, 2048)).await??;
    let spki = key.to_public_key().to_public_key_der()?.as_bytes().to_vec();
    let fingerprint = b64url(&sha2::Sha256::digest(&spki));
    let mut req = format!("{}/?v=2", rest.ep.remote_auth.trim_end_matches('/')).into_client_request()?;
    req.headers_mut().insert("Origin", rest.ep.web.parse()?);
    req.headers_mut().insert("User-Agent", rest.info.user_agent.parse()?);
    let (ws, _) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(req)).await??;
    let (mut sink, mut stream) = ws.split();
    let mut beat: Option<tokio::time::Interval> = None;
    loop {
        tokio::select! {
            m = stream.next() => {
                let text = match m {
                    Some(Ok(Ws::Text(t))) => t.to_string(),
                    Some(Ok(Ws::Close(f))) => {
                        let code: u16 = f.map(|f| f.code.into()).unwrap_or(1006);
                        anyhow::bail!("{}", if code == 4003 { "the code expired" } else { "the connection closed" });
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => anyhow::bail!("{e}"),
                    None => anyhow::bail!("the connection closed"),
                };
                let p: Value = serde_json::from_str(&text)?;
                match p.get("op").and_then(|o| o.as_str()).unwrap_or_default() {
                    "hello" => {
                        let ms = p.get("heartbeat_interval").and_then(|v| v.as_u64()).unwrap_or(41_250).max(1000);
                        beat = Some(tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_millis(ms), Duration::from_millis(ms)));
                        let init = json!({ "op": "init", "encoded_public_key": base64::engine::general_purpose::STANDARD.encode(&spki) });
                        sink.send(Ws::Text(init.to_string().into())).await?;
                    }
                    "nonce_proof" => {
                        let nonce = decrypt(&key, p.get("encrypted_nonce").and_then(|v| v.as_str()).unwrap_or_default())?;
                        sink.send(Ws::Text(json!({ "op": "nonce_proof", "nonce": b64url(&nonce) }).to_string().into())).await?;
                    }
                    "pending_remote_init" => {
                        let fp = p.get("fingerprint").and_then(|v| v.as_str()).unwrap_or_default();
                        if fp != fingerprint {
                            anyhow::bail!("the server's fingerprint doesn't match this device's key");
                        }
                        tx.send(Step::Qr(format!("{}/ra/{fp}", rest.ep.web))).await?;
                    }
                    "pending_ticket" => {
                        let payload = decrypt(&key, p.get("encrypted_user_payload").and_then(|v| v.as_str()).unwrap_or_default())?;
                        let s = String::from_utf8_lossy(&payload).to_string();
                        let parts: Vec<&str> = s.splitn(4, ':').collect();
                        if parts.len() == 4 {
                            let avatar = Some(parts[2].to_string()).filter(|a| a != "0" && !a.is_empty());
                            tx.send(Step::Scanned { id: parts[0].into(), username: parts[3].into(), avatar }).await?;
                        }
                    }
                    "pending_login" => {
                        let ticket = p.get("ticket").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                        let enc = rest.remote_auth_login(&ticket).await?;
                        let token = String::from_utf8(decrypt(&key, &enc)?)?;
                        tx.send(Step::Token(token)).await?;
                        return Ok(());
                    }
                    "cancel" => {
                        tx.send(Step::Cancelled).await?;
                        return Ok(());
                    }
                    _ => {}
                }
            }
            _ = async { if let Some(b) = beat.as_mut() { b.tick().await; } }, if beat.is_some() => {
                if tx.is_closed() {
                    let _ = sink.close().await;
                    return Ok(());
                }
                sink.send(Ws::Text(json!({ "op": "heartbeat" }).to_string().into())).await?;
            }
        }
    }
}
