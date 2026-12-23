//! A local or USB source never creates its own folder again (#1020).

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::{Source, SourceKind};
use auris_sources::SourceBackend;
use auris_sources::local::{LocalSource, UsbSource};

/// `<tmp>/disk/music` is the folder of the source: removing `disk` shows
/// that neither the folder nor its parents come back.
struct Disk {
    tmp: PathBuf,
}

impl Disk {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp =
            std::env::temp_dir().join(format!("auris-missing-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let disk = Disk { tmp };
        disk.plug();
        disk
    }

    fn root(&self) -> PathBuf {
        self.tmp.join("disk").join("music")
    }

    fn plug(&self) {
        std::fs::create_dir_all(self.root()).unwrap();
    }

    fn unplug(&self) {
        std::fs::remove_dir_all(self.tmp.join("disk")).unwrap();
    }

    fn local(&self) -> LocalSource {
        LocalSource::new(Source::new_local("t", self.root().to_str().unwrap())).unwrap()
    }

    fn usb(&self) -> UsbSource {
        let mut source = Source::new_local("u", "");
        source.kind = SourceKind::Usb {
            path: self.root().to_string_lossy().into_owned(),
        };
        UsbSource::new(source).unwrap()
    }

    /// Nothing was created where the disk was, and the error names the folder.
    fn assert_refused<T: std::fmt::Debug>(&self, result: auris_core::Result<T>) {
        let message = result.unwrap_err().to_string();
        let expected = format!("Folder not found: {}", self.root().display());
        assert!(message.contains(&expected), "{message}");
        assert!(!self.tmp.join("disk").exists());
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

fn data() -> Box<Cursor<Vec<u8>>> {
    Box::new(Cursor::new(b"data".to_vec()))
}

#[tokio::test]
async fn mkdir_p_does_not_create_a_missing_root() {
    let disk = Disk::new("mkdir");
    let backend = disk.local();
    disk.unplug();
    disk.assert_refused(backend.mkdir_p("").await);
    disk.assert_refused(backend.mkdir_p("a/b").await);
}

#[tokio::test]
async fn put_does_not_create_a_missing_root() {
    let disk = Disk::new("put");
    let backend = disk.local();
    disk.unplug();
    disk.assert_refused(backend.put("t.flac", data(), None).await);
    disk.assert_refused(backend.put("a/b/t.flac", data(), None).await);
}

#[tokio::test]
async fn folders_below_the_root_are_created() {
    let disk = Disk::new("below");
    let backend = disk.local();
    backend.mkdir_p("a/b").await.unwrap();
    backend.mkdir_p("a/b").await.unwrap();
    assert!(disk.root().join("a/b").is_dir());
    assert_eq!(backend.put("c/d/t.flac", data(), None).await.unwrap(), 4);
    assert_eq!(
        std::fs::read(disk.root().join("c/d/t.flac")).unwrap(),
        b"data"
    );
}

#[tokio::test]
async fn the_same_source_writes_again_once_the_folder_is_back() {
    let disk = Disk::new("back");
    let backend = disk.local();
    disk.unplug();
    disk.assert_refused(backend.put("new/t.flac", data(), None).await);
    disk.plug();
    backend.put("new/t.flac", data(), None).await.unwrap();
    assert!(disk.root().join("new/t.flac").is_file());
}

#[tokio::test]
async fn usb_source_does_not_create_a_missing_root() {
    let disk = Disk::new("usb");
    let backend = disk.usb();
    disk.unplug();
    disk.assert_refused(backend.mkdir_p("a").await);
    disk.assert_refused(backend.put("a/t.flac", data(), None).await);
}
