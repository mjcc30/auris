//! What the user made. The favorites, the pins, the history and the skips are one
//! value each: a change reads one once, and writes it once, at its `commit`.

use std::collections::BTreeMap;

use auris_core::{
    AppQueue, Bookmark, FavKind, Favorites, HistoryEntry, PinKind, Pins, Playlist, ShareLink,
    SkipEntry, UserData,
};
use serde::de::DeserializeOwned;

use super::access::{Access, json, text};
use super::{
    APP_QUEUE, BOOKMARKS, FAVORITES, HISTORY, MATCH_CHOICES, PINS, PLAYLISTS, RATINGS, SHARES,
    SKIPS, USER,
};
use crate::{IndexRead, IndexWrite, Result, StoreError, UserRead, UserWrite};

/// Key of the record of a tree that has only one.
const ONLY: &str = "all";

/// Lists a change writes, as they are now. Those it has changed are written at
/// its `commit`.
#[derive(Default)]
pub(super) struct Lists {
    favorites: Option<Favorites>,
    pins: Option<Pins>,
    history: Option<Vec<HistoryEntry>>,
    skips: Option<Vec<SkipEntry>>,
    favorites_changed: bool,
    pins_changed: bool,
}

fn rating(value: &[u8]) -> Result<u8> {
    let rating = value.first().copied();
    rating.ok_or_else(|| StoreError::Damaged("empty rating".into()))
}

/// `false` if it was already so.
fn set(list: &mut Vec<String>, id: &str, on: bool) -> bool {
    if list.iter().any(|x| x == id) == on {
        return false;
    }
    match on {
        true => list.push(id.into()),
        false => list.retain(|x| x != id),
    }
    true
}

impl Access<'_> {
    /// The value of a tree that has one list. A damaged one is an empty one.
    fn only<T: DeserializeOwned + Default>(&self, tree: &'static str) -> Result<T> {
        let found = self.or_left_out(self.record(tree, ONLY))?;
        Ok(found.unwrap_or_default())
    }

    /// Every record of a tree.
    fn records<T: DeserializeOwned>(&self, tree: &'static str) -> Result<Vec<T>> {
        let mut all = Vec::new();
        self.each(tree, "", &mut |_, record| {
            all.push(json(record)?);
            Ok(())
        })?;
        Ok(all)
    }

    /// Writes the lists this change has changed.
    pub(super) fn put_lists(&mut self) -> Result<()> {
        let lists = std::mem::take(self.lists.get_mut());
        if let Some(favorites) = lists.favorites.filter(|_| lists.favorites_changed) {
            self.put_record(FAVORITES, ONLY, &favorites)?;
        }
        if let Some(pins) = lists.pins.filter(|_| lists.pins_changed) {
            self.put_record(PINS, ONLY, &pins)?;
        }
        if let Some(history) = &lists.history {
            self.put_record(HISTORY, ONLY, history)?;
        }
        if let Some(skips) = &lists.skips {
            self.put_record(SKIPS, ONLY, skips)?;
        }
        Ok(())
    }
}

impl UserRead for Access<'_> {
    fn favorites(&self) -> Result<Favorites> {
        let changed = self.lists.borrow().favorites.clone();
        changed.map_or_else(|| self.only(FAVORITES), Ok)
    }

    fn pins(&self) -> Result<Pins> {
        let changed = self.lists.borrow().pins.clone();
        changed.map_or_else(|| self.only(PINS), Ok)
    }

    fn history(&self) -> Result<Vec<HistoryEntry>> {
        let changed = self.lists.borrow().history.clone();
        changed.map_or_else(|| self.only(HISTORY), Ok)
    }

    fn skips(&self) -> Result<Vec<SkipEntry>> {
        let changed = self.lists.borrow().skips.clone();
        changed.map_or_else(|| self.only(SKIPS), Ok)
    }

    fn playlists(&self) -> Result<Vec<Playlist>> {
        self.records(PLAYLISTS)
    }

    fn playlist(&self, id: &str) -> Result<Option<Playlist>> {
        self.record(PLAYLISTS, id)
    }

    fn shares(&self) -> Result<Vec<ShareLink>> {
        self.records(SHARES)
    }

    fn share(&self, token: &str) -> Result<Option<ShareLink>> {
        self.record(SHARES, token)
    }

    fn ratings(&self) -> Result<BTreeMap<String, u8>> {
        let mut all = BTreeMap::new();
        self.each(RATINGS, "", &mut |id, value| {
            all.insert(id.into(), rating(value)?);
            Ok(())
        })?;
        Ok(all)
    }

    fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        self.records(BOOKMARKS)
    }

    fn app_queue(&self) -> Result<Option<AppQueue>> {
        self.record(APP_QUEUE, ONLY)
    }

    fn match_choice(&self, key: &str) -> Result<Option<String>> {
        let found = self.get(MATCH_CHOICES, key)?;
        found.map(|uri| text(&uri)).transpose()
    }

    fn user_lists(&self) -> Result<UserData> {
        let mut match_choices = BTreeMap::new();
        self.each(MATCH_CHOICES, "", &mut |key, uri| {
            match_choices.insert(key.into(), text(uri)?);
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
        self.check()?;
        // taken, not copied: an app can send hundreds of songs at once
        let known = self.lists.get_mut().favorites.take();
        let mut f = known.map_or_else(|| self.favorites(), Ok)?;
        let list = match kind {
            FavKind::Track => &mut f.tracks,
            FavKind::Album => &mut f.albums,
            FavKind::Artist => &mut f.artists,
        };
        let changed = set(list, id, on);
        let lists = self.lists.get_mut();
        lists.favorites = Some(f);
        lists.favorites_changed |= changed;
        Ok(changed)
    }

    fn set_pin(&mut self, kind: PinKind, id: &str, on: bool) -> Result<bool> {
        self.check()?;
        let known = self.lists.get_mut().pins.take();
        let mut p = known.map_or_else(|| self.pins(), Ok)?;
        let list = match kind {
            PinKind::Album => &mut p.albums,
            PinKind::Playlist => &mut p.playlists,
            PinKind::Radio => &mut p.radios,
        };
        let changed = set(list, id, on);
        let lists = self.lists.get_mut();
        lists.pins = Some(p);
        lists.pins_changed |= changed;
        Ok(changed)
    }

    fn add_play(&mut self, play: &HistoryEntry, keep: usize) -> Result<()> {
        self.check()?;
        // taken, not copied: an app can send thousands of plays
        let changed = self.lists.get_mut().history.take();
        let mut all = changed.map_or_else(|| self.history(), Ok)?;
        let at = all.partition_point(|e| e.played_at <= play.played_at);
        all.insert(at, play.clone());
        all.drain(..all.len().saturating_sub(keep));
        self.lists.get_mut().history = Some(all);
        Ok(())
    }

    fn add_skip(&mut self, skip: &SkipEntry, keep: usize) -> Result<()> {
        self.check()?;
        let changed = self.lists.get_mut().skips.take();
        let mut all = changed.map_or_else(|| self.skips(), Ok)?;
        all.push(skip.clone());
        all.drain(..all.len().saturating_sub(keep));
        self.lists.get_mut().skips = Some(all);
        Ok(())
    }

    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()> {
        self.put_record(PLAYLISTS, &playlist.id, playlist)
    }

    fn remove_playlist(&mut self, id: &str) -> Result<bool> {
        self.take(PLAYLISTS, id)
    }

    fn put_share(&mut self, share: &ShareLink) -> Result<()> {
        self.put_record(SHARES, &share.token, share)
    }

    fn remove_share(&mut self, token: &str) -> Result<bool> {
        self.take(SHARES, token)
    }

    fn set_rating(&mut self, id: &str, rating: u8) -> Result<()> {
        match rating {
            0 => self.take(RATINGS, id).map(drop),
            rating => self.put(RATINGS, id, &[rating]),
        }
    }

    fn put_bookmark(&mut self, bookmark: &Bookmark) -> Result<()> {
        self.put_record(BOOKMARKS, &bookmark.track_id, bookmark)
    }

    fn remove_bookmark(&mut self, track_id: &str) -> Result<()> {
        self.take(BOOKMARKS, track_id).map(drop)
    }

    fn set_app_queue(&mut self, queue: Option<&AppQueue>) -> Result<()> {
        match queue {
            Some(queue) => self.put_record(APP_QUEUE, ONLY, queue),
            None => self.remove(APP_QUEUE, ONLY),
        }
    }

    fn set_match_choice(&mut self, key: &str, chosen: Option<&str>) -> Result<bool> {
        let before = self.get(MATCH_CHOICES, key)?.is_some();
        match chosen {
            Some(uri) => self.put(MATCH_CHOICES, key, uri)?,
            None => drop(self.take(MATCH_CHOICES, key)?),
        }
        Ok(before)
    }

    fn replace_all(&mut self, data: &UserData) -> Result<()> {
        self.check()?;
        self.needs_more_room = true;
        for tree in USER {
            let mut keys = Vec::new();
            self.each(tree, "", &mut |key, _| {
                keys.push(key.to_string());
                Ok(())
            })?;
            for key in keys {
                self.remove(tree, &key)?;
            }
        }
        *self.lists.get_mut() = Lists {
            favorites: Some(data.favorites.clone()),
            pins: Some(data.pins.clone()),
            history: Some(data.history.clone()),
            skips: Some(data.skips.clone()),
            favorites_changed: true,
            pins_changed: true,
        };
        data.playlists
            .iter()
            .try_for_each(|p| self.put_playlist(p))?;
        data.shares.iter().try_for_each(|s| self.put_share(s))?;
        data.bookmarks
            .iter()
            .try_for_each(|b| self.put_bookmark(b))?;
        for (id, rating) in &data.ratings {
            self.set_rating(id, *rating)?;
        }
        self.set_app_queue(data.app_queue.as_ref())?;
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
