// SPDX-License-Identifier: GPL-3.0-only
//! Your Discord sign-in: the token, kept only in the keyring (gnome-keyring), read once per start.
//! Test instances can be given a token for the local mock (CORDCTRL_TEST_TOKEN) instead.

use std::sync::Mutex;

use super::keys;

static TOKEN: Mutex<Option<Option<String>>> = Mutex::new(None);

/// The token, if you're signed in.
pub fn token() -> Option<String> {
    if let Some(t) = crate::test_env("CORDCTRL_TEST_TOKEN") {
        return Some(t);
    }
    let mut g = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(keys::get_text(keys::TOKEN).filter(|t| !t.trim().is_empty()));
    }
    g.clone().flatten()
}

pub fn signed_in() -> bool {
    token().is_some()
}

/// Keeps a new token (after sign-in). False when the keyring can't be used.
pub fn save(token: &str) -> bool {
    let ok = keys::put_text(keys::TOKEN, token.to_string());
    if ok {
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Some(token.to_string()));
    }
    ok
}

/// Forgets the token here (Discord revokes it separately, see Client::sign_out).
pub fn forget() {
    keys::delete(keys::TOKEN);
    *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(None);
}
