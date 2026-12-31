//! A music file being written: under a hidden name beside its own, which it
//! only takes once complete. A copy that fails, hangs or is cut by a stop
//! leaves the file already there as it was, and no half file (#1011).

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// A name of its own at each call: a late creation must not empty the file of
/// another copy. Short, because the name of the track may be near the limit.
/// The dot hides it from lists and scans.
pub(crate) fn hidden_name() -> String {
    format!(".auris-{}.part", uuid::Uuid::new_v4().simple())
}

pub(crate) struct NewFile {
    // closed before the removal of `hidden`: fields are dropped in this order
    pub(crate) file: File,
    hidden: Hidden,
    dest: PathBuf,
}

/// Removed when dropped; after `finish` there is nothing left to remove.
struct Hidden(PathBuf);

impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl NewFile {
    pub(crate) fn create(dest: &Path) -> io::Result<Self> {
        // write through a symlinked file instead of replacing the link
        let dest = fs::canonicalize(dest).unwrap_or_else(|_| dest.to_path_buf());
        let hidden = dest.with_file_name(hidden_name());
        Ok(NewFile {
            file: File::create_new(&hidden)?,
            hidden: Hidden(hidden),
            dest,
        })
    }

    /// To be called once all of it is written: a file is complete on the disk
    /// before it takes its name.
    pub(crate) fn sync(&self) -> io::Result<()> {
        flushed(self.file.sync_all())
    }

    /// Gives the file its name, over the old one. To be called after `sync`.
    pub(crate) fn finish(self) -> io::Result<()> {
        drop(self.file);
        fs::rename(&self.hidden.0, &self.dest)
    }
}

/// A share mounted on macOS refuses the full flush `sync_all` asks for there.
fn flushed(done: io::Result<()>) -> io::Result<()> {
    match done {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Cursor, Error, ErrorKind, Read};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use auris_core::Source;

    use crate::SourceBackend;
    use crate::folder::Folder;
    use crate::local::LocalSource;
    use crate::test_hang::freeze;

    #[test]
    fn only_a_refused_flush_is_accepted_1011() {
        assert!(super::flushed(Ok(())).is_ok());
        assert!(super::flushed(Err(ErrorKind::Unsupported.into())).is_ok());
        let full = super::flushed(Err(ErrorKind::StorageFull.into()));
        assert_eq!(full.unwrap_err().kind(), ErrorKind::StorageFull);
    }

    fn music() -> (PathBuf, LocalSource) {
        let root = std::env::temp_dir().join(format!("auris-1011-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = Source::new_local("t", root.to_str().unwrap());
        let source = LocalSource::new(source).unwrap();
        (root, source)
    }

    fn names(dir: &Path) -> Vec<String> {
        let names = fs::read_dir(dir).unwrap().flatten();
        let mut names: Vec<_> = names
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Gives some bytes, then fails like a source that goes away.
    struct Cut(Cursor<Vec<u8>>);

    impl Read for Cut {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf)? {
                0 => Err(Error::other("gone")),
                n => Ok(n),
            }
        }
    }

    #[tokio::test]
    async fn a_copy_that_hangs_leaves_the_old_file_1011() {
        let root = std::env::temp_dir().join(format!("auris-1011-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.wav"), b"the old one").unwrap();
        let folder = Folder::with_limit(&root, Duration::from_millis(300));
        let source = Source::new_local("t", root.to_str().unwrap());
        let source = LocalSource::unchecked(source, root.clone());

        let frozen = freeze(&root);
        let copy = source.put("a.wav", Box::new(&b"new"[..]), None).await;
        let why = copy.unwrap_err().to_string();
        assert!(why.contains("Folder not answering"), "{why}");
        drop(frozen);
        // answers again only once the late call is over
        while folder.call(|_| ()).await.is_err() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(fs::read(root.join("a.wav")).unwrap(), b"the old one");
        for _ in 0..400 {
            if names(&root) == ["a.wav"] {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(names(&root), ["a.wav"], "the late file is removed");

        source
            .put("a.wav", Box::new(&b"new"[..]), None)
            .await
            .unwrap();
        assert_eq!(fs::read(root.join("a.wav")).unwrap(), b"new");
        assert_eq!(names(&root), ["a.wav"]);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_copy_cut_midway_leaves_nothing_1011() {
        let (root, source) = music();
        fs::write(root.join("old.wav"), b"the old one").unwrap();
        for name in ["old.wav", "new.wav"] {
            let cut = Cut(Cursor::new(vec![1; 100_000]));
            let why = source.put(name, Box::new(cut), None).await.unwrap_err();
            assert!(why.to_string().contains("gone"), "{why}");
        }
        assert_eq!(names(&root), ["old.wav"]);
        assert_eq!(fs::read(root.join("old.wav")).unwrap(), b"the old one");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_file_being_copied_is_not_seen_yet_1011() {
        struct Look(PathBuf, Vec<String>);
        impl Read for Look {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                self.1 = names(&self.0);
                assert_eq!(self.1.len(), 1);
                assert!(self.1[0].starts_with('.'), "{:?}", self.1);
                Ok(0)
            }
        }
        let (root, source) = music();
        let look = Look(root.clone(), Vec::new());
        source.put("a.wav", Box::new(look), None).await.unwrap();
        assert_eq!(names(&root), ["a.wav"]);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_name_of_250_bytes_is_copied_1011() {
        let (root, source) = music();
        let name = format!("{}.wav", "n".repeat(246));
        source
            .put(&name, Box::new(&b"new"[..]), None)
            .await
            .unwrap();
        assert_eq!(names(&root), [name]);
        let _ = fs::remove_dir_all(root);
    }
}
