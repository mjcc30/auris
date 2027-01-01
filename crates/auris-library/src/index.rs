//! Writing the index outside a scan, and the keys of its albums.

use auris_core::{Album, Result, Track};
use auris_sources::parse_src_uri;
use auris_store::{RecordKind, View};

use crate::Library;
use crate::groups::regroup_in;
use crate::store::known;

impl Library {
    /// Inserts or replaces a track in the index (idempotent by id and by URI).
    /// Used for tracks played outside a scan (folder browsed directly).
    pub fn upsert_track(&self, t: &Track) -> Result<()> {
        self.upsert_tracks([&mut t.clone()])
    }

    /// `upsert_track` for several tracks, in one change. Each one takes the id
    /// that the library has for its address.
    pub fn upsert_tracks<'a>(&self, tracks: impl IntoIterator<Item = &'a mut Track>) -> Result<()> {
        // before the change: what gives the tracks may ask the library
        let tracks: Vec<_> = tracks.into_iter().collect();
        // no wait for a scan that is writing
        if let Some(ids) = self.read_list(|v| ids_if_stored(v, &tracks)) {
            tracks.into_iter().zip(ids).for_each(|(t, id)| t.id = id);
            return Ok(());
        }
        let new = self.change(|c| {
            let mut new = false;
            for t in tracks {
                match known(c.track_id(&t.uri))? {
                    Some(id) => t.id = id,
                    None => new = true,
                }
                c.put_track(t)?;
            }
            Ok(new)
        })?;
        self.invalidate();
        // a track played again is no news for the apps
        if new {
            self.changes.database();
        }
        Ok(())
    }

    /// Deletes all tracks of a source, and the covers only they used.
    pub fn purge_source(&self, source_id: &str) -> Result<usize> {
        let gone = self.change(|c| {
            let mut gone = Vec::new();
            c.each_track(&mut |t| {
                if t.source_id == source_id {
                    gone.push(t.id);
                }
            })?;
            if c.damaged() > 0 {
                // their address tells their source; left there, they would stop
                // every regrouping
                let lost = c.lost()?.into_iter();
                let lost = lost.filter(|l| l.kind == RecordKind::Track && l.damaged);
                let of_source =
                    |uri: &str| parse_src_uri(uri).is_some_and(|(id, _)| id == source_id);
                gone.extend(lost.filter(|l| of_source(&l.key)).map(|l| l.id));
            }
            for id in &gone {
                c.remove_track(id)?;
                c.set_cover(id, None)?;
            }
            regroup_in(c)?;
            Ok(gone.len())
        })?;
        self.invalidate();
        if gone > 0 {
            self.changes.database();
        }
        self.covers.sweep()?;
        Ok(gone)
    }
}

/// The ids of these tracks, if the index has each of them as it is.
fn ids_if_stored(
    view: &dyn View,
    tracks: &[&mut Track],
) -> auris_store::Result<Option<Vec<String>>> {
    let mut ids = Vec::new();
    for t in tracks {
        let Some(old) = known(view.track_by_uri(&t.uri))? else {
            return Ok(None);
        };
        let new = Track {
            id: old.id.clone(),
            ..(**t).clone()
        };
        match (serde_json::to_vec(&old), serde_json::to_vec(&new)) {
            (Ok(a), Ok(b)) if a == b => ids.push(old.id),
            _ => return Ok(None),
        }
    }
    Ok(Some(ids))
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
