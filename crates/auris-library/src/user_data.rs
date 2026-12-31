//! All the user data in one value, read or replaced at once (#1165). This is
//! what `Store::user_data` and `Store::replace_all` of `auris-store` do: they
//! take the place of `read`, `with_records` and `replace_all` (#1166).

use std::collections::{BTreeMap, HashMap};
use std::sync::MutexGuard;

use auris_core::{MutexExt, Result, UserData};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::covers::CoverStore;
use crate::disk::{MIN_FREE_BYTES, Record, Records, waiting};
use crate::index::album_key_of;
use crate::match_overrides::TREE_MATCH_OVERRIDES;
use crate::migrate::room;
use crate::{
    TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_APP_QUEUE, TREE_ARTIST_BY_KEY, TREE_ARTISTS,
    TREE_BOOKMARKS, TREE_BY_URI, TREE_FAVS, TREE_HISTORY, TREE_PINS, TREE_PLAYLISTS, TREE_RATINGS,
    TREE_SHARES, TREE_SKIPS, TREE_TRACKS, dec, enc, se,
};

/// Key of the record of a tree that has only one.
const ONLY: &str = "all";

/// Held while all the user data is read or replaced; after `grouping`, if both
/// are needed.
pub(crate) fn hold(store: &CoverStore) -> [MutexGuard<'_, ()>; 4] {
    let locks = [
        &store.keeping,
        &store.history_writing,
        &store.skips_writing,
        &*store.choices_writing,
    ];
    waiting(|| locks.map(|lock| lock.lock_or_recover()))
}

/// The user data, without the records it names. A damaged one is left out, as
/// everywhere else.
pub(crate) fn read(store: &CoverStore) -> Result<UserData> {
    fn only<T: DeserializeOwned + Default>(store: &CoverStore, tree: &str) -> Result<T> {
        let tree = store.db.open_tree(tree).map_err(se)?;
        let record = tree.get(ONLY).map_err(se)?;
        Ok(record.and_then(|v| dec(&v).ok()).unwrap_or_default())
    }
    fn each<T>(
        store: &CoverStore,
        tree: &str,
        read: impl Fn(&[u8], &[u8]) -> Option<T>,
    ) -> Result<Vec<T>> {
        let mut all = Vec::new();
        for entry in &store.db.open_tree(tree).map_err(se)? {
            let (key, value) = entry.map_err(se)?;
            all.extend(read(&key, &value));
        }
        Ok(all)
    }
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).ok();
    let ratings = each(store, TREE_RATINGS, |id, v| Some((text(id)?, *v.first()?)))?;
    let choices = each(store, TREE_MATCH_OVERRIDES, |key, uri| {
        Some((text(key)?, text(uri)?))
    })?;
    Ok(UserData {
        favorites: only(store, TREE_FAVS)?,
        pins: only(store, TREE_PINS)?,
        playlists: each(store, TREE_PLAYLISTS, |_, v| dec(v).ok())?,
        history: only(store, TREE_HISTORY)?,
        skips: only(store, TREE_SKIPS)?,
        ratings: ratings.into_iter().collect(),
        bookmarks: each(store, TREE_BOOKMARKS, |_, v| dec(v).ok())?,
        app_queue: only(store, TREE_APP_QUEUE)?,
        shares: each(store, TREE_SHARES, |_, v| dec(v).ok())?,
        match_choices: choices.into_iter().collect(),
        ..Default::default()
    })
}

/// Adds the records the user data names. Without the lyrics: they are large, and
/// a scan reads them again.
pub(crate) fn with_records(store: &CoverStore, mut data: UserData) -> Result<UserData> {
    fn records<T: DeserializeOwned>(
        store: &CoverStore,
        tree: &str,
        ids: &[&str],
    ) -> Result<Vec<T>> {
        let tree = store.db.open_tree(tree).map_err(se)?;
        let mut all = Vec::new();
        for id in ids {
            let record = tree.get(id).map_err(se)?;
            all.extend(record.and_then(|v| dec::<T>(&v).ok()));
        }
        Ok(all)
    }
    let ids: Vec<&str> = data.named_ids().into_iter().collect();
    let mut tracks: Vec<auris_core::Track> = records(store, TREE_TRACKS, &ids)?;
    let albums: Vec<auris_core::Album> = records(store, TREE_ALBUMS, &ids)?;
    let artists: Vec<auris_core::Artist> = records(store, TREE_ARTISTS, &ids)?;
    tracks.iter_mut().for_each(|t| t.lyrics = None);
    data.tracks = tracks;
    data.albums = albums.into_iter().map(|a| (album_key_of(&a), a)).collect();
    let keyed = |a: auris_core::Artist| (a.name.to_lowercase(), a);
    data.artists = artists.into_iter().map(keyed).collect();
    Ok(data)
}

/// Replaces all the user data and, with `also`, whatever else belongs to the
/// same change: all of it or nothing, also after a crash. A record it names is
/// put in the index, unless the index has one with this id. The caller holds
/// `grouping`, then `hold`, from the reading of what it writes.
pub(crate) fn replace_all(store: &CoverStore, data: &UserData, also: Records) -> Result<()> {
    fn only<T: Serialize>(record: Option<&T>) -> Result<BTreeMap<Vec<u8>, Vec<u8>>> {
        let record = record.map(|r| Ok((ONLY.into(), enc(r)?)));
        record.into_iter().collect()
    }
    fn each<T: Serialize>(
        records: &[T],
        key: impl Fn(&T) -> &String,
    ) -> Result<BTreeMap<Vec<u8>, Vec<u8>>> {
        let record = |r| Ok((key(r).clone().into_bytes(), enc(r)?));
        records.iter().map(record).collect()
    }
    let ratings = data.ratings.iter().filter(|(_, rating)| **rating > 0);
    let ratings = ratings.map(|(id, rating)| (id.clone().into(), vec![(*rating).min(5)]));
    let choices = data.match_choices.iter();
    let choices = choices.map(|(key, uri)| (key.clone().into(), uri.clone().into()));

    let mut all = also;
    for (tree, wanted) in [
        (TREE_FAVS, only(Some(&data.favorites))?),
        (TREE_PINS, only(Some(&data.pins))?),
        (TREE_HISTORY, only(Some(&data.history))?),
        (TREE_SKIPS, only(Some(&data.skips))?),
        (TREE_APP_QUEUE, only(data.app_queue.as_ref())?),
        (TREE_PLAYLISTS, each(&data.playlists, |p| &p.id)?),
        (TREE_SHARES, each(&data.shares, |s| &s.token)?),
        (TREE_BOOKMARKS, each(&data.bookmarks, |b| &b.track_id)?),
        (TREE_RATINGS, ratings.collect()),
        (TREE_MATCH_OVERRIDES, choices.collect()),
    ] {
        all.entry(tree)
            .or_default()
            .extend(replaced(store, tree, wanted)?);
    }
    let tracks = data.tracks.iter().map(|t| (&t.id, &t.uri, t));
    add_missing(store, [TREE_TRACKS, TREE_BY_URI], tracks, &mut all)?;
    let albums = data.albums.iter().map(|(key, a)| (&a.id, key, a));
    add_missing(store, [TREE_ALBUMS, TREE_ALBUM_BY_KEY], albums, &mut all)?;
    let artists = data.artists.iter().map(|(key, a)| (&a.id, key, a));
    add_missing(store, [TREE_ARTISTS, TREE_ARTIST_BY_KEY], artists, &mut all)?;

    let records = all.values().flatten();
    let size: usize = records
        .map(|(k, v)| k.len() + v.as_ref().map_or(0, Vec::len))
        .sum();
    // sled writes a page again each time a few of its records change
    room(store.db.free_bytes(), MIN_FREE_BYTES + 10 * size as u64)?;
    store.db.save_all(all)
}

/// What to write so that `tree` holds `wanted` and nothing else.
fn replaced(
    store: &CoverStore,
    tree: &str,
    mut wanted: BTreeMap<Vec<u8>, Vec<u8>>,
) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    for entry in &store.db.open_tree(tree).map_err(se)? {
        let (key, value) = entry.map_err(se)?;
        match wanted.remove(&key[..]) {
            Some(new) if value == new => {}
            new => records.push((key.to_vec(), new)),
        }
    }
    records.extend(wanted.into_iter().map(|(key, new)| (key, Some(new))));
    Ok(records)
}

/// Puts the records (id, key, record) that the first tree does not have. The
/// second one gives the id of a key, which has one record: another one that had
/// it is removed.
fn add_missing<'a, T: Serialize + 'a>(
    store: &CoverStore,
    names: [&'static str; 2],
    records: impl Iterator<Item = (&'a String, &'a String, &'a T)>,
    all: &mut Records,
) -> Result<()> {
    let [by_id, by_key] = names.map(|name| store.db.open_tree(name).map_err(se));
    let (by_id, by_key) = (by_id?, by_key?);
    let mut new: BTreeMap<&str, Option<Vec<u8>>> = BTreeMap::new();
    let mut ids: HashMap<&str, &str> = HashMap::new();
    let mut taken = Vec::new();
    for (id, key, record) in records {
        if new.contains_key(&id[..]) || by_id.contains_key(id).map_err(se)? {
            continue;
        }
        if let Some(other) = ids.insert(key, id) {
            new.insert(other, None);
        } else if let Some(other) = by_key.get(key).map_err(se)? {
            taken.push((dec::<String>(&other)?.into_bytes(), None));
        }
        new.insert(id, Some(enc(record)?));
    }
    let new = new.into_iter().map(|(id, record)| (id.into(), record));
    let into = all.entry(names[0]).or_default();
    into.extend(taken);
    into.extend(new);
    let into = all.entry(names[1]).or_default();
    for (key, id) in ids {
        into.push((key.into(), Some(enc(&id)?)));
    }
    Ok(())
}
