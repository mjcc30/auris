//! #832: the `match_overrides` store must not keep the sled lock alive once
//! the Library is dropped — the sources manager only holds a weak reference,
//! so the data dir can be reopened on the same sources manager.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use auris_library::Library;
use auris_sources::SourcesManager;

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}", std::process::id()))
}

#[test]
fn dropping_the_library_releases_the_data_dir_832() {
    let root = unique_tmp("match-reopen");
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    {
        let _lib = Library::open(&root, sources.clone()).unwrap();
    }
    // sled releases the file lock asynchronously after the drop: retry briefly.
    let mut last_err = None;
    let mut reopened = false;
    for _ in 0..50 {
        match Library::open(&root, sources.clone()) {
            Ok(lib) => {
                reopened = true;
                drop(lib);
                break;
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        reopened,
        "data dir still locked after the library was dropped: {last_err:?}"
    );
}
