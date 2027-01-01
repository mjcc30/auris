//! Tracks, albums, artists, and what is kept about them.

use std::collections::HashSet;

use auris_core::{Album, Artist, Track};
use rusqlite::types::ValueRef;

use super::access::Access;
use super::table::{
    ALBUMS, ARTISTS, BIOS, COVERS, LOUDNESS, RESTORED, Row, TRACKS, Table, UNREAD_DEPTHS,
    UNREAD_SOURCES,
};
use crate::{Digest, IndexRead, IndexWrite, Kept, Lost, RecordKind, Result};

const LISTED: &str = "";

fn keyed<T: serde::de::DeserializeOwned>(row: &Row) -> Result<(String, T)> {
    Ok((row.get(1)?, row.json(2)?))
}

impl Access<'_> {
    fn all_keyed<T: serde::de::DeserializeOwned>(&self, table: &Table) -> Result<Vec<(String, T)>> {
        let mut all = Vec::new();
        self.each(table, "", &mut |row| {
            all.push(keyed(row)?);
            Ok(())
        })?;
        Ok(all)
    }

    /// Ids of a table that has nothing else.
    fn marked(&self, table: &Table) -> Result<HashSet<String>> {
        let mut ids = HashSet::new();
        self.each(table, "", &mut |row| {
            ids.insert(row.get(0)?);
            Ok(())
        })?;
        Ok(ids)
    }

    fn mark(&self, table: &Table, id: &str, on: bool) -> Result<()> {
        match on {
            true => self.put(table, &[id.into()]),
            false => self.remove(table, &[(0, id)]).map(drop),
        }
    }

    pub(super) fn keyed_album(&self, id: &str) -> Result<Option<(String, Album)>> {
        self.find(&ALBUMS, &[(0, id)], keyed)
    }

    pub(super) fn keyed_artist(&self, id: &str) -> Result<Option<(String, Artist)>> {
        self.find(&ARTISTS, &[(0, id)], keyed)
    }
}

impl IndexRead for Access<'_> {
    fn track(&self, id: &str) -> Result<Option<Track>> {
        self.find(&TRACKS, &[(0, id)], |row| row.json(2))
    }

    fn track_by_uri(&self, uri: &str) -> Result<Option<Track>> {
        self.find(&TRACKS, &[(1, uri)], |row| row.json(2))
    }

    fn track_id(&self, uri: &str) -> Result<Option<String>> {
        self.id_of(&TRACKS, uri)
    }

    fn track_count(&self) -> Result<usize> {
        self.count(&TRACKS)
    }

    fn each_track(&self, f: &mut dyn FnMut(Track)) -> Result<()> {
        self.each(&TRACKS, "", &mut |row| {
            f(row.json(2)?);
            Ok(())
        })
    }

    fn album(&self, id: &str) -> Result<Option<Album>> {
        Ok(self.keyed_album(id)?.map(|(_, album)| album))
    }

    fn album_by_key(&self, key: &str) -> Result<Option<Album>> {
        self.find(&ALBUMS, &[(1, key)], |row| row.json(2))
    }

    fn albums(&self) -> Result<Vec<(String, Album)>> {
        self.all_keyed(&ALBUMS)
    }

    fn album_count(&self, prefix: &str) -> Result<usize> {
        // no key goes on with the last character of Unicode
        let end = format!("{prefix}{}", char::MAX);
        let sql = "SELECT count(*) FROM albums WHERE key>=? AND key<?";
        Ok(usize::try_from(self.number(sql, &[prefix, &end])?).unwrap_or(0))
    }

    fn artist(&self, id: &str) -> Result<Option<Artist>> {
        Ok(self.keyed_artist(id)?.map(|(_, artist)| artist))
    }

    fn artist_by_key(&self, key: &str) -> Result<Option<Artist>> {
        self.find(&ARTISTS, &[(1, key)], |row| row.json(2))
    }

    fn artists(&self) -> Result<Vec<(String, Artist)>> {
        self.all_keyed(&ARTISTS)
    }

    fn lost(&self) -> Result<Vec<Lost>> {
        let mut lost = Vec::new();
        for (kind, table) in [
            (RecordKind::Track, &TRACKS),
            (RecordKind::Album, &ALBUMS),
            (RecordKind::Artist, &ARTISTS),
        ] {
            for (id, key) in self.ids_and_keys(table)? {
                lost.extend(Lost::find(self, kind, key, id)?);
            }
        }
        Ok(lost)
    }

    fn cover(&self, track_id: &str) -> Result<Option<Digest>> {
        self.find(&COVERS, &[(0, track_id)], |row| row.get(1))
    }

    fn covers(&self) -> Result<HashSet<Digest>> {
        let mut all = HashSet::new();
        self.each(&COVERS, "", &mut |row| {
            all.insert(row.get(1)?);
            Ok(())
        })?;
        Ok(all)
    }

    fn bio(&self, artist_key: &str) -> Result<Option<String>> {
        self.find(&BIOS, &[(0, artist_key)], |row| row.get(1))
    }

    fn loudness(&self, track_id: &str) -> Result<Option<f64>> {
        self.find(&LOUDNESS, &[(0, track_id)], |row| row.get(1))
    }

    fn loudness_count(&self) -> Result<usize> {
        self.count(&LOUDNESS)
    }

    fn each_kept(&self, f: &mut dyn FnMut(Kept)) -> Result<()> {
        self.each(&COVERS, "", &mut |row| {
            f(Kept::Cover(row.text(0)?, row.get(1)?));
            Ok(())
        })?;
        self.each(&BIOS, "", &mut |row| {
            f(Kept::Bio(row.text(0)?, row.text(1)?));
            Ok(())
        })?;
        self.each(&LOUDNESS, "", &mut |row| {
            f(Kept::Loudness(row.text(0)?, row.get(1)?));
            Ok(())
        })
    }

    fn unread_depths(&self) -> Result<Option<Vec<String>>> {
        let (mut ids, mut listed) = (Vec::new(), false);
        self.each(&UNREAD_DEPTHS, "", &mut |row| {
            match row.text(0)? {
                LISTED => listed = true,
                id => ids.push(id.to_string()),
            }
            Ok(())
        })?;
        Ok(listed.then_some(ids))
    }

    fn restored(&self) -> Result<HashSet<String>> {
        self.marked(&RESTORED)
    }

    fn unread_sources(&self) -> Result<HashSet<String>> {
        self.marked(&UNREAD_SOURCES)
    }
}

impl IndexWrite for Access<'_> {
    fn put_track(&mut self, track: &Track) -> Result<()> {
        self.put_record(&TRACKS, &track.id, &track.uri, track)
    }

    fn keep_track_id(&mut self, uri: &str, id: &str) -> Result<()> {
        // no JSON: the row is whole, its record is not one
        self.put(&TRACKS, &[id.into(), uri.into(), ValueRef::Blob(b"")])
    }

    fn remove_track(&mut self, id: &str) -> Result<()> {
        self.remove(&TRACKS, &[(0, id)]).map(drop)
    }

    fn put_album(&mut self, key: &str, album: &Album) -> Result<()> {
        self.put_record(&ALBUMS, &album.id, key, album)
    }

    fn remove_album(&mut self, id: &str) -> Result<()> {
        self.remove(&ALBUMS, &[(0, id)]).map(drop)
    }

    fn put_artist(&mut self, key: &str, artist: &Artist) -> Result<()> {
        self.put_record(&ARTISTS, &artist.id, key, artist)
    }

    fn remove_artist(&mut self, id: &str) -> Result<()> {
        self.remove(&ARTISTS, &[(0, id)]).map(drop)
    }

    fn set_cover(&mut self, track_id: &str, picture: Option<&Digest>) -> Result<()> {
        match picture {
            Some(digest) => self.put(&COVERS, &[track_id.into(), digest[..].into()]),
            None => self.remove(&COVERS, &[(0, track_id)]).map(drop),
        }
    }

    fn set_bio(&mut self, artist_key: &str, text: &str) -> Result<()> {
        self.put(&BIOS, &[artist_key.into(), text.into()])
    }

    fn set_loudness(&mut self, track_id: &str, lufs: f64) -> Result<()> {
        self.put(&LOUDNESS, &[track_id.into(), ValueRef::Real(lufs)])
    }

    fn list_unread_depths(&mut self, track_ids: &[String]) -> Result<()> {
        let ids = track_ids.iter().map(String::as_str);
        for id in ids.chain([LISTED]) {
            self.put(&UNREAD_DEPTHS, &[id.into()])?;
        }
        Ok(())
    }

    fn remove_unread_depth(&mut self, track_id: &str) -> Result<()> {
        self.remove(&UNREAD_DEPTHS, &[(0, track_id)]).map(drop)
    }

    fn set_restored(&mut self, id: &str, on: bool) -> Result<()> {
        self.mark(&RESTORED, id, on)
    }

    fn set_unread_source(&mut self, source_id: &str, on: bool) -> Result<()> {
        self.mark(&UNREAD_SOURCES, source_id, on)
    }
}
