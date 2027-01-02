//! Tracks, albums, artists, and what is kept about them.

use std::collections::{HashMap, HashSet};

use auris_core::{Album, Artist, Track};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::access::{Access, json, text};
use super::{
    ALBUM_BY_KEY, ALBUMS, ARTIST_BY_KEY, ARTISTS, BIOS, BY_URI, COVER_REFS, LOUDNESS, OLD_COVERS,
    RESTORED, TRACKS, UNREAD_DEPTHS, UNREAD_SOURCES,
};
use crate::{Digest, IndexRead, IndexWrite, Kept, Lost, RecordKind, Result, StoreError};

/// Key of `UNREAD_DEPTHS` once the list is made; no track has an empty id.
const LISTED: &str = "";

/// A tree of records by id, and the one that gives the id of a key.
type Keyed = [&'static str; 2];
const ALBUM: Keyed = [ALBUMS, ALBUM_BY_KEY];
const ARTIST: Keyed = [ARTISTS, ARTIST_BY_KEY];

fn digest(value: &[u8]) -> Result<Digest> {
    let wrong = |_| StoreError::Damaged("not a sha256".into());
    value.try_into().map_err(wrong)
}

impl Access<'_> {
    /// The record whose id `by` has under this key.
    fn by<T: DeserializeOwned>(&self, [ids, by]: Keyed, key: &str) -> Result<Option<T>> {
        match self.record::<String>(by, key)? {
            Some(id) => self.record(ids, &id),
            None => Ok(None),
        }
    }

    /// Reads the keys of each id, the first time.
    fn read_keys(&self, by: &'static str) -> Result<()> {
        if self.keys.borrow().contains_key(by) {
            return Ok(());
        }
        let mut all: HashMap<String, Vec<String>> = HashMap::new();
        self.each(by, "", &mut |key, id| {
            all.entry(json(id)?).or_default().push(key.into());
            Ok(())
        })?;
        self.keys.borrow_mut().insert(by, all);
        Ok(())
    }

    fn keys_of(&self, by: &'static str, id: &str) -> Result<Vec<String>> {
        self.read_keys(by)?;
        let keys = self.keys.borrow();
        Ok(keys[by].get(id).cloned().unwrap_or_default())
    }

    fn set_keys(&mut self, by: &'static str, id: &str, now: Vec<String>) {
        if let Some(keys) = self.keys.get_mut().get_mut(by) {
            keys.insert(id.into(), now);
        }
    }

    /// The key a record was put under: its own id if it has none.
    fn key_of(&self, by: &'static str, id: &str) -> Result<String> {
        self.read_keys(by)?;
        let keys = self.keys.borrow();
        let key = keys[by].get(id).and_then(|keys| keys.first());
        Ok(key.map_or(id, |key| key).into())
    }

    fn all_keyed<T: DeserializeOwned>(&self, [ids, by]: Keyed) -> Result<Vec<(String, T)>> {
        let mut all = Vec::new();
        self.each(ids, "", &mut |id, record| {
            all.push((self.key_of(by, id)?, json(record)?));
            Ok(())
        })?;
        Ok(all)
    }

    fn put_keyed(
        &mut self,
        [ids, by]: Keyed,
        key: &str,
        id: &str,
        record: &impl Serialize,
    ) -> Result<()> {
        // a damaged id leads nowhere: replaced
        let other = self.or_left_out(self.record::<String>(by, key))?;
        if let Some(other) = other.filter(|other| other != id) {
            let mut left = self.keys_of(by, &other)?;
            left.retain(|k| k != key);
            if left.is_empty() {
                self.remove(ids, &other)?;
            }
            self.set_keys(by, &other, left);
        }
        for old in self.keys_of(by, id)? {
            if old != key {
                self.remove(by, &old)?;
            }
        }
        self.put_record(ids, id, record)?;
        self.put_record(by, key, &id)?;
        self.set_keys(by, id, vec![key.into()]);
        Ok(())
    }

    fn remove_keyed(&mut self, [ids, by]: Keyed, id: &str) -> Result<()> {
        for key in self.keys_of(by, id)? {
            self.remove(by, &key)?;
        }
        self.set_keys(by, id, Vec::new());
        self.remove(ids, id)
    }

    pub(super) fn keyed_album(&self, id: &str) -> Result<Option<(String, Album)>> {
        let album = self.album(id)?;
        album
            .map(|a| Ok((self.key_of(ALBUM_BY_KEY, id)?, a)))
            .transpose()
    }

    pub(super) fn keyed_artist(&self, id: &str) -> Result<Option<(String, Artist)>> {
        let artist = self.artist(id)?;
        artist
            .map(|a| Ok((self.key_of(ARTIST_BY_KEY, id)?, a)))
            .transpose()
    }

    /// The address leads to this track no more.
    fn forget_address(&mut self, uri: &str, id: &str) -> Result<()> {
        let known = self.or_left_out(self.record::<String>(BY_URI, uri))?;
        match known.is_some_and(|known| known == id) {
            true => self.remove(BY_URI, uri),
            false => Ok(()),
        }
    }

    fn count(&self, tree: &'static str, prefix: &str) -> Result<usize> {
        let mut count = 0;
        self.each(tree, prefix, &mut |_, _| {
            count += 1;
            Ok(())
        })?;
        Ok(count)
    }

    /// Keys of a tree that has nothing else.
    fn marked(&self, tree: &'static str) -> Result<HashSet<String>> {
        let mut ids = HashSet::new();
        self.each(tree, "", &mut |id, _| {
            ids.insert(id.into());
            Ok(())
        })?;
        Ok(ids)
    }

    fn mark(&mut self, tree: &'static str, id: &str, on: bool) -> Result<()> {
        match on {
            true => self.put(tree, id, &[]),
            false => self.take(tree, id).map(drop),
        }
    }
}

impl IndexRead for Access<'_> {
    fn track(&self, id: &str) -> Result<Option<Track>> {
        self.record(TRACKS, id)
    }

    fn track_by_uri(&self, uri: &str) -> Result<Option<Track>> {
        self.by([TRACKS, BY_URI], uri)
    }

    fn track_id(&self, uri: &str) -> Result<Option<String>> {
        self.record(BY_URI, uri)
    }

    fn track_count(&self) -> Result<usize> {
        self.count(TRACKS, "")
    }

    fn each_track(&self, f: &mut dyn FnMut(Track)) -> Result<()> {
        self.each(TRACKS, "", &mut |_, track| {
            f(json(track)?);
            Ok(())
        })
    }

    fn album(&self, id: &str) -> Result<Option<Album>> {
        self.record(ALBUMS, id)
    }

    fn album_by_key(&self, key: &str) -> Result<Option<Album>> {
        self.by(ALBUM, key)
    }

    fn albums(&self) -> Result<Vec<(String, Album)>> {
        self.all_keyed(ALBUM)
    }

    fn album_count(&self, prefix: &str) -> Result<usize> {
        self.count(ALBUM_BY_KEY, prefix)
    }

    fn artist(&self, id: &str) -> Result<Option<Artist>> {
        self.record(ARTISTS, id)
    }

    fn artist_by_key(&self, key: &str) -> Result<Option<Artist>> {
        self.by(ARTIST, key)
    }

    fn artists(&self) -> Result<Vec<(String, Artist)>> {
        self.all_keyed(ARTIST)
    }

    fn lost(&self) -> Result<Vec<Lost>> {
        let mut lost = Vec::new();
        for (kind, by) in [
            (RecordKind::Track, BY_URI),
            (RecordKind::Album, ALBUM_BY_KEY),
            (RecordKind::Artist, ARTIST_BY_KEY),
        ] {
            self.each(by, "", &mut |key, id| {
                lost.extend(Lost::find(self, kind, key.into(), json(id)?)?);
                Ok(())
            })?;
        }
        Ok(lost)
    }

    fn cover(&self, track_id: &str) -> Result<Option<Digest>> {
        let found = self.get(COVER_REFS, track_id)?;
        found.map(|value| digest(&value)).transpose()
    }

    fn covers(&self) -> Result<HashSet<Digest>> {
        let mut all = HashSet::new();
        self.each(COVER_REFS, "", &mut |_, value| {
            all.insert(digest(value)?);
            Ok(())
        })?;
        Ok(all)
    }

    fn bio(&self, artist_key: &str) -> Result<Option<String>> {
        let found = self.get(BIOS, artist_key)?;
        found.map(|value| text(&value)).transpose()
    }

    fn loudness(&self, track_id: &str) -> Result<Option<f64>> {
        self.record(LOUDNESS, track_id)
    }

    fn loudness_count(&self) -> Result<usize> {
        self.count(LOUDNESS, "")
    }

    fn each_kept(&self, f: &mut dyn FnMut(Kept)) -> Result<()> {
        self.each(COVER_REFS, "", &mut |id, value| {
            f(Kept::Cover(id, digest(value)?));
            Ok(())
        })?;
        self.each(BIOS, "", &mut |key, value| {
            f(Kept::Bio(key, &text(value)?));
            Ok(())
        })?;
        self.each(LOUDNESS, "", &mut |id, value| {
            f(Kept::Loudness(id, json(value)?));
            Ok(())
        })
    }

    fn unread_depths(&self) -> Result<Option<Vec<String>>> {
        let (mut ids, mut listed) = (Vec::new(), false);
        self.each(UNREAD_DEPTHS, "", &mut |id, _| {
            match id {
                LISTED => listed = true,
                id => ids.push(id.into()),
            }
            Ok(())
        })?;
        Ok(listed.then_some(ids))
    }

    fn restored(&self) -> Result<HashSet<String>> {
        self.marked(RESTORED)
    }

    fn unread_sources(&self) -> Result<HashSet<String>> {
        self.marked(UNREAD_SOURCES)
    }
}

impl IndexWrite for Access<'_> {
    fn put_track(&mut self, track: &Track) -> Result<()> {
        let old = self.or_left_out(self.track(&track.id))?;
        if let Some(old) = old.filter(|old| old.uri != track.uri) {
            self.forget_address(&old.uri, &track.id)?;
        }
        let other = self.or_left_out(self.record::<String>(BY_URI, &track.uri))?;
        if let Some(other) = other.filter(|other| *other != track.id) {
            self.remove(TRACKS, &other)?;
        }
        self.put_record(TRACKS, &track.id, track)?;
        self.put_record(BY_URI, &track.uri, &track.id)
    }

    fn keep_track_id(&mut self, uri: &str, id: &str) -> Result<()> {
        self.put(TRACKS, id, &[])?;
        self.put_record(BY_URI, uri, &id)
    }

    fn remove_track(&mut self, id: &str) -> Result<()> {
        if let Some(old) = self.or_left_out(self.track(id))? {
            self.forget_address(&old.uri, id)?;
        }
        self.take(TRACKS, id).map(drop)
    }

    fn put_album(&mut self, key: &str, album: &Album) -> Result<()> {
        self.put_keyed(ALBUM, key, &album.id, album)
    }

    fn remove_album(&mut self, id: &str) -> Result<()> {
        self.remove_keyed(ALBUM, id)
    }

    fn put_artist(&mut self, key: &str, artist: &Artist) -> Result<()> {
        self.put_keyed(ARTIST, key, &artist.id, artist)
    }

    fn remove_artist(&mut self, id: &str) -> Result<()> {
        self.remove_keyed(ARTIST, id)
    }

    fn set_cover(&mut self, track_id: &str, picture: Option<&Digest>) -> Result<()> {
        match picture {
            Some(digest) => self.put(COVER_REFS, track_id, digest),
            None => {
                self.take(COVER_REFS, track_id)?;
                self.take(OLD_COVERS, track_id).map(drop)
            }
        }
    }

    fn set_bio(&mut self, artist_key: &str, text: &str) -> Result<()> {
        self.put(BIOS, artist_key, text)
    }

    fn set_loudness(&mut self, track_id: &str, lufs: f64) -> Result<()> {
        self.put_record(LOUDNESS, track_id, &lufs)
    }

    fn list_unread_depths(&mut self, track_ids: &[String]) -> Result<()> {
        let ids = track_ids.iter().map(String::as_str);
        for id in ids.chain([LISTED]) {
            self.mark(UNREAD_DEPTHS, id, true)?;
        }
        Ok(())
    }

    fn remove_unread_depth(&mut self, track_id: &str) -> Result<()> {
        self.mark(UNREAD_DEPTHS, track_id, false)
    }

    fn set_restored(&mut self, id: &str, on: bool) -> Result<()> {
        self.mark(RESTORED, id, on)
    }

    fn set_unread_source(&mut self, source_id: &str, on: bool) -> Result<()> {
        self.mark(UNREAD_SOURCES, source_id, on)
    }
}
