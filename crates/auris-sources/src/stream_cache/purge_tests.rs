use super::tests::{entry_path, read_all, test_dir};
use super::*;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The purge runs when the last `Arc<Shared>` drops, often the download
/// thread's, so it can land shortly after the reader is gone (#722).
fn wait_until_gone(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    !path.exists()
}

/// Real file-backed sink that writes up to `fail_write_after` bytes on disk before
/// failing with `StorageFull`, or fails `sync_data` / `read` (#722).
struct DiskFailingSink {
    file: File,
    written: u64,
    fail_write_after: Option<u64>,
    fail_sync: bool,
    fail_read: bool,
    sync_reached: mpsc::Sender<()>,
}

impl Read for DiskFailingSink {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.fail_read {
            return Err(std::io::Error::other("corrupt sector on SD card"));
        }
        self.file.read(buf)
    }
}

impl Write for DiskFailingSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(limit) = self.fail_write_after
            && self.written >= limit
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "no space left on device",
            ));
        }
        let n = self.file.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl Seek for DiskFailingSink {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(pos)
    }
}

impl super::reader::CacheSink for DiskFailingSink {
    fn sync_data(&self) -> std::io::Result<()> {
        let _ = self.sync_reached.send(());
        if self.fail_sync {
            Err(std::io::Error::other("sync I/O error"))
        } else {
            self.file.sync_data()
        }
    }
}

#[test]
fn cache_failure_purges_partial_files_from_disk_722() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 64 * 1024 * 1024);
    let body: Vec<u8> = (0..192 * 1024).map(|i| (i % 251) as u8).collect();

    for (key, fail_write_after, fail_sync, fail_read) in [
        ("archive://item/enospc", Some(64 * 1024), false, false),
        ("archive://item/sync-enospc", None, true, false),
        ("archive://item/read-io", None, false, true),
    ] {
        let audio_path = entry_path(&cache, key, "audio");
        let access_path = entry_path(&cache, key, "access");
        let complete_path = entry_path(&cache, key, "complete");
        fs::create_dir_all(audio_path.parent().unwrap()).unwrap();
        // Pre-populate a stale .complete marker so purge is verified for all 3 extensions.
        fs::write(&complete_path, "0").unwrap();
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&audio_path)
            .unwrap();
        let (sync_reached, sync_seen) = mpsc::channel();
        let sink = DiskFailingSink {
            file,
            written: 0,
            fail_write_after,
            fail_sync,
            fail_read,
            sync_reached,
        };
        let direct_body = body.clone();
        let direct: DirectOpener =
            Box::new(move || Ok(Box::new(Cursor::new(direct_body)) as Box<dyn SeekRead>));

        let mut reader = cache
            .open_with_sink(
                key,
                Box::new(Cursor::new(body.clone())),
                Box::new(sink),
                Some(direct),
            )
            .unwrap();
        if fail_sync {
            // The writer keeps the state lock from the sync until the failure
            // is recorded, so a read issued after this signal sees it.
            sync_seen.recv_timeout(Duration::from_secs(5)).unwrap();
        }

        // Read past the 64 KiB boundary while keeping `reader` alive (long track still playing):
        // once switched to Direct, partial cache files must already be purged from disk.
        let mut first_half = vec![0u8; 96 * 1024];
        reader.read_exact(&mut first_half).unwrap();
        assert_eq!(&first_half[..], &body[..96 * 1024]);

        // The purge removes the three files one by one: wait for each of them.
        assert!(
            wait_until_gone(&audio_path),
            "{key}: partial .audio must be purged on cache failure while playing"
        );
        assert!(
            wait_until_gone(&access_path),
            "{key}: .access must be purged on cache failure"
        );
        assert!(
            wait_until_gone(&complete_path),
            "{key}: stale .complete must be purged on cache failure"
        );
        assert_eq!(cache.info().unwrap().bytes, 0);
        assert_eq!(cache.info().unwrap().files, 0);

        // Finish reading the rest of the stream seamlessly.
        let rest = read_all(&mut reader);
        assert_eq!(&rest[..], &body[96 * 1024..]);
        drop(reader);
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn marker_write_failure_purges_orphan_audio_files_722() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    let body = b"marker-write-failure-payload".to_vec();

    // 1. Progressive download reaches EOF, syncs .audio, then fails writing .complete.
    let key_prog = "archive://item/marker-fail-prog";
    fs::create_dir_all(entry_path(&cache, key_prog, "complete")).unwrap();
    let mut reader = cache
        .open(key_prog, Box::new(Cursor::new(body.clone())), false)
        .unwrap();
    assert_eq!(read_all(&mut reader), body);
    drop(reader);
    assert!(wait_until_gone(&entry_path(&cache, key_prog, "audio")));
    assert!(wait_until_gone(&entry_path(&cache, key_prog, "access")));

    // 2. open_with_direct finds pre-existing .audio of full size, then fails writing .complete.
    let key_open = "archive://item/marker-fail-open";
    let audio_open = entry_path(&cache, key_open, "audio");
    let access_open = entry_path(&cache, key_open, "access");
    fs::create_dir_all(entry_path(&cache, key_open, "complete")).unwrap();
    fs::write(&audio_open, &body).unwrap();
    fs::write(&access_open, "1").unwrap();

    let mut reader = cache
        .open_with_direct(key_open, Box::new(Cursor::new(body.clone())), None, false)
        .unwrap();
    assert!(!audio_open.exists());
    assert!(!access_open.exists());
    assert_eq!(read_all(&mut reader), body);
    drop(reader);

    let _ = fs::remove_dir_all(dir);
}
