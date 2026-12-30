//! Plain JSON files in one directory. A file that exists but cannot be read is
//! an error, never silently replaced with an empty one.
use crate::{MAX_FOLLOWS, MAX_POST_CHARS, Result, feed};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{fs, path::PathBuf};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Me {
    pub name: String,
    /// Where the exported feed.xml will be published. Empty until hosted.
    pub feed_url: String,
}

/// A pointer to the post being answered: whose feed, and which item in it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ReplyTo {
    pub feed_url: String,
    pub id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Post {
    pub id: String,
    pub text: String,
    pub at: DateTime<Utc>,
    pub link: Option<String>,
    pub reply_to: Option<ReplyTo>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Neighbor {
    pub feed_url: String,
    pub name: String,
    pub etag: Option<String>,
    pub modified: Option<String>,
    pub posts: Vec<Post>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Store { dir })
    }

    /// Held while reading then writing, so the CLI and the web app cannot
    /// overwrite each other. Released when the returned file is dropped.
    fn lock(&self) -> Result<fs::File> {
        let f = fs::File::create(self.dir.join(".lock"))?;
        f.lock()?;
        Ok(f)
    }

    fn read<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        match fs::read(self.dir.join(name)) {
            Ok(b) => Ok(serde_json::from_slice(&b)
                .map_err(|e| format!("{name} is damaged, left untouched: {e}"))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        let tmp = self.dir.join(format!("{name}.tmp"));
        fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
        fs::rename(tmp, self.dir.join(name))?;
        Ok(())
    }

    pub fn me(&self) -> Result<Me> {
        let me: Me = self.read("me.json")?;
        if me.name.is_empty() {
            return Err("run `village init <your name>` first".into());
        }
        Ok(me)
    }

    pub fn init(&self, name: &str, feed_url: &str) -> Result<()> {
        if name.trim().is_empty() {
            return Err("name cannot be empty".into());
        }
        if !feed_url.is_empty() {
            feed::check_url(feed_url)?;
        }
        let _l = self.lock()?;
        self.write(
            "me.json",
            &Me {
                name: name.trim().into(),
                feed_url: feed_url.into(),
            },
        )
    }

    pub fn posts(&self) -> Result<Vec<Post>> {
        self.read("posts.json")
    }

    pub fn neighbors(&self) -> Result<Vec<Neighbor>> {
        self.read("neighbors.json")
    }

    pub fn post(&self, text: &str, reply_to: Option<ReplyTo>) -> Result<Post> {
        let text = text.replace("\r\n", "\n");
        let text = feed::xml_safe(text.trim());
        if text.is_empty() {
            return Err("nothing to post".into());
        }
        if text.chars().count() > MAX_POST_CHARS {
            return Err(format!("keep it under {MAX_POST_CHARS} characters").into());
        }
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
        let id: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let post = Post {
            id: format!("urn:village:{id}"),
            text,
            at: Utc::now(),
            link: None,
            reply_to,
        };
        let _l = self.lock()?;
        let mut posts = self.posts()?;
        posts.push(post.clone());
        self.write("posts.json", &posts)?;
        Ok(post)
    }

    pub fn follow(&self, url: &str) -> Result<String> {
        let url = feed::check_url(url)?;
        let full = || -> Box<dyn std::error::Error + Send + Sync> {
            format!("your village is full ({MAX_FOLLOWS}). Unfollow someone first").into()
        };
        let existing = self.neighbors()?;
        if existing.iter().any(|n| n.feed_url == url) {
            return Err("you already follow that feed".into());
        }
        if existing.len() >= MAX_FOLLOWS {
            return Err(full());
        }
        // Fetch before saving, so a typo never becomes a neighbor.
        let mut n = Neighbor {
            feed_url: url.clone(),
            ..Default::default()
        };
        feed::fetch(&mut n)?;
        let _l = self.lock()?;
        let mut all = self.neighbors()?;
        if all.iter().any(|x| x.feed_url == url) {
            return Err("you already follow that feed".into());
        }
        if all.len() >= MAX_FOLLOWS {
            return Err(full());
        }
        let name = n.name.clone();
        all.push(n);
        self.write("neighbors.json", &all)?;
        Ok(name)
    }

    pub fn unfollow(&self, url: &str) -> Result<()> {
        let _l = self.lock()?;
        let mut all = self.neighbors()?;
        let before = all.len();
        all.retain(|n| n.feed_url != url);
        if all.len() == before {
            return Err("you don't follow that feed".into());
        }
        self.write("neighbors.json", &all)
    }

    /// Only ever runs when you ask. Returns one message per feed that failed;
    /// those keep their last good posts.
    pub fn refresh(&self) -> Result<Vec<String>> {
        let mut fetched = self.neighbors()?;
        let mut failed = Vec::new();
        for n in &mut fetched {
            if let Err(e) = feed::fetch(n) {
                failed.push(format!("{}: {e}", n.name));
            }
        }
        // Merge under the lock: follows made while fetching must survive.
        let _l = self.lock()?;
        let mut all = self.neighbors()?;
        for n in &mut all {
            if let Some(new) = fetched.iter().find(|f| f.feed_url == n.feed_url) {
                *n = new.clone();
            }
        }
        self.write("neighbors.json", &all)?;
        Ok(failed)
    }
}
