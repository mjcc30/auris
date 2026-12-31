//! Writing the index: probing a file, storing its track and the album/artist
//! aggregates, purging a source.

use std::sync::Arc;

use auris_core::{Album, Artist, AurisError, MutexExt, Result, Track};
use auris_player::probe_meta_with_path;
use auris_sources::SourcesManager;

use crate::covers::CoverStore;
use crate::{
    Library, TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_ARTIST_BY_KEY, TREE_ARTISTS, TREE_BY_URI,
    TREE_TRACKS, dec, enc, groups, relink, se,
};

impl Library {
    /// Inserts or replaces a track in the index (idempotent by id and by URI).
    /// Used for tracks played outside a scan (folder browsed directly).
    pub fn upsert_track(&self, t: &Track) -> Result<()> {
        self.tree(TREE_TRACKS)
            .insert(t.id.as_bytes(), enc(t)?)
            .map_err(se)?;
        let known = self
            .tree(TREE_BY_URI)
            .insert(t.uri.as_bytes(), enc(&t.id)?)
            .map_err(se)?
            .is_some();
        self.invalidate();
        // a track played again is no news for the apps
        if !known {
            self.changes.database();
        }
        Ok(())
    }

    /// Deletes all tracks of a source, and the covers only they used.
    pub fn purge_source(&self, source_id: &str) -> Result<usize> {
        let mut gone = Vec::new();
        for (_, v) in self.tree(TREE_TRACKS).iter().flatten() {
            if let Ok(t) = dec::<Track>(&v)
                && t.source_id == source_id
            {
                gone.push((t.id, t.uri));
            }
        }
        for (id, uri) in &gone {
            self.tree(TREE_TRACKS).remove(id).map_err(se)?;
            self.tree(TREE_BY_URI).remove(uri).map_err(se)?;
            self.covers.forget(id)?;
        }
        groups::regroup(&self.covers, 0)?;
        self.covers.settle()?;
        self.invalidate();
        if !gone.is_empty() {
            self.changes.database();
        }
        Ok(gone.len())
    }
}

pub(crate) fn album_key_of(a: &Album) -> String {
    // Same normalization as Track::finalize_keys (#559, multi-disc albums).
    Track::album_key_for(&a.artist, &a.title)
}

/// Key of the album of a track, to compare with `album_key_of`. The stored
/// `album_key` is another one if an Auris older than #559 indexed it (#943).
pub(crate) fn album_key_of_track(t: &Track) -> String {
    Track::album_key_for(&t.album_artist, &t.album)
}

/// Whether two tracks have the same `album_key_of_track`, without computing
/// it: it is slow. Tracks of one album follow each other in `tracks()`.
pub(crate) fn same_album(a: &Track, b: &Track) -> bool {
    a.album == b.album && a.album_artist == b.album_artist
}

/// Fills album credits (label/publisher/copyright) from a track (#73):
/// the first value found wins.
pub(crate) fn merge_album_credits(a: &mut Album, t: &Track) {
    if a.label.is_none() {
        a.label = t.label.clone();
    }
    if a.publisher.is_none() {
        a.publisher = t.publisher.clone();
    }
    if a.copyright.is_none() {
        a.copyright = t.copyright.clone();
    }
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

/// Probes a file and records it in the index.
pub(crate) async fn probe_and_store(
    covers: &CoverStore,
    sources: &Arc<SourcesManager>,
    uri: &str,
    // in bytes, from the listing of its folder
    size: Option<u64>,
) -> Result<()> {
    #[cfg(test)]
    if uri.contains("PANIC") {
        panic!("simulated probe panic");
    }
    let reader = sources.open_uri(uri).await?;
    // Local path if available: ffprobe probes the file directly (#54).
    let local_path = sources.local_path_for_uri(uri);
    let modified_at = local_path.as_deref().and_then(file_date);
    let (meta, _spec, dur) = probe_meta_with_path(reader, extension_of(uri), local_path)?;
    let (source_id, rel) =
        auris_sources::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.into()))?;
    let mut t = Track::new(uri.to_string(), source_id);
    if let Some(v) = &meta.title {
        t.title = v.clone();
    }
    if let Some(v) = &meta.artist {
        t.artist = v.clone();
    }
    if let Some(v) = &meta.album {
        t.album = v.clone();
    }
    t.album_artist = meta
        .album_artist
        .clone()
        .or(meta.artist.clone())
        .unwrap_or_else(|| "Artiste inconnu".into());
    t.track_number = meta.track_number;
    t.disc_number = meta.disc_number;
    t.year = meta.year;
    t.genre = meta.genre.clone();
    // For DSD (DSF/DFF), the duration comes from the header's samples field,
    // not from the tagged metadata.
    t.duration_secs = meta.duration_secs.or(dur);
    t.format = meta.format;
    t.size_bytes = size;
    t.has_cover = meta.has_cover;
    // extended credits (#73)
    t.composer = meta.composer.clone();
    t.producer = meta.producer.clone();
    t.label = meta.label.clone();
    t.publisher = meta.publisher.clone();
    t.isrc = meta.isrc.clone();
    t.copyright = meta.copyright.clone();
    t.lyrics = meta.lyrics.clone();
    t.mb_track_id = meta.mb_track_id.clone();
    t.replay_gain = meta.replay_gain;
    // AI badge (#122): conservative heuristic on the title
    t.ai_flag = if auris_core::detect_ai_title(&t.title) {
        Some(true)
    } else {
        None
    };
    t.modified_at = modified_at;
    t.finalize_keys();

    let db = &covers.db;
    let tracks = db
        .open_tree(TREE_TRACKS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let by_uri = db
        .open_tree(TREE_BY_URI)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let albums = db
        .open_tree(TREE_ALBUMS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let album_by_key = db
        .open_tree(TREE_ALBUM_BY_KEY)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let artists = db
        .open_tree(TREE_ARTISTS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let artist_by_key = db
        .open_tree(TREE_ARTIST_BY_KEY)
        .map_err(|e| AurisError::Storage(e.to_string()))?;

    // no regrouping between the entries of a new album and its first track
    let _grouping = covers.grouping.lock_or_recover();
    // idempotent: an already indexed URI reuses its id (no duplicate on re-scan)
    let existing: Option<String> = by_uri
        .get(uri.as_bytes())
        .map_err(se)?
        .map(|v| dec(&v))
        .transpose()?;
    let is_new = existing.is_none();
    if let Some(id) = existing {
        // a rescan keeps the date the track entered the library (#926)
        if let Some(v) = tracks.get(id.as_bytes()).map_err(se)?
            && let Ok(old) = dec::<Track>(&v)
        {
            t.added_at = old.added_at;
        }
        t.id = id;
    }

    if is_new {
        // artist
        let artist_id = match artist_by_key.get(t.artist_key.as_bytes()).map_err(se)? {
            Some(v) => dec::<String>(&v)?,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                artist_by_key
                    .insert(t.artist_key.as_bytes(), enc(&id)?)
                    .map_err(se)?;
                artists
                    .insert(
                        id.as_bytes(),
                        enc(&Artist {
                            id: id.clone(),
                            name: t.album_artist.clone(),
                            album_count: 0,
                            cover_track_id: if t.has_cover {
                                Some(t.id.clone())
                            } else {
                                None
                            },
                        })?,
                    )
                    .map_err(se)?;
                id
            }
        };

        // album
        let album_id = match album_by_key.get(t.album_key.as_bytes()).map_err(se)? {
            Some(v) => dec::<String>(&v)?,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                album_by_key
                    .insert(t.album_key.as_bytes(), enc(&id)?)
                    .map_err(se)?;
                albums
                    .insert(
                        id.as_bytes(),
                        enc(&Album {
                            id: id.clone(),
                            title: t.album.clone(),
                            artist: t.album_artist.clone(),
                            // files are read in parallel: the regrouping at
                            // the end of the scan gives the year (#1033)
                            year: None,
                            cover_track_id: None,
                            track_count: 0,
                            duration_secs: 0.0,
                            label: t.label.clone(),
                            publisher: t.publisher.clone(),
                            copyright: t.copyright.clone(),
                        })?,
                    )
                    .map_err(se)?;
                id
            }
        };

        // updates the album/artist aggregates
        if let Some(v) = albums.get(album_id.as_bytes()).map_err(se)? {
            let mut a: Album = dec(&v)?;
            a.track_count += 1;
            a.duration_secs += t.duration_secs.unwrap_or(0.0);
            if a.cover_track_id.is_none() && t.has_cover {
                a.cover_track_id = Some(t.id.clone());
            }
            merge_album_credits(&mut a, &t);
            albums.insert(album_id.as_bytes(), enc(&a)?).map_err(se)?;
        }
        if let Some(v) = artists.get(artist_id.as_bytes()).map_err(se)? {
            let mut a: Artist = dec(&v)?;
            // the album keys of an artist start with "<artist_key>|"
            a.album_count = album_by_key
                .scan_prefix(format!("{}|", t.artist_key))
                .flatten()
                .count();
            if a.cover_track_id.is_none() && t.has_cover {
                a.cover_track_id = Some(t.id.clone());
            }
            artists.insert(artist_id.as_bytes(), enc(&a)?).map_err(se)?;
        }
    } // end if is_new

    by_uri.insert(uri.as_bytes(), enc(&t.id)?).map_err(se)?;
    tracks.insert(t.id.as_bytes(), enc(&t)?).map_err(se)?;
    relink::found(db, &t.id)?;
    // last: a full disk costs the picture, not the track
    match &meta.cover {
        Some(c) => covers.put(&t.id, c)?,
        None => covers.forget(&t.id)?,
    }
    let _ = rel;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_key_of_delegue_a_album_key_for_559() {
        let a = Album {
            id: "al1".into(),
            title: "What's Going On [Deluxe Edition], Disc 2".into(),
            artist: "Marvin Gaye".into(),
            year: Some(1971),
            cover_track_id: None,
            track_count: 2,
            duration_secs: 0.0,
            label: None,
            publisher: None,
            copyright: None,
        };
        // multi-disc normalization must match the track key (#559)
        assert_eq!(
            album_key_of(&a),
            Track::album_key_for("Marvin Gaye", "What's Going On (Deluxe Edition)")
        );
    }
    fn track_with_credits() -> Track {
        let mut t = Track::new("src://s/a.flac".into(), "s".into());
        t.label = Some("Deutsche Grammophon".into());
        t.publisher = Some("DG".into());
        t.copyright = Some("© 2018".into());
        t
    }

    #[test]
    fn credits_album_remplis_depuis_la_piste() {
        let mut a = Album {
            id: "a1".into(),
            title: "Album".into(),
            artist: "Artiste".into(),
            year: None,
            cover_track_id: None,
            track_count: 0,
            duration_secs: 0.0,
            label: None,
            publisher: None,
            copyright: None,
        };
        merge_album_credits(&mut a, &track_with_credits());
        assert_eq!(a.label.as_deref(), Some("Deutsche Grammophon"));
        assert_eq!(a.publisher.as_deref(), Some("DG"));
        assert_eq!(a.copyright.as_deref(), Some("© 2018"));
        // a second track does not overwrite
        let mut t2 = Track::new("src://s/b.flac".into(), "s".into());
        t2.label = Some("Autre label".into());
        merge_album_credits(&mut a, &t2);
        assert_eq!(a.label.as_deref(), Some("Deutsche Grammophon"));
    }
}
