//! What a batch of a scan stores, and when.

use std::path::PathBuf;

use super::*;
use crate::Library;

struct Fixture {
    root: PathBuf,
    lib: Library,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("auris-probe-{}", uuid::Uuid::new_v4()));
    let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
    let lib = Library::open(&root, sources).unwrap();
    Fixture { root, lib }
}

fn file(name: &str, picture: Option<&[u8]>) -> Probed {
    let mut track = Track::new(format!("src://s/{name}.mp3"), "s".into());
    track.has_cover = picture.is_some();
    track.finalize_keys();
    Probed {
        track,
        picture: picture.map(|bytes| (digest_of(bytes), bytes.to_vec())),
    }
}

#[test]
fn a_batch_is_stored_when_it_is_old_or_large_1166() {
    let mut batch = Batch::default();
    assert!(!batch.is_due());
    for n in 0..BATCH_FILES {
        assert!(!batch.is_due(), "{n}");
        batch.add(file("1", None));
    }
    assert!(batch.is_due());

    let mut batch = Batch::default();
    batch.add(file("1", Some(&vec![0; BATCH_BYTES])));
    assert!(batch.is_due());

    let mut batch = Batch::default();
    batch.add(file("1", None));
    assert!(batch.time_left() > Duration::ZERO && !batch.is_due());
    batch.since = Instant::now().checked_sub(BATCH_TIME);
    assert!(batch.is_due());
}

#[test]
fn the_files_of_a_batch_share_their_album_1166() {
    let f = fixture();
    let mut batch = Batch::default();
    for name in ["1", "2", "3"] {
        batch.add(file(name, Some(b"picture")));
    }
    let stored = batch.store(&f.lib.covers);
    assert_eq!(stored.iter().filter(|(_, done)| done.is_ok()).count(), 3);
    assert!(batch.store(&f.lib.covers).is_empty(), "stored once");
    let (albums, artists) = (f.lib.albums(), f.lib.artists());
    assert_eq!((albums.len(), albums[0].track_count), (1, 3));
    assert_eq!((artists.len(), artists[0].album_count), (1, 1));
}

/// A picture that cannot be written is an error of its file, which is stored.
#[test]
fn a_lost_picture_does_not_cost_the_track_1166() {
    let f = fixture();
    let covers = f.root.join(crate::covers::COVERS_DIR);
    std::fs::remove_dir_all(&covers).unwrap();
    std::fs::write(&covers, b"no folder to write to").unwrap();
    let mut batch = Batch::default();
    batch.add(file("1", Some(b"picture")));
    batch.add(file("2", None));
    let stored = batch.store(&f.lib.covers);
    let failed: Vec<_> = stored.iter().filter(|(_, done)| done.is_err()).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "src://s/1.mp3");
    assert_eq!(f.lib.track_count(), 2);
}

/// Played again from an online catalogue: its favorite and playlists stay its own.
#[test]
fn a_track_met_again_keeps_its_id_1166() {
    let f = fixture();
    let new = || Track::new("src://web/1".into(), "web".into());
    let mut tracks = [new(), new()];
    f.lib.upsert_tracks(&mut tracks).unwrap();
    assert_eq!(tracks[0].id, tracks[1].id);
    f.lib.upsert_track(&new()).unwrap();
    assert_eq!(f.lib.track_count(), 1);
    assert!(f.lib.track(&tracks[0].id).is_some());
}
