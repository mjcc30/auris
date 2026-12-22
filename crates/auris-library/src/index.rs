//! Writing the index: probing a file, storing its track and the album/artist
//! aggregates, purging a source.

use std::sync::Arc;

use auris_core::{Album, Artist, AurisError, Result, Track};
use auris_player::probe_meta_with_path;
use auris_sources::SourcesManager;

use crate::{
    Library, TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_ARTIST_BY_KEY, TREE_ARTISTS, TREE_BY_URI,
    TREE_COVERS, TREE_TRACKS, dec, enc, se,
};

impl Library {
    /// Inserts or replaces a track in the index (idempotent by id and by URI).
    /// Used for tracks played outside a scan (folder browsed directly).
    pub fn upsert_track(&self, t: &Track) -> Result<()> {
        self.tree(TREE_TRACKS)
            .insert(t.id.as_bytes(), enc(t)?)
            .map_err(se)?;
        self.tree(TREE_BY_URI)
            .insert(t.uri.as_bytes(), enc(&t.id)?)
            .map_err(se)?;
        self.invalidate();
        Ok(())
    }
}

pub(crate) fn album_key_of(a: &Album) -> String {
    // Same normalization as Track::finalize_keys (#559, multi-disc albums).
    Track::album_key_for(&a.artist, &a.title)
}

/// Fills album credits (label/publisher/copyright) from a track (#73):
/// the first value found wins.
fn merge_album_credits(a: &mut Album, t: &Track) {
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

/// Probes a file and records it in the index.
pub(crate) async fn probe_and_store(
    db: &sled::Db,
    sources: &Arc<SourcesManager>,
    uri: &str,
) -> Result<()> {
    #[cfg(test)]
    if uri.contains("PANIC") {
        panic!("simulated probe panic");
    }
    let reader = sources.open_uri(uri).await?;
    let ext = uri
        .rsplit('.')
        .next()
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_string();
    // Local path if available: ffprobe probes the file directly (#54).
    let local_path = sources.local_path_for_uri(uri);
    let (meta, _spec, dur) = probe_meta_with_path(reader, &ext, local_path)?;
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
    // AI badge (#122): conservative heuristic on the title
    t.ai_flag = if auris_core::detect_ai_title(&t.title) {
        Some(true)
    } else {
        None
    };
    t.finalize_keys();

    let tracks = db
        .open_tree(TREE_TRACKS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let by_uri = db
        .open_tree(TREE_BY_URI)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let covers = db
        .open_tree(TREE_COVERS)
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
                            year: t.year,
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
            // count of distinct albums of the artist
            let n = album_by_key
                .iter()
                .filter_map(|r| r.ok())
                .filter(|(k, _)| {
                    // album key starting with "<artist_key>|"
                    k.starts_with(format!("{}|", t.artist_key).as_bytes())
                })
                .count();
            a.album_count = n;
            if a.cover_track_id.is_none() && t.has_cover {
                a.cover_track_id = Some(t.id.clone());
            }
            artists.insert(artist_id.as_bytes(), enc(&a)?).map_err(se)?;
        }
    } // end if is_new

    if let Some(c) = &meta.cover {
        covers.insert(t.id.as_bytes(), c.clone()).map_err(se)?;
    }
    by_uri.insert(uri.as_bytes(), enc(&t.id)?).map_err(se)?;
    tracks.insert(t.id.as_bytes(), enc(&t)?).map_err(se)?;
    let _ = rel;
    Ok(())
}

/// Deletes all tracks of a source (clean rescan).
pub fn purge_source(db: &sled::Db, source_id: &str) -> Result<usize> {
    let tracks = db
        .open_tree(TREE_TRACKS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let by_uri = db
        .open_tree(TREE_BY_URI)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let covers = db
        .open_tree(TREE_COVERS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let mut ids: Vec<String> = Vec::new();
    let mut uris: Vec<Vec<u8>> = Vec::new();
    for (_, v) in tracks.iter().flatten() {
        if let Ok(t) = dec::<Track>(&v)
            && t.source_id == source_id
        {
            ids.push(t.id.clone());
            uris.push(t.uri.clone().into_bytes());
        }
    }
    let n = ids.len();
    for id in &ids {
        tracks.remove(id.as_bytes()).map_err(se)?;
        covers.remove(id.as_bytes()).map_err(se)?;
    }
    for u in &uris {
        by_uri.remove(u).map_err(se)?;
    }
    Ok(n)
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
