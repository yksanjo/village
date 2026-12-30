//! The whole protocol: RSS 2.0 out, any RSS or Atom in. Replies use the Atom
//! threading extension (RFC 4685) and live in the replier's own feed.
use crate::{
    Result,
    store::{Me, Neighbor, Post, ReplyTo},
};
use chrono::Utc;
use std::{collections::HashMap, time::Duration};

pub const THREAD_NS: &str = "http://purl.org/syndication/thread/1.0";
const MAX_BYTES: u64 = 5 * 1024 * 1024;
const KEEP_PER_FEED: usize = 50;

pub fn check_url(u: &str) -> Result<String> {
    let p = url::Url::parse(u.trim()).map_err(|_| "that is not a web address")?;
    if !matches!(p.scheme(), "http" | "https") {
        return Err("feeds must be http or https".into());
    }
    Ok(p.to_string())
}

/// Drops characters XML 1.0 does not allow, so one stray byte cannot break a feed.
pub fn xml_safe(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}')
        })
        .collect()
}

pub fn escape(s: &str) -> String {
    xml_safe(s)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Other people's HTML is never rendered. It is reduced to plain text.
pub fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut tag: Option<String> = None;
    for c in html.chars() {
        match (&mut tag, c) {
            (None, '<') => tag = Some(String::new()),
            (None, _) => out.push(c),
            (Some(t), '>') => {
                let name = t
                    .trim_start_matches('/')
                    .split([' ', '/', '\n'])
                    .next()
                    .unwrap_or("");
                if ["p", "br", "div", "li", "h1", "h2", "h3"]
                    .contains(&name.to_ascii_lowercase().as_str())
                {
                    out.push('\n');
                }
                tag = None;
            }
            (Some(t), _) => t.push(c),
        }
    }
    for (from, to) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        out = out.replace(from, to);
    }
    let lines: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

fn clip(s: String, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

pub fn render(me: &Me, posts: &[Post]) -> String {
    let home = escape(&me.feed_url);
    let mut x = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\" xmlns:thr=\"{THREAD_NS}\">\n<channel>\n\
         <title>{}</title>\n<link>{home}</link>\n<description>A village feed</description>\n",
        escape(&me.name)
    );
    for p in posts.iter().rev().take(KEEP_PER_FEED) {
        x += &format!(
            "<item>\n<guid isPermaLink=\"false\">{}</guid>\n<pubDate>{}</pubDate>\n<description>{}</description>\n",
            escape(&p.id),
            p.at.to_rfc2822(),
            // Description is HTML in RSS, so escape once for HTML and once for XML.
            escape(&escape(&p.text).replace('\n', "<br/>"))
        );
        if let Some(r) = &p.reply_to {
            x += &format!(
                "<thr:in-reply-to ref=\"{}\" source=\"{}\"/>\n",
                escape(&r.id),
                escape(&r.feed_url)
            );
        }
        x += "</item>\n";
    }
    x + "</channel>\n</rss>\n"
}

/// item id -> what it answers
fn replies(xml: &str) -> HashMap<String, ReplyTo> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return HashMap::new();
    };
    doc.descendants()
        .filter(|n| matches!(n.tag_name().name(), "item" | "entry"))
        .filter_map(|item| {
            let child = |name: &str| item.children().find(|c| c.tag_name().name() == name);
            let id = child("guid")
                .or_else(|| child("id"))?
                .text()?
                .trim()
                .to_string();
            let r = item
                .children()
                .find(|c| c.has_tag_name((THREAD_NS, "in-reply-to")))?;
            let reply = ReplyTo {
                id: r.attribute("ref")?.into(),
                feed_url: r.attribute("source")?.into(),
            };
            Some((id, reply))
        })
        .collect()
}

pub fn parse(bytes: &[u8]) -> Result<(String, Vec<Post>)> {
    let f = feed_rs::parser::parse(bytes).map_err(|e| format!("not an RSS or Atom feed: {e}"))?;
    let mut answers = replies(&String::from_utf8_lossy(bytes));
    let name = f
        .title
        .map(|t| clip(plain_text(&t.content), 80))
        .filter(|t| !t.is_empty());
    let mut posts: Vec<Post> = f
        .entries
        .into_iter()
        .map(|e| {
            let title = e.title.map(|t| plain_text(&t.content)).unwrap_or_default();
            let body = e
                .summary
                .map(|s| s.content)
                .or_else(|| e.content.and_then(|c| c.body))
                .map(|b| plain_text(&b))
                .unwrap_or_default();
            let text = match (title.is_empty(), body.is_empty()) {
                (false, false) if body != title => format!("{title}\n{body}"),
                (false, _) => title,
                _ => body,
            };
            // Undated items sort last instead of jumping to the top on every fetch.
            let at = e
                .published
                .or(e.updated)
                .unwrap_or_default()
                .min(Utc::now());
            let link = e.links.into_iter().find_map(|l| check_url(&l.href).ok());
            Post {
                reply_to: answers.remove(&e.id),
                id: e.id,
                text: clip(text, 600),
                at,
                link,
            }
        })
        .collect();
    posts.sort_by_key(|p| std::cmp::Reverse(p.at));
    posts.truncate(KEEP_PER_FEED);
    Ok((name.unwrap_or_else(|| "(unnamed feed)".into()), posts))
}

pub fn fetch(n: &mut Neighbor) -> Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent("village/0.1 (+RSS reader)")
        .build()
        .into();
    let mut req = agent.get(&n.feed_url);
    if let Some(v) = &n.etag {
        req = req.header("If-None-Match", v);
    }
    if let Some(v) = &n.modified {
        req = req.header("If-Modified-Since", v);
    }
    let mut res = req.call()?;
    if res.status() == 304 {
        return Ok(());
    }
    let header = |k: &str| {
        res.headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
    };
    let (etag, modified) = (header("etag"), header("last-modified"));
    let bytes = res
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()?;
    let (name, posts) = parse(&bytes)?;
    (n.name, n.posts, n.etag, n.modified) = (name, posts, etag, modified);
    Ok(())
}
