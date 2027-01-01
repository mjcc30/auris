//! When a start converts, what it copies, and what it says.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use tracing::Dispatch;
use tracing::subscriber::NoSubscriber;

use super::fixture::*;
use super::tests::*;
use super::*;
use crate::contract::Folder;

/// The copy, the new library and the pictures: with less, the disk could fill up
/// half way.
#[test]
fn the_room_asked_is_three_times_the_old_library_and_a_margin() {
    for (missing, converted) in [(1, false), (0, true)] {
        let folder = Folder::new();
        healthy(&folder.0);
        // sled has ended once its file can be locked
        drop(retry(|| files::lock(&folder.0.join("library/db"))).unwrap());
        let size: usize = old_files(&folder).values().map(Vec::len).sum();
        let free = Some(3 * size as u64 + 64_000_000 - missing);
        let store = retry(|| start_with(&folder.0, SETTINGS, &|| free)).unwrap();
        assert_eq!(store.old_pictures().is_none(), converted, "{missing} less");
    }
}

/// Nothing to copy: a small disk is no reason to start on sled.
#[test]
fn a_new_install_starts_on_sqlite_without_asking_for_room() {
    let folder = Folder::new();
    let store = start_with(&folder.0, SETTINGS, &|| Some(0)).unwrap();
    assert!(store.old_pictures().is_none(), "on sled");
    assert_eq!(old::mark(&folder.0), Ok(None));
}

/// What `f` logs, on this thread.
fn logged(f: impl FnOnce()) -> String {
    /// With a single subscriber, a test without one that logs the same line first
    /// turns it off for all (see `test_log.rs` of auris-sources).
    static SECOND: LazyLock<Dispatch> = LazyLock::new(|| Dispatch::new(NoSubscriber::default()));
    LazyLock::force(&SECOND);
    let folder = Folder::new();
    let path = folder.0.join("log");
    let file = Arc::new(File::create(&path).unwrap());
    let log = tracing_subscriber::fmt().with_writer(file).finish();
    tracing::subscriber::with_default(log, f);
    std::fs::read_to_string(path).unwrap()
}

/// The user must know that favorites added there are not here, and must not be
/// told so for nothing.
#[test]
fn the_use_of_the_old_library_by_an_older_auris_is_told() {
    let folder = Folder::new();
    healthy(&folder.0);
    let told = || {
        let log = logged(|| drop(start(&folder.0)));
        log.contains("If an older Auris was used since")
    };
    assert!(!told(), "at the conversion");
    assert!(!told(), "at the next start");
    drop(open_raw(&folder.0));
    assert!(told(), "used since");
    retry(|| std::fs::remove_dir_all(folder.0.join("library"))).unwrap();
    assert!(!told(), "deleted by the user");
}

/// The files sled sets aside are not copied, and its snapshot is not when it is
/// what stops the reading.
#[test]
fn a_copy_has_what_sled_reads_and_nothing_else() {
    let folder = Folder::new();
    let library = folder.0.join("library");
    std::fs::create_dir_all(library.join("blobs")).unwrap();
    for name in [
        "db",
        "conf",
        "blobs/7",
        "snap.1",
        "reserve",
        "damaged-1-snap.0",
    ] {
        std::fs::write(library.join(name), name).unwrap();
    }
    let old = Old::open(&folder.0).unwrap();
    let copied = |to: &str, with_snapshots| {
        let to = Folder(folder.0.join(to));
        old.copy(&to.0, with_snapshots).unwrap();
        let files = old_files(&to).into_iter();
        let names = files.map(|(path, bytes)| {
            let name = path.strip_prefix(to.0.join("library")).unwrap();
            let name = name.to_str().unwrap().replace('\\', "/");
            assert_eq!(bytes, name.as_bytes());
            name
        });
        names.collect::<BTreeSet<_>>()
    };
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
    let with: BTreeSet<_> = names(&["blobs/7", "conf", "db", "snap.1"]);
    assert_eq!(copied("with", true), with);
    let without: BTreeSet<_> = names(&["blobs/7", "conf", "db"]);
    assert_eq!(copied("without", false), without);
}
