use std::{fs, path::Path, thread};
use village::{feed, store::*, web};

fn fresh(tag: &str) -> Store {
    let d = std::env::temp_dir().join(format!("village-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    Store::open(d).unwrap()
}

/// Serves a directory over real HTTP, like any static host.
fn host(dir: &Path) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let dir = dir.to_path_buf();
    thread::spawn(move || {
        for r in server.incoming_requests() {
            let _ = match fs::read(dir.join(r.url().trim_start_matches('/'))) {
                Ok(b) => r.respond(tiny_http::Response::from_data(b)),
                Err(_) => r.respond(tiny_http::Response::empty(404)),
            };
        }
    });
    base
}

fn publish(s: &Store, dir: &Path, file: &str) {
    fs::write(
        dir.join(file),
        feed::render(&s.me().unwrap(), &s.posts().unwrap()),
    )
    .unwrap();
}

#[test]
fn two_neighbors_talk_with_no_server_between_them() {
    let www = std::env::temp_dir().join(format!("village-www-{}", std::process::id()));
    fs::create_dir_all(&www).unwrap();
    let base = host(&www);
    let (a_url, b_url) = (format!("{base}/a.xml"), format!("{base}/b.xml"));
    let (a, b) = (fresh("a"), fresh("b"));
    a.init("Ana", &a_url).unwrap();
    b.init("Ben", &b_url).unwrap();

    let hello = a
        .post("Bread is out <b>now</b> & it's \"good\"\nsecond line", None)
        .unwrap();
    publish(&a, &www, "a.xml");
    assert_eq!(b.follow(&a_url).unwrap(), "Ana");
    let got = &b.neighbors().unwrap()[0].posts[0];
    assert_eq!(got.text, hello.text, "text survives the round trip exactly");

    b.post(
        "Save me a loaf",
        Some(ReplyTo {
            feed_url: a_url.clone(),
            id: got.id.clone(),
        }),
    )
    .unwrap();
    publish(&b, &www, "b.xml");
    a.follow(&b_url).unwrap();
    let reply = a.neighbors().unwrap()[0].posts[0].clone();
    assert_eq!(
        reply.reply_to,
        Some(ReplyTo {
            feed_url: a_url.clone(),
            id: hello.id
        })
    );
    let page = web::timeline(&a, "t", "").unwrap();
    assert!(page.contains("Replying to <b>Ana</b>"));
    assert!(!page.contains("<b>now</b>"), "post text is never live HTML");

    assert!(a.follow(&b_url).is_err(), "no duplicate follows");
    a.post("later", None).unwrap();
    publish(&a, &www, "a.xml");
    assert!(b.refresh().unwrap().is_empty());
    assert_eq!(b.neighbors().unwrap()[0].posts.len(), 2);

    fs::remove_file(www.join("a.xml")).unwrap();
    assert_eq!(b.refresh().unwrap().len(), 1);
    assert_eq!(
        b.neighbors().unwrap()[0].posts.len(),
        2,
        "a dead feed keeps its old posts"
    );
}

#[test]
fn hostile_feed_is_defanged() {
    let xml = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>x</title><link>http://x</link><description/>
      <item><guid>1</guid><title>hi</title><link>javascript:alert(1)</link>
      <description><![CDATA[<img src=x onerror=alert(1)><script>alert(2)</script>&lt;script&gt;]]></description></item></channel></rss>"#;
    let (_, posts) = feed::parse(xml).unwrap();
    assert_eq!(posts[0].link, None);
    let me = Me {
        name: "<script>".into(),
        feed_url: String::new(),
    };
    assert!(!web::profile(&me, &posts).contains("<script"));
    assert!(feed::check_url("file:///etc/passwd").is_err());
}

#[test]
fn damaged_data_is_never_overwritten() {
    let d = std::env::temp_dir().join(format!("village-bad-{}", std::process::id()));
    let s = Store::open(&d).unwrap();
    fs::write(d.join("posts.json"), "{oops").unwrap();
    assert!(s.post("hi", None).is_err());
    assert_eq!(fs::read_to_string(d.join("posts.json")).unwrap(), "{oops");
}
