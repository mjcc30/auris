//! What a scan does with each file: reads it, then stores it with others. One
//! change per file would wait for the disk at each of them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{Album, Artist, AurisError, Result, Track};
use auris_player::probe_meta_with_path;
use auris_sources::SourcesManager;
use auris_store::{Change, Digest};

use crate::covers::{CoverStore, digest_of};
use crate::index::merge_album_credits;
use crate::store::known;

/// A file that was read.
pub(crate) struct Probed {
    track: Track,
    picture: Option<(Digest, Vec<u8>)>,
}

/// Date of the last change of a file, in Unix seconds.
fn file_date(path: &std::path::Path) -> Option<i64> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

/// Extension of a URI, without its query and fragment.
pub(crate) fn extension_of(uri: &str) -> &str {
    let last = uri.rsplit('.').next().unwrap_or("");
    last.split(['?', '#']).next().unwrap_or("")
}

/// Reads the tags of a file.
pub(crate) async fn probe(
    sources: &Arc<SourcesManager>,
    uri: &str,
    // in bytes, from the listing of its folder
    size: Option<u64>,
) -> Result<Probed> {
    #[cfg(test)]
    if uri.contains("PANIC") {
        panic!("simulated probe panic");
    }
    let reader = sources.open_uri(uri).await?;
    // Local path if available: ffprobe probes the file directly (#54).
    let local_path = sources.local_path_for_uri(uri);
    let modified_at = local_path.as_deref().and_then(file_date);
    let (meta, _spec, dur) = probe_meta_with_path(reader, extension_of(uri), local_path)?;
    let (source_id, _) =
        auris_sources::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.into()))?;
    let mut t = Track::new(uri.to_string(), source_id);
    if let Some(v) = meta.title {
        t.title = v;
    }
    if let Some(v) = &meta.artist {
        t.artist = v.clone();
    }
    if let Some(v) = meta.album {
        t.album = v;
    }
    t.album_artist = meta
        .album_artist
        .or(meta.artist)
        .unwrap_or_else(|| "Artiste inconnu".into());
    t.track_number = meta.track_number;
    t.disc_number = meta.disc_number;
    t.year = meta.year;
    t.genre = meta.genre;
    // For DSD (DSF/DFF), the duration comes from the header's samples field,
    // not from the tagged metadata.
    t.duration_secs = meta.duration_secs.or(dur);
    t.format = meta.format;
    t.size_bytes = size;
    t.has_cover = meta.has_cover;
    // extended credits (#73)
    t.composer = meta.composer;
    t.producer = meta.producer;
    t.label = meta.label;
    t.publisher = meta.publisher;
    t.isrc = meta.isrc;
    t.copyright = meta.copyright;
    t.lyrics = meta.lyrics;
    t.mb_track_id = meta.mb_track_id;
    t.replay_gain = meta.replay_gain;
    // AI badge (#122): conservative heuristic on the title
    t.ai_flag = auris_core::detect_ai_title(&t.title).then_some(true);
    t.modified_at = modified_at;
    t.finalize_keys();
    Ok(Probed {
        track: t,
        picture: meta.cover.map(|bytes| (digest_of(&bytes), bytes)),
    })
}

const BATCH_FILES: usize = 100;
/// Pictures held in memory.
const BATCH_BYTES: usize = 16_000_000;
/// What a crash can take from a scan, as before this batch: sled wrote on a
/// timer of 500 ms.
const BATCH_TIME: Duration = Duration::from_millis(500);

/// Files read, and not stored yet.
#[derive(Default)]
pub(crate) struct Batch {
    files: Vec<Probed>,
    picture_bytes: usize,
    /// When the first of them was read.
    since: Option<Instant>,
    /// `CoverStore::resets` when the scan began.
    resets: u32,
}

impl Batch {
    pub(crate) fn new(resets: u32) -> Self {
        Batch {
            resets,
            ..Default::default()
        }
    }

    pub(crate) fn add(&mut self, file: Probed) {
        self.picture_bytes += file.picture.as_ref().map_or(0, |(_, bytes)| bytes.len());
        self.since.get_or_insert_with(Instant::now);
        self.files.push(file);
    }

    /// Time until `is_due`, if no other file comes.
    pub(crate) fn time_left(&self) -> Duration {
        let waited = self.since.map_or(Duration::ZERO, |since| since.elapsed());
        BATCH_TIME.saturating_sub(waited)
    }

    pub(crate) fn is_due(&self) -> bool {
        self.files.len() >= BATCH_FILES
            || self.picture_bytes >= BATCH_BYTES
            || self.time_left().is_zero()
    }

    /// Stores the files as one change, and tells what became of each one. Nothing
    /// of a library that was reset since.
    pub(crate) fn store(&mut self, covers: &CoverStore) -> Vec<(String, Result<()>)> {
        let files = std::mem::replace(self, Batch::new(self.resets)).files;
        if files.is_empty() {
            return Vec::new();
        }
        let _writing = covers.writing();
        if covers.resets() != self.resets {
            return Vec::new();
        }
        // a picture that cannot be written does not cost the track
        let pictures: Vec<Result<()>> = files
            .iter()
            .map(|file| match &file.picture {
                Some((digest, bytes)) => covers.write(digest, bytes),
                None => Ok(()),
            })
            .collect();
        let stored: Result<()> = covers.change(|c| {
            for (file, picture) in files.iter().zip(&pictures) {
                let id = store_track(c, file.track.clone())?;
                if picture.is_ok() {
                    c.set_cover(&id, file.picture.as_ref().map(|(digest, _)| digest))?;
                }
            }
            Ok(())
        });
        // one error for all of them, in the words of the disk
        let refused = stored.err().map(|e| match e {
            AurisError::DiskFull(text) => (true, text),
            e => (false, e.to_string()),
        });
        let uris = files.into_iter().map(|file| file.track.uri);
        uris.zip(pictures)
            .map(|(uri, picture)| match &refused {
                Some((true, text)) => (uri, Err(AurisError::DiskFull(text.clone()))),
                Some((false, text)) => (uri, Err(AurisError::other(text.clone()))),
                None => (uri, picture),
            })
            .collect()
    }
}

/// Stores a track, and its album and its artist if it is new. Returns the id it
/// has in the library.
fn store_track(c: &mut dyn Change, mut t: Track) -> Result<String> {
    // idempotent: an already indexed URI reuses its id (no duplicate on re-scan)
    match known(c.track_id(&t.uri))? {
        Some(id) => {
            // a rescan keeps the date the track entered the library (#926)
            if let Some(old) = known(c.track(&id))? {
                t.added_at = old.added_at;
            }
            t.id = id;
        }
        None => add_to_groups(c, &t)?,
    }
    c.put_track(&t)?;
    c.set_restored(&t.id, false)?;
    Ok(t.id)
}

fn add_to_groups(c: &mut dyn Change, t: &Track) -> Result<()> {
    let cover = || t.has_cover.then(|| t.id.clone());
    let mut album = known(c.album_by_key(&t.album_key))?.unwrap_or_else(|| Album {
        id: uuid::Uuid::new_v4().to_string(),
        title: t.album.clone(),
        artist: t.album_artist.clone(),
        // files are read in parallel: the regrouping at the end of the scan
        // gives the year (#1033)
        year: None,
        cover_track_id: None,
        track_count: 0,
        duration_secs: 0.0,
        label: None,
        publisher: None,
        copyright: None,
    });
    album.track_count += 1;
    album.duration_secs += t.duration_secs.unwrap_or(0.0);
    album.cover_track_id = album.cover_track_id.or_else(cover);
    merge_album_credits(&mut album, t);
    c.put_album(&t.album_key, &album)?;

    let mut artist = known(c.artist_by_key(&t.artist_key))?.unwrap_or_else(|| Artist {
        id: uuid::Uuid::new_v4().to_string(),
        name: t.album_artist.clone(),
        album_count: 0,
        cover_track_id: None,
    });
    // the album keys of an artist start with "<artist_key>|"
    artist.album_count = c.album_count(&format!("{}|", t.artist_key))?;
    artist.cover_track_id = artist.cover_track_id.or_else(cover);
    c.put_artist(&t.artist_key, &artist)?;
    Ok(())
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
