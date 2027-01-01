use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::fixture::*;
use super::*;
use crate::contract::Folder;
use crate::{DATA_DIRS, KeepPictures, OldPictures};

/// Step where the child process stops, and its data folder.
const STOP: &str = "AURIS_CONVERT_STOP";
const DIR: &str = "AURIS_CONVERT_DIR";

/// As a kill: nothing is closed, nothing is removed.
pub(super) fn at(step: &str) {
    if std::env::var(STOP).is_ok_and(|stop| stop == step) {
        std::process::abort();
    }
}

fn plenty() -> Option<u64> {
    Some(u64::MAX)
}

/// A start of Auris with the switch.
fn start_with(
    dir: &Path,
    settings: Settings,
    free: &dyn Fn() -> Option<u64>,
) -> Result<Box<dyn Store>> {
    open_with(dir, settings, free, &mut |picture| Ok(digest(picture)))
}

/// Another one can have just let go of the folder.
fn start(dir: &Path) -> Box<dyn Store> {
    let started = retry(|| start_with(dir, SETTINGS, &plenty));
    started.unwrap()
}

/// What the data folder has beside the folders of sled.
fn new_files(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).unwrap().flatten();
    let names = names.map(|e| e.file_name().into_string().unwrap());
    let mut names: Vec<_> = names.filter(|n| !DATA_DIRS.contains(&&n[..])).collect();
    names.sort();
    names
}

#[test]
fn a_library_of_0_9_1_is_converted_whole() {
    let folder = Folder::new();
    healthy(&folder.0);
    let before = old_files(&folder);
    let store = start(&folder.0);
    check_healthy(&*store);
    drop(store);
    assert_eq!(new_files(&folder.0), ["library.lock", "library.sqlite"]);
    assert!(old_files(&folder) == before, "the old folder has changed");

    // the second start reads what the first one wrote, and converts no more
    let mut c_store = start(&folder.0);
    let mut c = c_store.change().unwrap();
    c.set_rating("since", 4).unwrap();
    c.commit().unwrap();
    drop(c_store);
    c_store = start(&folder.0);
    assert_eq!(c_store.view().unwrap().ratings().unwrap()["since"], 4);
    drop(c_store);
    assert!(old_files(&folder) == before, "the old folder has changed");
}

#[test]
fn doubles_and_damaged_records_lose_nothing_of_the_user() {
    let folder = Folder::new();
    healthy(&folder.0);
    add_damages(&folder.0);
    let before = old_files(&folder);
    check_damages(&*start(&folder.0));
    assert!(old_files(&folder) == before, "the old folder has changed");
}

/// An index that still has its pictures (#935), and one on its way.
#[test]
fn pictures_leave_an_older_index() {
    for half_way in [false, true] {
        let folder = Folder::new();
        healthy(&folder.0);
        let db = open_raw(&folder.0);
        db.drop_tree("cover_refs").unwrap();
        for (id, byte) in [("t1", 1), ("t2", 2), ("n5", 5)] {
            put(&db, "covers", id, &[byte; 50_000]);
        }
        db.flush().unwrap();
        drop(db);
        if half_way {
            let store = retry(|| open_sled(&folder.0, None)).unwrap();
            assert!(store.old_pictures().unwrap().waiting());
            drop(store);
            assert!(folder.0.join("library-old").exists());
        }
        let before = old_files(&folder);
        let store = start(&folder.0);
        let v = store.view().unwrap();
        for (id, byte) in [("t1", 1), ("t2", 2), ("n5", 5)] {
            assert_eq!(v.cover(id).unwrap(), Some([byte; 32]), "{id}");
        }
        drop(v);
        drop(store);
        assert!(old_files(&folder) == before, "the old folder has changed");
    }
}

/// The child of `a_stop_at_any_step_begins_again`.
#[test]
#[ignore = "stops its process"]
fn stopped() {
    let dir = PathBuf::from(std::env::var_os(DIR).unwrap());
    let _ = start_with(&dir, SETTINGS, &plenty);
}

#[test]
fn a_stop_at_any_step_begins_again() {
    let whole = Folder::new();
    healthy(&whole.0);
    let files = old_files(&whole);
    let steps = [
        "start",
        "copied",
        "user data",
        "batch",
        "tracks",
        "groups",
        "filled",
        "checked",
        "renamed",
    ];
    std::thread::scope(|s| {
        for step in steps {
            let (files, whole) = (&files, &whole);
            s.spawn(move || {
                let folder = Folder::new();
                for (path, bytes) in files {
                    let to = folder.0.join(path.strip_prefix(&whole.0).unwrap());
                    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                    std::fs::write(to, bytes).unwrap();
                }
                let before = old_files(&folder);
                let ended = Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "convert::tests::stopped", "--ignored"])
                    .envs([(STOP, step.as_ref()), (DIR, folder.0.as_os_str())])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .unwrap();
                assert!(!ended.success(), "{step}: not stopped");
                let made = folder.0.join(SQLITE).exists();
                assert_eq!(made, step == "renamed", "{step}");
                let begun = folder.0.join(WORK_DIR).exists();
                assert_eq!(begun, step != "start", "{step}");
                check_healthy(&*start(&folder.0));
                assert_eq!(new_files(&folder.0), ["library.lock", "library.sqlite"]);
                assert!(old_files(&folder) == before, "{step}: the old folder");
            });
        }
    });
}

/// Auris goes on with sled, and nothing is left of the attempt.
fn goes_on_with_sled(why: &str, settings: Settings, free: &dyn Fn() -> Option<u64>) {
    let folder = Folder::new();
    healthy(&folder.0);
    let store = retry(|| start_with(&folder.0, settings, free)).unwrap();
    check_healthy(&*store);
    assert!(store.old_pictures().is_some(), "{why}: not sled");
    assert_eq!(new_files(&folder.0), ["library.lock"], "{why}");
    drop(store);
    // with room again
    let store = start(&folder.0);
    check_healthy(&*store);
    assert!(store.old_pictures().is_none(), "{why}: still sled");
}

#[test]
fn a_full_disk_leaves_the_old_library() {
    let small = |max_pages| Settings {
        max_pages,
        ..SETTINGS
    };
    // while the tables are made, then in the records
    goes_on_with_sled("no table", small(20), &plenty);
    goes_on_with_sled("some records", small(120), &plenty);
}

#[test]
fn without_room_nothing_is_tried() {
    goes_on_with_sled("no room", SETTINGS, &|| Some(MORE_BYTES));
}

#[test]
fn a_picture_that_cannot_be_kept_leaves_the_old_library() {
    let folder = Folder::new();
    healthy(&folder.0);
    let db = open_raw(&folder.0);
    db.drop_tree("cover_refs").unwrap();
    put(&db, "covers", "t1", &[1; 50_000]);
    db.flush().unwrap();
    drop(db);
    let full = |_: &[u8]| Err(StoreError::DiskFull("full".into()));
    let store = open_with(&folder.0, SETTINGS, &plenty, &mut { full }).unwrap();
    assert!(store.old_pictures().is_some());
    assert!(!folder.0.join(SQLITE).exists() && !folder.0.join(WORK_DIR).exists());
}

/// An index older than #935 whose pictures cannot move.
struct Stuck(StoreError);

impl OldPictures for Stuck {
    fn picture(&self, _: &str) -> Result<Option<Vec<u8>>> {
        unreachable!()
    }
    fn waiting(&self) -> bool {
        true
    }
    fn move_some(&self, _: KeepPictures) -> Result<bool> {
        Err(self.0.clone())
    }
    fn stop(&self) -> Result<()> {
        unreachable!()
    }
}

/// With room, the next start can have them. A damaged index never gives them.
#[test]
fn pictures_without_room_to_move_stop_the_conversion() {
    let moved = |why| fill::old_pictures(&Stuck(why), &mut |_| unreachable!());
    let full = StoreError::DiskFull("full".into());
    assert_eq!(moved(full.clone()), Err(full));
    assert!(moved(StoreError::Damaged("bad".into())).unwrap().is_empty());
}

/// Where sled stops, Auris goes on as it did before; else the folder stays as it
/// was, and the new library has what can be read.
#[test]
fn a_damaged_folder_gives_what_can_be_read() {
    let whole = Folder::new();
    healthy(&whole.0);
    // the start writes the snapshot of what was added
    drop(open_raw(&whole.0));
    let files = old_files(&whole);
    let db_path = whole.0.join("library").join("db");
    let used = files[&db_path].iter().rposition(|b| *b != 0).unwrap();
    for (what, at, snapshot, least) in [
        ("middle", used / 2, true, TRACKS * 9 / 10),
        ("end", used - 5000, true, TRACKS / 2),
        ("end, no snapshot", used - 5000, false, TRACKS / 2),
        // sled can find nothing, or stop
        ("start", 0, true, 0),
        ("start, no snapshot", 0, false, 0),
    ] {
        let folder = Folder::new();
        for (path, bytes) in &files {
            let to = folder.0.join(path.strip_prefix(&whole.0).unwrap());
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            let mut bytes = bytes.clone();
            if *path == db_path {
                bytes[at..at + 4096].fill(0xA5);
            }
            let name = to.file_name().unwrap().to_string_lossy();
            if snapshot || !name.starts_with("snap.") {
                std::fs::write(&to, bytes).unwrap();
            }
        }
        let before = old_files(&folder);
        // the start with sled, if it comes to that, can panic too
        let started = contain(|| start_with(&folder.0, SETTINGS, &plenty));
        let made = folder.0.join(SQLITE).exists();
        assert!(made || least == 0, "{what}: {:?}", started.map(|s| s.err()));
        if made {
            let store = started.unwrap().unwrap();
            let v = store.long_view().unwrap();
            let found = v.track_count().unwrap();
            println!("{what}: {found} tracks, {} lost", v.lost().unwrap().len());
            assert!(found >= least, "{what}: {found} tracks");
            assert!(old_files(&folder) == before, "{what}: the old folder");
        }
    }
}

#[test]
fn a_second_auris_is_refused() {
    let folder = Folder::new();
    healthy(&folder.0);
    // one without the switch, or an older one
    let other = retry(|| open_sled(&folder.0, None)).unwrap();
    let busy = start_with(&folder.0, SETTINGS, &plenty).err();
    assert!(matches!(&busy, Some(StoreError::Busy(_))), "{busy:?}");
    assert_eq!(new_files(&folder.0), ["library.lock"]);
    drop(other);

    let first = start(&folder.0);
    let busy = start_with(&folder.0, SETTINGS, &plenty).err();
    assert!(
        matches!(&busy, Some(StoreError::Busy(m)) if m.contains("library.lock")),
        "{busy:?}"
    );
    drop(first);
}

/// Neither an empty library nor the old one, which has less.
#[test]
fn a_damaged_new_library_stops_the_start() {
    let folder = Folder::new();
    healthy(&folder.0);
    drop(start(&folder.0));
    let file = folder.0.join(SQLITE);
    std::fs::write(&file, vec![0xA5; 50_000]).unwrap();
    let damaged = start_with(&folder.0, SETTINGS, &plenty).err();
    assert!(
        matches!(&damaged, Some(StoreError::Damaged(m)) if m.contains(SQLITE)),
        "{damaged:?}"
    );
    assert_eq!(std::fs::read(&file).unwrap(), vec![0xA5; 50_000]);
}

#[test]
fn the_use_of_the_old_library_by_an_older_auris_is_seen() {
    let folder = Folder::new();
    healthy(&folder.0);
    let same = || {
        let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
        old::mark(&folder.0).unwrap() == store.converted_from().unwrap()
    };
    drop(start(&folder.0));
    drop(start(&folder.0));
    assert!(same());
    drop(open_raw(&folder.0));
    assert!(retry(|| if same() { Err(()) } else { Ok(()) }).is_ok());
    // it changes nothing here
    check_healthy(&*start(&folder.0));
}

#[test]
fn a_reset_library_is_not_converted_again() {
    let folder = Folder::new();
    healthy(&folder.0);
    let store = start(&folder.0);
    store.reset().unwrap();
    drop(store);
    assert!(old_files(&folder).is_empty());
    let v_store = start(&folder.0);
    let v = v_store.view().unwrap();
    assert_eq!(v.track_count().unwrap(), 0);
    assert!(v.favorites().unwrap().tracks.is_empty());
}
