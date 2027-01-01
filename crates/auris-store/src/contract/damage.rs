//! A file damaged while the store was closed: it may refuse to open, or say which
//! records it cannot read. It never panics, gives a wrong value, or hides one.

use std::collections::BTreeMap;
use std::path::Path;

use auris_core::{FavKind, HistoryEntry};
use serde_json::Value;

use super::user::sample;
use super::{Folder, Open, Rng, album, artist, json, setting, track};
use crate::{Result, Store, StoreError, View};

const TRACKS: usize = 400;

fn fill(store: &dyn Store) {
    let mut c = store.change().unwrap();
    c.replace_all(&sample()).unwrap();
    for n in 0..TRACKS {
        let mut t = track(
            &format!("id-{n:04}"),
            &format!("src://music/{n:04}.flac"),
            &format!("Artist {}", n / 40),
            &format!("Album {}", n / 10),
        );
        t.lyrics = (n % 50 == 0).then(|| "la ".repeat(2000));
        c.put_track(&t).unwrap();
        c.set_cover(&t.id, Some(&[(n % 250) as u8; 32])).unwrap();
        c.set_loudness(&t.id, n as f64 / -40.0).unwrap();
        let (a, b) = (format!("album-{}", n / 10), format!("artist-{}", n / 40));
        c.put_album(&t.album_key, &album(&a, &t.artist, &t.album))
            .unwrap();
        c.put_artist(&t.artist_key, &artist(&b, &t.artist)).unwrap();
        c.set_bio(&t.artist_key, &"Born. ".repeat(100)).unwrap();
        c.set_match_choice(&format!("spotify:track:{n}"), Some(&t.uri))
            .unwrap();
        let play = HistoryEntry {
            track_id: t.id.clone(),
            played_at: n as i64,
        };
        c.add_play(&play, 500).unwrap();
        c.set_favorite(FavKind::Track, &t.id, n % 3 == 0).unwrap();
        c.set_rating(&t.id, (n % 6) as u8).unwrap();
        c.set_restored(&t.id, n % 4 == 0).unwrap();
        c.set_unread_source(&t.id, n % 40 == 0).unwrap();
    }
    c.list_unread_depths(&["id-0001".into(), "id-0002".into()])
        .unwrap();
    c.commit().unwrap();
}

/// Everything, each list as its items, each record as an answer of its own.
fn lists(v: &dyn View) -> Result<BTreeMap<String, Vec<String>>> {
    let mut all = BTreeMap::new();
    let items = |v: Value| match v {
        Value::Array(items) => items.iter().map(Value::to_string).collect(),
        Value::Object(items) => items.iter().map(|(k, v)| format!("{k}: {v}")).collect(),
        v => vec![v.to_string()],
    };
    let mut tracks = Vec::new();
    v.each_track(&mut |t| tracks.push(json(&t).to_string()))?;
    all.insert("tracks".to_string(), tracks);
    all.insert("albums".into(), items(json(&v.albums()?)));
    all.insert("artists".into(), items(json(&v.artists()?)));
    all.insert("covers".into(), items(json(&v.covers()?)));
    all.insert("depths".into(), items(json(&v.unread_depths()?)));
    all.insert("restored".into(), items(json(&v.restored()?)));
    all.insert("unread sources".into(), items(json(&v.unread_sources()?)));
    let (favorites, pins) = (v.favorites()?, v.pins()?);
    all.insert("favorite tracks".into(), favorites.tracks);
    all.insert("favorite albums".into(), favorites.albums);
    all.insert("favorite artists".into(), favorites.artists);
    all.insert("pinned albums".into(), pins.albums);
    all.insert("pinned playlists".into(), pins.playlists);
    all.insert("pinned radios".into(), pins.radios);
    all.insert("history".into(), items(json(&v.history()?)));
    all.insert("skips".into(), items(json(&v.skips()?)));
    all.insert("playlists".into(), items(json(&v.playlists()?)));
    all.insert("shares".into(), items(json(&v.shares()?)));
    all.insert("ratings".into(), items(json(&v.ratings()?)));
    all.insert("bookmarks".into(), items(json(&v.bookmarks()?)));
    Ok(all)
}

/// Every record asked for by its id, address or key.
fn records(v: &dyn View) -> BTreeMap<String, Result<Value>> {
    let mut all = BTreeMap::new();
    let mut add = |name: String, found: Result<Value>| all.insert(name, found);
    for n in 0..TRACKS {
        let id = format!("id-{n:04}");
        add(format!("track {n}"), v.track(&id).map(|t| json(&t)));
        let found = v.track_by_uri(&format!("src://music/{n:04}.flac"));
        add(format!("uri {n}"), found.map(|t| json(&t)));
        let found = v.track_id(&format!("src://music/{n:04}.flac"));
        add(format!("id of uri {n}"), found.map(|id| json(&id)));
        add(format!("cover {n}"), v.cover(&id).map(|d| json(&d)));
        add(format!("loudness {n}"), v.loudness(&id).map(|l| json(&l)));
        let chosen = v.match_choice(&format!("spotify:track:{n}"));
        add(format!("choice {n}"), chosen.map(|c| json(&c)));
    }
    for n in 0..TRACKS / 10 {
        let found = v.album(&format!("album-{n}"));
        add(format!("album {n}"), found.map(|a| json(&a)));
        let found = v.album_by_key(&format!("artist {}|album {n}", n / 4));
        add(format!("album key {n}"), found.map(|a| json(&a)));
    }
    for n in 0..TRACKS / 40 {
        let found = v.artist(&format!("artist-{n}"));
        add(format!("artist {n}"), found.map(|a| json(&a)));
        let key = format!("artist {n}");
        add(
            format!("{key} key"),
            v.artist_by_key(&key).map(|a| json(&a)),
        );
        add(format!("bio {n}"), v.bio(&key).map(|b| json(&b)));
    }
    add("queue".into(), v.app_queue().map(|q| json(&q)));
    add("playlist".into(), v.playlist("p1").map(|p| json(&p)));
    add("share".into(), v.share("s1").map(|s| json(&s)));
    all
}

/// What the damage did.
#[derive(Default)]
struct Told {
    refused: u64,
    read_errors: u64,
    no_effect: u64,
    most_lost: usize,
}

type Known = (
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Result<Value>>,
);

/// Compares what a damaged store gives with what it held.
fn compare(store: &dyn Store, good: &Known, told: &mut Told, what: &str) {
    let v = store.long_view().unwrap();
    let mut lost = 0;
    match lists(&*v) {
        Err(StoreError::Damaged(_)) => lost += 1,
        Err(e) => panic!("{what}: {e}"),
        Ok(found) => {
            let mut missing = 0;
            for (name, good) in &good.0 {
                let found = &found[name];
                let wrong = found.iter().find(|item| !good.contains(item));
                assert_eq!(wrong, None, "{what}: wrong value in {name}");
                missing += good.len() - found.len();
            }
            assert!(
                missing <= v.damaged(),
                "{what}: {missing} left out in silence"
            );
            lost += v.damaged();
        }
    }
    for (name, found) in records(&*v) {
        match found {
            Ok(value) => assert_eq!(Ok(value), good.1[&name], "{what}: {name}"),
            Err(StoreError::Damaged(_)) => lost += 1,
            Err(e) => panic!("{what}: {name}: {e}"),
        }
    }
    match lost {
        0 => told.no_effect += 1,
        _ => told.read_errors += 1,
    }
    told.most_lost = told.most_lost.max(lost);
}

/// `file` is what the store leaves in its folder once closed.
/// `AURIS_STORE_DAMAGES` changes how many of each kind.
pub(crate) fn damages(open: Open, file: &str, each: u64) {
    let (good, bad) = (Folder::new(), Folder::new());
    let store = open(&good.0).unwrap();
    fill(&*store);
    let known = {
        let v = store.view().unwrap();
        (lists(&*v).unwrap(), records(&*v))
    };
    drop(store);
    let bytes = std::fs::read(good.0.join(file)).unwrap();
    let each = setting("AURIS_STORE_DAMAGES", each);
    let mut r = Rng(setting("AURIS_STORE_SEED", 5));
    println!(
        "| damage | refused at the opening | told at the reading | no effect | most records lost |"
    );
    println!("|---|---|---|---|---|");
    for kind in ["nothing", "one bit", "4 KB of zeros", "end cut"] {
        let mut told = Told::default();
        for i in 0..each {
            let mut b = bytes.clone();
            let at = r.below(b.len() as u64) as usize;
            match kind {
                "one bit" => b[at] ^= 1 << r.below(8),
                "4 KB of zeros" => b[at / 4096 * 4096..][..4096].fill(0),
                "end cut" => b.truncate(at.max(1)),
                _ => {}
            }
            let folder = bad.0.join(format!("{kind} {i}"));
            damaged_file(&folder, file, &b);
            let what = format!("{kind} {i} at {at}");
            match open(&folder) {
                Ok(store) => compare(&*store, &known, &mut told, &what),
                // a changed version is one bit away
                Err(StoreError::Damaged(_) | StoreError::NewerVersion(_)) => told.refused += 1,
                Err(e) => panic!("{what}: {e:?}"),
            }
            std::fs::remove_dir_all(folder).unwrap();
        }
        let Told {
            refused,
            read_errors,
            no_effect,
            most_lost,
        } = told;
        println!("| {kind} | {refused} | {read_errors} | {no_effect} | {most_lost} |");
        assert_eq!(kind == "nothing", no_effect == each, "{kind}");
    }
}

fn damaged_file(folder: &Path, file: &str, bytes: &[u8]) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(file), bytes).unwrap();
}
