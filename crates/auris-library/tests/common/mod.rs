//! A library on a folder of short tagged files, scanned for real.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::Source;
use auris_library::{Library, ScanStatus};
use auris_sources::SourcesManager;

pub fn tmp(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("auris-library-{tag}-{}", uuid::Uuid::new_v4()))
}

fn id3_frame(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend([0, 0]);
    out.extend(body);
    out
}

/// A short silent MP3 with ID3v2.3 tags and, if given, an embedded picture.
pub fn write_mp3(path: &Path, artist: &str, album: &str, title: &str, cover: Option<&[u8]>) {
    let text = |id, v: &str| id3_frame(id, &[&[0u8][..], v.as_bytes()].concat());
    let mut frames = [
        text(b"TIT2", title),
        text(b"TPE1", artist),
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

/// The library of `root/db`, with `root/music` as its source `s`.
pub fn open(root: &Path) -> Library {
    let src = Source {
        id: "s".into(),
        ..Source::new_local("music", root.join("music").to_str().unwrap())
    };
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    // the previous library of the test may still be closing
    for _ in 0..100 {
        if let Ok(lib) = Library::open(&root.join("db"), sources.clone()) {
            return lib;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Library::open(&root.join("db"), sources).unwrap()
}

/// Puts the library of `root/db` back on sled, as Auris 0.9 kept it: the next
/// start converts it. No library may be open.
#[allow(dead_code)] // most tests only need the current one
pub fn back_on_sled(root: &Path) {
    let dir = root.join("db");
    let no_picture = &mut |_: &[u8]| unreachable!("no picture of before #935");
    let from = auris_store::open_library(&dir, no_picture).unwrap();
    let to = auris_store::open_sled(&dir, None).unwrap();
    {
        let (view, mut change) = (from.long_view().unwrap(), to.change().unwrap());
        let mut tracks = Vec::new();
        view.each_track(&mut |t| tracks.push(t)).unwrap();
        tracks.iter().for_each(|t| change.put_track(t).unwrap());
        for (key, album) in view.albums().unwrap() {
            change.put_album(&key, &album).unwrap();
        }
        for (key, artist) in view.artists().unwrap() {
            change.put_artist(&key, &artist).unwrap();
        }
        for t in &tracks {
            let picture = view.cover(&t.id).unwrap();
            change.set_cover(&t.id, picture.as_ref()).unwrap();
        }
        change.replace_all(&view.user_data().unwrap()).unwrap();
        change.commit().unwrap();
    }
    drop((from, to));
    for name in ["sqlite", "sqlite-wal", "sqlite-shm", "lock"] {
        let _ = std::fs::remove_file(dir.join(format!("library.{name}")));
    }
    assert!(!dir.join("library.sqlite").exists());
}

pub fn scan(lib: &Library) {
    let st = try_scan(lib);
    assert_eq!(st.errors, 0, "{:?}", st.last_error);
}

pub fn try_scan(lib: &Library) -> ScanStatus {
    lib.scan_source("s").unwrap();
    for _ in 0..1200 {
        let st = lib.scan_status();
        if !st.running {
            return st;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("scan still running");
}
