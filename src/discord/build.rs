// SPDX-License-Identifier: GPL-3.0-only
//! The web client's current build number, read the way a browser gets it: the scripts discord.com
//! serves with its app page carry it. Checked at most once a day; on failure the last known (or a
//! recent) number is used.

/// Finds a build number in a script ("buildNumber":"123", build_number:"123", buildNumber:123).
pub fn find_in(text: &str) -> Option<u32> {
    for key in ["build_number", "buildNumber", "BUILD_NUMBER"] {
        let mut from = 0;
        while let Some(i) = text[from..].find(key) {
            let start = from + i + key.len();
            let rest = &text[start..text.len().min(start + 24)];
            let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
            let gap = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(99);
            if gap <= 4 && digits.len() >= 5 && digits.len() <= 8 {
                if let Ok(n) = digits.parse() {
                    return Some(n);
                }
            }
            from = start;
        }
    }
    None
}

/// The script addresses in the app page, in order.
pub fn scripts_in(html: &str) -> Vec<String> {
    let mut out = vec![];
    for part in html.split("<script").skip(1) {
        let tag = part.split('>').next().unwrap_or("");
        if let Some(i) = tag.find("src=\"") {
            let src = &tag[i + 5..];
            if let Some(end) = src.find('"') {
                out.push(src[..end].to_string());
            }
        }
    }
    out
}

/// Fetches the app page and its scripts (at most 12) until one names the build number.
pub async fn discover(client: &reqwest::Client, web: &str, user_agent: &str) -> Option<u32> {
    let get = |url: String| {
        let c = client.clone();
        let ua = user_agent.to_string();
        async move { c.get(url).header("User-Agent", ua).header("Accept-Language", "en-US,en;q=0.9").send().await.ok()?.text().await.ok() }
    };
    let html = get(format!("{web}/app")).await?;
    if let Some(n) = find_in(&html) {
        return Some(n);
    }
    // The build number usually sits in one of the last scripts (the sentry/web chunk).
    let mut scripts = scripts_in(&html);
    scripts.reverse();
    for src in scripts.into_iter().take(12) {
        let url = if src.starts_with("http") { src } else { format!("{web}{src}") };
        if let Some(js) = get(url).await {
            if let Some(n) = find_in(&js) {
                return Some(n);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_numbers() {
        assert_eq!(find_in(r#"x={buildNumber:"412345",version:"1"}"#), Some(412345));
        assert_eq!(find_in(r#"release:"discord_web-abc",build_number:"398765""#), Some(398765));
        assert_eq!(find_in(r#"buildNumber:e.x, buildNumber","400001""#), Some(400001));
        assert_eq!(find_in("nothing here"), None);
        let html = r#"<script src="/assets/a.js" defer></script><script nonce="x" src="/assets/b.js"></script>"#;
        assert_eq!(scripts_in(html), vec!["/assets/a.js", "/assets/b.js"]);
    }
}
