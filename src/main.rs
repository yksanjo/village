use std::{env, fs, path::PathBuf};
use village::{Result, feed, store::Store, web};

const HELP: &str = "village: a small, slow social network where every person is an RSS feed

  village init <name> [feed-url]   set up (feed-url: where you will host feed.xml)
  village                          open the app at http://127.0.0.1:7777
  village post <text>              write a post
  village follow <feed-url>        follow any RSS or Atom feed
  village unfollow <feed-url>
  village refresh                  check for new posts
  village export <dir>             write feed.xml and index.html to host anywhere

Data lives in ~/.village (override with VILLAGE_HOME).";

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if matches!(args.first(), Some(&("help" | "-h" | "--help"))) {
        println!("{HELP}");
        return Ok(());
    }
    let dir = match env::var_os("VILLAGE_HOME") {
        Some(d) => PathBuf::from(d),
        None => env::home_dir().ok_or("no home directory")?.join(".village"),
    };
    let store = Store::open(dir)?;
    match args.as_slice() {
        [] | ["serve"] => web::serve(store, 7777)?,
        ["serve", port] => web::serve(store, port.parse()?)?,
        ["init", name] => store.init(name, "")?,
        ["init", name, url] => store.init(name, url)?,
        ["post", text] => println!("{}", store.post(text, None)?.id),
        ["follow", url] => println!("following {}", store.follow(url)?),
        ["unfollow", url] => store.unfollow(url)?,
        ["refresh"] => store.refresh()?.iter().for_each(|f| eprintln!("{f}")),
        ["export", out] => {
            let me = store.me()?;
            if me.feed_url.is_empty() {
                return Err("set your feed address first: village init <name> <feed-url>".into());
            }
            let posts = store.posts()?;
            let out = PathBuf::from(out);
            fs::create_dir_all(&out)?;
            fs::write(out.join("feed.xml"), feed::render(&me, &posts))?;
            fs::write(out.join("index.html"), web::profile(&me, &posts))?;
            println!("wrote {}/feed.xml and index.html", out.display());
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
