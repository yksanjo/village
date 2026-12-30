//! The part that looks like social media. Server-rendered, no JavaScript.
use crate::{
    MAX_FOLLOWS, MAX_POST_CHARS, Result,
    feed::{self, escape},
    store::*,
};
use chrono::Local;
use std::{collections::HashMap, io::Read};
use tiny_http::{Header, Method, Request, Response, Server};

// Photocopied zine on a corkboard. System fonts and CSS only: no images,
// scripts or web fonts to download.
const CSS: &str = "body{font:16px/1.5 'Courier Prime','Courier New',monospace;color:#2b2620;margin:0;background:#b98d5f;
background-image:radial-gradient(#0000001f 1px,transparent 1.5px),radial-gradient(#fff3 1px,transparent 1.5px);background-size:11px 13px,17px 19px}
main{max-width:580px;margin:0 auto;padding:20px 18px}
h1{display:inline-block;margin:6px 0;padding:2px 16px;background:#1f1c18;color:#f6efdc;font:900 34px Impact,'Arial Narrow',sans-serif;letter-spacing:3px;transform:rotate(-2deg);box-shadow:5px 5px 0 #c4432b}
.card{position:relative;background:#f6efdc;padding:18px 16px 14px;margin:26px 0;overflow-wrap:anywhere;box-shadow:3px 5px 0 #0004;border-radius:2px 9px 3px 7px;transform:rotate(-.6deg)}
.card:nth-of-type(even){transform:rotate(.7deg);background:#fbf7ea}.card:nth-of-type(3n){background:#f3e7b3}
.card:before{content:'';position:absolute;top:-10px;left:42%;width:78px;height:21px;background:#e9dfb8b8;transform:rotate(-4deg);box-shadow:0 1px 1px #0002}
.card:nth-of-type(even):before{left:12%;transform:rotate(5deg)}
.card:focus-within{transform:none}
.row{display:flex;gap:11px;align-items:center}.av{width:40px;height:40px;border:2px solid #1f1c18;border-radius:48% 52% 45% 55%;color:#fff;display:flex;align-items:center;justify-content:center;font:900 20px Impact,sans-serif;flex:none;box-shadow:2px 2px 0 #1f1c18}
.muted,.muted a{color:#5e5443;font-size:13px}p.muted{background:#f6efdc;display:table;padding:1px 8px}.card p.muted{background:none;padding:0}
.text{white-space:pre-wrap;margin:10px 0}
.quote{border:1px dashed #857660;padding:5px 9px;margin:10px 0;background:#0000000a}
textarea,input{box-sizing:border-box;width:100%;font:inherit;color:inherit;border:0;border-bottom:2px solid #1f1c18;background:#fff8;padding:8px}
button{font:900 15px Impact,'Arial Narrow',sans-serif;letter-spacing:2px;text-transform:uppercase;background:#c4432b;color:#fff;border:2px solid #1f1c18;box-shadow:3px 3px 0 #1f1c18;padding:4px 16px;margin-top:10px;cursor:pointer}
button:active{transform:translate(3px,3px);box-shadow:none}
summary{cursor:pointer;color:#a3321f;font-size:14px;text-decoration:underline wavy}
.end{text-align:center;margin:34px auto;padding:8px 18px;border:3px double #5e5443;transform:rotate(-2deg)}
@media(prefers-reduced-motion:reduce){.card{transform:none!important}}";

fn avatar(name: &str) -> String {
    let hue = name
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()))
        % 360;
    let initial: String = name.chars().next().unwrap_or('?').to_uppercase().collect();
    format!(
        "<div class=av style=\"background:hsl({hue},45%,42%)\">{}</div>",
        escape(&initial)
    )
}

fn head(name: &str, at: &chrono::DateTime<chrono::Utc>) -> String {
    let when = if at.timestamp() == 0 {
        "undated".into()
    } else {
        at.with_timezone(&Local)
            .format("%b %-d, %Y · %-I:%M %p")
            .to_string()
    };
    format!(
        "<div class=row>{}<div><b>{}</b><div class=muted>{when}</div></div></div>",
        avatar(name),
        escape(name)
    )
}

fn layout(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
         <title>{}</title><style>{CSS}</style><main>{body}</main></html>",
        escape(title)
    )
}

/// The public page that gets hosted beside feed.xml. Your own posts only.
pub fn profile(me: &Me, posts: &[Post]) -> String {
    let mut body = format!(
        "<h1>{}</h1><p class=muted><a href=\"feed.xml\">Follow this feed</a></p>",
        escape(&me.name)
    );
    for p in posts.iter().rev().take(50) {
        body += &format!(
            "<article class=card>{}<div class=text>{}</div></article>",
            head(&me.name, &p.at),
            escape(&p.text)
        );
    }
    layout(&me.name, &body)
}

pub fn timeline(store: &Store, token: &str, notice: &str) -> Result<String> {
    let me = store.me()?;
    let neighbors = store.neighbors()?;
    let mine = store.posts()?;
    let own_url = if me.feed_url.is_empty() {
        "urn:village:local"
    } else {
        &me.feed_url
    };

    let mut all: Vec<(&str, &str, &Post)> = mine
        .iter()
        .map(|p| (own_url, me.name.as_str(), p))
        .collect();
    for n in &neighbors {
        all.extend(
            n.posts
                .iter()
                .map(|p| (n.feed_url.as_str(), n.name.as_str(), p)),
        );
    }
    let by_key: HashMap<(&str, &str), (&str, &Post)> = all
        .iter()
        .map(|(url, name, p)| ((*url, p.id.as_str()), (*name, *p)))
        .collect();
    all.sort_by_key(|x| std::cmp::Reverse(x.2.at));

    let hidden = format!("<input type=hidden name=token value=\"{token}\">");
    let mut body = format!(
        "<h1>village</h1><p class=muted>{} of {MAX_FOLLOWS} neighbors · newest first · no likes, no alerts</p>",
        neighbors.len()
    );
    if !notice.is_empty() {
        body += &format!("<div class=card>{}</div>", escape(notice));
    }
    body += &format!(
        "<form class=card method=post action=/post>{hidden}<textarea name=text rows=3 maxlength={MAX_POST_CHARS} required placeholder=\"What's going on, {}?\"></textarea><button>Post</button></form>\
         <form method=post action=/refresh>{hidden}<button>Check for new posts</button></form>",
        escape(&me.name)
    );
    for (url, name, p) in all.iter().take(50) {
        body += &format!("<article class=card>{}", head(name, &p.at));
        if let Some(r) = &p.reply_to {
            body += &match by_key.get(&(r.feed_url.as_str(), r.id.as_str())) {
                Some((who, parent)) => {
                    let excerpt: String = parent.text.chars().take(140).collect();
                    format!(
                        "<div class=\"quote muted\">Replying to <b>{}</b>: {}</div>",
                        escape(who),
                        escape(&excerpt)
                    )
                }
                None => "<div class=\"quote muted\">Replying to a post outside your village</div>"
                    .into(),
            };
        }
        body += &format!("<div class=text>{}</div>", escape(&p.text));
        if let Some(l) = &p.link {
            body += &format!(
                "<div class=muted><a href=\"{}\" rel=\"noreferrer noopener\">Read at source</a></div>",
                escape(l)
            );
        }
        body += &format!(
            "<details><summary>Reply on your own feed</summary><form method=post action=/post>{hidden}\
             <input type=hidden name=reply_feed value=\"{}\"><input type=hidden name=reply_id value=\"{}\">\
             <textarea name=text rows=2 maxlength={MAX_POST_CHARS} required></textarea><button>Reply</button></form></details></article>",
            escape(url),
            escape(&p.id)
        );
    }
    body += "<p class=\"end muted\">That's everything. Go outside.</p>";
    body += &format!(
        "<div class=card><b>Neighbors</b><form method=post action=/follow>{hidden}<input name=url type=url required placeholder=\"Paste any RSS or Atom feed address\"><button>Follow</button></form>"
    );
    for n in &neighbors {
        body += &format!(
            "<form method=post action=/unfollow>{hidden}<p>{} <span class=muted>{}</span><input type=hidden name=url value=\"{}\"><br><button>Unfollow</button></p></form>",
            escape(&n.name),
            escape(&n.feed_url),
            escape(&n.feed_url)
        );
    }
    body += "</div>";
    Ok(layout("village", &body))
}

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).expect("static header")
}

fn respond(req: Request, status: u16, kind: &str, body: String) {
    let r = Response::from_string(body)
        .with_status_code(status)
        .with_header(header("Content-Type", kind))
        .with_header(header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'"))
        .with_header(header("Referrer-Policy", "same-origin"));
    let _ = req.respond(r);
}

fn act(store: &Store, path: &str, form: &HashMap<String, String>) -> Result<String> {
    let get = |k: &str| form.get(k).map(String::as_str).unwrap_or("");
    Ok(match path {
        "/post" => {
            let reply = (!get("reply_id").is_empty()).then(|| ReplyTo {
                feed_url: get("reply_feed").into(),
                id: get("reply_id").into(),
            });
            store.post(get("text"), reply)?;
            "Posted.".into()
        }
        "/follow" => format!("You now follow {}.", store.follow(get("url"))?),
        "/unfollow" => {
            store.unfollow(get("url"))?;
            "Unfollowed.".into()
        }
        "/refresh" => match store.refresh()? {
            f if f.is_empty() => "Up to date.".into(),
            f => format!("Could not reach: {}", f.join("; ")),
        },
        _ => return Err("unknown action".into()),
    })
}

/// Listens on this computer only. Publishing is done with `village export`.
pub fn serve(store: Store, port: u16) -> Result<()> {
    let server = Server::http(("127.0.0.1", port))?;
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    println!("village is open at http://127.0.0.1:{port}");
    let mut notice = String::new();
    for mut req in server.incoming_requests() {
        // Stops other websites reaching this server through a rebound DNS name.
        if !req
            .headers()
            .iter()
            .any(|h| h.field.equiv("Host") && hosts.iter().any(|x| x == h.value.as_str()))
        {
            respond(req, 403, "text/plain", "forbidden".into());
            continue;
        }
        let path = req.url().split('?').next().unwrap_or("/").to_string();
        match (req.method().clone(), path.as_str()) {
            (Method::Get, "/") => match timeline(&store, &token, &std::mem::take(&mut notice)) {
                Ok(h) => respond(req, 200, "text/html; charset=utf-8", h),
                Err(e) => respond(req, 500, "text/plain", e.to_string()),
            },
            (Method::Get, "/feed.xml") => match store
                .me()
                .and_then(|me| Ok(feed::render(&me, &store.posts()?)))
            {
                Ok(x) => respond(req, 200, "application/rss+xml; charset=utf-8", x),
                Err(e) => respond(req, 500, "text/plain", e.to_string()),
            },
            (Method::Post, _) => {
                let mut body = String::new();
                if req
                    .as_reader()
                    .take(64 * 1024)
                    .read_to_string(&mut body)
                    .is_err()
                {
                    respond(req, 400, "text/plain", "bad request".into());
                    continue;
                }
                let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
                    .into_owned()
                    .collect();
                if form.get("token") != Some(&token) {
                    respond(
                        req,
                        403,
                        "text/plain",
                        "stale page, reload and try again".into(),
                    );
                    continue;
                }
                notice = act(&store, &path, &form).unwrap_or_else(|e| e.to_string());
                let r = Response::empty(303).with_header(header("Location", "/"));
                let _ = req.respond(r);
            }
            _ => respond(req, 404, "text/plain", "not found".into()),
        }
    }
    Ok(())
}
