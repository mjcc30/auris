//! A library on a disk whose free space the test gives.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use auris_core::{AurisError, FavKind, PinKind, ShareKind, SmartRules, Source, Track};
use auris_sources::SourcesManager;

use super::*;
use crate::{Library, TREE_ALBUMS, groups};

const PLENTY: u64 = 10 * LOW_FREE_BYTES;
/// The free space cannot be read.
const UNKNOWN: u64 = u64::MAX;

struct Fixture {
    root: PathBuf,
    free: Arc<AtomicU64>,
    sources: Arc<SourcesManager>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A few silent samples that symphonia decodes alone: CI has no ffmpeg.
fn silent_wav() -> Vec<u8> {
    const DATA: u32 = 16;
    [
        &b"RIFF"[..],
        &(36 + DATA).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),      // PCM
        &1u16.to_le_bytes(),      // mono
        &8000u32.to_le_bytes(),   // sample rate
        &16_000u32.to_le_bytes(), // bytes per second
        &2u16.to_le_bytes(),      // bytes per frame
        &16u16.to_le_bytes(),     // bits per sample
        b"data",
        &DATA.to_le_bytes(),
        &[0; DATA as usize],
    ]
    .concat()
}

fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("auris-disk-{}", uuid::Uuid::new_v4()));
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::write(music.join("a.wav"), silent_wav()).unwrap();
    let source = Source::new_local("s", music.to_str().unwrap());
    Fixture {
        root,
        free: Arc::new(AtomicU64::new(PLENTY)),
        sources: Arc::new(SourcesManager::new(vec![source]).unwrap()),
    }
}

impl Fixture {
    fn index(&self) -> PathBuf {
        self.root.join("library")
    }

    fn set_free(&self, bytes: u64) {
        self.free.store(bytes, Ordering::SeqCst);
    }

    fn open(&self) -> Library {
        let open = || {
            let free = self.free.clone();
            let read = move || Some(free.load(Ordering::SeqCst)).filter(|f| *f != UNKNOWN);
            Library::open_on(&self.root, self.sources.clone(), Box::new(read))
        };
        // the previous library of the test may still be closing
        for _ in 0..100 {
            if let Ok(lib) = open() {
                return lib;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        open().unwrap()
    }
}

fn track(n: usize) -> Track {
    let mut t = Track::new(format!("src://s/{n}.flac"), "s".into());
    t.id = format!("t{n}");
    t.finalize_keys();
    t
}

fn wait_scan(lib: &Library) -> crate::ScanStatus {
    for _ in 0..400 {
        let st = lib.scan_status();
        if !st.running {
            return st;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("scan still running");
}

#[test]
fn a_start_on_a_full_disk_does_not_lose_the_index_956() {
    let f = fixture();
    let lib = f.open();
    lib.upsert_track(&track(1)).unwrap();
    lib.toggle_favorite(FavKind::Track, "t1").unwrap();
    lib.create_playlist("Mine", vec!["t1".into()]).unwrap();
    lib.flush().unwrap();
    drop(lib);
    // what the failed start left on a real full disk: the first 4 kB of it
    let half = f.index().join("snap.7FFFFFFFFFFFFFFF.generating");
    std::fs::write(&half, vec![7; 4096]).unwrap();

    let lib = f.open();
    assert_eq!(lib.track_count(), 1);
    assert_eq!(lib.favorites().tracks, ["t1"]);
    assert_eq!(lib.playlists().len(), 1);
    assert!(!half.exists());
}

#[test]
fn only_unfinished_snapshots_are_removed_956() {
    let f = fixture();
    let dir = f.root.join("d");
    std::fs::create_dir_all(&dir).unwrap();
    let names = ["snap.0A", "snap.0B.generating", "db", "x.generating"];
    for name in names {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    remove_half_snapshots(&dir);
    let left = names.map(|n| dir.join(n).exists());
    assert_eq!(left, [true, false, true, true]);
}

#[test]
fn a_full_disk_refuses_every_change_and_still_reads_956() {
    let f = fixture();
    let lib = f.open();
    lib.upsert_track(&track(1)).unwrap();
    lib.toggle_favorite(FavKind::Track, "t1").unwrap();
    lib.put_cover("t1", b"png").unwrap();
    let list = lib.create_playlist("Mine", vec!["t1".into()]).unwrap().id;
    let link = lib.create_share(ShareKind::Track, "t1", "T", None).unwrap();
    let source = f.sources.list()[0].id.clone();
    // a track without its album yet: something to repair
    assert!(lib.tree(TREE_ALBUMS).is_empty());

    let changes = || -> Vec<(&str, auris_core::Result<()>)> {
        let rules = || serde_json::from_str::<SmartRules>(r#"{"rules":[]}"#).unwrap();
        let matches = &lib._match_overrides;
        vec![
            ("track", lib.upsert_track(&track(2))),
            (
                "favorite",
                lib.toggle_favorite(FavKind::Track, "t2").map(drop),
            ),
            ("pin", lib.toggle_pin(PinKind::Album, "a").map(drop)),
            ("playlist", lib.create_playlist("New", vec![]).map(drop)),
            ("smart", lib.create_smart_playlist("S", rules()).map(drop)),
            (
                "add",
                lib.add_to_playlist(&list, vec!["t2".into()]).map(drop),
            ),
            (
                "rename",
                lib.update_playlist(&list, Some("R"), None, None).map(drop),
            ),
            ("delete", lib.delete_playlist(&list).map(drop)),
            (
                "share",
                lib.create_share(ShareKind::Track, "t1", "T", None)
                    .map(drop),
            ),
            ("unshare", lib.delete_share(&link.token).map(drop)),
            ("history", lib.record_play("t1")),
            ("app queue", lib.set_app_queue(None)),
            ("rating", lib.set_rating("t1", 3)),
            ("bookmark", lib.set_bookmark("t1", 1, "")),
            ("skip", lib.record_skip("t1")),
            ("bio", lib.bio_set("alpha", "A band.")),
            ("loudness", lib.loudness_set("t1", -14.0)),
            ("cover", lib.put_cover("t1", b"other")),
            ("match", matches.set("spotify:track:x", "src://s/1.flac")),
            ("repair", groups::regroup(&lib.covers, 0).map(drop)),
            ("scan", lib.scan_source(&source)),
            ("scan all", lib.scan_all()),
            // last: once accepted, nothing is left for the others
            ("purge", lib.purge_source("s").map(drop)),
        ]
    };

    f.set_free(MIN_FREE_BYTES - 1);
    for (name, result) in changes() {
        let Err(AurisError::DiskFull(said)) = result else {
            panic!("{name}: {result:?}");
        };
        assert!(
            said.contains("63 MB free, 64 MB needed to change"),
            "{name}: {said}"
        );
    }
    assert_eq!(lib.track_count(), 1);
    assert_eq!(lib.favorites().tracks, ["t1"]);
    assert_eq!(lib.playlist(&list).unwrap().0.name, "Mine");
    assert_eq!(lib.shares().len(), 1);
    assert!(lib.history(10).is_empty() && lib.skips(10).is_empty());
    assert_eq!(lib.cover("t1").as_deref(), Some(&b"png"[..]));
    assert_eq!(
        std::fs::read_dir(f.root.join("library-covers"))
            .unwrap()
            .count(),
        1
    );
    assert!(!lib.scan_status().running);
    lib.flush().unwrap();

    // no restart needed
    f.set_free(MIN_FREE_BYTES);
    for (name, result) in changes() {
        // the second scan finds the first one running
        let busy = matches!(result, Err(AurisError::Other(_))) && name == "scan all";
        assert!(result.is_ok() || busy, "{name}: {result:?}");
    }
    wait_scan(&lib);
}

#[test]
fn a_change_goes_on_if_the_free_space_is_unknown_956() {
    let f = fixture();
    f.set_free(UNKNOWN);
    let lib = f.open();
    assert!(lib.toggle_favorite(FavKind::Track, "t1").unwrap());
    assert!(lib.tree(TREE_ALBUMS).disk.unknown.is_completed());
}

#[test]
fn a_disk_that_fills_up_during_a_scan_says_so_956() {
    let f = fixture();
    // how many times the disk still has room when asked
    let left = Arc::new(AtomicI64::new(1000));
    let read = {
        let left = left.clone();
        move || {
            let room = left.fetch_sub(1, Ordering::SeqCst) > 0;
            Some(if room { PLENTY } else { 0 })
        }
    };
    let lib = Library::open_on(&f.root, f.sources.clone(), Box::new(read)).unwrap();
    let source = f.sources.list()[0].id.clone();
    // enough to start the scan, not to read its file
    left.store(1, Ordering::SeqCst);
    lib.scan_source(&source).unwrap();
    let st = wait_scan(&lib);
    let said = st.last_error.unwrap();
    assert!(said.starts_with("Disk almost full"), "{said}");
    assert_eq!((st.added, st.errors), (0, 1));

    // room again: the next scan adds it
    left.store(1000, Ordering::SeqCst);
    lib.scan_source(&source).unwrap();
    let st = wait_scan(&lib);
    assert_eq!((st.added, st.errors), (1, 0), "{:?}", st.last_error);
}

#[test]
fn the_room_left_goes_down_in_steps_956() {
    assert_eq!(room_in(0), Room::Full);
    assert_eq!(room_in(MIN_FREE_BYTES - 1), Room::Full);
    assert_eq!(room_in(MIN_FREE_BYTES), Room::Low);
    assert_eq!(room_in(MIN_FREE_BYTES * 3 / 2), Room::Low);
    assert_eq!(room_in(LOW_FREE_BYTES - 1), Room::Low);
    assert_eq!(room_in(LOW_FREE_BYTES), Room::Enough);
}

#[test]
fn only_a_full_disk_is_told_as_one_956() {
    let told = |kind| crate::se(Error::new(kind, "x").into());
    assert!(matches!(
        told(ErrorKind::StorageFull),
        AurisError::DiskFull(_)
    ));
    assert!(matches!(told(ErrorKind::NotFound), AurisError::Storage(_)));
}

#[test]
fn the_log_says_each_step_once_956() {
    use Room::{Enough, Full, Low};
    let mut told = Enough;
    let said = [
        Enough, Low, Low, Full, Full, Low, Full, Enough, Enough, Full, Enough,
    ]
    .map(|room| news(&mut told, room));
    let expected = [
        None,
        Some(Low),
        None,
        Some(Full),
        None,
        // around the limit, nothing new
        None,
        None,
        Some(Enough),
        None,
        Some(Full),
        Some(Enough),
    ];
    assert_eq!(said, expected);
}

#[test]
fn the_reserve_is_kept_only_with_plenty_of_room_956() {
    let f = fixture();
    let reserve = f.index().join(RESERVE);
    f.set_free(LOW_FREE_BYTES - 1);
    drop(f.open());
    assert!(!reserve.exists());
    f.set_free(PLENTY);
    drop(f.open());
    assert_eq!(
        std::fs::metadata(&reserve).unwrap().len(),
        RESERVE_BYTES as u64
    );
}

#[test]
fn a_start_on_a_full_disk_uses_the_reserve_956() {
    let f = fixture();
    let dir = f.root.join("d");
    std::fs::create_dir_all(&dir).unwrap();
    let reserve = dir.join(RESERVE);
    let half = dir.join("snap.0B.generating");
    let error = |kind| -> sled::Result<()> { Err(Error::new(kind, "x").into()) };
    // fails like sled as long as the reserve takes the room
    let full = || {
        assert!(!half.exists());
        if reserve.exists() {
            std::fs::write(&half, b"x").unwrap();
            return error(ErrorKind::StorageFull);
        }
        Ok(())
    };

    std::fs::write(&reserve, b"x").unwrap();
    open_with(&dir, full).unwrap();
    assert!(!reserve.exists());

    // any other error leaves it, and without one the error is the one of sled
    std::fs::write(&reserve, b"x").unwrap();
    assert!(open_with(&dir, || error(ErrorKind::PermissionDenied)).is_err());
    assert!(reserve.exists());
    std::fs::remove_file(&reserve).unwrap();
    assert!(open_with(&dir, || error(ErrorKind::StorageFull)).is_err());
}

#[test]
fn the_free_space_is_read_from_the_folder_itself_1121() {
    let dir = std::env::temp_dir();
    let read = available_bytes(&dir).expect("free space of the temporary folder");
    let same = fs2::available_space(&dir).unwrap();
    // others write on this disk between the two readings
    assert!(read.abs_diff(same) < 1_000_000_000, "{read} {same}");
    // a folder that is not there has no reading, not the one of the volume
    // that its path names
    assert_eq!(available_bytes(&dir.join("auris-not-there-1121")), None);

    // past the 260 characters at which Windows stops by default
    let base = dir.join(format!("auris-long-1121-{}", std::process::id()));
    let long = (0..8).fold(base.clone(), |path, _| path.join("d".repeat(40)));
    std::fs::create_dir_all(&long).unwrap();
    let read = available_bytes(&long);
    std::fs::remove_dir_all(&base).unwrap();
    assert!(read.is_some(), "no reading of a long path");
}

#[test]
fn a_change_that_is_not_on_disk_is_undone_1160() {
    let f = fixture();
    let db = open_db(&f.index()).unwrap();
    // the file to sync is not there
    let broken = Index::new(db.clone(), &f.root.join("gone"), Box::new(|| None));
    let index = Index::new(db, &f.index(), Box::new(|| None));
    let tree = index.open_tree("t").unwrap();
    let some = |v: &str| Some(v.as_bytes().to_vec());
    tree.save([("a", some("1")), ("b", some("2"))]).unwrap();
    let content = || -> Vec<_> { tree.iter().map(|e| e.unwrap()).collect() };
    let before = content();

    let records = [("a", some("9")), ("b", None), ("c", some("3")), ("d", None)];
    broken
        .open_tree("t")
        .unwrap()
        .save(records.clone())
        .unwrap_err();
    assert_eq!(content(), before);
    tree.save(records).unwrap();
    assert_eq!(
        content(),
        [("a".into(), "9".into()), ("c".into(), "3".into())]
    );
}

#[test]
fn a_long_list_is_one_write_1160() {
    let f = fixture();
    // the free space is read once per write
    let writes = Arc::new(AtomicU64::new(0));
    let free = {
        let writes = writes.clone();
        move || {
            writes.fetch_add(1, Ordering::SeqCst);
            Some(PLENTY)
        }
    };
    let lib = Library::open_on(&f.root, f.sources.clone(), Box::new(free)).unwrap();
    let ids: Vec<String> = (0..100).map(|n| format!("t{n}")).collect();
    let p = lib.create_playlist("Mine", vec![]).unwrap();
    let playlists: Vec<_> = ids
        .iter()
        .map(|id| auris_core::Playlist {
            id: id.clone(),
            ..p.clone()
        })
        .collect();
    let share = lib.create_share(ShareKind::Track, "t1", "T", None).unwrap();
    let shares: Vec<_> = ids
        .iter()
        .map(|id| auris_core::ShareLink {
            token: id.clone(),
            ..share.clone()
        })
        .collect();
    let bookmarks: Vec<_> = ids
        .iter()
        .map(|id| auris_core::Bookmark {
            track_id: id.clone(),
            position_ms: 1,
            comment: String::new(),
            created_at: 1,
            changed_at: 1,
        })
        .collect();
    let stars: Vec<_> = ids.iter().map(|id| (FavKind::Track, &id[..])).collect();
    let plays: Vec<_> = ids.iter().map(|id| (&id[..], Some(1))).collect();
    let ratings = ids.iter().map(|id| (id.clone(), 3)).collect();

    let once = |name: &str, change: &dyn Fn() -> auris_core::Result<()>| {
        let before = writes.load(Ordering::SeqCst);
        change().unwrap();
        let n = writes.load(Ordering::SeqCst) - before;
        assert_eq!(n, 1, "{name}");
    };
    once("playlists", &|| lib.restore_playlists(&playlists));
    once("shares", &|| lib.restore_shares(&shares));
    once("bookmarks", &|| lib.restore_bookmarks(&bookmarks));
    once("ratings", &|| lib.restore_ratings(&ratings));
    once("no rating", &|| lib.restore_ratings(&Default::default()));
    once("favorites", &|| lib.set_favorites(&stars, true));
    once("history", &|| lib.record_plays(&plays));
    assert_eq!((lib.playlists().len(), lib.shares().len()), (101, 101));
    assert_eq!((lib.bookmarks().len(), lib.ratings().len()), (100, 0));
}

/// A change waits for the disk, or for another change that does. On a server
/// with one thread, everything else would wait too.
#[test]
fn a_change_that_waits_does_not_stop_the_server_1160() {
    use std::time::Duration;
    let f = fixture();
    let lib = Arc::new(f.open());
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    // another change, on a disk that takes its time
    let busy = lib.covers.keeping.lock_or_recover();
    let change = rt.spawn({
        let lib = lib.clone();
        async move { lib.toggle_favorite(FavKind::Track, "t1") }
    });
    std::thread::sleep(Duration::from_millis(200));
    let (done, answer) = std::sync::mpsc::channel();
    rt.spawn(async move { done.send(()) });
    let answered = answer.recv_timeout(Duration::from_secs(5));
    assert!(!change.is_finished());
    drop(busy);
    assert!(rt.block_on(change).unwrap().unwrap());
    assert!(answered.is_ok(), "the server waited for the disk");
}
