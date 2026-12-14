// SPDX-License-Identifier: GPL-3.0-only
//! Unicode emoji with their shortcodes (:thumbsup:), for the picker, :name suggestions and turning
//! typed shortcodes into emoji, as Discord does. From GitHub's gemoji list (data/emoji.tsv).

use std::sync::OnceLock;

pub struct Emoji {
    pub ch: &'static str,
    pub category: u8,
    pub names: Vec<&'static str>,
    pub description: &'static str,
}

pub fn all() -> &'static [Emoji] {
    static ALL: OnceLock<Vec<Emoji>> = OnceLock::new();
    ALL.get_or_init(|| {
        include_str!("../../data/emoji.tsv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .filter_map(|l| {
                let mut p = l.split('\t');
                let ch = p.next()?;
                let category = p.next()?.parse().ok()?;
                let names = p.next()?.split(' ').collect();
                let description = p.next().unwrap_or("");
                Some(Emoji { ch, category, names, description })
            })
            .collect()
    })
}

/// The emoji for a shortcode ("thumbsup", "+1", "heart").
pub fn by_name(name: &str) -> Option<&'static str> {
    all().iter().find(|e| e.names.contains(&name)).map(|e| e.ch)
}

/// The first shortcode of an emoji (for tooltips and :name: text).
pub fn name_of(ch: &str) -> Option<&'static str> {
    let base = ch.trim_end_matches('\u{FE0F}');
    all().iter().find(|e| e.ch == ch || e.ch.trim_end_matches('\u{FE0F}') == base).and_then(|e| e.names.first().copied())
}

/// Emoji whose names start with (then contain) `q`.
pub fn search(q: &str, max: usize) -> Vec<&'static Emoji> {
    let q = q.to_lowercase();
    let mut first: Vec<&Emoji> = all().iter().filter(|e| e.names.iter().any(|n| n.starts_with(&q))).collect();
    if first.len() < max {
        for e in all().iter().filter(|e| !e.names.iter().any(|n| n.starts_with(&q)) && (e.names.iter().any(|n| n.contains(&q)) || e.description.contains(&q))) {
            first.push(e);
        }
    }
    first.truncate(max);
    first
}

/// Replaces :shortcodes: of Unicode emoji in a message being sent (custom ones are already <:x:id>).
pub fn replace_shortcodes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(':') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find(':') {
            Some(j) if j > 0 && after[..j].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+' || c == '-') => {
                if let Some(e) = by_name(&after[..j]) {
                    out.push_str(e);
                    rest = &after[j + 1..];
                    continue;
                }
                out.push(':');
                rest = after;
            }
            _ => {
                out.push(':');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
