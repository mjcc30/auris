//! Writes the content of one store in another: first what the user made, then the
//! index, some records at a time.
//!
//! What an old library can have, and a store of today cannot:
//! - several records for one address, as Auris 0.9 left them: the one that the
//!   address leads to stays, and what named another one names it;
//! - a record that cannot be read: its id stays, with its address or its key, so
//!   that the next scan makes it again under the id the user data names.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

use auris_core::{Album, Artist, Track, UserData};

use super::{KeepPicture, at};
use crate::sled::SledStore;
use crate::sqlite::SqliteStore;
use crate::{Change, Digest, Kept, Lost, OldPictures, RecordKind, Result, Store, StoreError, View};

/// Records per change.
const SOME: usize = 1000;

/// What the new library must have.
pub(super) struct Content {
    tracks: usize,
    albums: usize,
    artists: usize,
    covers: usize,
    bios: usize,
    loudness: usize,
    unread_depths: Option<usize>,
    restored: usize,
    unread_sources: usize,
    user: serde_json::Value,
    /// Tracks of the count whose record is lost.
    lost: usize,
    /// For the log: records left out, as their address has another one.
    doubles: usize,
    /// For the log: records, or parts of a list, that could not be read.
    damaged: usize,
}

impl fmt::Display for Content {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{} tracks, {} albums, {} artists",
            self.tracks, self.albums, self.artists
        )?;
        if self.doubles > 0 {
            write!(f, ", {} double records merged", self.doubles)?;
        }
        Ok(())
    }
}

impl Content {
    /// Compares it with what `store` gives back.
    pub(super) fn check(&self, store: &SqliteStore) -> Result<()> {
        let v = store.long_view()?;
        let (mut tracks, mut covers, mut bios, mut loudness) = (0, 0, 0, 0);
        v.each_track(&mut |_| tracks += 1)?;
        v.each_kept(&mut |kept| match kept {
            Kept::Cover(..) => covers += 1,
            Kept::Bio(..) => bios += 1,
            Kept::Loudness(..) => loudness += 1,
        })?;
        for (what, found, wanted) in [
            ("tracks", tracks + v.damaged(), self.tracks),
            ("lost tracks", v.damaged(), self.lost),
            ("albums", v.albums()?.len(), self.albums),
            ("artists", v.artists()?.len(), self.artists),
            ("covers", covers, self.covers),
            ("biographies", bios, self.bios),
            ("loudness", loudness, self.loudness),
            ("restored", v.restored()?.len(), self.restored),
            ("sources", v.unread_sources()?.len(), self.unread_sources),
        ] {
            if found != wanted {
                return Err(different(&format!("{found} {what}, not {wanted}")));
            }
        }
        if v.unread_depths()?.map(|ids| ids.len()) != self.unread_depths {
            return Err(different("depths to read"));
        }
        if json(&v.user_lists()?)? != self.user {
            return Err(different("user data"));
        }
        Ok(())
    }
}

fn different(what: &str) -> StoreError {
    StoreError::Io(format!("the new library is not the old one: {what}"))
}

/// As it is read back: a number can lose its last digit.
fn json(data: &UserData) -> Result<serde_json::Value> {
    let text = serde_json::to_string(data);
    let value = text.and_then(|text| serde_json::from_str::<UserData>(&text));
    let value = value.and_then(serde_json::to_value);
    value.map_err(|e| StoreError::Io(e.to_string()))
}

/// Changes of a store, a few records in each.
struct Writer<'a> {
    store: &'a dyn Store,
    change: Option<Box<dyn Change + 'a>>,
    records: usize,
}

impl Writer<'_> {
    fn write<T>(&mut self, write: impl FnOnce(&mut dyn Change) -> Result<T>) -> Result<T> {
        let mut change = match self.change.take() {
            Some(change) => change,
            None => self.store.change()?,
        };
        let written = write(&mut *change)?;
        self.change = Some(change);
        self.records += 1;
        if self.records.is_multiple_of(SOME) {
            self.end()?;
            at("batch");
        }
        Ok(written)
    }

    fn end(&mut self) -> Result<()> {
        self.change.take().map_or(Ok(()), Change::commit)
    }
}

/// `f` for every track, until it fails.
fn each_track(v: &dyn View, mut f: impl FnMut(Track) -> Result<()>) -> Result<()> {
    let mut done = Ok(());
    v.each_track(&mut |t| {
        if done.is_ok() {
            done = f(t);
        }
    })?;
    done
}

/// The ids of the old library.
#[derive(Default)]
struct Ids {
    /// Id of a double -> id of the track of its address.
    renamed: HashMap<String, String>,
    /// Id of an address whose own record is lost -> id of the double that
    /// replaces it.
    instead: HashMap<String, String>,
    tracks: usize,
}

impl Ids {
    fn of(v: &dyn View) -> Result<Self> {
        let mut ids = Ids::default();
        // for the addresses that lead nowhere
        let mut first: HashMap<String, String> = HashMap::new();
        each_track(v, |t| {
            ids.tracks += 1;
            let (known, readable) = match known(v.track_id(&t.uri))? {
                Some(id) if id == t.id => return Ok(()),
                Some(id) => match known(v.track(&id))? {
                    Some(other) if other.uri != t.uri => (None, true),
                    other => (Some(id), other.is_some()),
                },
                None => (None, true),
            };
            let id = known.unwrap_or_else(|| {
                let first = first.entry(t.uri.clone());
                first.or_insert_with(|| t.id.clone()).clone()
            });
            if !readable {
                ids.instead
                    .entry(id.clone())
                    .or_insert_with(|| t.id.clone());
            }
            if id != t.id {
                ids.renamed.insert(t.id, id);
            }
            Ok(())
        })?;
        Ok(ids)
    }

    fn now(&self, id: String) -> String {
        self.renamed.get(&id).cloned().unwrap_or(id)
    }
}

/// A damaged record is none.
fn known<T>(found: Result<Option<T>>) -> Result<Option<T>> {
    match found {
        Err(StoreError::Damaged(_)) => Ok(None),
        found => found,
    }
}

pub(super) fn fill(from: &SledStore, to: &SqliteStore, keep: KeepPicture) -> Result<Content> {
    let mut pictures = old_pictures(from, keep)?;
    let v = &*from.long_view()?;
    let ids = Ids::of(v)?;
    let user = user_data(v, &ids)?;
    let damaged_lists = v.damaged();
    let named: HashSet<&str> = user.named_ids().into_iter().collect();
    let lost = v.lost()?;
    let has_user_data = json(&user)? != json(&UserData::default())?;
    if ids.tracks == 0 && !has_user_data && v.damaged() + lost.len() > 0 {
        return Err(StoreError::Damaged("nothing in it can be read".into()));
    }
    let mut out = Writer {
        store: to,
        change: None,
        records: 0,
    };
    out.write(|c| c.replace_all(&user))?;
    out.end()?;
    at("user data");

    // tracks, and the groups whose own record is lost
    let mut groups = Groups::of(&lost);
    let mut tracks = 0;
    each_track(v, |mut t| {
        if let Ok(Some(picture)) = from.picture(&t.id) {
            pictures.insert(t.id.clone(), keep(&picture)?);
        }
        if let Some(id) = ids.renamed.get(&t.id) {
            if ids.instead.get(id) != Some(&t.id) {
                return Ok(());
            }
            t.id.clone_from(id);
        }
        groups.add(&t);
        tracks += 1;
        out.write(|c| c.put_track(&t))
    })?;
    let mut kept_ids = HashSet::new();
    for l in lost.iter().filter(|l| l.kind == RecordKind::Track) {
        let wanted = l.damaged || named.contains(&l.id[..]);
        if wanted && !ids.instead.contains_key(&l.id) && kept_ids.insert(&l.id) {
            out.write(|c| c.keep_track_id(&l.key, &l.id))?;
        }
    }
    at("tracks");

    let mut albums = v.albums()?;
    albums.extend(groups.albums(&named));
    for (key, album) in &mut albums {
        album.cover_track_id = album.cover_track_id.take().map(|id| ids.now(id));
        out.write(|c| c.put_album(key, album))?;
    }
    let mut artists = v.artists()?;
    artists.extend(groups.artists(&named));
    for (key, artist) in &mut artists {
        artist.cover_track_id = artist.cover_track_id.take().map(|id| ids.now(id));
        out.write(|c| c.put_artist(key, artist))?;
    }
    at("groups");

    let (covers, bios, loudness) = kept_about(v, &ids, &pictures, &mut out)?;
    let unread = v.unread_depths()?.map(|list| {
        let list: BTreeSet<String> = list.into_iter().map(|id| ids.now(id)).collect();
        list.into_iter().collect::<Vec<_>>()
    });
    if let Some(unread) = &unread {
        out.write(|c| c.list_unread_depths(unread))?;
    }
    let restored: HashSet<_> = v.restored()?.into_iter().map(|id| ids.now(id)).collect();
    for id in &restored {
        out.write(|c| c.set_restored(id, true))?;
    }
    let sources = v.unread_sources()?;
    for id in &sources {
        out.write(|c| c.set_unread_source(id, true))?;
    }
    out.end()?;

    let content = Content {
        tracks: tracks + kept_ids.len(),
        albums: albums.len(),
        artists: artists.len(),
        covers,
        bios,
        loudness,
        unread_depths: unread.map(|ids| ids.len()),
        restored: restored.len(),
        unread_sources: sources.len(),
        user: json(&user)?,
        lost: kept_ids.len(),
        doubles: ids.tracks - tracks,
        damaged: v.damaged(),
    };
    content.warn(&lost, damaged_lists);
    Ok(content)
}

impl Content {
    /// Never a loss without a word.
    fn warn(&self, lost: &[Lost], damaged_lists: usize) {
        if self.tracks == 0 {
            // also what sled says of a file whose start is damaged
            tracing::warn!(
                "library: no track was found in the old library. If it had some, its file is \
                 damaged: keep the folder `library`"
            );
        }
        if self.damaged + lost.len() == 0 {
            return;
        }
        let count = |kind| lost.iter().filter(|l| l.kind == kind).count();
        tracing::error!(
            "library: the old library is damaged. Lost: {} tracks ({} keep their place in the \
             favorites and playlists, a scan reads their files again), {} albums and {} artists \
             (made again from their tracks). {} damaged parts in all, {} of them before the end of \
             the user data. The old folder still has everything",
            count(RecordKind::Track),
            self.lost,
            count(RecordKind::Album),
            count(RecordKind::Artist),
            self.damaged,
            damaged_lists,
        );
    }
}

/// What the user made, as a store of today gives it back.
fn user_data(v: &dyn View, ids: &Ids) -> Result<UserData> {
    let mut user = v.user_lists()?;
    user.rename_ids(&ids.renamed);
    for list in [&mut user.pins.playlists, &mut user.pins.radios] {
        let mut seen = HashSet::new();
        list.retain(|id| seen.insert(id.clone()));
    }
    user.ratings.retain(|_, rating| *rating > 0);
    user.history.sort_by_key(|play| play.played_at);
    user.playlists.sort_by(|a, b| a.id.cmp(&b.id));
    user.shares.sort_by(|a, b| a.token.cmp(&b.token));
    user.bookmarks.sort_by(|a, b| a.track_id.cmp(&b.track_id));
    Ok(user)
}

/// Takes the pictures out of an index older than #935. By track.
pub(super) fn old_pictures(
    from: &dyn OldPictures,
    keep: KeepPicture,
) -> Result<HashMap<String, Digest>> {
    let (mut all, mut refused) = (HashMap::new(), None);
    loop {
        let more = from.move_some(&mut |some| {
            for (id, picture) in some {
                let kept = keep(picture).inspect_err(|e| refused = Some(e.clone()))?;
                all.insert(id.clone(), kept);
            }
            Ok(())
        });
        match (more, refused.take()) {
            (_, Some(e)) => return Err(e),
            // the next start can have the room
            (Err(e @ StoreError::DiskFull(_)), None) => return Err(e),
            (Ok(true), None) => {}
            // the store has logged the error: a scan finds these pictures again
            (Ok(false) | Err(_), None) => return Ok(all),
        }
    }
}

/// Pictures, biographies and loudness: how many of each.
fn kept_about(
    v: &dyn View,
    ids: &Ids,
    pictures: &HashMap<String, Digest>,
    out: &mut Writer,
) -> Result<(usize, usize, usize)> {
    let (mut covers, mut bios, mut loudness) = (HashSet::new(), 0, HashSet::new());
    let mut done = Ok(());
    let mut put = |kept: Kept| match kept {
        Kept::Cover(id, digest) => {
            let now = ids.now(id.into());
            // what the double has only fills a hole
            if covers.insert(now.clone()) || now == id {
                out.write(|c| c.set_cover(&now, Some(&digest)))?;
            }
            Ok(())
        }
        Kept::Bio(key, text) => {
            bios += 1;
            out.write(|c| c.set_bio(key, text))
        }
        Kept::Loudness(id, lufs) => {
            let now = ids.now(id.into());
            if loudness.insert(now.clone()) || now == id {
                out.write(|c| c.set_loudness(&now, lufs))?;
            }
            Ok(())
        }
    };
    v.each_kept(&mut |kept| {
        if done.is_ok() {
            done = put(kept);
        }
    })?;
    done?;
    for (id, digest) in pictures {
        let now = ids.now(id.clone());
        if covers.insert(now.clone()) {
            out.write(|c| c.set_cover(&now, Some(digest)))?;
        }
    }
    Ok((covers.len(), bios, loudness.len()))
}

/// The albums and artists whose record is lost, from their tracks. The start of
/// the library completes them.
struct Groups<'a> {
    albums: HashMap<&'a str, (&'a Lost, Option<Album>)>,
    artists: HashMap<&'a str, (&'a Lost, Option<Artist>)>,
}

impl<'a> Groups<'a> {
    fn of(lost: &'a [Lost]) -> Self {
        let of = |kind| lost.iter().filter(move |l| l.kind == kind);
        Groups {
            albums: of(RecordKind::Album)
                .map(|l| (&l.key[..], (l, None)))
                .collect(),
            artists: of(RecordKind::Artist)
                .map(|l| (&l.key[..], (l, None)))
                .collect(),
        }
    }

    fn add(&mut self, t: &Track) {
        let cover = || t.has_cover.then(|| t.id.clone());
        if let Some((lost, album)) = self.albums.get_mut(&t.album_key[..]) {
            let album = album.get_or_insert_with(|| Album {
                id: lost.id.clone(),
                title: t.album.clone(),
                artist: t.album_artist.clone(),
                year: t.year,
                cover_track_id: None,
                track_count: 0,
                duration_secs: 0.0,
                label: None,
                publisher: None,
                copyright: None,
            });
            album.track_count += 1;
            album.duration_secs += t.duration_secs.unwrap_or_default();
            album.cover_track_id = album.cover_track_id.take().or_else(cover);
        }
        if let Some((lost, artist)) = self.artists.get_mut(&t.artist_key[..]) {
            let artist = artist.get_or_insert_with(|| Artist {
                id: lost.id.clone(),
                name: t.album_artist.clone(),
                album_count: 0,
                cover_track_id: None,
            });
            artist.cover_track_id = artist.cover_track_id.take().or_else(cover);
        }
    }

    /// Without those that had no record at all, unless the user names them.
    fn albums(&mut self, named: &HashSet<&str>) -> Vec<(String, Album)> {
        found(&mut self.albums, named)
    }

    fn artists(&mut self, named: &HashSet<&str>) -> Vec<(String, Artist)> {
        found(&mut self.artists, named)
    }
}

fn found<T>(
    groups: &mut HashMap<&str, (&Lost, Option<T>)>,
    named: &HashSet<&str>,
) -> Vec<(String, T)> {
    let wanted = groups
        .drain()
        .filter(|(_, (lost, _))| lost.damaged || named.contains(&lost.id[..]));
    wanted
        .filter_map(|(key, (_, made))| Some((key.to_string(), made?)))
        .collect()
}
