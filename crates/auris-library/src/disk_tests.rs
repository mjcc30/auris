//! A library still on sled, as when it cannot be converted, on a disk whose free
//! space the test gives.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use auris_core::{AurisError, FavKind, PinKind, ShareKind, SmartRules, Source, Track};
use auris_sources::SourcesManager;
use auris_store::FreeBytes;

use crate::{Library, groups};

const PLENTY: u64 = 1_280_000_000;
/// Free space under which the store refuses to change.
const MIN_FREE_BYTES: u64 = 64_000_000;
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

impl Library {
    /// On sled. `free` replaces the reading of the free space of the disk.
    pub(crate) fn open_on(
        dir: &Path,
        sources: Arc<SourcesManager>,
        free: Option<FreeBytes>,
    ) -> auris_core::Result<Self> {
        Self::on(auris_store::open_sled(dir, free)?, dir, sources)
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
            Library::open_on(&self.root, self.sources.clone(), Some(Box::new(read)))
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
    assert!(lib.albums().is_empty());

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
            ("repair", groups::regroup(&*lib.store, 0).map(drop)),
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
    let lib = Library::open_on(&f.root, f.sources.clone(), Some(Box::new(read))).unwrap();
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
    let lib = Library::open_on(&f.root, f.sources.clone(), Some(Box::new(free))).unwrap();
    let ids: Vec<String> = (0..100).map(|n| format!("t{n}")).collect();
    let stars: Vec<_> = ids.iter().map(|id| (FavKind::Track, &id[..])).collect();
    let plays: Vec<_> = ids.iter().map(|id| (&id[..], Some(1))).collect();

    let once = |name: &str, change: &dyn Fn() -> auris_core::Result<()>| {
        let before = writes.load(Ordering::SeqCst);
        change().unwrap();
        let n = writes.load(Ordering::SeqCst) - before;
        assert_eq!(n, 1, "{name}");
    };
    once("favorites", &|| lib.set_favorites(&stars, true));
    once("history", &|| lib.record_plays(&plays));
    assert_eq!(lib.favorites().tracks.len(), 100);
    assert_eq!(lib.history(1000).len(), 100);
}

#[test]
fn a_restore_on_a_full_disk_changes_nothing_1165() {
    let f = fixture();
    let lib = f.open();
    lib.upsert_track(&track(1)).unwrap();
    lib.toggle_favorite(FavKind::Track, "t1").unwrap();
    let files = lib.user_backup().unwrap();
    let files: Vec<_> = files.into_iter().map(|(n, b)| (n.to_string(), b)).collect();
    lib.toggle_favorite(FavKind::Track, "t1").unwrap();
    lib.set_rating("t1", 3).unwrap();
    let before = lib.user_backup().unwrap();
    let restore = || lib.restore_user_data(crate::UserBackup::read(&files).unwrap());

    // room for a small change, not for all of it
    f.set_free(MIN_FREE_BYTES + 1);
    assert!(matches!(restore(), Err(AurisError::DiskFull(_))));
    assert_eq!(lib.user_backup().unwrap(), before);
    f.set_free(PLENTY);
    restore().unwrap();
    assert_eq!(lib.favorites().tracks, ["t1"]);
    assert!(lib.ratings().is_empty());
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
    let busy = lib.store.change().unwrap();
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
