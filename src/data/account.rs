// SPDX-License-Identifier: GPL-3.0-only
//! Your Discord sign-in: the token, kept only in the keyring (gnome-keyring), read once per start.
//! With the app lock on, the token in the keyring is encrypted with the lock's vault key (`L1:` +
//! AES-256-GCM), so it can only be read after CordCtrl was unlocked with the PIN or a fingerprint:
//! another program that reads the keyring gets nothing it can use. Once unlocked, the token stays
//! in memory for as long as CordCtrl runs, so messages keep arriving while the lock screen shows.
//! After the phone restarts, notifications start again the first time CordCtrl is unlocked.
//! Test instances can be given a token for the local mock (CORDCTRL_TEST_TOKEN) instead.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use super::{keys, lock};

/// What a token sealed with the lock's key starts with in the keyring.
const SEALED: &str = "L1:";

static TOKEN: Mutex<Option<Option<String>>> = Mutex::new(None);
/// A sealed token is in the keyring and the lock hasn't been opened yet in this run.
static WAITING: AtomicBool = AtomicBool::new(false);
/// The keyring hasn't answered (yet): whether you're signed in isn't known.
static SILENT: AtomicBool = AtomicBool::new(false);
/// A sign-in is saved, but the lock's key doesn't open it any more (damaged).
static GONE: AtomicBool = AtomicBool::new(false);
/// Ends the pause before the keyring is asked again.
static NOW: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);

pub fn gone() -> bool {
    GONE.load(Ordering::SeqCst)
}

pub fn silent() -> bool {
    SILENT.load(Ordering::SeqCst)
}

/// Reads the sign-in off the main thread. True: done, [token] has it. False: the keyring takes
/// longer than two seconds; it's asked again by itself (after 5 seconds, then ever less often, up to
/// once a minute), and `later` runs on the main thread when it has answered.
pub fn read(later: impl FnOnce() + Send + 'static) -> bool {
    if crate::test_env("CORDCTRL_TEST_TOKEN").is_some() {
        return true;
    }
    if SILENT.swap(true, Ordering::SeqCst) {
        return false;
    }
    let (tx, rx) = mpsc::channel();
    let (go, now) = mpsc::channel();
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(go);
    std::thread::spawn(move || {
        let mut wait = 5;
        while look().is_err() {
            let _ = now.recv_timeout(Duration::from_secs(wait));
            while now.try_recv().is_ok() {}
            wait = (wait * 2).min(60);
        }
        SILENT.store(false, Ordering::SeqCst);
        // (Nobody waits any more after two seconds: the receiver is gone.)
        if tx.send(()).is_err() {
            gtk::glib::MainContext::default().invoke(later);
        }
    });
    rx.recv_timeout(Duration::from_secs(2)).is_ok()
}

/// "Try again", or CordCtrl came back in front.
pub fn try_now() {
    if silent() {
        super::guard::ask_again();
        if let Some(n) = NOW.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = n.send(());
        }
    }
}

fn seal(key: &[u8; 32], token: &str) -> String {
    format!("{SEALED}{}", keys::b64(&keys::seal(key, token.as_bytes())))
}

fn unseal(key: &[u8; 32], stored: &str) -> Option<String> {
    let body = stored.strip_prefix(SEALED)?;
    String::from_utf8(keys::open(key, &keys::unb64(body)?)?).ok()
}

/// Writes `text` as the keyring's token and reads it back; on any failure the text from before
/// (`old`) is put back, so a half-done change never costs the sign-in.
fn replace_checked(text: String, old: &str) -> bool {
    if keys::put_text(keys::TOKEN, text.clone()) && keys::get_text(keys::TOKEN).ok().flatten().as_deref() == Some(text.as_str()) {
        return true;
    }
    let _ = keys::put_text(keys::TOKEN, old.to_string());
    false
}

/// The token, if you're signed in (and, with the app lock on, CordCtrl has been unlocked).
pub fn token() -> Option<String> {
    if let Some(t) = crate::test_env("CORDCTRL_TEST_TOKEN") {
        return Some(t);
    }
    if silent() {
        return None;
    }
    look().ok().flatten()
}

/// Err: the keyring didn't answer; nothing is remembered then.
fn look() -> Result<Option<String>, ()> {
    let mut g = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = g.as_ref() {
        if t.is_some() || !WAITING.load(Ordering::SeqCst) || !lock::is_open() {
            return Ok(t.clone());
        }
    }
    let stored = keys::get_text(keys::TOKEN)?.filter(|t| !t.trim().is_empty());
    let value = match stored {
        None => {
            WAITING.store(false, Ordering::SeqCst);
            None
        }
        Some(s) if s.starts_with(SEALED) => match lock::with_key(|k| unseal(k, &s)) {
            // Locked: not signed out, just not readable yet.
            None => {
                WAITING.store(true, Ordering::SeqCst);
                None
            }
            Some(t) => {
                WAITING.store(false, Ordering::SeqCst);
                GONE.store(t.is_none(), Ordering::SeqCst);
                t
            }
        },
        Some(s) => {
            WAITING.store(false, Ordering::SeqCst);
            // Saved before the lock sealed tokens (or before the lock was on): seal it now.
            if lock::enabled() {
                let _ = lock::with_key(|k| replace_checked(seal(k, &s), &s));
            }
            Some(s)
        }
    };
    *g = Some(value.clone());
    Ok(value)
}

/// Signed in, also when the token can't be read until CordCtrl is unlocked or the keyring answers.
pub fn signed_in() -> bool {
    silent() || token().is_some() || WAITING.load(Ordering::SeqCst)
}

/// Keeps a new token (after sign-in). False when the keyring can't be used.
pub fn save(token: &str) -> bool {
    let text = if lock::seal_now() {
        match lock::with_key(|k| seal(k, token)) {
            Some(t) => t,
            None => return false,
        }
    } else {
        token.to_string()
    };
    let ok = keys::put_text(keys::TOKEN, text);
    if ok {
        WAITING.store(false, Ordering::SeqCst);
        GONE.store(false, Ordering::SeqCst);
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Some(token.to_string()));
    }
    ok
}

/// Test hook: CTRL_TEST_GAP=30 goes on keeping the sign-in for that many seconds from the PIN on that turns the lock off, and
/// says each time whether it is sealed.
#[cfg(feature = "testhooks")]
pub fn test_gap() {
    let Some(n) = std::env::var("CTRL_TEST_GAP").ok().and_then(|v| v.parse::<u32>().ok()) else { return };
    let Some(token) = token() else { return };
    std::thread::spawn(move || {
        for i in 0..n * 2 {
            let saved = save(&token);
            println!("TEST gap {i}: lock on {}, open {}, saved {saved}, sign-in sealed {:?}", lock::enabled(), lock::is_open(), keys::get_text(keys::TOKEN).map(|t| t.map(|t| t.starts_with(SEALED))));
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// Stores the token for the lock's state now: sealed with the vault key when the lock is on (call
/// right after it was turned on), plain when `plain` (call just BEFORE the lock is turned off,
/// while its key is still there). False when the keyring refused; the token is then as it was.
pub fn rewrap(plain: bool) -> bool {
    if crate::test_env("CORDCTRL_TEST_TOKEN").is_some() {
        return true;
    }
    if silent() {
        return false;
    }
    let Ok(token) = look() else { return false };
    let Some(token) = token else { return !WAITING.load(Ordering::SeqCst) };
    let Ok(Some(old)) = keys::get_text(keys::TOKEN) else { return false };
    let text = if plain {
        token
    } else {
        match lock::with_key(|k| seal(k, &token)) {
            Some(t) => t,
            None => return false,
        }
    };
    old == text || (old.starts_with(SEALED) && !plain) || replace_checked(text, &old)
}

/// The keyring has the token (or none) in a form that needs no app lock. False too when it doesn't
/// answer: only when this is known may the lock go.
pub fn without_lock() -> bool {
    matches!(keys::get_text(keys::TOKEN), Ok(t) if !t.as_deref().unwrap_or_default().starts_with(SEALED))
}

/// Forgets the token here (Discord revokes it separately, see Client::sign_out).
/// True when the token is really gone from the keyring.
pub fn forget() -> bool {
    let gone = keys::delete(keys::TOKEN);
    WAITING.store(false, Ordering::SeqCst);
    *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(None);
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keyring drops out right after the sealed token was written: the lock that seals it may not go.
    #[test]
    fn a_sealed_token_keeps_its_lock() {
        use crate::data::fake_keyring::with;
        let sealed = seal(&[7u8; 32], "mfa.token-value");
        assert!(without_lock(), "signed out");
        assert!(keys::put_text(keys::TOKEN, "mfa.token-value".into()) && without_lock());
        with(|k| k.answers = vec![true, false, false]);
        assert!(!replace_checked(sealed.clone(), "mfa.token-value"));
        assert!(!without_lock());
        with(|k| k.silent = true);
        assert!(!without_lock(), "not known");
        with(|k| k.silent = false);
        // It comes back in time: the old text is put back.
        with(|k| k.answers = vec![true, false, true]);
        assert!(!replace_checked(sealed, "mfa.token-value"));
        assert!(without_lock());
        assert_eq!(keys::get_text(keys::TOKEN), Ok(Some("mfa.token-value".into())));
    }

    #[test]
    fn sealed_token_needs_the_key() {
        let (k, other) = ([7u8; 32], [8u8; 32]);
        let s = seal(&k, "mfa.token-value");
        assert!(s.starts_with(SEALED) && !s.contains("token-value"));
        assert_eq!(unseal(&k, &s).as_deref(), Some("mfa.token-value"));
        assert_eq!(unseal(&other, &s), None);
        assert_eq!(unseal(&k, "mfa.token-value"), None, "a plain token isn't taken for a sealed one");
        assert_eq!(unseal(&k, "L1:not base64 at all"), None);
    }
}
