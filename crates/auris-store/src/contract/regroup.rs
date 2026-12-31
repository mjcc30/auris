//! The two largest changes of the library, written with the port as the library
//! will do: a batch of a scan (`probe_and_store`) and `regroup`. The rules are
//! those of `auris-library`, shortened.

use std::collections::{BTreeMap, HashMap, HashSet};

use auris_core::{Album, Artist, FavKind, PinKind, ShareKind, ShareLink, Track};

use super::{album, artist, same, track};
use crate::{Change, Result, Store};

/// One batch: the files were read before, so the change is short.
fn store_batch(c: &mut dyn Change, batch: &mut [Track]) -> Result<()> {
    for t in batch {
        if let Some(old) = c.track_by_uri(&t.uri)? {
            // a rescan keeps the id and the date
            (t.id, t.added_at) = (old.id, old.added_at);
        } else {
            let known = c.album_by_key(&t.album_key)?;
            let mut a = known
                .unwrap_or_else(|| album(&format!("album of {}", t.id), &t.album_artist, &t.album));
            a.track_count += 1;
            c.put_album(&t.album_key, &a)?;
            let known = c.artist_by_key(&t.artist_key)?;
            let mut a =
                known.unwrap_or_else(|| artist(&format!("artist of {}", t.id), &t.album_artist));
            a.album_count = c.album_count(&format!("{}|", t.artist_key))?;
            c.put_artist(&t.artist_key, &a)?;
        }
        c.put_track(t)?;
        c.set_cover(&t.id, None)?;
    }
    Ok(())
}

fn batch() -> Vec<Track> {
    let of = |n: u32, album: &str| {
        let mut t = track(
            &format!("t{n}"),
            &format!("src://music/{n}.flac"),
            "Björk",
            album,
        );
        t.added_at = 1;
        t
    };
    vec![of(1, "Debut"), of(2, "Debut"), of(3, "Post")]
}

pub(super) fn scan_batch(store: &dyn Store) {
    let mut c = store.change().unwrap();
    store_batch(&mut *c, &mut batch()).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    let debut = v.album_by_key("björk|debut").unwrap().unwrap();
    assert_eq!((&debut.id[..], debut.track_count), ("album of t1", 2));
    let by = v.artist_by_key("björk").unwrap().unwrap();
    assert_eq!((&by.id[..], by.album_count), ("artist of t1", 2));
    drop(v);

    // read again: other ids and dates, the same tracks
    let mut again = batch();
    for t in &mut again {
        (t.id, t.added_at) = (format!("other {}", t.id), 2);
    }
    let mut c = store.change().unwrap();
    store_batch(&mut *c, &mut again).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    let mut all = Vec::new();
    v.each_track(&mut |t| all.push(t)).unwrap();
    all.sort_by(|a, b| a.uri.cmp(&b.uri));
    same(&all, &batch());
    assert_eq!(v.albums().unwrap().len(), 2);
}

/// `ids` with those that moved replaced, each kept once.
fn follow(ids: &[String], moved: &HashMap<String, String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.iter()
        .map(|id| moved.get(id).unwrap_or(id).clone())
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

/// Makes the albums and the artists match the tracks, and the user data follow
/// the albums that were replaced: index and user data in one change.
fn regroup(c: &mut dyn Change) -> Result<()> {
    let mut albums: BTreeMap<String, Vec<Track>> = BTreeMap::new();
    c.each_track(&mut |t| albums.entry(t.album_key.clone()).or_default().push(t))?;
    let (stored, artists) = (c.albums()?, c.artists()?);
    assert_eq!(c.damaged(), 0, "a track not read would lose its album");

    // an album under the key of an older Auris can be the one of a group
    let key_of = |a: &Album| Track::album_key_for(&a.artist, &a.title);
    let (mut own, mut left) = (HashMap::new(), HashMap::new());
    for (key, a) in &stored {
        if albums.contains_key(key) {
            own.insert(key.clone(), a.clone());
        } else {
            left.entry(key_of(a)).or_insert_with(|| a.clone());
        }
    }
    let mut entries = BTreeMap::new();
    for (key, tracks) in &albums {
        let old = own.remove(key).or_else(|| left.remove(key));
        let mut a = old.unwrap_or_else(|| {
            let first = &tracks[0];
            album(&format!("new {key}"), &first.album_artist, &first.album)
        });
        a.track_count = tracks.len();
        entries.insert(key.clone(), a);
    }
    let kept: HashSet<&str> = entries.values().map(|a| &a.id[..]).collect();
    let gone = stored.iter().map(|(_, a)| a);
    let gone: Vec<&Album> = gone.filter(|a| !kept.contains(&a.id[..])).collect();
    let moved: HashMap<String, String> = gone
        .iter()
        .filter_map(|a| Some((a.id.clone(), entries.get(&key_of(a))?.id.clone())))
        .collect();

    // the order of a list is the order of its writes: the whole list again
    let favorites = c.favorites()?.albums;
    if favorites.iter().any(|id| moved.contains_key(id)) {
        for id in &favorites {
            c.set_favorite(FavKind::Album, id, false)?;
        }
        for id in follow(&favorites, &moved) {
            c.set_favorite(FavKind::Album, &id, true)?;
        }
    }
    let pins = c.pins()?.albums;
    if pins.iter().any(|id| moved.contains_key(id)) {
        for id in &pins {
            c.set_pin(PinKind::Album, id, false)?;
        }
        for id in follow(&pins, &moved) {
            c.set_pin(PinKind::Album, &id, true)?;
        }
    }
    for mut s in c.shares()? {
        if s.kind == ShareKind::Album
            && let Some(id) = moved.get(&s.id)
        {
            s.id.clone_from(id);
            c.put_share(&s)?;
        }
    }
    let ratings = c.ratings()?;
    for (old, new) in &moved {
        let Some(rating) = ratings.get(old) else {
            continue;
        };
        c.set_rating(old, 0)?;
        // the rating the album has already wins
        if !ratings.contains_key(new) {
            c.set_rating(new, *rating)?;
        }
    }

    for a in gone {
        c.remove_album(&a.id)?;
    }
    for (key, a) in &entries {
        c.put_album(key, a)?;
    }
    let names: HashSet<&str> = albums
        .values()
        .flatten()
        .map(|t| &t.artist_key[..])
        .collect();
    for (key, a) in artists {
        if !names.contains(&key[..]) {
            c.remove_artist(&a.id)?;
        }
    }
    for name in names {
        let known = c.artist_by_key(name)?;
        let mut a: Artist = known.unwrap_or_else(|| artist(&format!("new {name}"), name));
        a.album_count = c.album_count(&format!("{name}|"))?;
        c.put_artist(name, &a)?;
    }
    Ok(())
}

pub(super) fn in_one_change(store: &dyn Store) {
    let link = ShareLink {
        token: "s".into(),
        kind: ShareKind::Album,
        id: "disc 2".into(),
        title: "Debut".into(),
        created_at: 1,
        expires_at: None,
    };
    let mut c = store.change().unwrap();
    for t in batch() {
        c.put_track(&t).unwrap();
    }
    // an older Auris had one album per disc (#559), and one whose tracks left
    c.put_album("björk|debut, disc 1", &album("disc 1", "Björk", "Debut"))
        .unwrap();
    c.put_album("björk|debut", &album("whole", "Björk", "Debut"))
        .unwrap();
    c.put_album(
        "björk|debut, disc 2",
        &album("disc 2", "Björk", "Debut, Disc 2"),
    )
    .unwrap();
    c.put_album("abba|gold", &album("no tracks", "ABBA", "Gold"))
        .unwrap();
    c.put_artist("abba", &artist("no tracks", "ABBA")).unwrap();
    for id in ["disc 1", "no tracks", "disc 2", "whole"] {
        c.set_favorite(FavKind::Album, id, true).unwrap();
        c.set_pin(PinKind::Album, id, true).unwrap();
    }
    c.set_rating("disc 2", 4).unwrap();
    c.put_share(&link).unwrap();
    c.commit().unwrap();
    let before = store.view().unwrap().user_data().unwrap();

    // refused at the end: neither the index nor the user data moved
    let mut c = store.change().unwrap();
    regroup(&mut *c).unwrap();
    drop(c);
    let v = store.view().unwrap();
    same(&v.user_data().unwrap(), &before);
    assert_eq!(v.albums().unwrap().len(), 4);
    drop(v);

    let mut c = store.change().unwrap();
    regroup(&mut *c).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    let mut albums: Vec<_> = v.albums().unwrap();
    albums.sort_by(|a, b| a.0.cmp(&b.0));
    let albums: Vec<_> = albums
        .iter()
        .map(|(key, a)| (&key[..], &a.id[..], a.track_count))
        .collect();
    let expected = [
        ("björk|debut", "whole", 2),
        ("björk|post", "new björk|post", 1),
    ];
    assert_eq!(albums, expected);
    assert_eq!(v.favorites().unwrap().albums, ["whole", "no tracks"]);
    assert_eq!(v.pins().unwrap().albums, ["whole", "no tracks"]);
    assert_eq!(v.ratings().unwrap(), BTreeMap::from([("whole".into(), 4)]));
    assert_eq!(v.shares().unwrap()[0].id, "whole");
    let artists = v.artists().unwrap();
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0].1.album_count, 2);
}
