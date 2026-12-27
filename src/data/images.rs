// SPDX-License-Identifier: GPL-3.0-only
//! Pictures from Discord's CDN and media proxy (avatars, icons, emoji, attachment previews,
//! stickers): fetched with the browser's user agent, at most 6 at once, each once even when asked
//! for many times, kept in memory for what's on screen and on disk (~/.cache/cordctrl/img, trimmed
//! to 120 MB) for later. "Load pictures: on Wi-Fi only" leaves them out on metered connections.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use gtk::gdk;
use gtk::prelude::*;
use sha2::Digest;

const MEMORY_MAX: usize = 400;
const DISK_MAX: u64 = 120 * 1024 * 1024;

thread_local! {
    static MEM: RefCell<(HashMap<String, gdk::Texture>, Vec<String>)> = RefCell::new((HashMap::new(), Vec::new()));
    static WAITING: RefCell<HashMap<String, Vec<Box<dyn FnOnce(Option<gdk::Texture>)>>>> = RefCell::new(HashMap::new());
}

fn dir() -> PathBuf {
    super::prefs::cache_dir().join("img")
}

pub fn disk_path(url: &str) -> PathBuf {
    let h = sha2::Sha256::digest(url.as_bytes());
    let name: String = h.iter().take(16).map(|b| format!("{b:02x}")).collect();
    dir().join(name)
}

fn sem() -> &'static tokio::sync::Semaphore {
    static S: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    S.get_or_init(|| tokio::sync::Semaphore::new(6))
}

/// Whether pictures may load by themselves now (the "Load pictures" setting and the connection).
pub fn auto_load() -> bool {
    match super::prefs::load().load_media.as_str() {
        "tap" => false,
        "wifi" => !gtk::gio::NetworkMonitor::default().is_network_metered(),
        _ => true,
    }
}

fn remember(url: &str, t: &gdk::Texture) {
    MEM.with(|m| {
        let mut m = m.borrow_mut();
        if m.0.insert(url.to_string(), t.clone()).is_none() {
            m.1.push(url.to_string());
        }
        while m.1.len() > MEMORY_MAX {
            let old = m.1.remove(0);
            m.0.remove(&old);
        }
    });
}

/// The picture at `url` if it's in memory.
pub fn cached(url: &str) -> Option<gdk::Texture> {
    MEM.with(|m| m.borrow().0.get(url).cloned())
}

/// Loads the picture at `url` and calls `done` with it (None if it couldn't be loaded).
pub fn load(url: &str, done: impl FnOnce(Option<gdk::Texture>) + 'static) {
    if url.is_empty() {
        done(None);
        return;
    }
    if let Some(t) = cached(url) {
        done(Some(t));
        return;
    }
    let first = WAITING.with(|w| {
        let mut w = w.borrow_mut();
        let list = w.entry(url.to_string()).or_default();
        list.push(Box::new(done));
        list.len() == 1
    });
    if !first {
        return;
    }
    let url = url.to_string();
    crate::rt::spawn_local(async move {
        let u2 = url.clone();
        let tex = crate::rt::run(async move {
            // (Not one with too many pixels, or a drawing: a small file can take all the phone's memory.)
            let b = fetch(&u2).await.filter(|b| crate::picsize::sent_opens(b))?;
            let decode = move || {
                let _turn = crate::picsize::turn_for(&b);
                gdk::Texture::from_bytes(&gtk::glib::Bytes::from_owned(b)).ok()
            };
            tokio::task::spawn_blocking(decode).await.ok().flatten()
        })
        .await;
        // (Large ones aren't kept in memory: they are made again from the file.)
        if let Some(t) = tex.as_ref().filter(|t| t.width() as i64 * t.height() as i64 <= 4_000_000) {
            remember(&url, t);
        }
        let waiting = WAITING.with(|w| w.borrow_mut().remove(&url)).unwrap_or_default();
        for f in waiting {
            f(tex.clone());
        }
    });
}

/// Pictures load by themselves only from Discord's own hosts (its CDN and media proxy), never from
/// the address a message or embed points at.
pub fn allowed(url: &str) -> bool {
    crate::client::endpoints().serves(url)
}

async fn fetch(url: &str) -> Option<Vec<u8>> {
    if !allowed(url) {
        return None;
    }
    let path = disk_path(url);
    if let Ok(b) = tokio::fs::read(&path).await {
        return Some(b);
    }
    let _permit = sem().acquire().await.ok()?;
    let rest = crate::client::rest_for_files()?;
    let b = rest.fetch(url).await.ok()?;
    let _ = tokio::fs::create_dir_all(dir()).await;
    let _ = tokio::fs::write(&path, &b).await;
    let _ = tokio::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).await;
    Some(b)
}

/// Downloads a file to the cache (videos and audio to play, files to save) and returns its path.
pub async fn download(url: String, name: String) -> anyhow::Result<PathBuf> {
    crate::rt::run(async move {
        let d = super::prefs::cache_dir().join("files");
        tokio::fs::create_dir_all(&d).await?;
        let safe: String = name.chars().map(|c| if c == '/' || c == '\\' { '_' } else { c }).collect();
        let path = d.join(format!("{}-{safe}", &format!("{:x}", sha2::Sha256::digest(url.as_bytes()))[..10]));
        if tokio::fs::metadata(&path).await.is_ok() {
            return Ok(path);
        }
        let rest = crate::client::rest_for_files().ok_or_else(|| anyhow::anyhow!("not signed in"))?;
        let b = rest.fetch(&url).await?;
        tokio::fs::write(&path, &b).await?;
        let _ = tokio::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).await;
        Ok(path)
    })
    .await
}

/// Sets `pic` to the picture at `url` once loaded (only if it's still meant to show that one).
pub fn set_picture(pic: &gtk::Picture, url: &str) {
    pic.remove_css_class("no-picture");
    if let Some(t) = cached(url) {
        pic.set_paintable(Some(&t));
        return;
    }
    let weak = pic.downgrade();
    unsafe {
        pic.set_data("cord-url", url.to_string());
    }
    let u = url.to_string();
    load(url, move |t| {
        if let Some(p) = weak.upgrade() {
            let still = unsafe { p.data::<String>("cord-url").map(|d| d.as_ref() == &u).unwrap_or(true) };
            if still {
                p.set_paintable(t.as_ref());
                if t.is_none() {
                    p.add_css_class("no-picture");
                }
            }
        }
    });
}

/// Sets an avatar's picture (initials show until then, or when there's none).
pub fn set_avatar(av: &adw::Avatar, url: &str) {
    if let Some(t) = cached(url) {
        av.set_custom_image(Some(&t));
        return;
    }
    let weak = av.downgrade();
    load(url, move |t| {
        if let (Some(a), Some(t)) = (weak.upgrade(), t) {
            a.set_custom_image(Some(&t));
        }
    });
}

/// A small picture (emoji, icons) as a fixed-size image.
pub fn image(url: &str, size: i32) -> gtk::Image {
    let img = gtk::Image::builder().pixel_size(size).build();
    img.set_size_request(size, size);
    let weak = img.downgrade();
    load(url, move |t| {
        if let (Some(i), Some(t)) = (weak.upgrade(), t) {
            i.set_paintable(Some(&t));
        }
    });
    img
}

/// Trims the disk cache to its size limit, oldest first (at start, in the background).
pub fn trim_disk() {
    crate::rt::rt().spawn_blocking(|| {
        let Ok(rd) = std::fs::read_dir(dir()) else { return };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        for (_, len, p) in files {
            if total <= DISK_MAX {
                break;
            }
            let _ = std::fs::remove_file(p);
            total = total.saturating_sub(len);
        }
        // Downloaded files (videos, audio) are only kept for a day.
        if let Ok(rd) = std::fs::read_dir(super::prefs::cache_dir().join("files")) {
            for e in rd.flatten() {
                if e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 86_400) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    });
}

/// Deletes every cached picture and file (sign out, "Forgot PIN?").
pub fn clear() {
    MEM.with(|m| {
        let mut m = m.borrow_mut();
        m.0.clear();
        m.1.clear();
    });
    let _ = std::fs::remove_dir_all(super::prefs::cache_dir());
}

