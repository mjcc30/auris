//! An index as sled holds it, written here without Auris: by a version that kept
//! the pictures in it (before #935), with entries that lost their key, or damaged.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use auris_core::{FavKind, Track};
use auris_sources::SourcesManager;

use crate::Library;

const TRACKS: usize = 24;
const COVER_BYTES: usize = 150_000;
const INDEX: &str = "library";
const COPY: &str = "library-new";
const OLD: &str = "library-old";
const COVERS: &str = "library-covers";

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// How a library on sled is opened.
#[derive(Clone, Copy, PartialEq)]
enum Start {
    /// It could not be converted.
    OnSled,
    Converted,
}
use Start::{Converted, OnSled};

/// sled releases its files a moment after it is closed.
fn retry<T, E: std::fmt::Debug>(mut f: impl FnMut() -> Result<T, E>) -> T {
    for _ in 0..100 {
        if let Ok(v) = f() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f().unwrap()
}

fn uri(n: usize) -> String {
    format!("src://s/{n:02}.flac")
}

/// The picture of a track: one per album of 6.
fn picture(n: usize) -> Vec<u8> {
    let album = (n / 6) as u8;
    (0..COVER_BYTES).map(|i| album ^ (i % 251) as u8).collect()
}

fn folder() -> Folder {
    let name = format!("auris-older-{}", uuid::Uuid::new_v4());
    Folder(std::env::temp_dir().join(name))
}

impl Folder {
    fn dir(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn library(&self) -> Library {
        self.start(OnSled)
    }

    fn start(&self, how: Start) -> Library {
        let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
        if how == OnSled {
            return retry(|| Library::open_on(&self.0, sources.clone(), None));
        }
        let lib = retry(|| Library::open(&self.0, sources.clone()));
        assert!(self.dir("library.sqlite").exists());
        lib
    }

    /// Writes in the index while no Auris has it.
    fn edit(&self, edit: impl FnOnce(&sled::Db)) {
        let db = retry(|| sled::open(self.dir(INDEX)));
        edit(&db);
        db.flush().unwrap();
    }

    /// Puts the pictures where an Auris older than #935 stores them.
    fn store_as_before_935(&self, ids: &[String]) {
        self.edit(|db| {
            db.drop_tree("cover_refs").unwrap();
            let covers = db.open_tree("covers").unwrap();
            for (n, id) in ids.iter().enumerate() {
                covers.insert(id, picture(n)).unwrap();
            }
        });
    }

    fn assert_index_whole(&self, lib: &Library) {
        assert_eq!(lib.track_count(), TRACKS);
        assert_eq!(
            lib.playlist(&lib.playlists()[0].id).unwrap().1.len(),
            TRACKS
        );
        assert_eq!(lib.bio_get("alpha").as_deref(), Some("A band."));
        assert_eq!(lib.loudness_count(), 1);
    }

    fn wait_moved(&self) {
        for _ in 0..600 {
            if !self.dir(OLD).exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("library-old still there");
    }

    /// Opens the library, waits for the end of the move, checks it all.
    fn assert_migrates(&self) {
        let lib = self.library();
        self.assert_index_whole(&lib);
        self.wait_moved();
        for n in 0..TRACKS {
            let id = lib.get_by_uri(&uri(n)).unwrap().id;
            assert!(lib.cover(&id).as_deref() == Some(&picture(n)[..]), "{n}");
        }
        assert_eq!(count(&self.dir(COVERS)), TRACKS / 6);
        self.assert_index_whole(&lib);
        assert!(!self.dir(COPY).exists());
    }
}

fn count(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

fn old_index() -> (Folder, Vec<String>) {
    let f = folder();
    let lib = f.library();
    let tracks = (0..TRACKS).map(|n| {
        let mut t = Track::new(uri(n), "s".into());
        t.has_cover = true;
        t.finalize_keys();
        t
    });
    let mut tracks: Vec<_> = tracks.collect();
    lib.upsert_tracks(&mut tracks).unwrap();
    let ids: Vec<_> = tracks.into_iter().map(|t| t.id).collect();
    lib.create_playlist("Mine", ids.clone()).unwrap();
    lib.bio_set("alpha", "A band.").unwrap();
    lib.loudness_set(&ids[0], -14.0).unwrap();
    drop(lib);
    f.store_as_before_935(&ids);
    (f, ids)
}

#[test]
fn an_old_index_is_migrated_whole_935() {
    let (old, _) = old_index();
    old.assert_migrates();
    let files = std::fs::read_dir(old.dir(INDEX)).unwrap();
    let index: u64 = files
        .map(|e| e.unwrap())
        .filter(|e| e.file_name() != "reserve")
        .map(|e| e.metadata().unwrap().len())
        .sum();
    assert!(index < COVER_BYTES as u64 * 10, "{index} bytes");
    assert_eq!(count(&old.dir(INDEX).join("blobs")), 0);
    // nothing left to do at the next start
    old.assert_migrates();
}

/// What the conversion does instead: the pictures go to files, and the old folder
/// stays as it is.
#[test]
fn an_old_index_is_converted_whole_1166() {
    let (old, _) = old_index();
    let files = || {
        let entries = std::fs::read_dir(old.dir(INDEX)).unwrap().flatten();
        let mut files: Vec<_> = entries
            .map(|e| (e.file_name(), e.metadata().unwrap().len()))
            .collect();
        files.sort();
        files
    };
    let before = files();
    for _ in 0..2 {
        let lib = old.start(Converted);
        old.assert_index_whole(&lib);
        for n in 0..TRACKS {
            let id = lib.get_by_uri(&uri(n)).unwrap().id;
            assert!(lib.cover(&id).as_deref() == Some(&picture(n)[..]), "{n}");
        }
        assert_eq!(count(&old.dir(COVERS)), TRACKS / 6);
        assert_eq!(files(), before);
    }
}

#[test]
fn covers_that_cannot_be_moved_are_still_served_935() {
    for how in [OnSled, Converted] {
        let (old, ids) = old_index();
        // a file where the copy goes: neither removed nor opened as a folder
        std::fs::write(old.dir(COPY), b"").unwrap();
        let lib = old.start(how);
        old.assert_index_whole(&lib);
        for (n, id) in ids.iter().enumerate() {
            assert!(lib.has_cover_stored(id));
            assert!(lib.cover(id).as_deref() == Some(&picture(n)[..]));
        }
        assert_eq!(lib.purge_source("s").unwrap(), TRACKS);
        assert!(!lib.has_cover_stored(&ids[0]));
    }
}

#[test]
fn an_index_used_again_by_an_older_auris_is_migrated_again_935() {
    let (old, ids) = old_index();
    old.assert_migrates();
    drop(old.library());
    old.store_as_before_935(&ids);
    retry(|| std::fs::remove_dir_all(old.dir(COVERS)));
    old.assert_migrates();
}

/// An index stopped once its pictures are in `library-old`, where the last one
/// written is then damaged.
fn damaged_while_it_moves(how: impl Fn(&Path)) -> (Folder, Vec<String>) {
    let (old, ids) = old_index();
    let blobs = old.dir(OLD).join("blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    for (from, to) in [
        (INDEX.into(), old.dir(OLD)),
        (format!("{INDEX}/blobs"), blobs),
    ] {
        for file in std::fs::read_dir(old.dir(&from)).unwrap() {
            let file = file.unwrap();
            if file.file_type().unwrap().is_file() {
                retry(|| std::fs::copy(file.path(), to.join(file.file_name())));
            }
        }
    }
    old.edit(|db| assert!(db.drop_tree("covers").unwrap()));
    // opened twice, sled trusts its snapshot instead of reading everything
    drop(retry(|| sled::open(old.dir(OLD))));
    let lsn = |p: &PathBuf| p.file_name()?.to_str()?.parse::<i64>().ok();
    let blobs = std::fs::read_dir(old.dir(OLD).join("blobs")).unwrap();
    let last = blobs.map(|e| e.unwrap().path()).max_by_key(lsn).unwrap();
    retry(|| std::fs::OpenOptions::new().write(true).open(&last));
    how(&last);
    (old, ids)
}

#[test]
fn a_lost_picture_does_not_stop_the_others_935() {
    for how in [OnSled, Converted] {
        let (old, ids) = damaged_while_it_moves(|blob| std::fs::remove_file(blob).unwrap());
        let lib = old.start(how);
        if how == OnSled {
            old.wait_moved();
        }
        old.assert_index_whole(&lib);
        let mut kept = 0;
        for (n, id) in ids.iter().enumerate() {
            if let Some(cover) = lib.cover(id) {
                assert!(cover == picture(n));
                kept += 1;
            }
        }
        // sled stores several pictures per page: more than one can be lost
        assert!((1..TRACKS).contains(&kept), "{kept} covers kept");
    }
}

/// sled then refuses to open the whole database.
#[test]
fn a_damaged_old_index_costs_covers_not_tracks_935() {
    for how in [OnSled, Converted] {
        let (old, ids) = damaged_while_it_moves(|blob| std::fs::write(blob, b"damaged").unwrap());
        assert!(sled::open(old.dir(OLD)).is_err());
        let lib = old.start(how);
        old.assert_index_whole(&lib);
        assert_eq!(lib.cover(&ids[0]), None);
        lib.put_cover(&ids[0], b"read again by a scan").unwrap();
        assert!(lib.has_cover_stored(&ids[0]));
    }
}

/// Before #939 an album could be left without a key: its tracks find it again.
#[test]
fn an_album_without_a_key_is_found_again_or_removed_1166() {
    for how in [OnSled, Converted] {
        let f = folder();
        let lib = f.library();
        let mut t = Track::new("src://s/1.mp3".into(), "s".into());
        (t.album, t.album_artist) = ("One".into(), "Alpha".into());
        t.finalize_keys();
        lib.upsert_track(&t).unwrap();
        lib.purge_source("none").unwrap();
        let id = lib.albums()[0].id.clone();
        lib.toggle_favorite(FavKind::Album, &id).unwrap();
        drop(lib);
        f.edit(|db| {
            let albums = db.open_tree("albums").unwrap();
            let album = String::from_utf8(albums.get(&id).unwrap().unwrap().to_vec()).unwrap();
            let other = album.replace(&id, "gone").replace("One", "No track");
            albums.insert("gone", other.as_bytes()).unwrap();
            db.open_tree("album_by_key").unwrap().clear().unwrap();
        });

        let lib = f.start(how);
        lib.purge_source("none").unwrap();
        let albums: Vec<_> = lib.albums().into_iter().map(|a| a.id).collect();
        assert_eq!(albums, std::slice::from_ref(&id));
        assert_eq!(lib.album_id_of(&t, &Default::default()), Some(id));
        assert_eq!(lib.favorite_albums().len(), 1);
    }
}

#[test]
fn a_record_that_cannot_be_read_is_written_again_939() {
    let damages: [fn(&sled::Tree, &str); 2] = [
        |albums, id| drop(albums.insert(id, b"{").unwrap()),
        |albums, _| albums.clear().unwrap(),
    ];
    for (how, damage) in [OnSled, Converted]
        .into_iter()
        .flat_map(|how| damages.map(|damage| (how, damage)))
    {
        let f = folder();
        let lib = f.library();
        let mut t = Track::new("src://s/1.mp3".into(), "s".into());
        (t.album, t.album_artist) = ("One".into(), "Alpha".into());
        t.finalize_keys();
        lib.upsert_track(&t).unwrap();
        lib.purge_source("none").unwrap();
        let id = lib.albums()[0].id.clone();
        drop(lib);
        f.edit(|db| damage(&db.open_tree("albums").unwrap(), &id));
        let lib = f.start(how);
        lib.purge_source("none").unwrap();
        assert_eq!(lib.albums()[0].title, "One");
    }
}

/// An album whose tracks cannot all be read stays: they may be its own.
#[test]
fn damaged_tracks_remove_no_album_1166() {
    for how in [OnSled, Converted] {
        let f = folder();
        let lib = f.library();
        for name in ["One", "Two"] {
            let mut t = Track::new(format!("src://s/{name}.mp3"), "s".into());
            (t.id, t.album, t.album_artist) = (name.into(), name.into(), "Alpha".into());
            t.finalize_keys();
            lib.upsert_track(&t).unwrap();
        }
        lib.purge_source("none").unwrap();
        assert_eq!(lib.albums().len(), 2);
        drop(lib);
        f.edit(|db| drop(db.open_tree("tracks").unwrap().insert("Two", b"{").unwrap()));
        let lib = f.start(how);
        lib.purge_source("none").unwrap();
        assert_eq!((lib.tracks().len(), lib.albums().len()), (1, 2));
    }
}
