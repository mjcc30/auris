//! A restore that a crash has cut, finished by the next start (#1165): the web
//! route leaves the backup in `PENDING_RESTORE` until `config.toml` and the
//! library both have it.

use std::path::Path;

use auris_core::AurisError;
use auris_library::{Library, PENDING_RESTORE, UserBackup, remove_pending};

use crate::config::AppConfig;

type Files = Vec<(String, Vec<u8>)>;

/// The backup left in `dir`. One that cannot be read is removed: nothing of it
/// was written.
fn pending(dir: &Path) -> Option<Files> {
    let path = dir.join(PENDING_RESTORE);
    let bytes = std::fs::read(&path).ok()?;
    match auris_core::read_zip(&bytes) {
        Ok(files) => Some(files),
        Err(e) => {
            // empty: a finished one, back after a power cut
            if !bytes.is_empty() {
                tracing::error!("restore not finished, {} unreadable: {e}", path.display());
            }
            remove_pending(&path);
            None
        }
    }
}

/// Finishes `config.toml`. `true` when it has changed, and must be read again.
pub(crate) fn finish_config(dir: &Path) -> bool {
    let Some(files) = pending(dir) else {
        return false;
    };
    let Some((_, config)) = files.iter().find(|(name, _)| name == "config.toml") else {
        return false;
    };
    // written before the crash: `config.toml.bak` is still the older one
    if std::fs::read(dir.join("config.toml")).is_ok_and(|now| now == *config) {
        return false;
    }
    match AppConfig::restore_toml(dir, config) {
        Ok(_) => true,
        Err(e) => {
            // the library comes after it: nothing of the backup is there
            tracing::error!("restore not finished, nothing was changed: {e:#}");
            remove_pending(&dir.join(PENDING_RESTORE));
            false
        }
    }
}

/// Finishes the user data. `start_dir` has had [`finish_config`]; its
/// `config.toml` can name another data directory.
pub(crate) fn finish_user_data(start_dir: &Path, data_dir: &Path, library: &Library) {
    if data_dir != start_dir {
        finish_config(data_dir);
    }
    for dir in [start_dir, data_dir] {
        let Some(files) = pending(dir) else {
            continue;
        };
        match UserBackup::read(&files).and_then(|backup| library.restore_user_data(backup)) {
            Ok(_) => tracing::info!("restore cut by a stop, finished"),
            Err(e @ AurisError::DiskFull(_)) => {
                tracing::error!("restore not finished, tried again at the next start: {e}");
                continue;
            }
            Err(e) => tracing::error!("restore not finished, only config.toml was restored: {e}"),
        }
        remove_pending(&dir.join(PENDING_RESTORE));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use auris_core::{FavKind, ZipWriter};
    use auris_sources::SourcesManager;

    use super::*;

    const OLD: &[u8] = b"port = 3000\n";
    const NEW: &[u8] = b"port = 4000\n";

    fn data_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("auris-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), OLD).unwrap();
        dir
    }

    fn open(dir: &Path) -> Library {
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        // the previous library of the test may still be closing
        for _ in 0..100 {
            if let Ok(library) = Library::open(dir, sources.clone()) {
                return library;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Library::open(dir, sources).unwrap()
    }

    fn backup(config: &[u8]) -> Vec<u8> {
        let mut z = ZipWriter::new();
        z.add_file("config.toml", config);
        z.add_file(
            "data/favorites.json",
            br#"{"tracks":["new"],"albums":[],"artists":[]}"#,
        );
        z.finish()
    }

    /// What a start does with `pending`: config.toml, the favorites, and whether
    /// config.toml is read again.
    fn start(dir: &Path, pending: &[u8]) -> (Vec<u8>, Vec<String>, bool) {
        let left = dir.join(PENDING_RESTORE);
        std::fs::write(&left, pending).unwrap();
        let changed = finish_config(dir);
        let library = open(dir);
        finish_user_data(dir, dir, &library);
        assert!(!left.exists());
        let config = std::fs::read(dir.join("config.toml")).unwrap();
        (config, library.favorites().tracks, changed)
    }

    #[test]
    fn a_start_finishes_a_restore_1165() {
        // cut before config.toml, then between it and the library
        for (config, changed) in [(OLD, true), (NEW, false)] {
            let dir = data_dir("finish");
            std::fs::write(dir.join("config.toml"), config).unwrap();
            open(&dir).toggle_favorite(FavKind::Track, "old").unwrap();
            let state = start(&dir, &backup(NEW));
            assert_eq!(state, (NEW.to_vec(), vec!["new".to_string()], changed));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_start_leaves_what_it_cannot_restore_1165() {
        // finished, damaged, refused
        let cut = &backup(NEW)[..40];
        for pending in [&b""[..], cut, &backup(b"port = \"no\"\n")] {
            let dir = data_dir("refused");
            open(&dir).toggle_favorite(FavKind::Track, "old").unwrap();
            let state = start(&dir, pending);
            assert_eq!(state, (OLD.to_vec(), vec!["old".to_string()], false));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn the_restored_config_can_name_another_folder_1165() {
        let (start_dir, data_dir) = (data_dir("start"), data_dir("data"));
        std::fs::write(start_dir.join(PENDING_RESTORE), backup(NEW)).unwrap();
        assert!(finish_config(&start_dir));
        let library = open(&data_dir);
        finish_user_data(&start_dir, &data_dir, &library);
        assert_eq!(library.favorites().tracks, ["new"]);
        assert!(!start_dir.join(PENDING_RESTORE).exists());
        drop(library);
        for dir in [start_dir, data_dir] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
