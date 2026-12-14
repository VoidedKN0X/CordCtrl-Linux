// SPDX-License-Identifier: GPL-3.0-only
//! Discord's markdown, parsed into blocks and inline pieces the app draws: bold, italics,
//! underline, strikethrough, spoilers, inline code and code blocks (with a language), quotes
//! (> and >>>), headings (#, ##, ###), subtext (-#), lists, masked links and bare links, user,
//! role and channel mentions, @everyone/@here, custom emoji, timestamps (<t:…:R>), slash
//! command mentions and backslash escapes. Rules follow Discord's (simple-markdown based) ones.

use super::snowflake::Id;

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Break,
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Underline(Vec<Inline>),
    Strike(Vec<Inline>),
    Spoiler(Vec<Inline>),
    Code(String),
    /// A link; `text` is the masked text, or the address itself for bare links.
    Link { url: String, text: Vec<Inline>, masked: bool },
    User(Id),
    Role(Id),
    Channel(Id),
    Everyone,
    Here,
    Emoji { name: String, id: Id, animated: bool },
    /// Unix seconds and the style letter (t T d D f F R).
    Timestamp { secs: i64, style: char },
    Command { name: String, id: Id },
    /// <id:customize>, <id:browse>, <id:guide>…
    GuildNav(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Subtext(Vec<Inline>),
    /// A list item: its number when ordered, how deep it's indented (0, 1, …).
    Item { number: Option<u32>, depth: u8, content: Vec<Inline> },
    Quote(Vec<Block>),
    Code { lang: Option<String>, code: String },
}

/// Parses a message.
pub fn parse(s: &str) -> Vec<Block> {
    let mut out = vec![];
    for seg in split_code_blocks(s) {
        match seg {
            Seg::Code(lang, code) => out.push(Block::Code { lang, code }),
            Seg::Text(t) => out.extend(parse_lines(&t, true)),
        }
    }
    out
}

enum Seg {
    Text(String),
    Code(Option<String>, String),
}

/// Splits out ``` code blocks (they may start in the middle of a line, like on Discord).
fn split_code_blocks(s: &str) -> Vec<Seg> {
    let mut out = vec![];
    let mut rest = s;
    let mut text = String::new();
    while let Some(i) = find_unescaped(rest, "```") {
        let after = &rest[i + 3..];
        let Some(j) = after.find("```") else { break };
        let inner = &after[..j];
        if inner.trim().is_empty() {
            // "``````" is literal text.
            text.push_str(&rest[..i + 6 + j]);
            rest = &after[j + 3..];
            continue;
        }
        text.push_str(&rest[..i]);
        if !text.is_empty() {
            out.push(Seg::Text(std::mem::take(&mut text)));
        }
        let (lang, code) = match inner.split_once('\n') {
            Some((first, body)) if !first.is_empty() && first.chars().all(|c| c.is_ascii_alphanumeric() || "_+-.#".contains(c)) && !body.trim().is_empty() => (Some(first.to_string()), body),
            _ => (None, inner),
        };
        let code = code.trim_start_matches('\n').trim_end_matches('\n').to_string();
        out.push(Seg::Code(lang, code));
        rest = &after[j + 3..];
        // The newline right after a block belongs to it.
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    text.push_str(rest);
    if !text.is_empty() {
        out.push(Seg::Text(text));
    }
    out
}

fn find_unescaped(s: &str, pat: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = s[from..].find(pat) {
        let at = from + i;
        let backslashes = s[..at].chars().rev().take_while(|c| *c == '\\').count();
        if backslashes % 2 == 0 {
            return Some(at);
        }
        from = at + pat.len();
    }
    None
}

fn parse_lines(s: &str, allow_quotes: bool) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let lines: Vec<&str> = s.split('\n').collect();
    let mut para: Vec<&str> = vec![];
    let flush = |para: &mut Vec<&str>, out: &mut Vec<Block>| {
        if para.is_empty() {
            return;
        }
        let joined = para.join("\n");
        para.clear();
        let inl = parse_inline(&joined);
        if !inl.is_empty() {
            out.push(Block::Text(inl));
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if allow_quotes {
            if let Some(rest) = line.strip_prefix(">>> ") {
                flush(&mut para, &mut out);
                let body = std::iter::once(rest).chain(lines[i + 1..].iter().copied()).collect::<Vec<_>>().join("\n");
                out.push(Block::Quote(parse_lines(&body, false)));
                return out;
            }
            if line.starts_with("> ") || line == ">" {
                flush(&mut para, &mut out);
                let mut q = vec![];
                while i < lines.len() && (lines[i].starts_with("> ") || lines[i] == ">") {
                    q.push(lines[i].strip_prefix("> ").unwrap_or(""));
                    i += 1;
                }
                out.push(Block::Quote(parse_lines(&q.join("\n"), false)));
                continue;
            }
        }
        if let Some((level, rest)) = heading(line) {
            flush(&mut para, &mut out);
            out.push(Block::Heading(level, parse_inline(rest)));
        } else if let Some(rest) = line.strip_prefix("-# ").filter(|r| !r.trim().is_empty()) {
            flush(&mut para, &mut out);
            out.push(Block::Subtext(parse_inline(rest)));
        } else if let Some((number, depth, rest)) = list_item(line) {
            flush(&mut para, &mut out);
            out.push(Block::Item { number, depth, content: parse_inline(rest) });
        } else {
            para.push(line);
        }
        i += 1;
    }
    flush(&mut para, &mut out);
    out
}

fn heading(line: &str) -> Option<(u8, &str)> {
    for (p, l) in [("### ", 3), ("## ", 2), ("# ", 1)] {
        if let Some(rest) = line.strip_prefix(p) {
            if !rest.trim().is_empty() {
                return Some((l, rest));
            }
        }
    }
    None
}

fn list_item(line: &str) -> Option<(Option<u32>, u8, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let t = &line[indent..];
    let depth = (indent / 2).min(4) as u8;
    for p in ["- ", "* "] {
        if let Some(rest) = t.strip_prefix(p) {
            if !rest.trim().is_empty() {
                return Some((None, depth, rest));
            }
        }
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && digits.len() <= 9 {
        if let Some(rest) = t[digits.len()..].strip_prefix(". ") {
            if !rest.trim().is_empty() {
                return Some((digits.parse().ok(), depth, rest));
            }
        }
    }
    None
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where the closing `delim` is (searching from `from`), skipping escapes; `not_followed` is a
/// character the closing delimiter mustn't be followed by.
fn find_close(s: &str, from: usize, delim: &str, not_followed: Option<char>) -> Option<usize> {
    let mut j = from;
    while j < s.len() {
        let rest = &s[j..];
        if rest.starts_with('\\') {
            j += 1 + rest[1..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            continue;
        }
        if rest.starts_with(delim) && j > from {
            let next = rest[delim.len()..].chars().next();
            if not_followed.is_none() || next != not_followed {
                return Some(j);
            }
        }
        j += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    None
}

/// The closing `*` of an italic span, Discord-style: content can hold `**` pairs, can't end with
/// a space, and the `*` isn't followed by another.
fn find_star_close(s: &str, from: usize) -> Option<usize> {
    let mut j = from;
    let mut prev: Option<char> = None;
    while j < s.len() {
        let rest = &s[j..];
        if rest.starts_with('\\') {
            let n = rest[1..].chars().next();
            j += 1 + n.map(|c| c.len_utf8()).unwrap_or(0);
            prev = n;
            continue;
        }
        if rest.starts_with("**") {
            if j > from && !prev.is_some_and(char::is_whitespace) && !rest[1..].starts_with("**") {
                // "*a**" closes at the first; "**" inside otherwise counts as content.
            }
            j += 2;
            prev = Some('*');
            continue;
        }
        if rest.starts_with('*') && j > from && !prev.is_some_and(char::is_whitespace) {
            return Some(j);
        }
        let c = rest.chars().next().unwrap_or(' ');
        prev = Some(c);
        j += c.len_utf8();
    }
    None
}

/// The closing `_` of an underscore italic: followed by a non-word character or the end.
fn find_underscore_close(s: &str, from: usize) -> Option<usize> {
    let mut j = from;
    while j < s.len() {
        let rest = &s[j..];
        if rest.starts_with('\\') {
            j += 1 + rest[1..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            continue;
        }
        if rest.starts_with("__") {
            j += 2;
            continue;
        }
        if rest.starts_with('_') && j > from {
            let next = rest[1..].chars().next();
            if !next.is_some_and(is_word) {
                return Some(j);
            }
        }
        j += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    None
}

fn push_text(out: &mut Vec<Inline>, t: &str) {
    if t.is_empty() {
        return;
    }
    if let Some(Inline::Text(last)) = out.last_mut() {
        last.push_str(t);
    } else {
        out.push(Inline::Text(t.to_string()));
    }
}

fn digits(s: &str) -> Option<Id> {
    if s.is_empty() || s.len() > 20 || !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// <…> forms: mentions, emoji, timestamps, commands, server pages, embed-less links.
fn angle(inner: &str) -> Option<Inline> {
    if let Some(r) = inner.strip_prefix("@&") {
        return digits(r).map(Inline::Role);
    }
    if let Some(r) = inner.strip_prefix("@!").or_else(|| inner.strip_prefix('@')) {
        return digits(r).map(Inline::User);
    }
    if let Some(r) = inner.strip_prefix('#') {
        return digits(r).map(Inline::Channel);
    }
    if let Some(r) = inner.strip_prefix("t:") {
        let (n, style) = match r.split_once(':') {
            Some((n, st)) if st.len() == 1 && "tTdDfFR".contains(st) => (n, st.chars().next().unwrap_or('f')),
            Some(_) => return None,
            None => (r, 'f'),
        };
        let neg = n.starts_with('-');
        let secs: i64 = digits(n.trim_start_matches('-')).map(|v| v as i64)?;
        return Some(Inline::Timestamp { secs: if neg { -secs } else { secs }, style });
    }
    if let Some(r) = inner.strip_prefix('/') {
        let (name, id) = r.rsplit_once(':')?;
        if name.is_empty() {
            return None;
        }
        return Some(Inline::Command { name: name.to_string(), id: digits(id)? });
    }
    if let Some(r) = inner.strip_prefix("id:") {
        if r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !r.is_empty() {
            return Some(Inline::GuildNav(r.to_string()));
        }
        return None;
    }
    let (animated, r) = if let Some(r) = inner.strip_prefix("a:") { (true, r) } else if let Some(r) = inner.strip_prefix(':') { (false, r) } else { (false, "") };
    if !r.is_empty() {
        let (name, id) = r.split_once(':')?;
        if name.len() >= 2 && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Some(Inline::Emoji { name: name.to_string(), id: digits(id)?, animated });
        }
        return None;
    }
    if (inner.starts_with("https://") || inner.starts_with("http://")) && !inner.contains(' ') {
        return Some(Inline::Link { url: inner.to_string(), text: vec![Inline::Text(inner.to_string())], masked: false });
    }
    None
}

/// The end of a bare link: up to a space or <, without trailing punctuation (parentheses kept
/// when balanced, as in Wikipedia links).
fn url_end(s: &str) -> usize {
    let mut end = s.find(|c: char| c.is_whitespace() || c == '<').unwrap_or(s.len());
    loop {
        let t = &s[..end];
        let Some(last) = t.chars().last() else { break };
        if ".,:;\"'!?".contains(last) {
            end -= last.len_utf8();
        } else if last == ')' && t.matches('(').count() < t.matches(')').count() {
            end -= 1;
        } else if last == '*' || last == '_' || last == '~' || last == '|' {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

/// Parses inline formatting.
pub fn parse_inline(s: &str) -> Vec<Inline> {
    let mut out: Vec<Inline> = vec![];
    let mut i = 0;
    let wrap = |out: &mut Vec<Inline>, kind: fn(Vec<Inline>) -> Inline, inner: &str| {
        out.push(kind(parse_inline(inner)));
    };
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap_or(' ');
        // Backslash escapes for punctuation.
        if c == '\\' {
            if let Some(n) = rest[1..].chars().next().filter(|n| n.is_ascii_punctuation()) {
                push_text(&mut out, &n.to_string());
                i += 1 + n.len_utf8();
                continue;
            }
        }
        if c == '\n' {
            out.push(Inline::Break);
            i += 1;
            continue;
        }
        if c == '<' {
            if let Some(j) = rest.find('>') {
                if let Some(node) = angle(&rest[1..j]) {
                    out.push(node);
                    i += j + 1;
                    continue;
                }
            }
        }
        if c == '`' {
            let n = rest.chars().take_while(|c| *c == '`').count();
            let fence = "`".repeat(n);
            let mut from = n;
            let mut found = None;
            while let Some(j) = rest[from..].find(&fence) {
                let at = from + j;
                let run = rest[at..].chars().take_while(|c| *c == '`').count();
                if run == n {
                    found = Some(at);
                    break;
                }
                from = at + run;
            }
            if let Some(j) = found.filter(|j| *j > n) {
                let inner = &rest[n..j];
                let inner = if inner.len() >= 2 && inner.starts_with(' ') && inner.ends_with(' ') && !inner.trim().is_empty() { &inner[1..inner.len() - 1] } else { inner };
                out.push(Inline::Code(inner.to_string()));
                i += j + n;
                continue;
            }
            push_text(&mut out, &fence);
            i += n;
            continue;
        }
        if rest.starts_with("||") {
            if let Some(j) = find_close(rest, 2, "||", None) {
                wrap(&mut out, Inline::Spoiler, &rest[2..j]);
                i += j + 2;
                continue;
            }
        }
        if rest.starts_with("**") {
            if let Some(j) = find_close(rest, 2, "**", Some('*')) {
                wrap(&mut out, Inline::Bold, &rest[2..j]);
                i += j + 2;
                continue;
            }
        }
        if rest.starts_with("__") {
            if let Some(j) = find_close(rest, 2, "__", Some('_')) {
                wrap(&mut out, Inline::Underline, &rest[2..j]);
                i += j + 2;
                continue;
            }
        }
        if rest.starts_with("~~") {
            if let Some(j) = find_close(rest, 2, "~~", Some('~')) {
                wrap(&mut out, Inline::Strike, &rest[2..j]);
                i += j + 2;
                continue;
            }
        }
        if c == '*' && rest[1..].chars().next().is_some_and(|n| !n.is_whitespace()) {
            if let Some(j) = find_star_close(rest, 1) {
                wrap(&mut out, Inline::Italic, &rest[1..j]);
                i += j + 1;
                continue;
            }
        }
        if c == '_' && !s[..i].chars().last().is_some_and(is_word) {
            if let Some(j) = find_underscore_close(rest, 1) {
                wrap(&mut out, Inline::Italic, &rest[1..j]);
                i += j + 1;
                continue;
            }
        }
        if c == '[' {
            if let Some(node_len) = masked_link(rest, &mut out) {
                i += node_len;
                continue;
            }
        }
        if (rest.starts_with("https://") || rest.starts_with("http://")) && !s[..i].chars().last().is_some_and(|p| p.is_alphanumeric()) {
            let end = url_end(rest);
            if end > 8 {
                let url = &rest[..end];
                out.push(Inline::Link { url: url.to_string(), text: vec![Inline::Text(url.to_string())], masked: false });
                i += end;
                continue;
            }
        }
        if rest.starts_with("@everyone") {
            out.push(Inline::Everyone);
            i += 9;
            continue;
        }
        if rest.starts_with("@here") {
            out.push(Inline::Here);
            i += 5;
            continue;
        }
        push_text(&mut out, &c.to_string());
        i += c.len_utf8();
    }
    out
}

/// [text](https://…) or [text](<https://…>); returns how much it used.
fn masked_link(rest: &str, out: &mut Vec<Inline>) -> Option<usize> {
    let close = find_close(rest, 1, "](", None)?;
    let text = &rest[1..close];
    if text.is_empty() || text.contains('\n') {
        return None;
    }
    let after = &rest[close + 2..];
    let end = after.find(')')?;
    let mut url = after[..end].trim();
    if let Some(u) = url.strip_prefix('<').and_then(|u| u.strip_suffix('>')) {
        url = u;
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(' ') {
        return None;
    }
    out.push(Inline::Link { url: url.to_string(), text: parse_inline(text), masked: true });
    Some(close + 2 + end + 1)
}

/// Unicode emoji (enough to tell an emoji-only message).
pub fn is_emoji_char(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2190..=0x21FF | 0x2300..=0x23FF
        | 0xFE0F | 0x200D | 0x20E3 | 0xE0020..=0xE007F | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x00A9 | 0x00AE | 0x2122 | 0x2139 | 0x24C2 | 0x25AA..=0x25FE)
}

/// How many emoji a message is made of, when it's only emoji (and spaces): such messages show
/// big, as on Discord (up to 30).
pub fn emoji_only(blocks: &[Block]) -> Option<usize> {
    let [Block::Text(inl)] = blocks else { return None };
    let mut n = 0;
    for x in inl {
        match x {
            Inline::Emoji { .. } => n += 1,
            Inline::Text(t) => {
                for c in t.chars() {
                    if c.is_whitespace() {
                        continue;
                    }
                    let keycap = (c.is_ascii_digit() || c == '#' || c == '*') && t.contains('\u{20E3}');
                    if !is_emoji_char(c) && !keycap {
                        return None;
                    }
                    // Count base characters only (not joiners, selectors, skin tones).
                    if !matches!(c as u32, 0xFE0F | 0x200D | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F) {
                        n += 1;
                    }
                }
            }
            Inline::Break => {}
            _ => return None,
        }
    }
    (n > 0 && n <= 30).then_some(n)
}

/// Names for mentions when making plain text.
pub trait Names {
    fn user(&self, id: Id) -> String;
    fn role(&self, id: Id) -> String;
    fn channel(&self, id: Id) -> String;
}

/// The message as plain text (notifications, reply previews, search): formatting dropped,
/// mentions as @name and #channel, spoilers hidden, emoji as :name:.
pub fn plain(blocks: &[Block], names: &dyn Names) -> String {
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match b {
            Block::Text(x) | Block::Heading(_, x) | Block::Subtext(x) => plain_inline(x, names, &mut out),
            Block::Item { number, content, .. } => {
                match number {
                    Some(n) => out.push_str(&format!("{n}. ")),
                    None => out.push_str("• "),
                }
                plain_inline(content, names, &mut out);
            }
            Block::Quote(inner) => {
                out.push_str("> ");
                out.push_str(&plain(inner, names).replace('\n', "\n> "));
            }
            Block::Code { code, .. } => out.push_str(code),
        }
    }
    out
}

fn plain_inline(x: &[Inline], names: &dyn Names, out: &mut String) {
    for i in x {
        match i {
            Inline::Text(t) => out.push_str(t),
            Inline::Break => out.push('\n'),
            Inline::Bold(c) | Inline::Italic(c) | Inline::Underline(c) | Inline::Strike(c) => plain_inline(c, names, out),
            Inline::Spoiler(_) => out.push_str("▮▮▮▮"),
            Inline::Code(t) => out.push_str(t),
            Inline::Link { text, .. } => plain_inline(text, names, out),
            Inline::User(id) => out.push_str(&format!("@{}", names.user(*id))),
            Inline::Role(id) => out.push_str(&format!("@{}", names.role(*id))),
            Inline::Channel(id) => out.push_str(&format!("#{}", names.channel(*id))),
            Inline::Everyone => out.push_str("@everyone"),
            Inline::Here => out.push_str("@here"),
            Inline::Emoji { name, .. } => out.push_str(&format!(":{name}:")),
            Inline::Timestamp { secs, .. } => out.push_str(&format!("<t:{secs}>")),
            Inline::Command { name, .. } => out.push_str(&format!("/{name}")),
            Inline::GuildNav(n) => out.push_str(n),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Inline::*;
    use super::*;

    fn t(s: &str) -> Inline {
        Text(s.into())
    }

    #[test]
    fn emphasis() {
        assert_eq!(parse_inline("**bold** and *it* and __u__ ~~s~~"), vec![Bold(vec![t("bold")]), t(" and "), Italic(vec![t("it")]), t(" and "), Underline(vec![t("u")]), t(" "), Strike(vec![t("s")])]);
        assert_eq!(parse_inline("***both***"), vec![Bold(vec![Italic(vec![t("both")])])]);
        assert_eq!(parse_inline("_under_ score"), vec![Italic(vec![t("under")]), t(" score")]);
        // Not italics: snake_case_names and a lone star.
        assert_eq!(parse_inline("snake_case_name"), vec![t("snake_case_name")]);
        assert_eq!(parse_inline("2 * 3 = 6"), vec![t("2 * 3 = 6")]);
        assert_eq!(parse_inline("**unclosed"), vec![t("**unclosed")]);
        assert_eq!(parse_inline("__**nested**__"), vec![Underline(vec![Bold(vec![t("nested")])])]);
    }

    #[test]
    fn escapes_and_code() {
        assert_eq!(parse_inline(r"\*not\*"), vec![t("*not*")]);
        assert_eq!(parse_inline("`a **b**`"), vec![Code("a **b**".into())]);
        assert_eq!(parse_inline("``a ` b``"), vec![Code("a ` b".into())]);
        assert_eq!(parse_inline("`` `x` ``"), vec![Code("`x`".into())]);
    }

    #[test]
    fn spoilers_and_links() {
        assert_eq!(parse_inline("||secret **x**||"), vec![Spoiler(vec![t("secret "), Bold(vec![t("x")])])]);
        assert_eq!(
            parse_inline("see https://example.org/a_(b). ok"),
            vec![t("see "), Link { url: "https://example.org/a_(b)".into(), text: vec![t("https://example.org/a_(b)")], masked: false }, t(". ok")]
        );
        assert_eq!(parse_inline("[the docs](https://docs.example.org)"), vec![Link { url: "https://docs.example.org".into(), text: vec![t("the docs")], masked: true }]);
        assert_eq!(parse_inline("<https://x.example>"), vec![Link { url: "https://x.example".into(), text: vec![t("https://x.example")], masked: false }]);
        assert_eq!(parse_inline("[no](javascript:alert(1))"), vec![t("[no](javascript:alert(1))")]);
    }

    #[test]
    fn mentions_emoji_timestamps() {
        assert_eq!(
            parse_inline("<@123> <@!45> <@&6> <#7> @everyone @here"),
            vec![User(123), t(" "), User(45), t(" "), Role(6), t(" "), Channel(7), t(" "), Everyone, t(" "), Here]
        );
        assert_eq!(parse_inline("<:blob:99><a:dance:100>"), vec![Emoji { name: "blob".into(), id: 99, animated: false }, Emoji { name: "dance".into(), id: 100, animated: true }]);
        assert_eq!(parse_inline("<t:1700000000:R> <t:1700000000>"), vec![Timestamp { secs: 1700000000, style: 'R' }, t(" "), Timestamp { secs: 1700000000, style: 'f' }]);
        assert_eq!(parse_inline("</ping:42> </role add:43>"), vec![Command { name: "ping".into(), id: 42 }, t(" "), Command { name: "role add".into(), id: 43 }]);
        assert_eq!(parse_inline("<not a mention>"), vec![t("<not a mention>")]);
        assert_eq!(parse_inline("<id:customize>"), vec![GuildNav("customize".into())]);
    }

    #[test]
    fn blocks() {
        let b = parse("# Title\nline one\nline two\n> quoted\n> more\n-# small\n- item\n  - deeper\n1. first\n```rust\nfn main() {}\n```after");
        assert_eq!(b[0], Block::Heading(1, vec![t("Title")]));
        assert_eq!(b[1], Block::Text(vec![t("line one"), Break, t("line two")]));
        assert_eq!(b[2], Block::Quote(vec![Block::Text(vec![t("quoted"), Break, t("more")])]));
        assert_eq!(b[3], Block::Subtext(vec![t("small")]));
        assert_eq!(b[4], Block::Item { number: None, depth: 0, content: vec![t("item")] });
        assert_eq!(b[5], Block::Item { number: None, depth: 1, content: vec![t("deeper")] });
        assert_eq!(b[6], Block::Item { number: Some(1), depth: 0, content: vec![t("first")] });
        assert_eq!(b[7], Block::Code { lang: Some("rust".into()), code: "fn main() {}".into() });
        assert_eq!(b[8], Block::Text(vec![t("after")]));
        let q = parse(">>> all\nof this");
        assert_eq!(q, vec![Block::Quote(vec![Block::Text(vec![t("all"), Break, t("of this")])])]);
        assert_eq!(parse("inline ```code``` here"), vec![Block::Text(vec![t("inline ")]), Block::Code { lang: None, code: "code".into() }, Block::Text(vec![t(" here")])]);
        assert_eq!(parse("#notaheading"), vec![Block::Text(vec![t("#notaheading")])]);
        assert_eq!(parse("```\nonly one line```"), vec![Block::Code { lang: None, code: "only one line".into() }]);
    }

    #[test]
    fn emoji_only_and_plain() {
        assert_eq!(emoji_only(&parse("👍🏽 🎉")), Some(2));
        assert_eq!(emoji_only(&parse("<:a1:1><:b2:2>")), Some(2));
        assert_eq!(emoji_only(&parse("hi 👋")), None);
        assert_eq!(emoji_only(&parse("6")), None);
        assert_eq!(emoji_only(&parse("1\u{FE0F}\u{20E3}")), Some(1));
        struct N;
        impl Names for N {
            fn user(&self, _: Id) -> String {
                "Alex".into()
            }
            fn role(&self, _: Id) -> String {
                "mods".into()
            }
            fn channel(&self, _: Id) -> String {
                "general".into()
            }
        }
        assert_eq!(plain(&parse("**hey** <@1> in <#2> ||spoiler||"), &N), "hey @Alex in #general ▮▮▮▮");
    }
}
