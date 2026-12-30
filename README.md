# village

A small, slow social network where every person is an RSS feed. Written in Rust.

![The village timeline](docs/village.png)

It looks like a social app: a timeline, a post box, replies. Underneath there is
no company and no central server.

    you ── post ──> your feed.xml ──> any static host
    you <── pull ── your neighbors' feeds (up to 150)

A reply is a post in *your* feed that points at theirs (RFC 4685). You only see
replies from people you follow, so strangers cannot reach you.

On purpose: no likes, no follower counts, no notifications, no algorithm, no
auto-refresh, and the timeline ends.

## Run

    cargo install --path .
    village init "Your Name" https://you.example/feed.xml
    village                 # http://127.0.0.1:7777
    village export site/    # upload site/ to GitHub Pages or any host

Leave the address off `init` to try it locally first. Set it before you reply to
anyone, so their replies-to-your-replies thread correctly.

## Limits in 0.1

- One computer, no phone app. The app only listens on 127.0.0.1.
- Publishing is a manual `export` and upload.
- No discovery: you need someone's feed address.
- Images and video are not shown. Feed content is reduced to plain text.

Inspired by Chrs56k's essay on RSS as a social network (https://chrs.wales/).
MIT licensed.
