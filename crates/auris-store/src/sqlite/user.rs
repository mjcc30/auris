//! What the user made: one row per entry, so that a play or a favorite does not
//! write a whole list again.

use std::collections::BTreeMap;

use auris_core::{
    AppQueue, Bookmark, FavKind, Favorites, HistoryEntry, PinKind, Pins, Playlist, ShareLink,
    SkipEntry, UserData,
};
use rusqlite::types::ValueRef;
use serde::de::DeserializeOwned;

use super::access::Access;
use super::table::{
    APP_QUEUE, BOOKMARKS, FAVORITES, HISTORY, MATCH_CHOICES, PINS, PLAYLISTS, RATINGS, SHARES,
    SKIPS, Table, USER,
};
use crate::{IndexRead, IndexWrite, Result, UserRead, UserWrite};

/// Key of the only row of `app_queue`.
const QUEUE: &str = "all";

fn fav_name(kind: FavKind) -> &'static str {
    match kind {
        FavKind::Track => "track",
        FavKind::Album => "album",
        FavKind::Artist => "artist",
    }
}

fn pin_name(kind: PinKind) -> &'static str {
    match kind {
        PinKind::Album => "album",
        PinKind::Playlist => "playlist",
        PinKind::Radio => "radio",
    }
}

impl Access<'_> {
    /// Ids of `FAVORITES` or `PINS`, by kind.
    fn members(&self, table: &Table) -> Result<BTreeMap<String, Vec<String>>> {
        let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
        self.each(table, "seq", &mut |row| {
            lists.entry(row.get(1)?).or_default().push(row.get(2)?);
            Ok(())
        })?;
        Ok(lists)
    }

    fn set_member(&self, table: &Table, kind: &str, id: &str, on: bool) -> Result<bool> {
        let by = [(1, kind), (2, id)];
        // a damaged entry is added again, at the end
        let found = self.or_left_out(self.find(table, &by, |_| Ok(())))?;
        if found.is_some() == on {
            return Ok(false);
        }
        self.remove(table, &by)?;
        if on {
            self.push(table, &[kind.into(), id.into()])?;
        }
        Ok(true)
    }

    /// Adds a row after the others.
    fn push(&self, table: &Table, values: &[ValueRef]) -> Result<()> {
        let sql = format!("SELECT ifnull(max(seq),0)+1 FROM {}", table.name);
        let seq = ValueRef::Integer(self.number(&sql, &[])?);
        self.put(table, &[&[seq], values].concat())
    }

    /// Removes the rows after the first `keep` ones, in this order.
    fn keep(&self, table: &Table, order: &str, keep: usize) -> Result<()> {
        let name = table.name;
        let sql = format!(
            "DELETE FROM {name} WHERE seq IN (SELECT seq FROM {name} ORDER BY {order} LIMIT -1 OFFSET ?)"
        );
        let keep = i64::try_from(keep).unwrap_or(i64::MAX);
        self.write(&sql, [ValueRef::Integer(keep)]).map(drop)
    }

    fn push_play(&self, e: &HistoryEntry) -> Result<()> {
        let at = ValueRef::Integer(e.played_at);
        self.push(&HISTORY, &[at, e.track_id[..].into()])
    }

    fn push_skip(&self, e: &SkipEntry) -> Result<()> {
        let at = ValueRef::Integer(e.skipped_at);
        self.push(&SKIPS, &[at, e.track_id[..].into()])
    }

    /// Every record of a table of keys and records.
    fn records<T: DeserializeOwned>(&self, table: &Table) -> Result<Vec<T>> {
        let mut all = Vec::new();
        self.each(table, table.column(0), &mut |row| {
            all.push(row.json(1)?);
            Ok(())
        })?;
        Ok(all)
    }

    fn put_json(&self, table: &Table, key: &str, record: &impl serde::Serialize) -> Result<()> {
        let json = self.json(record)?;
        self.put(table, &[key.into(), json[..].into()])
    }
}

impl UserRead for Access<'_> {
    fn favorites(&self) -> Result<Favorites> {
        let mut lists = self.members(&FAVORITES)?;
        let mut take = |kind| lists.remove(fav_name(kind)).unwrap_or_default();
        Ok(Favorites {
            tracks: take(FavKind::Track),
            albums: take(FavKind::Album),
            artists: take(FavKind::Artist),
        })
    }

    fn pins(&self) -> Result<Pins> {
        let mut lists = self.members(&PINS)?;
        let mut take = |kind| lists.remove(pin_name(kind)).unwrap_or_default();
        Ok(Pins {
            albums: take(PinKind::Album),
            playlists: take(PinKind::Playlist),
            radios: take(PinKind::Radio),
        })
    }

    fn history(&self) -> Result<Vec<HistoryEntry>> {
        let mut all = Vec::new();
        self.each(&HISTORY, "at,seq", &mut |row| {
            all.push(HistoryEntry {
                played_at: row.get(1)?,
                track_id: row.get(2)?,
            });
            Ok(())
        })?;
        Ok(all)
    }

    fn skips(&self) -> Result<Vec<SkipEntry>> {
        let mut all = Vec::new();
        self.each(&SKIPS, "seq", &mut |row| {
            all.push(SkipEntry {
                skipped_at: row.get(1)?,
                track_id: row.get(2)?,
            });
            Ok(())
        })?;
        Ok(all)
    }

    fn playlists(&self) -> Result<Vec<Playlist>> {
        self.records(&PLAYLISTS)
    }

    fn playlist(&self, id: &str) -> Result<Option<Playlist>> {
        self.find(&PLAYLISTS, &[(0, id)], |row| row.json(1))
    }

    fn shares(&self) -> Result<Vec<ShareLink>> {
        self.records(&SHARES)
    }

    fn share(&self, token: &str) -> Result<Option<ShareLink>> {
        self.find(&SHARES, &[(0, token)], |row| row.json(1))
    }

    fn ratings(&self) -> Result<BTreeMap<String, u8>> {
        let mut all = BTreeMap::new();
        self.each(&RATINGS, "", &mut |row| {
            all.insert(row.get(0)?, row.get(1)?);
            Ok(())
        })?;
        Ok(all)
    }

    fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        self.records(&BOOKMARKS)
    }

    fn app_queue(&self) -> Result<Option<AppQueue>> {
        self.find(&APP_QUEUE, &[(0, QUEUE)], |row| row.json(1))
    }

    fn match_choice(&self, key: &str) -> Result<Option<String>> {
        self.find(&MATCH_CHOICES, &[(0, key)], |row| row.get(1))
    }

    fn user_lists(&self) -> Result<UserData> {
        let mut match_choices = BTreeMap::new();
        self.each(&MATCH_CHOICES, "", &mut |row| {
            match_choices.insert(row.get(0)?, row.get(1)?);
            Ok(())
        })?;
        Ok(UserData {
            favorites: self.favorites()?,
            pins: self.pins()?,
            playlists: self.playlists()?,
            history: self.history()?,
            skips: self.skips()?,
            ratings: self.ratings()?,
            bookmarks: self.bookmarks()?,
            app_queue: self.or_left_out(self.app_queue())?,
            shares: self.shares()?,
            match_choices,
            ..Default::default()
        })
    }

    fn user_data(&self) -> Result<UserData> {
        let mut data = self.user_lists()?;
        let (mut tracks, mut albums, mut artists) = (Vec::new(), Vec::new(), Vec::new());
        for id in data.named_ids() {
            tracks.extend(self.or_left_out(self.track(id))?);
            albums.extend(self.or_left_out(self.keyed_album(id))?);
            artists.extend(self.or_left_out(self.keyed_artist(id))?);
        }
        (data.tracks, data.albums, data.artists) = (tracks, albums, artists);
        Ok(data)
    }
}

impl UserWrite for Access<'_> {
    fn set_favorite(&mut self, kind: FavKind, id: &str, on: bool) -> Result<bool> {
        self.set_member(&FAVORITES, fav_name(kind), id, on)
    }

    fn set_pin(&mut self, kind: PinKind, id: &str, on: bool) -> Result<bool> {
        self.set_member(&PINS, pin_name(kind), id, on)
    }

    fn add_play(&mut self, play: &HistoryEntry, keep: usize) -> Result<()> {
        self.push_play(play)?;
        self.keep(&HISTORY, "at DESC,seq DESC", keep)
    }

    fn add_skip(&mut self, skip: &SkipEntry, keep: usize) -> Result<()> {
        self.push_skip(skip)?;
        self.keep(&SKIPS, "seq DESC", keep)
    }

    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()> {
        self.put_json(&PLAYLISTS, &playlist.id, playlist)
    }

    fn remove_playlist(&mut self, id: &str) -> Result<bool> {
        Ok(self.remove(&PLAYLISTS, &[(0, id)])? > 0)
    }

    fn put_share(&mut self, share: &ShareLink) -> Result<()> {
        self.put_json(&SHARES, &share.token, share)
    }

    fn remove_share(&mut self, token: &str) -> Result<bool> {
        Ok(self.remove(&SHARES, &[(0, token)])? > 0)
    }

    fn set_rating(&mut self, id: &str, rating: u8) -> Result<()> {
        match rating {
            0 => self.remove(&RATINGS, &[(0, id)]).map(drop),
            rating => self.put(&RATINGS, &[id.into(), ValueRef::Integer(rating.into())]),
        }
    }

    fn put_bookmark(&mut self, bookmark: &Bookmark) -> Result<()> {
        self.put_json(&BOOKMARKS, &bookmark.track_id, bookmark)
    }

    fn remove_bookmark(&mut self, track_id: &str) -> Result<()> {
        self.remove(&BOOKMARKS, &[(0, track_id)]).map(drop)
    }

    fn set_app_queue(&mut self, queue: Option<&AppQueue>) -> Result<()> {
        match queue {
            Some(queue) => self.put_json(&APP_QUEUE, QUEUE, queue),
            None => self.remove(&APP_QUEUE, &[(0, QUEUE)]).map(drop),
        }
    }

    fn set_match_choice(&mut self, key: &str, chosen: Option<&str>) -> Result<bool> {
        let before = self.remove(&MATCH_CHOICES, &[(0, key)])? > 0;
        if let Some(uri) = chosen {
            self.put(&MATCH_CHOICES, &[key.into(), uri.into()])?;
        }
        Ok(before)
    }

    fn replace_all(&mut self, data: &UserData) -> Result<()> {
        for table in USER {
            self.write(&format!("DELETE FROM {}", table.name), [])?;
        }
        for (kind, ids) in [
            (FavKind::Track, &data.favorites.tracks),
            (FavKind::Album, &data.favorites.albums),
            (FavKind::Artist, &data.favorites.artists),
        ] {
            for id in ids {
                self.set_favorite(kind, id, true)?;
            }
        }
        for (kind, ids) in [
            (PinKind::Album, &data.pins.albums),
            (PinKind::Playlist, &data.pins.playlists),
            (PinKind::Radio, &data.pins.radios),
        ] {
            for id in ids {
                self.set_pin(kind, id, true)?;
            }
        }
        data.playlists
            .iter()
            .try_for_each(|p| self.put_playlist(p))?;
        data.history.iter().try_for_each(|e| self.push_play(e))?;
        data.skips.iter().try_for_each(|e| self.push_skip(e))?;
        for (id, rating) in &data.ratings {
            self.set_rating(id, *rating)?;
        }
        data.bookmarks
            .iter()
            .try_for_each(|b| self.put_bookmark(b))?;
        self.set_app_queue(data.app_queue.as_ref())?;
        data.shares.iter().try_for_each(|s| self.put_share(s))?;
        for (key, uri) in &data.match_choices {
            self.set_match_choice(key, Some(uri))?;
        }
        // a damaged record of the index is replaced
        for track in &data.tracks {
            if self.or_left_out(self.track(&track.id))?.is_none() {
                self.put_track(track)?;
            }
        }
        for (key, album) in &data.albums {
            if self.or_left_out(self.album(&album.id))?.is_none() {
                self.put_album(key, album)?;
            }
        }
        for (key, artist) in &data.artists {
            if self.or_left_out(self.artist(&artist.id))?.is_none() {
                self.put_artist(key, artist)?;
            }
        }
        Ok(())
    }
}
