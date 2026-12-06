//! #152 — ZIP archives in local sources: virtual folders in list(), streamed
//! members in open(), and extraction through SourcesManager::extract_archive.

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::Source;
use auris_sources::local::LocalSource;
use auris_sources::{SourceBackend, SourcesManager};

fn unique_tmp(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

/// ~120 KiB of pseudo-audio (deflates well, still big enough to chunk).
fn big(tag: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(120 * 1024);
    let mut x = tag;
    while v.len() < 120 * 1024 {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        v.extend_from_slice(&x.to_le_bytes());
    }
    v
}

fn make_zip(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content, deflate) in members {
        let method = if *deflate {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let opts: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(method);
        w.start_file(*name, opts).unwrap();
        w.write_all(content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn fixture() -> (PathBuf, Vec<u8>, Vec<u8>) {
    let root = unique_tmp("local-archive");
    std::fs::create_dir_all(&root).unwrap();
    let dsf = big(7);
    let flac = b"fLaC-fake-but-long-enough-to-matter".to_vec();
    let zip = make_zip(&[
        ("01 - Song.dsf", &dsf, true),
        ("02 - Song.flac", &flac, false),
        ("CD2/03 - Live.dsf", &big(9), true),
        ("cover.jpg", b"jpeg", true),
        ("notes.txt", b"hello", true),
    ]);
    std::fs::write(root.join("album.zip"), &zip).unwrap();
    std::fs::write(root.join("loose.wav"), b"wav").unwrap();
    (root, dsf, flac)
}

#[tokio::test]
async fn archive_is_a_virtual_dir_and_members_are_listed() {
    let (root, _dsf, _flac) = fixture();
    let src = Source::new_local("t", root.to_str().unwrap());
    let id = src.id.clone();
    let backend = LocalSource::new(src).unwrap();

    // root: album.zip appears as a dir, loose.wav as audio
    let entries = backend.list("").await.unwrap();
    let zip = entries.iter().find(|e| e.name == "album.zip").unwrap();
    assert!(zip.is_dir && !zip.is_audio, "archive with audio = folder");
    assert!(entries.iter().any(|e| e.name == "loose.wav" && e.is_audio));

    // entering the archive lists its audio members (non-audio filtered by web layer)
    let inner = backend.list("album.zip").await.unwrap();
    let names: Vec<&str> = inner.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "CD2",
            "01 - Song.dsf",
            "02 - Song.flac",
            "cover.jpg",
            "notes.txt"
        ]
    );
    let cd2 = inner.iter().find(|e| e.name == "CD2").unwrap();
    assert!(cd2.is_dir);
    assert_eq!(cd2.uri, format!("src://{id}/album.zip/CD2"));
    let dsf = inner.iter().find(|e| e.name == "01 - Song.dsf").unwrap();
    assert!(dsf.is_audio && !dsf.is_dir);
    assert_eq!(dsf.uri, format!("src://{id}/album.zip/01 - Song.dsf"));
    assert_eq!(dsf.size, Some(120 * 1024));

    // nested virtual dir
    let cd2_entries = backend.list("album.zip/CD2").await.unwrap();
    assert_eq!(cd2_entries.len(), 1);
    assert_eq!(cd2_entries[0].name, "03 - Live.dsf");
    assert!(cd2_entries[0].is_audio);

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn open_member_streams_bit_exact_and_stat_works() {
    let (root, dsf, flac) = fixture();
    let src = Source::new_local("t", root.to_str().unwrap());
    let backend = LocalSource::new(src).unwrap();

    // deflated member: full read is bit-exact (no disk extraction)
    let mut r = backend.open("album.zip/01 - Song.dsf").await.unwrap();
    let mut got = Vec::new();
    r.read_to_end(&mut got).unwrap();
    assert_eq!(got, dsf);

    // stored member
    let mut r = backend.open("album.zip/02 - Song.flac").await.unwrap();
    let mut got = Vec::new();
    r.read_to_end(&mut got).unwrap();
    assert_eq!(got, flac);

    // opening the archive itself is an error (it is a dir)
    assert!(backend.open("album.zip").await.is_err());

    // size + local_path semantics
    assert_eq!(
        backend.size("album.zip/01 - Song.dsf").await.unwrap(),
        Some(dsf.len() as u64)
    );
    assert_eq!(backend.local_path("album.zip/01 - Song.dsf"), None);
    assert_eq!(
        backend.local_path("album.zip"),
        Some(root.join("album.zip"))
    );

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn manager_extract_archive_writes_files_next_to_the_zip() {
    let (root, dsf, _flac) = fixture();
    let mut src = Source::new_local("t", root.to_str().unwrap());
    src.id = "t".into();
    let mgr = SourcesManager::new(vec![src]).unwrap();

    let progress = Arc::new(std::sync::Mutex::new(Vec::new()));
    let progress2 = progress.clone();
    let report = mgr
        .extract_archive(
            "src://t/album.zip",
            Arc::new(move |d, t| {
                progress2.lock().unwrap().push((d, t));
            }),
        )
        .await
        .unwrap();

    assert_eq!(report.files, 5);
    assert_eq!(report.dest, root.join("album").to_string_lossy());
    assert_eq!(
        std::fs::read(root.join("album/01 - Song.dsf")).unwrap(),
        dsf
    );
    assert!(root.join("album/CD2/03 - Live.dsf").exists());
    assert!(root.join("album/cover.jpg").exists());
    assert!(
        !progress.lock().unwrap().is_empty(),
        "progress callbacks fired"
    );
    let (d, t) = *progress.lock().unwrap().last().unwrap();
    assert_eq!(d, t);
    assert_eq!(t, report.bytes);

    // not an archive -> error
    assert!(
        mgr.extract_archive("src://t/loose.wav", Arc::new(|_, _| {}))
            .await
            .is_err()
    );

    std::fs::remove_dir_all(&root).ok();
}
