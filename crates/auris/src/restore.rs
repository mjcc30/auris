//! A restore that a crash has cut, finished by the next start (#1165): the web
//! route leaves the backup in `PENDING_RESTORE` until `config.toml` and the
//! library both have it.

use std::path::Path;

use anyhow::Context;
use auris_library::{Library, PENDING_RESTORE, UserBackup, remove_pending, undo_config};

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

/// Removes the files that `write_atomic` had not renamed to `PENDING_RESTORE` when
/// Auris was killed: `restore-pending.zip.<pid>-<n>.tmp`. The restore had not begun.
fn remove_cut_copies(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_str().and_then(|n| n.strip_prefix(PENDING_RESTORE));
        let name = name.and_then(|n| n.strip_prefix('.')?.strip_suffix(".tmp"));
        let number = |n: &str| n.parse::<u32>().is_ok();
        if name
            .and_then(|n| n.split_once('-'))
            .is_some_and(|(pid, n)| number(pid) && number(n))
            && let Err(e) = std::fs::remove_file(entry.path())
        {
            tracing::warn!("{} not removed: {e}", entry.path().display());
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
///
/// If it cannot, on a full disk for example, the restore is undone and the start
/// fails: this process has read the `config.toml` of the backup. The next start
/// is a normal one.
pub(crate) fn finish_user_data(
    start_dir: &Path,
    data_dir: &Path,
    library: &Library,
) -> anyhow::Result<()> {
    if data_dir != start_dir {
        finish_config(data_dir);
    }
    for dir in [start_dir, data_dir] {
        remove_cut_copies(dir);
        let Some(files) = pending(dir) else {
            continue;
        };
        let done = UserBackup::read(&files).and_then(|backup| library.restore_user_data(backup));
        if done.is_err() {
            undo_config(dir).context("config.toml not put back after a restore that failed")?;
        }
        remove_pending(&dir.join(PENDING_RESTORE));
        done.context(
            "a restore cut by a stop could not be finished: it was given up and changed \
             nothing. Start Auris again",
        )?;
        tracing::info!("restore cut by a stop, finished");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use auris_core::{FavKind, ZipWriter};
    use auris_library::OLD_CONFIG;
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
        finish_user_data(dir, dir, &library).unwrap();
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

    /// Kept for a later start, it would come over what the user does until then.
    #[test]
    fn a_restore_that_a_start_cannot_finish_is_undone_1165() {
        let mut z = ZipWriter::new();
        z.add_file("config.toml", NEW);
        z.add_file(
            "data/favorites.json",
            br#"{"tracks":["new"],"albums":[],"artists":[]}"#,
        );
        z.add_file("data/skips.json", b"refused");
        let pending = z.finish();
        // cut before config.toml, after it, and with one that is the same
        for (config, old) in [(OLD, None), (NEW, Some(OLD)), (NEW, None)] {
            let dir = data_dir("undone");
            std::fs::write(dir.join("config.toml"), config).unwrap();
            if let Some(old) = old {
                std::fs::write(dir.join(OLD_CONFIG), old).unwrap();
            }
            std::fs::write(dir.join(PENDING_RESTORE), &pending).unwrap();
            let library = open(&dir);
            library.toggle_favorite(FavKind::Track, "old").unwrap();
            finish_config(&dir);
            assert!(finish_user_data(&dir, &dir, &library).is_err());
            let now = std::fs::read(dir.join("config.toml")).unwrap();
            assert_eq!(now, old.unwrap_or(config));
            assert_eq!(library.favorites().tracks, ["old"]);
            // the next start has nothing left to do
            assert!(!finish_config(&dir));
            finish_user_data(&dir, &dir, &library).unwrap();
            assert_eq!(library.favorites().tracks, ["old"]);
            drop(library);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A kill while the backup is written leaves the file `write_atomic` has not
    /// renamed yet: nobody would ever remove it.
    #[test]
    fn a_start_removes_the_copies_that_were_cut_1165() {
        let dir = data_dir("copies");
        let cut = [
            "restore-pending.zip.12-0.tmp",
            "restore-pending.zip.9-41.tmp",
        ];
        let others = [
            "restore-pending.zip.tmp",
            "restore-pending.zip.mine.tmp",
            "restore-pending.zip.1-2.zip",
            "config.toml.12-0.tmp",
            "my restore-pending.zip.1-2.tmp",
        ];
        for name in cut.iter().chain(&others) {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let library = open(&dir);
        finish_user_data(&dir, &dir, &library).unwrap();
        for name in cut {
            assert!(!dir.join(name).exists(), "{name}");
        }
        for name in others {
            assert!(dir.join(name).exists(), "{name}");
        }
        drop(library);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_restored_config_can_name_another_folder_1165() {
        let (start_dir, data_dir) = (data_dir("start"), data_dir("data"));
        std::fs::write(start_dir.join(PENDING_RESTORE), backup(NEW)).unwrap();
        assert!(finish_config(&start_dir));
        let library = open(&data_dir);
        finish_user_data(&start_dir, &data_dir, &library).unwrap();
        assert_eq!(library.favorites().tracks, ["new"]);
        assert!(!start_dir.join(PENDING_RESTORE).exists());
        drop(library);
        for dir in [start_dir, data_dir] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
