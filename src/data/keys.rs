// SPDX-License-Identifier: GPL-3.0-only
//! Keys kept in the keyring (gnome-keyring through org.freedesktop.secrets), the Linux
//! stand-in for the Android Keystore: your Discord token (only ever stored here), and the app
//! lock's pepper and fingerprint keys (the series' LockVault, 32 random bytes each, made the first
//! time). CORDCTRL_TEST=1 uses items of its own.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine;
use rand::RngCore;

use super::guard::{self, Secret};

static CACHE: Mutex<Option<HashMap<&'static str, [u8; 32]>>> = Mutex::new(None);

pub const LOCK_PEPPER: &str = "lock-pepper";
pub const LOCK_BIOMETRIC: &str = "lock-biometric";

fn label(kind: &str) -> String {
    format!("CordCtrl {kind}")
}

/// One keyring request (guard.rs's one function), from any thread (the GTK main thread or a Tokio
/// worker): on a thread and runtime of its own, as the shared one may have every worker waiting on
/// the keyring. Err: it didn't answer or refused, or not within `wait`; then nothing is known
/// about the item.
#[cfg(not(test))]
fn ask(kind: &'static str, what: Secret, wait: Duration) -> Result<Option<Vec<u8>>, ()> {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| ())?;
        rt.block_on(async { tokio::time::timeout(wait, guard::keyring(crate::app_id(), kind, what)).await.map_err(|_| ())? })
    })
    .join()
    .map_err(|_| ())?
}

#[cfg(test)]
fn ask(kind: &'static str, what: Secret, _wait: Duration) -> Result<Option<Vec<u8>>, ()> {
    super::fake_keyring::ask(kind, "", what)
}

/// Long enough to type the keyring's password.
const PROMPT: Duration = Duration::from_secs(180);

/// Somebody is waiting for the answer in front of the screen: a keyring that says nothing (a prompt
/// nobody sees, a stuck service) is given up on after this.
const WAIT: Duration = Duration::from_secs(15);

/// The same for a request made on this thread. Every step of one has its own limit in guard.rs (15 s for an answer, two
/// minutes for the question about the keyring's password, so there is time to type it), and other threads need no more
/// than that. The window's own thread stands still meanwhile: never longer than [WAIT].
fn patience() -> Duration {
    if on_main() { WAIT } else { 10 * WAIT }
}

fn on_main() -> bool {
    std::thread::current().name() == Some("main")
}

static GETTING: Mutex<()> = Mutex::new(());

/// The turn for a lookup. Another one may have it as long as the keyring's question is up. None: not in time.
fn turn(until: Option<Instant>) -> Option<MutexGuard<'static, ()>> {
    let Some(t) = until else { return Some(GETTING.lock().unwrap_or_else(|e| e.into_inner())) };
    loop {
        match GETTING.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= t => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn cached(kind: &str) -> Option<[u8; 32]> {
    CACHE.lock().ok()?.as_ref()?.get(kind).copied()
}

/// The key `kind`, made (and stored) the first time when `create`. Ok(None): the keyring answered
/// and has none (or one that isn't a key). Err: it didn't answer; never taken for "none yet", as a
/// new key would take the place of the one in use.
pub fn get(kind: &'static str, create: bool) -> Result<Option<[u8; 32]>, ()> {
    if let Some(k) = cached(kind) {
        return Ok(Some(k));
    }
    // One lookup at a time: two callers at once must not each make (and store) a key.
    let _one_at_a_time = turn(on_main().then(|| Instant::now() + WAIT)).ok_or(())?;
    // (Found by the one before, perhaps.)
    if let Some(k) = cached(kind) {
        return Ok(Some(k));
    }
    // (Somebody at the PIN screen may see the keyring's own password prompt again.)
    if kind.starts_with("lock-") {
        guard::ask_again();
    }
    let key = get_or_make(create, |what| ask(kind, what, patience()), &label(kind))?;
    if let (Some(k), Ok(mut c)) = (key, CACHE.lock()) {
        c.get_or_insert_with(HashMap::new).insert(kind, k);
    }
    Ok(key)
}

fn get_or_make(create: bool, ask: impl Fn(Secret) -> Result<Option<Vec<u8>>, ()>, label: &str) -> Result<Option<[u8; 32]>, ()> {
    let read = |b: Vec<u8>| std::str::from_utf8(&b).ok().and_then(unb64).and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok());
    if let Some(b) = ask(Secret::GetKey)? {
        return Ok(read(b));
    }
    if !create {
        return Ok(None);
    }
    let mut k = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut k);
    ask(Secret::PutNew { label: label.to_string(), value: b64(&k).into_bytes() })?;
    // Only used once it's safely in the keyring.
    match ask(Secret::GetKey)?.and_then(read) {
        Some(back) if back == k => Ok(Some(k)),
        _ => Err(()),
    }
}

/// Deletes the key `kind` (turning the app lock off, fingerprint unlock off).
/// True once the keyring has said it's gone.
pub fn delete(kind: &'static str) -> bool {
    if let Ok(mut c) = CACHE.lock() {
        if let Some(m) = c.as_mut() {
            m.remove(kind);
        }
    }
    ask(kind, Secret::Delete, patience()).is_ok()
}

/// AES-256-GCM with a random 12-byte nonce in front.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = iv.to_vec();
    out.extend(cipher.encrypt(aes_gcm::Nonce::from_slice(&iv), plain).expect("encrypt"));
    out
}

pub fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 12 + 16 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(aes_gcm::Nonce::from_slice(&data[..12]), &data[12..]).ok()
}

pub fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

pub const TOKEN: &str = "discord-token";

/// Stores a secret text (the sign-in) as the keyring item `kind`,
/// replacing the one before. False when the keyring can't be used. Off the main thread, like the
/// one below: the keyring may be asking for its password.
pub fn put_text(kind: &'static str, text: String) -> bool {
    ask(kind, Secret::Put { label: label(kind), value: text.into_bytes() }, PROMPT).is_ok()
}

/// The secret text stored as `kind`. Ok(None): the keyring answered and has none. Err: it didn't
/// answer, so whether there is one isn't known.
pub fn get_text(kind: &'static str) -> Result<Option<String>, ()> {
    ask(kind, Secret::Get, PROMPT)?.map(|b| String::from_utf8(b).map_err(|_| ())).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_waits_for_its_turn_only_so_long() {
        let held = GETTING.lock().unwrap_or_else(|e| e.into_inner());
        let t = Instant::now();
        assert!(turn(Some(t + Duration::from_millis(200))).is_none());
        assert!(t.elapsed() < Duration::from_secs(2));
        drop(held);
        assert!(turn(Some(Instant::now() + Duration::from_secs(5))).is_some());
        assert!(turn(None).is_some());
        // (No thread of a test is the window's.)
        assert!(patience() > Duration::from_secs(130));
    }
    use std::cell::RefCell;

    /// A keyring with one place: `up` says whether it answers.
    struct Fake {
        item: RefCell<Option<Vec<u8>>>,
        up: RefCell<Vec<bool>>,
    }

    impl Fake {
        fn ask(&self, what: Secret) -> Result<Option<Vec<u8>>, ()> {
            let mut up = self.up.borrow_mut();
            if !(if up.len() > 1 { up.remove(0) } else { up[0] }) {
                return Err(());
            }
            let mut item = self.item.borrow_mut();
            match what {
                Secret::Get | Secret::GetKey => return Ok(item.clone()),
                Secret::Put { value, .. } => *item = Some(value),
                Secret::PutNew { value, .. } => *item = Some(item.take().unwrap_or(value)),
                Secret::Delete => *item = None,
            }
            Ok(None)
        }
    }

    #[test]
    fn a_failed_read_never_makes_a_key() {
        let old = b64(&[9; 32]).into_bytes();
        // Silent for the read, back for whatever would come next: nothing comes next.
        let k = Fake { item: RefCell::new(Some(old.clone())), up: RefCell::new(vec![false, true]) };
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Err(()));
        assert_eq!(*k.item.borrow(), Some(old.clone()));
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Ok(Some([9; 32])));
        // Something that isn't a key isn't replaced either.
        let k = Fake { item: RefCell::new(Some(b"odd".to_vec())), up: RefCell::new(vec![true]) };
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Ok(None));
        assert_eq!(*k.item.borrow(), Some(b"odd".to_vec()));
        // None there: one is made, once, and only used when it reads back.
        let k = Fake { item: RefCell::new(None), up: RefCell::new(vec![true]) };
        assert_eq!(get_or_make(false, |w| k.ask(w), "x"), Ok(None));
        let made = get_or_make(true, |w| k.ask(w), "x").unwrap().unwrap();
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Ok(Some(made)));
        let k = Fake { item: RefCell::new(None), up: RefCell::new(vec![true, true, false]) };
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Err(()));
    }
}
