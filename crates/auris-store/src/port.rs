//! What the library asks of a database. An adapter stores and finds records; it
//! never computes an album or an artist.

use std::collections::{BTreeMap, HashSet};

use auris_core::{
    Album, AppQueue, Artist, Bookmark, FavKind, Favorites, HistoryEntry, PinKind, Pins, Playlist,
    ShareLink, SkipEntry, Track, UserData,
};

use crate::{Result, StoreError};

/// sha256 of a picture.
pub type Digest = [u8; 32];

/// A thread holds one view or one change at a time: a second one is refused
/// with `Busy`, as it could wait for the first one for ever.
pub trait Store: Send + Sync {
    /// To read a few records. It shows the store at one moment, whatever is
    /// written meanwhile. Drop it soon.
    fn view(&self) -> Result<Box<dyn View + '_>>;
    /// The same for whole lists: a `view` does not wait for it.
    fn long_view(&self) -> Result<Box<dyn View + '_>>;
    /// To write. Waits for the change in progress: read the files before.
    fn change(&self) -> Result<Box<dyn Change + '_>>;
    /// `DiskFull` if the next changes would be refused, or if the disk has less
    /// than `bytes` free: ask before a long work.
    fn check_room(&self, bytes: u64) -> Result<()>;
    /// For a store that can hold pictures, as Auris did before #935.
    fn old_pictures(&self) -> Option<&dyn OldPictures> {
        None
    }
    /// Factory reset: nothing is left, here or in what another database has in the
    /// same folder, so that no later start brings it back.
    fn reset(&self) -> Result<()>;
}

/// What a move of old pictures calls with some of them, by track.
pub type KeepPictures<'a> = &'a mut dyn FnMut(&[(String, Vec<u8>)]) -> Result<()>;

/// Pictures of an Auris older than #935, on their way out of the store: the
/// library keeps them in files, and `IndexRead::cover` names them.
pub trait OldPictures: Send + Sync {
    /// The picture of a track, if the store still has it. One that `cover` names
    /// is more recent.
    fn picture(&self, track_id: &str) -> Result<Option<Vec<u8>>>;
    /// Whether `move_some` has something to do.
    fn waiting(&self) -> bool;
    /// Gives some of those that wait to `keep`, a few at a time; `keep` may open a
    /// change. `false` once none is left, and never again.
    fn move_some(&self, keep: KeepPictures) -> Result<bool>;
    /// Auris stops, and it is not a crash: a move that dies too often is given up.
    fn stop(&self) -> Result<()>;
}

/// What is kept about a track or an artist, also one that has no record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kept<'a> {
    /// By track.
    Cover(&'a str, Digest),
    /// By key of the artist.
    Bio(&'a str, &'a str),
    /// By track.
    Loudness(&'a str, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RecordKind {
    Track,
    Album,
    Artist,
}

/// A record that cannot be read, while its address or its key still gives its id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lost {
    pub kind: RecordKind,
    /// Address of the track, or key of the album or of the artist.
    pub key: String,
    pub id: String,
    /// `false` if there is no record at all.
    pub damaged: bool,
}

impl Lost {
    /// `None` if the record can be read.
    pub(crate) fn find(
        index: &dyn IndexRead,
        kind: RecordKind,
        key: String,
        id: String,
    ) -> Result<Option<Lost>> {
        let found = match kind {
            RecordKind::Track => index.track(&id).map(|t| t.is_some()),
            RecordKind::Album => index.album(&id).map(|a| a.is_some()),
            RecordKind::Artist => index.artist(&id).map(|a| a.is_some()),
        };
        let damaged = match found {
            Ok(true) => return Ok(None),
            Ok(false) => false,
            Err(StoreError::Damaged(_)) => true,
            Err(e) => return Err(e),
        };
        Ok(Some(Lost {
            kind,
            key,
            id,
            damaged,
        }))
    }
}

pub trait View: IndexRead + UserRead {
    /// How many damaged records the lists read so far have left out. Do not
    /// remove what a list no longer has unless this is 0.
    fn damaged(&self) -> usize;
}

/// Reads see what this change has written. After an error of a write, or of the
/// disk in a read, only a drop is possible: writes and `commit` are refused.
pub trait Change: View + IndexWrite + UserWrite {
    /// All or nothing; `Ok` once it is on the disk. A change dropped without it
    /// leaves nothing.
    fn commit(self: Box<Self>) -> Result<()>;
}

/// A record that cannot be read is `Damaged` when asked for by its id, address or
/// key, and left out of the lists (see `View::damaged`).
pub trait IndexRead {
    fn track(&self, id: &str) -> Result<Option<Track>>;
    fn track_by_uri(&self, uri: &str) -> Result<Option<Track>>;
    /// Id of the track of an address, also when its record is damaged: what the
    /// user has names this id, so whoever writes the track again keeps it.
    fn track_id(&self, uri: &str) -> Result<Option<String>>;
    fn track_count(&self) -> Result<usize>;
    /// In no particular order.
    fn each_track(&self, f: &mut dyn FnMut(Track)) -> Result<()>;

    fn album(&self, id: &str) -> Result<Option<Album>>;
    fn album_by_key(&self, key: &str) -> Result<Option<Album>>;
    /// Each with the key it was put under, in no particular order. One that an
    /// older Auris left without a key comes under its own id, so that the next
    /// regrouping gives it a key, or removes it.
    fn albums(&self) -> Result<Vec<(String, Album)>>;
    /// How many albums have a key that starts with `prefix`.
    fn album_count(&self, prefix: &str) -> Result<usize>;

    fn artist(&self, id: &str) -> Result<Option<Artist>>;
    fn artist_by_key(&self, key: &str) -> Result<Option<Artist>>;
    /// Each with the key it was put under, in no particular order.
    fn artists(&self) -> Result<Vec<(String, Artist)>>;

    /// In no particular order.
    fn lost(&self) -> Result<Vec<Lost>>;

    /// Picture of a track.
    fn cover(&self, track_id: &str) -> Result<Option<Digest>>;
    /// Every picture a track has.
    fn covers(&self) -> Result<HashSet<Digest>>;

    /// Biography of an artist.
    fn bio(&self, artist_key: &str) -> Result<Option<String>>;
    /// Integrated loudness of a track, in LUFS.
    fn loudness(&self, track_id: &str) -> Result<Option<f64>>;
    fn loudness_count(&self) -> Result<usize>;
    /// All three of them, in no particular order.
    fn each_kept(&self, f: &mut dyn FnMut(Kept)) -> Result<()>;

    /// Tracks whose depth is still to be read again (#1089); `None` until
    /// `list_unread_depths`.
    fn unread_depths(&self) -> Result<Option<Vec<String>>>;

    /// Ids of the records that a restore put in the index, and whose music no scan
    /// has found yet (#1165).
    fn restored(&self) -> Result<HashSet<String>>;
    /// Ids of the sources whose last scan has not read every file (#1165).
    fn unread_sources(&self) -> Result<HashSet<String>>;
}

pub trait IndexWrite {
    /// By id. An address has one track: another one that had it is removed, so ask
    /// `track_id` first.
    fn put_track(&mut self, track: &Track) -> Result<()>;
    /// The record of this address is lost, not its id: it is a damaged track until
    /// `put_track` writes it again.
    fn keep_track_id(&mut self, uri: &str, id: &str) -> Result<()>;
    fn remove_track(&mut self, id: &str) -> Result<()>;
    /// By id. A key has one album: another one that had it is removed.
    fn put_album(&mut self, key: &str, album: &Album) -> Result<()>;
    fn remove_album(&mut self, id: &str) -> Result<()>;
    /// As `put_album`.
    fn put_artist(&mut self, key: &str, artist: &Artist) -> Result<()>;
    fn remove_artist(&mut self, id: &str) -> Result<()>;
    /// `None`: the track has no picture, not even one in `OldPictures`.
    fn set_cover(&mut self, track_id: &str, picture: Option<&Digest>) -> Result<()>;
    fn set_bio(&mut self, artist_key: &str, text: &str) -> Result<()>;
    fn set_loudness(&mut self, track_id: &str, lufs: f64) -> Result<()>;
    fn list_unread_depths(&mut self, track_ids: &[String]) -> Result<()>;
    fn remove_unread_depth(&mut self, track_id: &str) -> Result<()>;
    fn set_restored(&mut self, id: &str, on: bool) -> Result<()>;
    fn set_unread_source(&mut self, source_id: &str, on: bool) -> Result<()>;
}

/// Damaged records: as `IndexRead`.
pub trait UserRead {
    /// In the order they were added.
    fn favorites(&self) -> Result<Favorites>;
    /// In the order they were added.
    fn pins(&self) -> Result<Pins>;
    /// Oldest first; plays of the same second in the order they were added.
    fn history(&self) -> Result<Vec<HistoryEntry>>;
    /// In the order they were added.
    fn skips(&self) -> Result<Vec<SkipEntry>>;
    /// By id.
    fn playlists(&self) -> Result<Vec<Playlist>>;
    fn playlist(&self, id: &str) -> Result<Option<Playlist>>;
    /// By token.
    fn shares(&self) -> Result<Vec<ShareLink>>;
    fn share(&self, token: &str) -> Result<Option<ShareLink>>;
    fn ratings(&self) -> Result<BTreeMap<String, u8>>;
    /// By track.
    fn bookmarks(&self) -> Result<Vec<Bookmark>>;
    fn app_queue(&self) -> Result<Option<AppQueue>>;
    /// Copy chosen for a `spotify:track:<id>`.
    fn match_choice(&self, key: &str) -> Result<Option<String>>;
    /// All of it, without the records it names.
    fn user_lists(&self) -> Result<UserData>;
    /// All of it, with the records it names.
    fn user_data(&self) -> Result<UserData>;
}

pub trait UserWrite {
    /// `false` if it was already so.
    fn set_favorite(&mut self, kind: FavKind, id: &str, on: bool) -> Result<bool>;
    /// `false` if it was already so.
    fn set_pin(&mut self, kind: PinKind, id: &str, on: bool) -> Result<bool>;
    /// Then keeps the `keep` latest plays.
    fn add_play(&mut self, play: &HistoryEntry, keep: usize) -> Result<()>;
    /// Then keeps the last `keep` skips.
    fn add_skip(&mut self, skip: &SkipEntry, keep: usize) -> Result<()>;
    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()>;
    /// `false` if there was none.
    fn remove_playlist(&mut self, id: &str) -> Result<bool>;
    fn put_share(&mut self, share: &ShareLink) -> Result<()>;
    /// `false` if there was none.
    fn remove_share(&mut self, token: &str) -> Result<bool>;
    /// 0 removes the rating.
    fn set_rating(&mut self, id: &str, rating: u8) -> Result<()>;
    /// One per track.
    fn put_bookmark(&mut self, bookmark: &Bookmark) -> Result<()>;
    fn remove_bookmark(&mut self, track_id: &str) -> Result<()>;
    fn set_app_queue(&mut self, queue: Option<&AppQueue>) -> Result<()>;
    /// `None` forgets it. `false` if there was none before.
    fn set_match_choice(&mut self, key: &str, chosen: Option<&str>) -> Result<bool>;
    /// Replaces all the user data. A record it names is put in the index, unless
    /// the index has one with this id: that one is more recent.
    fn replace_all(&mut self, data: &UserData) -> Result<()>;
}
