//! A backup restored on another install finds its tracks again (#1165).
//! Everything goes through the REST routes and real scans of tagged files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use auris_core::{FavKind, PinKind, ShareKind, Source, ZipWriter, read_zip};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::Value;

/// A silent MP3. `frames` gives its length and its size.
fn mp3(artist: &str, album: &str, title: &str, number: u32, frames: usize) -> Vec<u8> {
    let frame = |id: &str, value: &str| {
        let body = [b"\0", value.as_bytes()].concat();
        let size = (body.len() as u32).to_be_bytes();
        [id.as_bytes(), &size, &[0, 0], &body].concat()
    };
    let tags = [
        frame("TIT2", title),
        frame("TPE1", artist),
        frame("TALB", album),
        frame("TRCK", &number.to_string()),
    ]
    .concat();
    let n = tags.len();
    let size = [n >> 21, n >> 14, n >> 7, n].map(|b| (b & 0x7f) as u8);
    let mut silence = vec![0u8; 417];
    silence[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    [&b"ID3\x03\0\0"[..], &size, &tags, &silence.repeat(frames)].concat()
}

/// Five songs of one album, in `dir`.
fn write_album(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for n in 1..=5 {
        let song = mp3("Alpha", "First", &format!("Song {n}"), n, 40 + n as usize);
        std::fs::write(dir.join(format!("{n}.mp3")), song).unwrap();
    }
}

struct Install {
    root: PathBuf,
    base: String,
    library: Arc<Library>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Install {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Install {
    fn root() -> PathBuf {
        std::env::temp_dir().join(format!("auris-1165-{}", uuid::Uuid::new_v4()))
    }

    /// A new install, with the source `source` on `root/music`.
    async fn new(source: &str) -> Self {
        let root = Self::root();
        std::fs::create_dir_all(root.join("music")).unwrap();
        Self::open(root, source).await
    }

    async fn open(root: PathBuf, source: &str) -> Self {
        let mut src = Source::new_local(source, root.join("music").to_str().unwrap());
        src.id = source.into();
        let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
        let mut library = Library::open(&root.join("db"), sources.clone());
        // sled can keep its lock for a moment after a stop
        for _ in 0..100 {
            if library.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            library = Library::open(&root.join("db"), sources.clone());
        }
        let library = Arc::new(library.unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Install {
            root,
            base,
            library,
            server,
        }
    }

    async fn scan(&self) {
        self.library.scan_all().unwrap();
        for _ in 0..400 {
            let st = self.library.scan_status();
            if !st.running {
                assert_eq!(st.errors, 0, "{:?}", st.last_error);
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the scan never ends");
    }

    async fn backup(&self) -> Vec<u8> {
        let r = reqwest::get(format!("{}/api/settings/backup", self.base)).await;
        r.unwrap().bytes().await.unwrap().to_vec()
    }

    async fn restore(&self, zip: &[u8]) -> (u16, Value) {
        let url = format!("{}/api/settings/restore", self.base);
        let r = reqwest::Client::new().post(url).body(zip.to_vec()).send();
        let r = r.await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    /// Songs found in the only playlist, then favorites found.
    fn found(&self) -> (usize, usize) {
        let l = &self.library;
        let playlists = l.playlists();
        assert_eq!(playlists.len(), 1);
        let songs = l.playlist(&playlists[0].id).unwrap().1;
        let favorites =
            l.favorite_tracks().len() + l.favorite_albums().len() + l.favorite_artists().len();
        (songs.len(), favorites)
    }

    /// Tracks, albums, artists: no double.
    fn sizes(&self) -> (usize, usize, usize) {
        let l = &self.library;
        l.invalidate();
        (l.track_count(), l.albums().len(), l.artists().len())
    }

    /// Everything a user keeps, by title and name instead of ids.
    fn kept(&self) -> Value {
        let l = &self.library;
        let title = |id: &str| l.track(id).map(|t| t.title);
        let album = |id: &str| l.album_entry(id).map(|a| a.title);
        let ratings: Vec<_> = l
            .ratings()
            .into_iter()
            .map(|(id, n)| (title(&id).or(album(&id)), n))
            .collect();
        let mut ratings: Vec<_> = ratings.iter().map(|r| format!("{r:?}")).collect();
        ratings.sort();
        let mut shares: Vec<_> = l
            .shares()
            .into_iter()
            .map(|s| (s.token, title(&s.id).or(album(&s.id))))
            .collect();
        shares.sort();
        let queue = l.app_queue().unwrap();
        serde_json::json!({
            "playlists": l.playlists().iter().map(|p| {
                let songs = l.playlist(&p.id).unwrap().1;
                (p.name.clone(), songs.into_iter().map(|t| t.title).collect::<Vec<_>>())
            }).collect::<Vec<_>>(),
            "tracks": l.favorite_tracks().iter().map(|t| t.title.clone()).collect::<Vec<_>>(),
            "albums": l.favorite_albums().iter().map(|a| a.title.clone()).collect::<Vec<_>>(),
            "artists": l.favorite_artists().iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
            "pins": l.pinned_albums().iter().map(|a| a.title.clone()).collect::<Vec<_>>(),
            "history": l.history_tracks(100).iter().map(|(t, at)| (t.title.clone(), *at)).collect::<Vec<_>>(),
            "skips": l.skips(100).iter().map(|s| (title(&s.track_id), s.skipped_at)).collect::<Vec<_>>(),
            "ratings": ratings,
            "bookmarks": l.bookmarks().iter().map(|b| (title(&b.track_id), b.position_ms)).collect::<Vec<_>>(),
            "queue": queue.track_ids.iter().map(|id| title(id)).collect::<Vec<_>>(),
            "current": (queue.current.map(|id| title(&id)), queue.position_ms),
            "shares": shares,
        })
    }
}

/// The install of the issue: five songs, a playlist of them, three favorites,
/// and one of each other thing a user keeps.
async fn first_install() -> Install {
    let a = Install::new("s").await;
    write_album(&a.root.join("music/Alpha"));
    a.scan().await;
    let l = &a.library;
    let mut songs = l.tracks();
    songs.sort_by(|a, b| a.title.cmp(&b.title));
    let ids: Vec<String> = songs.into_iter().map(|t| t.id).collect();
    let (album, artist) = (l.albums()[0].id.clone(), l.artists()[0].id.clone());
    l.create_playlist("Mine", ids.clone()).unwrap();
    l.set_favorites(
        &[
            (FavKind::Track, &ids[0]),
            (FavKind::Album, &album),
            (FavKind::Artist, &artist),
        ],
        true,
    )
    .unwrap();
    l.toggle_pin(PinKind::Album, &album).unwrap();
    l.record_plays(&[(&ids[1], Some(10)), (&ids[2], Some(20))])
        .unwrap();
    l.record_skip(&ids[3]).unwrap();
    l.set_rating(&ids[4], 4).unwrap();
    l.set_rating(&album, 5).unwrap();
    l.set_bookmark(&ids[2], 1234, "here").unwrap();
    l.set_app_queue(Some(&auris_core::AppQueue {
        track_ids: vec![ids[0].clone(), ids[1].clone()],
        current: Some(ids[1].clone()),
        position_ms: 7,
        changed_at: 1,
        changed_by: "app".into(),
    }))
    .unwrap();
    l.create_share(ShareKind::Track, &ids[0], "T", None)
        .unwrap();
    l.create_share(ShareKind::Album, &album, "A", None).unwrap();
    a
}

/// `zip` without the files `names`, as an older Auris wrote it.
fn without(zip: &[u8], names: &[&str]) -> Vec<u8> {
    let mut out = ZipWriter::new();
    for (name, data) in read_zip(zip).unwrap() {
        if !names.contains(&&name[..]) {
            out.add_file(&name, &data);
        }
    }
    out.finish()
}

const NEW_FILES: [&str; 3] = [
    "data/records.json.gz",
    "data/skips.json",
    "data/match_choices.json",
];

/// The table of the issue, then the same with music in another folder.
#[tokio::test(flavor = "multi_thread")]
async fn every_line_of_the_table_finds_all_of_it_1165() {
    let a = first_install().await;
    let mut lines = vec![("first install", a.found())];
    a.scan().await;
    lines.push(("first install, scanned again", a.found()));
    let (zip, kept) = (a.backup().await, a.kept());

    // `s`: the same address on the new install; `new`: another one
    for (source, folder) in [("s", "music/Alpha"), ("new", "music/Moved/Here")] {
        let b = Install::new(source).await;
        write_album(&b.root.join(folder));
        b.scan().await;
        assert_eq!(b.restore(&zip).await.0, 200);
        lines.push(("restored after the scan", b.found()));
        assert_eq!(b.sizes(), (5, 1, 1), "{source}: after the scan");
        assert_eq!(b.kept(), kept, "{source}: after the scan");
        b.scan().await;
        lines.push(("the same, scanned again", b.found()));
        assert_eq!(b.sizes(), (5, 1, 1), "{source}: scanned again");

        let c = Install::new(source).await;
        assert_eq!(c.restore(&zip).await.0, 200);
        lines.push(("restored before the first scan", c.found()));
        write_album(&c.root.join(folder));
        c.scan().await;
        lines.push(("the same, scanned", c.found()));
        assert_eq!(c.sizes(), (5, 1, 1), "{source}: before the scan");
        assert_eq!(c.kept(), kept, "{source}: before the scan");
    }
    let wanted: Vec<_> = lines.iter().map(|(name, _)| (*name, (5, 3))).collect();
    assert_eq!(lines, wanted);
}

/// Each start and each scan removes the albums and artists that have no track.
#[tokio::test(flavor = "multi_thread")]
async fn a_scan_without_the_music_of_a_favorite_keeps_it_1165() {
    let write_other = |i: &Install| {
        let dir = i.root.join("music/Beta");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b.mp3"), mp3("Beta", "Second", "B", 1, 50)).unwrap();
    };
    let a = Install::new("s").await;
    write_album(&a.root.join("music/Alpha"));
    a.scan().await;
    let l = &a.library;
    // none of their tracks is in the backup
    let (album, artist) = (l.albums()[0].id.clone(), l.artists()[0].id.clone());
    write_other(&a);
    a.scan().await;
    let other = l.tracks().into_iter().find(|t| t.title == "B").unwrap().id;
    let items = [
        (FavKind::Track, &other[..]),
        (FavKind::Album, &album),
        (FavKind::Artist, &artist),
    ];
    l.set_favorites(&items, true).unwrap();
    let zip = a.backup().await;
    let favorites = |i: &Install| {
        let l = &i.library;
        [
            l.favorite_tracks().len(),
            l.favorite_albums().len(),
            l.favorite_artists().len(),
        ]
    };

    let c = Install::new("s").await;
    assert_eq!(c.restore(&zip).await.0, 200);
    write_other(&c);
    c.scan().await;
    assert_eq!(favorites(&c), [1, 1, 1], "the folder is not there yet");
    write_album(&c.root.join("music/Alpha"));
    c.scan().await;
    assert_eq!(favorites(&c), [1, 1, 1]);
    assert_eq!(c.sizes(), (6, 2, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_backup_is_accepted_and_says_what_it_cannot_do_1165() {
    let a = first_install().await;
    let kept = a.kept();
    let old = without(&a.backup().await, &NEW_FILES);

    // where it was made: as before, and what it does not hold stays
    a.library.toggle_favorite(FavKind::Track, "x").unwrap();
    let (status, answer) = a.restore(&old).await;
    assert_eq!(status, 200);
    assert_eq!(answer["message"], Value::Null);
    assert_eq!(a.kept(), kept);

    let b = Install::new("s").await;
    write_album(&b.root.join("music/Alpha"));
    b.scan().await;
    let (status, answer) = b.restore(&old).await;
    assert_eq!(status, 200);
    assert_eq!(answer["entries"]["playlists"]["saved"], 5);
    assert_eq!(answer["entries"]["playlists"]["not_found"], 5);
    assert_eq!(answer["entries"]["favorites"]["not_found"], 3);
    let message = answer["message"].as_str().unwrap();
    assert!(message.contains("older Auris"), "{message}");
    assert_eq!(b.found(), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_counts_what_is_not_there_1165() {
    let a = first_install().await;
    let zip = a.backup().await;
    let b = Install::new("s").await;
    write_album(&b.root.join("music/Alpha"));
    for n in [2, 3] {
        std::fs::remove_file(b.root.join(format!("music/Alpha/{n}.mp3"))).unwrap();
    }
    b.scan().await;
    let (_, answer) = b.restore(&zip).await;
    let playlists = &answer["entries"]["playlists"];
    assert_eq!(
        playlists,
        &serde_json::json!({ "saved": 5, "waiting": 2, "not_found": 0 })
    );
    assert_eq!(answer["entries"]["history"]["waiting"], 2);
    assert_eq!(answer["entries"]["favorites"]["waiting"], 0);
    // they come back with their files
    write_album(&b.root.join("music/Back"));
    b.scan().await;
    let songs = b.library.playlist(&b.library.playlists()[0].id).unwrap().1;
    let back = songs.iter().filter(|t| t.uri.contains("/Back/")).count();
    assert_eq!((songs.len(), back), (5, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_or_hostile_backup_changes_nothing_1165() {
    let a = first_install().await;
    let zip = a.backup().await;
    let kept = a.kept();
    let config = std::fs::read(a.root.join("config.toml")).ok();

    let mut bad: Vec<(String, Vec<u8>)> = Vec::new();
    // cut, or with one wrong byte, anywhere
    for n in 0..40 {
        let at = zip.len() * n / 40;
        bad.push((format!("cut at {at}"), zip[..at].to_vec()));
        let mut flipped = zip.clone();
        flipped[at] ^= 0x55;
        bad.push((format!("byte {at}"), flipped));
    }
    // one good file, then a wrong one: of the wrong type, or too deep
    let deep = [vec![b'['; 100_000], vec![b']'; 100_000]].concat();
    for (name, data) in [
        ("data/records.json.gz", &b"[1,2]"[..]),
        ("data/skips.json", b"{}"),
        ("data/settings.json", b"nonsense"),
        ("data/playlists.json", &deep),
    ] {
        let mut z = ZipWriter::new();
        z.add_file(
            "data/favorites.json",
            br#"{"tracks":["no"],"albums":[],"artists":[]}"#,
        );
        z.add_file("config.toml", b"port = 4444\n");
        z.add_file(name, data);
        bad.push((name.into(), z.finish()));
    }
    // many entries that all are the same large one
    let mut z = ZipWriter::new();
    z.add_file("a", &vec![0; 1_000_000]);
    let mut bomb = z.finish();
    let end = bomb.len() - 22;
    let start = end - 47;
    let entry = bomb[start..end].to_vec();
    let mut tail = bomb.split_off(end);
    bomb.extend(entry.repeat(20_000));
    tail[8..12].copy_from_slice(&[0x21, 0x4e, 0x21, 0x4e]);
    bomb.extend(tail);
    bad.push(("bomb".into(), bomb));

    for (what, zip) in bad {
        let (status, _) = a.restore(&zip).await;
        // a wrong byte where nothing reads it changes nothing either
        assert!(
            status == 400 || what.starts_with("byte"),
            "{what}: {status}"
        );
        assert_eq!(a.kept(), kept, "{what}");
        if status == 400 {
            let now = std::fs::read(a.root.join("config.toml")).ok();
            assert_eq!(now, config, "{what}");
        }
    }
}

/// An older Auris refuses a backup over the 2 MB axum accepts by default.
#[tokio::test(flavor = "multi_thread")]
async fn a_large_backup_can_be_restored_1165() {
    let a = Install::new("s").await;
    let new_id = |_| uuid::Uuid::new_v4().to_string();
    let ids: Vec<String> = (0..4000).map(new_id).collect();
    for id in &ids {
        let mut t = auris_core::Track::new(format!("src://s/{id}.mp3"), "s".into());
        t.id.clone_from(id);
        t.composer = Some("Composer ".repeat(20));
        t.finalize_keys();
        a.library.upsert_track(&t).unwrap();
    }
    a.library.create_playlist("Large", ids.clone()).unwrap();
    let zip = a.backup().await;
    assert!(zip.len() < 1_000_000, "{}", zip.len());
    for _ in 0..20 {
        a.library.create_playlist("Large", ids.clone()).unwrap();
    }
    let zip = a.backup().await;
    assert!(zip.len() > 2_097_152, "{}", zip.len());
    let b = Install::new("s").await;
    let (status, answer) = b.restore(&zip).await;
    assert_eq!(status, 200, "{answer}");
    let id = b.library.playlists()[0].id.clone();
    assert_eq!(b.library.playlist(&id).unwrap().1.len(), 4000);
}
