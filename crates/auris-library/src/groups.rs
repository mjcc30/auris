//! Album and artist entries of the index. A scan adds them as it finds new
//! files, so that they show at once; `regroup` then makes them match the tracks,
//! also those that were played before the scan or whose tags changed (#939).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use auris_core::{
    Album, Artist, AurisError, FavKind, MutexExt, PinKind, Result, ShareKind, Track, contain,
};
use auris_store::{Change, Store, View};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Memos;
use crate::covers::CoverStore;
use crate::index::{album_key_of, merge_album_credits};
use crate::relink::groups_without_tracks;
use crate::store::change;

/// Free disk space without which a start repairs nothing: a library of 16,000
/// tracks fits in it several times.
const REPAIR_FREE_BYTES: u64 = 512_000_000;

/// Repairs the entries of an existing library in the background: a scan can
/// take hours on a NAS, and the first answer must not wait.
pub(crate) fn spawn(covers: &Arc<CoverStore>, memo: &Arc<Mutex<Memos>>) -> Result<()> {
    if covers.store.long_view()?.track_count()? == 0 {
        return Ok(());
    }
    let (covers, memo) = (Arc::downgrade(covers), memo.clone());
    std::thread::spawn(move || {
        let Some(covers) = covers.upgrade() else {
            return;
        };
        // runs at each start: a panic that stopped Auris would come back (#1129)
        match contain(|| regroup(&*covers.store, REPAIR_FREE_BYTES)).unwrap_or_else(Err) {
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
/// less than `needed` free bytes.
pub(crate) fn regroup(store: &dyn Store, needed: u64) -> Result<usize> {
    // first without a change: the others would wait for it, often for nothing
    let plan = Plan::of(&*store.long_view()?)?;
    if plan.count() == 0 {
        return Ok(0);
    }
    drop(plan);
    store.check_room(needed)?;
    change(store, regroup_in)
}

/// `regroup`, as a part of a change.
pub(crate) fn regroup_in(c: &mut dyn Change) -> Result<usize> {
    let plan = Plan::of(c)?;
    let followed = follow(c, &plan.albums.moved)?;
    for id in &plan.albums.removed {
        c.remove_album(id)?;
    }
    for (key, album) in &plan.albums.put {
        c.put_album(key, album)?;
    }
    for id in &plan.artists.removed {
        c.remove_artist(id)?;
    }
    for (key, artist) in &plan.artists.put {
        c.put_artist(key, artist)?;
    }
    for id in &plan.no_longer {
        c.set_restored(id, false)?;
    }
    Ok(followed + plan.count())
}

/// Tracks by album key or by artist key.
type Groups<'a> = HashMap<&'a str, Vec<&'a Track>>;
/// Id of a removed entry -> id of the one that has its tracks now.
type Moved = BTreeMap<String, String>;

/// What to write so that the entries match the tracks.
#[derive(Default)]
struct Plan {
    albums: Entries<Album>,
    artists: Entries<Artist>,
    /// Restored entries that have their music again, or that nothing names.
    no_longer: Vec<String>,
}

struct Entries<T> {
    /// By key.
    put: Vec<(String, T)>,
    removed: Vec<String>,
    moved: Moved,
    /// Entries and keys that change.
    count: usize,
}

impl<T> Default for Entries<T> {
    fn default() -> Self {
        Entries {
            put: Vec::new(),
            removed: Vec::new(),
            moved: Moved::new(),
            count: 0,
        }
    }
}

impl Plan {
    fn of(view: &dyn View) -> Result<Plan> {
        // a change can have met some before, and removed them
        let before = view.damaged();
        let mut tracks = Vec::new();
        view.each_track(&mut |mut t| {
            t.lyrics = None;
            tracks.push(t);
        })?;
        tracks.sort_unstable_by(|a, b| {
            (a.disc_number, a.track_number, &a.uri).cmp(&(b.disc_number, b.track_number, &b.uri))
        });
        let mut albums: Groups = HashMap::new();
        let mut artists: Groups = HashMap::new();
        for t in &tracks {
            albums.entry(&t.album_key).or_default().push(t);
            artists.entry(&t.artist_key).or_default().push(t);
        }
        let (restored, no_longer) = groups_without_tracks(view, |album, artist| {
            album.is_some_and(|a| albums.contains_key(&a.key()[..]))
                || artist.is_some_and(|a| artists.contains_key(&a.key()[..]))
        })?;
        // not for a damaged entry: it is made again from its tracks
        let damaged = view.damaged() - before;
        if damaged > 0 {
            tracing::warn!("library: albums left as they are, {damaged} records are damaged");
            return Ok(Plan::default());
        }
        Ok(Plan {
            albums: plan(view.albums()?, &albums, &restored, album_of)?,
            artists: plan(view.artists()?, &artists, &restored, artist_of)?,
            no_longer,
        })
    }

    fn count(&self) -> usize {
        self.albums.count + self.artists.count + self.no_longer.len()
    }
}

trait Entry: Clone + Serialize + DeserializeOwned {
    fn id(&self) -> &str;
    /// The one Auris gives it today: it can be stored under an older one.
    fn key(&self) -> String;
}

impl Entry for Album {
    fn id(&self) -> &str {
        &self.id
    }

    fn key(&self) -> String {
        album_key_of(self)
    }
}

impl Entry for Artist {
    fn id(&self) -> &str {
        &self.id
    }

    fn key(&self) -> String {
        self.name.to_lowercase()
    }
}

/// What to write so that there is one entry per group. `make` gives the entry of
/// a group from the stored one. The entries `restored` stay, though no track has
/// their key.
fn plan<T: Entry>(
    mut stored: Vec<(String, T)>,
    groups: &Groups,
    restored: &HashSet<String>,
    make: impl Fn(Option<T>, &[&Track]) -> T,
) -> Result<Entries<T>> {
    // an entry without a key comes under its own id: last, for what the others leave
    let has_key = |key: &str, entry: &T| key != entry.id();
    stored.sort_by(|(a, x), (b, y)| (!has_key(a, x), a).cmp(&(!has_key(b, y), b)));
    // an entry whose key no track has any more can be the one of a group under
    // the key of an older Auris (#559)
    let (mut own, mut left) = (HashMap::new(), HashMap::new());
    let mut ids: HashMap<String, String> = HashMap::new();
    for (key, old) in &stored {
        if restored.contains(old.id()) {
            ids.insert(key.clone(), old.id().into());
        } else if groups.contains_key(&key[..]) {
            own.insert(&key[..], (key, old));
        } else {
            left.entry(old.key()).or_insert((key, old));
        }
    }
    let mut entries = Entries::default();
    let mut kept: HashSet<String> = restored.clone();
    for (key, tracks) in groups {
        let old = own.remove(key).or_else(|| left.remove(*key));
        let new = make(old.map(|(_, old)| old.clone()), tracks);
        let count = match old {
            None => 2,
            Some((old_key, old)) => {
                let moved = match old_key == key {
                    true => 0,
                    false => 1 + usize::from(has_key(old_key, old)),
                };
                moved + usize::from(!same(old, &new)?)
            }
        };
        ids.insert(key.to_string(), new.id().into());
        kept.insert(new.id().into());
        if count > 0 {
            entries.put.push((key.to_string(), new));
        }
        entries.count += count;
    }
    for (key, old) in &stored {
        if kept.contains(old.id()) {
            continue;
        }
        entries.count += 1 + usize::from(has_key(key, old));
        entries.removed.push(old.id().into());
        if let Some(new) = ids.get(&old.key()) {
            entries.moved.insert(old.id().into(), new.clone());
        }
    }
    Ok(entries)
}

/// Whether `new` would be stored as what `old` was read from. A length in seconds
/// is not always read back to its last digit.
fn same<T: Entry>(old: &T, new: &T) -> Result<bool> {
    let json = |entry: &T| serde_json::to_vec(entry);
    let read = || {
        let new: T = serde_json::from_slice(&json(new)?)?;
        Ok::<_, serde_json::Error>(json(old)? == json(&new)?)
    };
    read().map_err(|e| AurisError::Storage(e.to_string()))
}

/// What the user has on an entry goes to the one that has its tracks now.
/// Returns how many records changed.
fn follow(c: &mut dyn Change, moved: &Moved) -> Result<usize> {
    if moved.is_empty() {
        return Ok(0);
    }
    let mut count = 0;
    let favorites = c.favorites()?.albums;
    if let Some(new) = renamed(&favorites, moved) {
        // all of them: each keeps its place
        for id in &favorites {
            c.set_favorite(FavKind::Album, id, false)?;
        }
        for id in &new {
            c.set_favorite(FavKind::Album, id, true)?;
        }
        count += 1;
    }
    let pins = c.pins()?.albums;
    if let Some(new) = renamed(&pins, moved) {
        for id in &pins {
            c.set_pin(PinKind::Album, id, false)?;
        }
        for id in &new {
            c.set_pin(PinKind::Album, id, true)?;
        }
        count += 1;
    }
    for mut share in c.shares()? {
        if let Some(new) = moved.get(&share.id)
            && share.kind == ShareKind::Album
        {
            share.id.clone_from(new);
            c.put_share(&share)?;
            count += 1;
        }
    }
    let mut ratings = c.ratings()?;
    for (old, new) in moved {
        if let Some(rating) = ratings.remove(old) {
            // the one the new id already has wins
            if !ratings.contains_key(new) {
                c.set_rating(new, rating)?;
                ratings.insert(new.clone(), rating);
            }
            c.set_rating(old, 0)?;
            count += 1;
        }
    }
    Ok(count)
}

/// The list with the ids of `moved` replaced, each kept once. `None` if it has
/// none of them.
fn renamed(ids: &[String], moved: &Moved) -> Option<Vec<String>> {
    if !ids.iter().any(|id| moved.contains_key(id)) {
        return None;
    }
    let mut seen = HashSet::new();
    let new = ids.iter().map(|id| moved.get(id).unwrap_or(id).clone());
    Some(new.filter(|id| seen.insert(id.clone())).collect())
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
