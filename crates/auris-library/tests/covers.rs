//! Covers of a scanned library (#935): one file per distinct picture, gone
//! with its last track, and an index that is on disk when the scan ends.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::Source;
use auris_library::Library;
use auris_sources::SourcesManager;

const COVER_BYTES: usize = 150_000;

fn tmp(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("auris-covers-{tag}-{}", uuid::Uuid::new_v4()))
}

/// A picture of the size seen in real libraries, different for each seed.
fn picture(seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    })
    .take(COVER_BYTES)
    .collect()
}

fn id3_frame(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend([0, 0]);
    out.extend(body);
    out
}

/// A short silent MP3 with ID3v2.3 tags and, if given, an embedded picture.
fn write_mp3(path: &Path, album: &str, title: &str, cover: Option<&[u8]>) {
    let text = |id, v: &str| id3_frame(id, &[&[0u8][..], v.as_bytes()].concat());
    let mut frames = [
        text(b"TIT2", title),
        text(b"TPE1", "Alpha"),
        text(b"TALB", album),
    ]
    .concat();
    if let Some(c) = cover {
        let body = [&b"\0image/jpeg\0\x03\0"[..], c].concat();
        frames.extend(id3_frame(b"APIC", &body));
    }
    let n = frames.len() as u32;
    let mut out = b"ID3\x03\0\0".to_vec();
    out.extend([21, 14, 7, 0].map(|shift| ((n >> shift) & 0x7f) as u8));
    out.extend(frames);
    for _ in 0..20 {
        out.extend([0xFF, 0xFB, 0x90, 0x00]);
        out.extend([0u8; 413]);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, out).unwrap();
}

fn open(root: &Path) -> Library {
    let src = Source {
        id: "s".into(),
        ..Source::new_local("music", root.join("music").to_str().unwrap())
    };
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    Library::open(&root.join("db"), sources).unwrap()
}

fn scan(lib: &Library) {
    lib.scan_source("s").unwrap();
    for _ in 0..1200 {
        let st = lib.scan_status();
        if !st.running {
            assert_eq!(st.errors, 0, "{:?}", st.last_error);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("scan still running");
}

fn album(root: &Path, n: u32, tracks: u32, cover: Option<&[u8]>) {
    for t in 0..tracks {
        let path = root.join(format!("music/a{n}/t{t}.mp3"));
        write_mp3(&path, &format!("Album {n}"), &format!("Track {t}"), cover);
    }
}

fn cover_files(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root.join("db/library-covers"))
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default()
}

fn size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let m = e.metadata().unwrap();
            if m.is_dir() { size(&e.path()) } else { m.len() }
        })
        .sum()
}

#[test]
fn the_picture_of_an_album_is_stored_once_935() {
    let root = tmp("once");
    let pictures: Vec<_> = (0..10).map(picture).collect();
    for (n, p) in pictures.iter().enumerate() {
        album(&root, n as u32, 12, Some(p));
    }
    let lib = open(&root);
    scan(&lib);

    assert_eq!(lib.track_count(), 120);
    assert_eq!(cover_files(&root).len(), 10);
    for t in lib.tracks() {
        let n: usize = t.album.strip_prefix("Album ").unwrap().parse().unwrap();
        assert!(lib.has_cover_stored(&t.id));
        assert!(lib.cover(&t.id).as_deref() == Some(&pictures[n][..]));
    }
    let stored = size(&root.join("db"));
    let distinct = (10 * COVER_BYTES) as u64;
    assert!(stored < 3 * distinct, "{stored} bytes for {distinct}");
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_artist_without_picture_has_no_cover_935() {
    let root = tmp("none");
    album(&root, 1, 2, None);
    let lib = open(&root);
    scan(&lib);
    assert_eq!(lib.artists()[0].cover_track_id, None);
    assert_eq!(lib.albums()[0].cover_track_id, None);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_picture_leaves_with_its_last_track_935() {
    let root = tmp("orphan");
    let (old, new) = (picture(1), picture(2));
    album(&root, 1, 2, Some(&old));
    let lib = open(&root);
    scan(&lib);
    let id = |title: &str| {
        let all = lib.tracks();
        all.into_iter().find(|t| t.title == title).unwrap().id
    };
    let (first, second) = (id("Track 0"), id("Track 1"));

    // one track has a new picture: the other still needs the old one
    write_mp3(
        &root.join("music/a1/t0.mp3"),
        "Album 1",
        "Track 0",
        Some(&new),
    );
    scan(&lib);
    assert!(lib.cover(&first).unwrap() == new);
    assert!(lib.cover(&second).unwrap() == old);
    assert_eq!(cover_files(&root).len(), 2);

    // the other has none any more: nothing needs the old one
    write_mp3(&root.join("music/a1/t1.mp3"), "Album 1", "Track 1", None);
    scan(&lib);
    assert!(lib.cover(&first).unwrap() == new);
    assert!(!lib.has_cover_stored(&second));
    assert_eq!(lib.cover(&second), None);
    assert_eq!(cover_files(&root).len(), 1);

    assert_eq!(lib.purge_source("other").unwrap(), 0);
    assert_eq!(cover_files(&root).len(), 1);
    assert_eq!(lib.purge_source("s").unwrap(), 2);
    assert_eq!(lib.track_count(), 0);
    assert_eq!(cover_files(&root).len(), 0);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_damaged_or_missing_picture_is_no_cover_until_the_next_scan_935() {
    let root = tmp("damaged");
    let p = picture(3);
    album(&root, 1, 1, Some(&p));
    let lib = open(&root);
    scan(&lib);
    let id = lib.tracks()[0].id.clone();
    let file = cover_files(&root).remove(0);

    let mut flipped = p.clone();
    flipped[9] ^= 1;
    let damages: [&dyn Fn(); 3] = [
        &|| std::fs::write(&file, &flipped).unwrap(),
        &|| std::fs::write(&file, &p[..100]).unwrap(),
        &|| std::fs::remove_file(&file).unwrap(),
    ];
    for damage in damages {
        damage();
        assert_eq!(lib.cover(&id), None);
        assert!(!lib.has_cover_stored(&id));
        scan(&lib);
        assert!(lib.cover(&id).as_deref() == Some(&p[..]));
    }

    // truncated and never displayed: the scan alone repairs it
    std::fs::write(&file, b"").unwrap();
    scan(&lib);
    assert!(lib.cover(&id).as_deref() == Some(&p[..]));
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

const DYING_CHILD: &str = "AURIS_TEST_DYING_CHILD";

/// Runs the calling test again in a child that aborts after `f`, as a power cut
/// or a kill would.
fn abort_after(test: &str, root: &Path, f: impl Fn(&Library)) {
    if let Ok(root) = std::env::var(DYING_CHILD) {
        let lib = open(Path::new(&root));
        // sled writes without pause after the opening, then every 500 ms:
        // only what comes later needs a flush
        std::thread::sleep(std::time::Duration::from_millis(700));
        f(&lib);
        std::process::abort();
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env(DYING_CHILD, root)
        .output()
        .unwrap();
    assert!(!child.status.success());
}

#[test]
fn a_finished_scan_is_on_disk_935() {
    let root = tmp("scan-kill");
    album(&root, 1, 12, Some(&picture(4)));
    abort_after("a_finished_scan_is_on_disk_935", &root, scan);
    let lib = open(&root);
    assert_eq!(lib.track_count(), 12);
    assert!(lib.tracks().iter().all(|t| lib.cover(&t.id).is_some()));
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_flush_puts_the_index_on_disk_935() {
    let root = tmp("flush-kill");
    std::fs::create_dir_all(root.join("music")).unwrap();
    abort_after("a_flush_puts_the_index_on_disk_935", &root, |lib| {
        lib.create_playlist("Mine", Vec::new()).unwrap();
        lib.flush().unwrap();
    });
    let lib = open(&root);
    assert_eq!(lib.playlists().len(), 1);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

/// A factory reset deletes the folder while the server runs.
#[test]
fn a_cover_is_stored_after_a_factory_reset_935() {
    let root = tmp("reset");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = open(&root);
    std::fs::remove_dir_all(root.join("db/library-covers")).unwrap();
    lib.put_cover("t", &picture(1)).unwrap();
    assert!(lib.cover("t").as_deref() == Some(&picture(1)[..]));
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}
