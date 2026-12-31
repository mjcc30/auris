//! Tests for the read-only ZIP archive reader (#152): fixtures are built in
//! memory with `zip::ZipWriter` (stored + deflate members, nested paths),
//! written to a temp file, then listed / streamed / extracted.

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::*;

/// Builds a ZIP fixture in memory: `members` = (name, content, deflate?).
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

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("auris-ziparch-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn write_fixture(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    let mut f = File::create(&p).unwrap();
    f.write_all(bytes).unwrap();
    p
}

/// ~200 KiB of pseudo-audio, compressible but not trivially.
fn big_content() -> Vec<u8> {
    let mut v = Vec::with_capacity(200 * 1024);
    let mut x: u32 = 0x12345678;
    while v.len() < 200 * 1024 {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        v.extend_from_slice(&x.to_le_bytes());
        if v.len() % 97 == 0 {
            v.extend_from_slice(b"DSFDSF");
        }
    }
    v
}

#[test]
fn list_archive_returns_members_without_extraction() {
    let dir = tmp_dir("list");
    let zip = make_zip(&[
        ("01 - Song.flac", b"flac-data-1", true),
        ("CD2/02 - Song.dsf", b"dsf-data-2", false),
        ("cover.jpg", b"jpeg", true),
    ]);
    let p = write_fixture(&dir, "album.zip", &zip);

    let members = list_archive(&p).unwrap();
    let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["01 - Song.flac", "CD2/02 - Song.dsf", "cover.jpg"]);
    assert_eq!(members[0].size, 11);
    assert!(!members[0].is_dir);

    assert!(archive_has_audio(&p)); // .flac + .dsf inside
    let noaudio = write_fixture(&dir, "texts.zip", &make_zip(&[("readme.txt", b"hi", true)]));
    assert!(!archive_has_audio(&noaudio));

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn open_member_streams_deflated_content_bit_exact() {
    let dir = tmp_dir("stream");
    let content = big_content();
    let zip = make_zip(&[("album/01 - Song.dsf", &content, true)]);
    let p = write_fixture(&dir, "album.zip", &zip);

    let mut r = open_member(&p, "album/01 - Song.dsf").unwrap();
    assert_eq!(r.size, content.len() as u64);
    let mut got = Vec::new();
    r.read_to_end(&mut got).unwrap();
    assert_eq!(got, content, "decompressed bytes must be bit-exact");

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn open_member_stored_content_and_unknown_member() {
    let dir = tmp_dir("stored");
    let zip = make_zip(&[("a.flac", b"0123456789", false)]);
    let p = write_fixture(&dir, "a.zip", &zip);

    let mut r = open_member(&p, "a.flac").unwrap();
    let mut got = Vec::new();
    r.read_to_end(&mut got).unwrap();
    assert_eq!(got, b"0123456789");

    assert!(open_member(&p, "nope.flac").is_err());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn seek_backward_restarts_and_matches_sequential_read() {
    let dir = tmp_dir("seek");
    let content = big_content();
    let zip = make_zip(&[
        ("t.dsf", &content, true),
        ("s.flac", b"stored-bytes", false),
    ]);
    let p = write_fixture(&dir, "s.zip", &zip);

    let mut r = open_member(&p, "t.dsf").unwrap();
    // read a bit, seek back to 0, re-read: must match the original prefix
    let mut head = [0u8; 1000];
    r.read_exact(&mut head).unwrap();
    assert_eq!(r.seek(SeekFrom::Start(0)).unwrap(), 0);
    let mut head2 = [0u8; 1000];
    r.read_exact(&mut head2).unwrap();
    assert_eq!(head, head2);
    assert_eq!(&head2[..], &content[..1000]);

    // forward seek then read
    assert_eq!(r.seek(SeekFrom::Start(100_000)).unwrap(), 100_000);
    let mut chunk = [0u8; 500];
    r.read_exact(&mut chunk).unwrap();
    assert_eq!(&chunk[..], &content[100_000..100_500]);

    // relative + end seeks
    assert_eq!(r.seek(SeekFrom::Current(-500)).unwrap(), 100_000);
    assert_eq!(
        r.seek(SeekFrom::End(-10)).unwrap(),
        content.len() as u64 - 10
    );
    let mut tail = Vec::new();
    r.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, content[content.len() - 10..]);

    // stored member: random access
    let mut s = open_member(&p, "s.flac").unwrap();
    assert_eq!(s.seek(SeekFrom::Start(7)).unwrap(), 7);
    let mut rest = String::new();
    s.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "bytes");

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn extract_archive_writes_all_files_with_progress() {
    let dir = tmp_dir("extract");
    let content = big_content();
    let zip = make_zip(&[
        ("album/01 - A.dsf", &content, true),
        ("album/02 - B.flac", b"small", false),
        ("album/cover.jpg", b"jpeg-bytes", true),
    ]);
    let p = write_fixture(&dir, "album.zip", &zip);
    let dest = dir.join("out");

    let mut calls = 0usize;
    let rep = extract_archive(&p, &dest, |done, total| {
        calls += 1;
        assert!(done <= total);
        assert_eq!(total, content.len() as u64 + 5 + 10);
    })
    .unwrap();
    assert_eq!(rep.files, 3);
    assert_eq!(rep.bytes, content.len() as u64 + 5 + 10);
    assert!(calls > 1, "progress callback fired per chunk");

    assert_eq!(fs::read(dest.join("album/01 - A.dsf")).unwrap(), content);
    assert_eq!(fs::read(dest.join("album/02 - B.flac")).unwrap(), b"small");
    assert_eq!(
        fs::read(dest.join("album/cover.jpg")).unwrap(),
        b"jpeg-bytes"
    );

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn extract_archive_drops_path_traversal_members() {
    let dir = tmp_dir("traversal");
    // hand-built zip with a hostile member name
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default();
    w.start_file("../evil.txt", opts).unwrap();
    w.write_all(b"evil").unwrap();
    w.start_file("ok.txt", opts).unwrap();
    w.write_all(b"ok").unwrap();
    let bytes = w.finish().unwrap().into_inner();
    let p = write_fixture(&dir, "t.zip", &bytes);

    let dest = dir.join("out");
    let rep = extract_archive(&p, &dest, |_, _| {}).unwrap();
    assert_eq!(rep.files, 1, "the ../ member must be dropped");
    assert_eq!(fs::read(dest.join("ok.txt")).unwrap(), b"ok");
    assert!(!dir.join("evil.txt").exists());

    fs::remove_dir_all(&dir).ok();
}

/// A disk holding `music/album.zip`, with a member at its root and one in a
/// folder.
fn disk_with_archive(tag: &str) -> (PathBuf, PathBuf) {
    let dir = tmp_dir(tag);
    let music = dir.join("disk").join("music");
    fs::create_dir_all(&music).unwrap();
    let content = big_content();
    let zip = make_zip(&[("01.dsf", &content, false), ("CD2/02.dsf", &content, true)]);
    write_fixture(&music, "album.zip", &zip);
    (dir, music)
}

#[test]
fn extraction_stops_when_the_music_folder_goes_away_1031() {
    // during the first member, and during the last one
    let first = big_content().len() as u64;
    for (tag, unplugged_after) in [("gone-first", 0), ("gone-last", first)] {
        let (dir, music) = disk_with_archive(tag);
        let disk = dir.join("disk");
        let result = extract_archive(&music.join("album.zip"), &music.join("album"), |done, _| {
            if done > unplugged_after && disk.exists() {
                fs::remove_dir_all(&disk).unwrap();
            }
        });
        assert!(!disk.exists(), "{tag}: created again");
        let error = result.unwrap_err();
        let expected = format!("Folder not found: {}", music.display());
        assert!(error.contains(&expected), "{tag}: {error}");
        fs::remove_dir_all(&dir).ok();
    }
}

/// An unmounted disk leaves its mount point, which looks like an empty music
/// folder: the archive is gone with the disk, so nothing is made there.
#[test]
fn extraction_creates_nothing_once_the_archive_is_gone_1031() {
    let (dir, music) = disk_with_archive("empty-mount");
    let mut unmounted = false;
    let result = extract_archive(&music.join("album.zip"), &music.join("album"), |_, _| {
        if !unmounted {
            fs::remove_dir_all(&music).unwrap();
            fs::create_dir(&music).unwrap();
            unmounted = true;
        }
    });
    assert!(result.is_err());
    assert_eq!(fs::read_dir(&music).unwrap().count(), 0);
    fs::remove_dir_all(&dir).ok();
}

/// The archive cannot be read to its end: the track extracted before stays, and
/// there is no half file, under any name.
#[test]
fn extraction_cut_midway_leaves_no_half_file_1011() {
    let (dir, music) = disk_with_archive("cut");
    let zip = music.join("album.zip");
    let mut bytes = fs::read(&zip).unwrap();
    // in the compressed data of the second member, the last one
    let at = bytes.len() - 60_000;
    bytes[at..at + 2_000].fill(0xFF);
    fs::write(&zip, bytes).unwrap();
    let cd2 = music.join("album/CD2");
    for old in [None, Some("the old one")] {
        if let Some(old) = old {
            fs::write(cd2.join("02.dsf"), old).unwrap();
        }
        extract_archive(&zip, &music.join("album"), |_, _| {}).unwrap_err();
        let left = fs::read_dir(&cd2).unwrap().count();
        assert_eq!(left, usize::from(old.is_some()));
        let kept = fs::read_to_string(cd2.join("02.dsf")).ok();
        assert_eq!(kept.as_deref(), old);
        assert!(music.join("album/01.dsf").exists());
    }
    fs::remove_dir_all(&dir).ok();
}

/// Silence deflates so well that the archive is read to its end while the
/// decompressor still holds bytes that did not fit in the buffer.
#[test]
fn silence_past_the_buffer_is_extracted_whole_1011() {
    let dir = tmp_dir("silence");
    // just past the 256 KiB buffer of the extraction
    for size in [262_165, 262_300, 262_386] {
        let silence = vec![0u8; size];
        let zip = make_zip(&[("01.wav", &silence, true), ("02.wav", b"next", true)]);
        let p = write_fixture(&dir, "album.zip", &zip);
        let dest = dir.join(size.to_string());
        extract_archive(&p, &dest, |_, _| {}).unwrap();
        assert!(fs::read(dest.join("01.wav")).unwrap() == silence, "{size}");
        assert_eq!(fs::read(dest.join("02.wav")).unwrap(), b"next");
    }
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn extraction_never_creates_the_folder_of_its_destination_1031() {
    let (dir, music) = disk_with_archive("no-folder");
    let away = dir.join("away");
    let dest = away.join("music").join("album");
    let error = extract_archive(&music.join("album.zip"), &dest, |_, _| {}).unwrap_err();
    assert!(error.contains("Folder not found"), "{error}");
    assert!(!away.exists());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn extension_detection() {
    assert!(is_archive_file("Album.ZIP"));
    assert!(is_archive_file("a.7z"));
    assert!(is_archive_file("a.rar"));
    assert!(!is_archive_file("a.flac"));
    assert!(is_supported_archive("a.zip"));
    assert!(!is_supported_archive("a.7z"));
}
