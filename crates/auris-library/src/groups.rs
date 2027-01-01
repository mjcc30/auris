//! Album and artist entries of the index. A scan adds them as it finds new
//! files, so that they show at once; `regroup` then makes them match the tracks,
//! also those that were played before the scan or whose tags changed (#939).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use auris_core::{
    Album, Artist, Favorites, MutexExt, Pins, Result, ShareKind, ShareLink, Track, contain,
};
use sled::Batch;

use crate::covers::CoverStore;
use crate::disk::Tree;
use crate::index::{album_key_of, merge_album_credits};
use crate::migrate::{COPY_FREE_BYTES, room};
use crate::relink::groups_without_tracks;
use crate::{
    Memos, TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_ARTIST_BY_KEY, TREE_ARTISTS, TREE_FAVS, TREE_PINS,
    TREE_RATINGS, TREE_RESTORED, TREE_SHARES, TREE_TRACKS, dec, enc, se,
};

/// Repairs the entries of an existing library in the background: a scan can
/// take hours on a NAS, and the first answer must not wait.
pub(crate) fn spawn(covers: &Arc<CoverStore>, memo: &Arc<Mutex<Memos>>) -> Result<()> {
    if covers.db.open_tree(TREE_TRACKS).map_err(se)?.is_empty() {
        return Ok(());
    }
    let (covers, memo) = (Arc::downgrade(covers), memo.clone());
    std::thread::spawn(move || {
        let Some(covers) = covers.upgrade() else {
            return;
        };
        // runs at each start: a panic that stopped Auris would come back (#1129)
        match contain(|| regroup(&covers, COPY_FREE_BYTES)).unwrap_or_else(Err) {
            Ok(0) => {}
            Ok(changes) => {
                *memo.lock_or_recover() = Memos::default();
                tracing::info!("library: {changes} album and artist entries repaired");
            }
            Err(e) => tracing::warn!("library: albums not repaired, next try at a scan: {e}"),
        }
    });
    Ok(())
}

/// Makes the album and artist entries match the tracks, and returns how many
/// records changed. Writes nothing if they match already, or if the disk has
/// less than `needed` free bytes: one write can destroy the index of a full
/// disk (#956).
pub(crate) fn regroup(store: &CoverStore, needed: u64) -> Result<usize> {
    let _grouping = store.grouping.lock_or_recover();
    let mut tracks = Vec::new();
    for entry in &store.db.open_tree(TREE_TRACKS).map_err(se)? {
        // not skipped: a disk that does not answer must not remove albums
        let (_, v) = entry.map_err(se)?;
        if let Ok(mut t) = dec::<Track>(&v) {
            t.lyrics = None;
            tracks.push(t);
        }
    }
    tracks.sort_unstable_by(|a, b| {
        (a.disc_number, a.track_number, &a.uri).cmp(&(b.disc_number, b.track_number, &b.uri))
    });

    let mut albums: Groups = HashMap::new();
    let mut artists: Groups = HashMap::new();
    for t in &tracks {
        albums.entry(&t.album_key).or_default().push(t);
        artists.entry(&t.artist_key).or_default().push(t);
    }
    let artist_key = |a: &Artist| a.name.to_lowercase();
    let view = store.store.view()?;
    let (restored, no_longer) = groups_without_tracks(&*view, |album, artist| {
        album.is_some_and(|a| albums.contains_key(&album_key_of(a)[..]))
            || artist.is_some_and(|a| artists.contains_key(&artist_key(a)[..]))
    })?;
    drop(view);
    let ([album_entries, album_keys], moved) = plan(
        store,
        [TREE_ALBUMS, TREE_ALBUM_BY_KEY],
        &albums,
        &restored,
        |old, on| {
            let a = album_of(old, on);
            (a.id.clone(), a)
        },
        album_key_of,
    )?;
    // the key of an artist never changed: none is replaced by another
    let ([artist_entries, artist_keys], _) = plan(
        store,
        [TREE_ARTISTS, TREE_ARTIST_BY_KEY],
        &artists,
        &restored,
        |old, by| {
            let a = artist_of(old, by);
            (a.id.clone(), a)
        },
        artist_key,
    )?;
    let mut found = Changes {
        tree: store.db.open_tree(TREE_RESTORED).map_err(se)?,
        batch: Batch::default(),
        count: no_longer.len(),
    };
    no_longer
        .iter()
        .for_each(|id| found.batch.remove(id.as_bytes()));

    let _keeping = store.keeping.lock_or_recover();
    let changes = [
        // first: once an entry is gone, nothing tells which one replaced it
        rewrite(store, TREE_FAVS, |f: &mut Favorites| {
            follow(&mut f.albums, &moved)
        })?,
        rewrite(store, TREE_PINS, |p: &mut Pins| {
            follow(&mut p.albums, &moved)
        })?,
        rewrite(store, TREE_SHARES, |s: &mut ShareLink| {
            let new = moved.get(&s.id).filter(|_| s.kind == ShareKind::Album);
            new.map(|id| s.id.clone_from(id)).is_some()
        })?,
        rekey(store, TREE_RATINGS, &moved)?,
        album_entries,
        album_keys,
        artist_entries,
        artist_keys,
        found,
    ];
    let count = changes.iter().map(|c| c.count).sum();
    if count > 0 {
        room(store.db.free_bytes(), needed)?;
        for c in changes {
            c.tree.apply_batch(c.batch).map_err(se)?;
        }
    }
    Ok(count)
}

/// Tracks by album key or by artist key.
type Groups<'a> = HashMap<&'a str, Vec<&'a Track>>;

struct Changes {
    tree: Tree,
    batch: Batch,
    count: usize,
}

/// Id of a removed entry -> id of the one that has its tracks now.
type Moved = HashMap<String, String>;

/// Replaces the ids of `moved` in a list, each kept once. False if none is there.
fn follow(ids: &mut Vec<String>, moved: &Moved) -> bool {
    if !ids.iter().any(|id| moved.contains_key(id)) {
        return false;
    }
    let mut seen = HashSet::new();
    *ids = std::mem::take(ids)
        .into_iter()
        .map(|id| moved.get(&id).cloned().unwrap_or(id))
        .filter(|id| seen.insert(id.clone()))
        .collect();
    true
}

/// What to write for a tree whose keys are ids, to move the records of `moved`
/// ids; the record the new id already has wins.
fn rekey(store: &CoverStore, tree: &str, moved: &Moved) -> Result<Changes> {
    let tree = store.db.open_tree(tree).map_err(se)?;
    let (mut batch, mut count) = (Batch::default(), 0);
    let mut taken = HashSet::new();
    for (old, new) in moved {
        let Some(record) = tree.get(old).map_err(se)? else {
            continue;
        };
        if !tree.contains_key(new).map_err(se)? && taken.insert(new) {
            batch.insert(new.as_bytes(), record);
        }
        batch.remove(old.as_bytes());
        count += 1;
    }
    Ok(Changes { tree, batch, count })
}

/// What to write for the records of a tree that `edit` changes.
fn rewrite<T: serde::Serialize + serde::de::DeserializeOwned>(
    store: &CoverStore,
    tree: &str,
    edit: impl Fn(&mut T) -> bool,
) -> Result<Changes> {
    let tree = store.db.open_tree(tree).map_err(se)?;
    let (mut batch, mut count) = (Batch::default(), 0);
    for entry in &tree {
        let (key, v) = entry.map_err(se)?;
        if let Ok(mut record) = dec::<T>(&v)
            && edit(&mut record)
        {
            batch.insert(key, enc(&record)?);
            count += 1;
        }
    }
    Ok(Changes { tree, batch, count })
}

/// What to write so that the first tree has one entry per group, and the second
/// one its id by key. `make` gives the entry of a group from the stored one. The
/// entries `restored` stay, though no track has their key.
fn plan<T: serde::Serialize + serde::de::DeserializeOwned>(
    store: &CoverStore,
    trees: [&str; 2],
    groups: &Groups,
    restored: &HashSet<String>,
    make: impl Fn(Option<T>, &[&Track]) -> (String, T),
    key_of: impl Fn(&T) -> String,
) -> Result<([Changes; 2], Moved)> {
    let [by_id, by_key] = trees.map(|t| store.db.open_tree(t).map_err(se));
    let (by_id, by_key) = (by_id?, by_key?);
    // an entry whose key no track has any more can be the one of a group under
    // the key of an older Auris (#559)
    let (mut own, mut left) = (HashMap::new(), HashMap::new());
    let (mut entries, mut ids) = (HashMap::new(), HashMap::new());
    for entry in &by_key {
        let (key, id) = entry.map_err(se)?;
        let Some(v) = by_id.get(dec::<String>(&id)?).map_err(se)? else {
            continue;
        };
        let Ok(old) = dec::<T>(&v) else { continue };
        if restored.contains(&dec::<String>(&id)?) {
            ids.insert(key.to_vec(), id.to_vec());
            entries.insert(dec::<String>(&id)?.into_bytes(), v.to_vec());
            continue;
        }
        let key = String::from_utf8_lossy(&key).into_owned();
        if groups.contains_key(&key[..]) {
            own.insert(key, old);
        } else {
            left.entry(key_of(&old)).or_insert(old);
        }
    }
    for (key, tracks) in groups {
        let old = own.remove(*key).or_else(|| left.remove(*key));
        let (id, new) = make(old, tracks);
        ids.insert(key.as_bytes().to_vec(), enc(&id)?);
        entries.insert(id.into_bytes(), enc(&new)?);
    }
    let mut moved = Moved::new();
    for entry in &by_id {
        let (id, v) = entry.map_err(se)?;
        if entries.contains_key(&id[..]) {
            continue;
        }
        if let Ok(old) = dec::<T>(&v)
            && let Some(new) = ids.get(key_of(&old).as_bytes())
        {
            moved.insert(String::from_utf8_lossy(&id).into_owned(), dec(new)?);
        }
    }
    Ok(([changes(by_id, entries)?, changes(by_key, ids)?], moved))
}

/// What to write so that `tree` holds `wanted` and nothing else.
fn changes(tree: Tree, mut wanted: HashMap<Vec<u8>, Vec<u8>>) -> Result<Changes> {
    let (mut batch, mut count) = (Batch::default(), 0);
    for entry in &tree {
        let (key, value) = entry.map_err(se)?;
        match wanted.remove(&key[..]) {
            Some(new) if value == new => continue,
            Some(new) => batch.insert(key, new),
            None => batch.remove(key),
        }
        count += 1;
    }
    count += wanted.len();
    for (key, new) in wanted {
        batch.insert(key, new);
    }
    Ok(Changes { tree, batch, count })
}

fn album_of(old: Option<Album>, tracks: &[&Track]) -> Album {
    let id = old.as_ref().map_or_else(new_id, |a| a.id.clone());
    // the names and the year of the entry are those of its tracks, unless their
    // tags changed since; a filled year can be that of another spelling
    let current = |a: &Album| {
        let names = |t: &&Track| (&t.album, &t.album_artist) == (&a.title, &a.artist);
        tracks.iter().any(names) && tracks.iter().any(|t| t.year == a.year)
    };
    let mut a = old.filter(current).unwrap_or_else(|| Album {
        id,
        title: tracks[0].album.clone(),
        artist: tracks[0].album_artist.clone(),
        year: None,
        cover_track_id: None,
        track_count: 0,
        duration_secs: 0.0,
        label: None,
        publisher: None,
        copyright: None,
    });
    // a new entry takes the year of all its tracks, never of the first one
    // (#1021, #1033); an entry that has a year keeps it
    a.year = a.year.or_else(|| year_of(tracks));
    a.track_count = tracks.len();
    a.duration_secs = tracks.iter().filter_map(|t| t.duration_secs).sum();
    a.cover_track_id = cover_of(a.cover_track_id, tracks);
    for t in tracks {
        merge_album_credits(&mut a, t);
    }
    a
}

/// The most frequent year of the dated tracks, on a tie the most recent.
fn year_of(tracks: &[&Track]) -> Option<u32> {
    let mut counts = HashMap::new();
    for year in tracks.iter().filter_map(|t| t.year) {
        *counts.entry(year).or_insert(0usize) += 1;
    }
    let best = counts.into_iter().max_by_key(|&(year, n)| (n, year));
    best.map(|(year, _)| year)
}

fn artist_of(old: Option<Artist>, tracks: &[&Track]) -> Artist {
    let id = old.as_ref().map_or_else(new_id, |a| a.id.clone());
    let current = |a: &Artist| tracks.iter().any(|t| t.album_artist == a.name);
    let mut a = old.filter(current).unwrap_or_else(|| Artist {
        id,
        name: tracks[0].album_artist.clone(),
        album_count: 0,
        cover_track_id: None,
    });
    let albums: HashSet<_> = tracks.iter().map(|t| &t.album_key).collect();
    a.album_count = albums.len();
    a.cover_track_id = cover_of(a.cover_track_id, tracks);
    a
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The track whose picture stands for a group: the same as before if it still
/// has one.
fn cover_of(old: Option<String>, tracks: &[&Track]) -> Option<String> {
    let mut with_cover = tracks.iter().filter(|t| t.has_cover).map(|t| &t.id);
    let first = with_cover.clone().next();
    with_cover
        .find(|id| Some(*id) == old.as_ref())
        .or(first)
        .cloned()
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod tests;
