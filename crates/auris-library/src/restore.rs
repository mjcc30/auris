//! The user data in the files of a backup, and back (#40, #1165). The files an
//! Auris before #1165 wrote keep their names and content, so that it can restore
//! a newer backup; those of the records, the skips and the chosen matches are new.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use auris_core::{Album, Artist, AurisError, MutexExt, Result, Track, UserData};
use auris_store::View;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};

use crate::history::{HISTORY_CAP, SKIPS_CAP};
use crate::index::album_key_of;
use crate::relink::{is_file, link};
use crate::store::{known, waiting};
use crate::{Library, enc, groups};

/// In the data directory: the backup whose restore is not finished. A start that
/// finds it does the restore again, or undoes it, before Auris answers anyone: it
/// never comes over what the user has done since.
pub const PENDING_RESTORE: &str = "restore-pending.zip";

/// Compressed: an Auris before #1165 refuses to restore a backup over 2 MB, and
/// 4,000 tracks take 3 MB.
const RECORDS: &str = "data/records.json.gz";
/// Largest content accepted from it: about 190,000 tracks.
const MAX_RECORDS_BYTES: u64 = 128 * 1024 * 1024;

/// Longest key accepted from a backup. An address is the longest real one.
const MAX_KEY_BYTES: usize = 16_384;

/// The restore is finished, or given up.
pub fn remove_pending(pending: &Path) {
    // emptied first: a removed file can be back after a power cut, and it would
    // undo what the user has done since
    let emptied = std::fs::File::create(pending).and_then(|f| f.sync_all());
    if let Err(e) = std::fs::remove_file(pending).or(emptied) {
        tracing::error!("{} not removed: {e}", pending.display());
    }
}

/// The `config.toml` that a restore replaces, until the next restore.
pub const OLD_CONFIG: &str = "config.toml.bak";

/// Puts back the `config.toml` that a restore has replaced, if it has.
pub fn undo_config(dir: &Path) -> std::io::Result<()> {
    let (old, new) = (dir.join(OLD_CONFIG), dir.join("config.toml"));
    if !old.exists() {
        return Ok(());
    }
    // renamed: the disk may be full. Not over a link, nor to another disk
    let link = new.is_symlink();
    if !link && std::fs::rename(&old, &new).is_ok() {
        return Ok(());
    }
    auris_core::write_atomic(&new, &std::fs::read(&old)?)
}

/// What the ids of the other files name.
#[derive(Default, Serialize, Deserialize)]
struct RecordsFile {
    tracks: Vec<Track>,
    albums: Vec<(String, Album)>,
    artists: Vec<(String, Artist)>,
}

/// The user data of a backup, read and checked.
#[derive(Default)]
pub struct UserBackup {
    data: UserData,
    /// Kinds it has, with their number of entries: the others stay as they are.
    kinds: BTreeMap<&'static str, serde_json::Value>,
    /// False for an Auris before #1165.
    has_records: bool,
    /// Ids of the sources of its `config.toml`, if it has one.
    sources: Option<HashSet<String>>,
}

/// What is read here of `config.toml`.
#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    sources: Vec<ConfigSource>,
}

#[derive(Deserialize)]
struct ConfigSource {
    id: String,
}

/// How many entries of a kind a backup has, and how many have no music here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Entries {
    pub saved: usize,
    /// No scan has found their file: they come back when one does.
    pub waiting: usize,
    /// Nothing tells what they are.
    pub not_found: usize,
}

/// What a restore did.
#[derive(Debug, Serialize)]
pub struct Restored {
    pub restored: BTreeMap<&'static str, serde_json::Value>,
    pub entries: BTreeMap<&'static str, Entries>,
    /// For the user, when some entries have no music.
    pub message: Option<String>,
}

impl UserBackup {
    /// Reads the files of a backup, by name. One that cannot be read refuses the
    /// whole backup; an unknown one is left to its reader.
    pub fn read(files: &[(String, Vec<u8>)]) -> Result<Self> {
        let mut b = UserBackup::default();
        for (name, bytes) in files {
            b.read_file(name, bytes)
                .map_err(|e| AurisError::other(format!("backup damaged, {name}: {e}")))?;
        }
        b.check_keys()?;
        Ok(b)
    }

    /// Everything that becomes the key of a record of the index.
    fn check_keys(&self) -> Result<()> {
        let data = &self.data;
        let ids = data.playlists.iter().map(|p| &p.id);
        let ids = ids.chain(data.shares.iter().map(|s| &s.token));
        let ids = ids.chain(data.bookmarks.iter().map(|b| &b.track_id));
        let ids = ids.chain(data.ratings.keys());
        let ids = ids.chain(data.match_choices.keys());
        let ids = ids.chain(data.tracks.iter().flat_map(|t| [&t.id, &t.uri]));
        let ids = ids.chain(data.albums.iter().flat_map(|(key, a)| [key, &a.id]));
        let mut ids = ids.chain(data.artists.iter().map(|(_, a)| &a.id));
        // the keys of the album and the artist of a track are made of them. A tag
        // can be there and empty: so is the key of its artist
        let names = data.tracks.iter().flat_map(|t| [&t.album, &t.album_artist]);
        let mut names = names.chain(data.artists.iter().map(|(key, _)| key));
        let endless = |key: &String| key.len() > MAX_KEY_BYTES;
        if ids.any(|id| id.is_empty() || endless(id)) || names.any(endless) {
            return Err(AurisError::other("backup damaged: empty or endless id"));
        }
        Ok(())
    }

    fn read_file(&mut self, name: &str, bytes: &[u8]) -> serde_json::Result<()> {
        fn json<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> serde_json::Result<T> {
            serde_json::from_slice(bytes)
        }
        let data = &mut self.data;
        let (kind, count) = match name {
            "data/favorites.json" => {
                data.favorites = json(bytes)?;
                ("favorites", true.into())
            }
            "data/pins.json" => {
                data.pins = json(bytes)?;
                ("pins", true.into())
            }
            "data/playlists.json" => {
                data.playlists = json(bytes)?;
                ("playlists", data.playlists.len().into())
            }
            "data/history.json" => {
                // the file has the most recent play first
                data.history = json(bytes)?;
                data.history.reverse();
                data.history.sort_by_key(|e| e.played_at);
                keep_last(&mut data.history, HISTORY_CAP);
                ("history", data.history.len().into())
            }
            "data/skips.json" => {
                data.skips = json(bytes)?;
                keep_last(&mut data.skips, SKIPS_CAP);
                ("skips", data.skips.len().into())
            }
            "data/shares.json" => {
                data.shares = json(bytes)?;
                ("shares", data.shares.len().into())
            }
            "data/app_queue.json" => {
                data.app_queue = json(bytes)?;
                ("app_queue", true.into())
            }
            "data/ratings.json" => {
                data.ratings = json(bytes)?;
                data.ratings.values_mut().for_each(|r| *r = (*r).min(5));
                ("ratings", data.ratings.len().into())
            }
            "data/bookmarks.json" => {
                data.bookmarks = json(bytes)?;
                ("bookmarks", data.bookmarks.len().into())
            }
            "data/match_choices.json" => {
                data.match_choices = json(bytes)?;
                ("match_choices", data.match_choices.len().into())
            }
            RECORDS => {
                let mut text = Vec::new();
                GzDecoder::new(bytes)
                    .take(MAX_RECORDS_BYTES)
                    .read_to_end(&mut text)
                    .map_err(serde_json::Error::io)?;
                let records: RecordsFile = json(&text)?;
                data.tracks = records.tracks;
                data.albums = records.albums;
                data.artists = records.artists;
                self.has_records = true;
                return Ok(());
            }
            "config.toml" => {
                // a damaged one is refused by who writes it
                let config = std::str::from_utf8(bytes).ok();
                let config = config.and_then(|text| toml::from_str::<Config>(text).ok());
                self.sources = config.map(|c| c.sources.into_iter().map(|s| s.id).collect());
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.kinds.insert(kind, count);
        Ok(())
    }

    /// Takes from `now` the kinds this backup does not have, and the playlists
    /// and share links made since: a restore never removes one.
    fn complete(&mut self, now: UserData) {
        let data = &mut self.data;
        let absent = |kind| !self.kinds.contains_key(kind);
        fn fill<T>(absent: bool, into: &mut T, now: T) {
            if absent {
                *into = now;
            }
        }
        fill(absent("favorites"), &mut data.favorites, now.favorites);
        fill(absent("pins"), &mut data.pins, now.pins);
        fill(absent("history"), &mut data.history, now.history);
        fill(absent("skips"), &mut data.skips, now.skips);
        fill(absent("ratings"), &mut data.ratings, now.ratings);
        fill(absent("bookmarks"), &mut data.bookmarks, now.bookmarks);
        fill(absent("app_queue"), &mut data.app_queue, now.app_queue);
        fill(
            absent("match_choices"),
            &mut data.match_choices,
            now.match_choices,
        );
        let ids: HashSet<String> = data.playlists.iter().map(|p| p.id.clone()).collect();
        let since = now.playlists.into_iter().filter(|p| !ids.contains(&p.id));
        data.playlists.extend(since);
        let tokens: HashSet<String> = data.shares.iter().map(|s| s.token.clone()).collect();
        let since = now
            .shares
            .into_iter()
            .filter(|s| !tokens.contains(&s.token));
        data.shares.extend(since);
    }

    fn message(&self, entries: &BTreeMap<&'static str, Entries>) -> Option<String> {
        let sum = |count: fn(&Entries) -> usize| entries.values().map(count).sum::<usize>();
        let (saved, waiting, not_found) =
            (sum(|e| e.saved), sum(|e| e.waiting), sum(|e| e.not_found));
        // ids are random: a library that has one of them is the one of the backup
        if !self.has_records && not_found == saved && saved > 0 {
            return Some(format!(
                "This backup comes from an older Auris, which did not save what its entries \
                 name: none of the {saved} can be found in this library. Only the Auris \
                 that made it can restore them: update it, then make a new backup."
            ));
        }
        let mut message = Vec::new();
        if not_found > 0 {
            message.push(format!(
                "{not_found} of {saved} entries name music that has left the library: they \
                 cannot be found."
            ));
        }
        if waiting > 0 {
            message.push(format!(
                "{waiting} of {saved} entries have no music in this library yet: they come \
                 back when a scan finds their files."
            ));
        }
        (!message.is_empty()).then(|| message.join(" "))
    }
}

fn keep_last<T>(list: &mut Vec<T>, count: usize) {
    list.drain(..list.len().saturating_sub(count));
}

impl Library {
    /// The user data as the files of a backup, by name.
    pub fn user_backup(&self) -> Result<Vec<(&'static str, Vec<u8>)>> {
        let view = self.store.view()?;
        let mut data = view.user_data()?;
        // `relink::follow_choices` needs those of the files chosen for Spotify tracks
        let mut saved: HashSet<String> = data.tracks.iter().map(|t| t.id.clone()).collect();
        for uri in data.match_choices.values() {
            if let Some(t) = known(view.track_by_uri(uri))?
                && is_file(&self.sources, &t)
                && saved.insert(t.id.clone())
            {
                data.tracks.push(t);
            }
        }
        drop(view);
        // they are large, and a scan reads them again
        data.tracks.iter_mut().for_each(|t| t.lyrics = None);
        // the keys of today, not those an older Auris gave them (#559)
        for (key, album) in &mut data.albums {
            *key = album_key_of(album);
        }
        for (key, artist) in &mut data.artists {
            *key = artist.name.to_lowercase();
        }
        data.history.reverse();
        let records = RecordsFile {
            tracks: data.tracks,
            albums: data.albums,
            artists: data.artists,
        };
        let mut compressed = GzEncoder::new(Vec::new(), Compression::default());
        compressed.write_all(&enc(&records)?)?;
        Ok(vec![
            ("data/favorites.json", enc(&data.favorites)?),
            ("data/pins.json", enc(&data.pins)?),
            ("data/playlists.json", enc(&data.playlists)?),
            ("data/history.json", enc(&data.history)?),
            ("data/skips.json", enc(&data.skips)?),
            ("data/shares.json", enc(&data.shares)?),
            ("data/app_queue.json", enc(&data.app_queue)?),
            ("data/ratings.json", enc(&data.ratings)?),
            ("data/bookmarks.json", enc(&data.bookmarks)?),
            ("data/match_choices.json", enc(&data.match_choices)?),
            (RECORDS, compressed.finish()?),
        ])
    }

    /// Replaces the user data by that of a backup, as one change, and finds the
    /// music it names in this library (see `relink`). Blocks: on the disk, and
    /// for a second or two on a large library.
    pub fn restore_user_data(&self, mut backup: UserBackup) -> Result<Restored> {
        let store = &*self.covers;
        let grouping = waiting(|| store.grouping.lock_or_recover());
        let mut next_sources = store.next_sources.lock_or_recover();
        let next = backup.sources.take().unwrap_or(next_sources.clone());
        let (new_records, entries) = self.change(|c| {
            let data = std::mem::take(&mut backup.data);
            let data = link(c, &self.sources, &next, data)?;
            // counted later, without what this library had
            let named: Vec<(&'static str, Vec<String>)> = data
                .entries()
                .into_iter()
                .map(|(kind, ids)| (kind, ids.into_iter().map(String::from).collect()))
                .collect();
            backup.data = data;
            backup.complete(c.user_data()?);

            let data = &backup.data;
            c.replace_all(data)?;
            let files = data.tracks.iter().filter(|t| is_file(&self.sources, t));
            let new = files
                .map(|t| &t.id)
                .chain(data.albums.iter().map(|(_, a)| &a.id))
                .chain(data.artists.iter().map(|(_, a)| &a.id));
            for id in new {
                c.set_restored(id, true)?;
            }
            let none = data.tracks.is_empty() && data.albums.is_empty() && data.artists.is_empty();
            Ok((!none, count(c, named)?))
        })?;
        *next_sources = next;
        drop((next_sources, grouping));
        if new_records && let Err(e) = groups::regroup(store, 0) {
            // done again at the next start or scan
            tracing::warn!("library: albums of the restored tracks not made: {e}");
        }
        self.invalidate();
        self.changes.playlists();
        if new_records {
            self.changes.database();
        }
        Ok(Restored {
            message: backup.message(&entries),
            restored: backup.kinds,
            entries,
        })
    }
}

/// Which of these ids have their music, or a record that waits for it.
fn count(
    view: &dyn View,
    named: Vec<(&'static str, Vec<String>)>,
) -> Result<BTreeMap<&'static str, Entries>> {
    let waiting = view.restored()?;
    let mut entries = BTreeMap::new();
    for (kind, ids) in named {
        let mut e = Entries {
            saved: ids.len(),
            ..Default::default()
        };
        for id in ids {
            let found = known(view.track(&id))?.is_some()
                || known(view.album(&id))?.is_some()
                || known(view.artist(&id))?.is_some();
            e.waiting += usize::from(waiting.contains(&id));
            e.not_found += usize::from(!found);
        }
        entries.insert(kind, e);
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a backup that has these records only.
    fn read_records(mut text: impl Read) -> Result<UserBackup> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        std::io::copy(&mut text, &mut gz).unwrap();
        UserBackup::read(&[(RECORDS.into(), gz.finish().unwrap())])
    }

    #[test]
    fn damaged_or_endless_records_are_refused_1165() {
        let none = br#"{"tracks":[],"albums":[],"artists":[]}"#;
        assert!(read_records(&none[..]).is_ok());
        assert!(read_records(&none[..9]).is_err());
        // good, then more spaces than the limit
        let spaces = std::io::repeat(b' ').take(MAX_RECORDS_BYTES);
        assert!(read_records(spaces.chain(&none[..])).is_err());

        let long = "x".repeat(MAX_KEY_BYTES + 1);
        for uri in ["", &long] {
            let t = Track::new(uri.into(), "s".into());
            let records = serde_json::json!({"tracks": [t], "albums": [], "artists": []});
            assert!(read_records(records.to_string().as_bytes()).is_err());
        }
    }
}
