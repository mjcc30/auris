use super::tests::{SlowReader, entry_path, read_all, seed_complete, test_dir};
use super::*;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};

/// Source whose reads fail once `fail_at` bytes have been served.
struct FailingSource {
    inner: Cursor<Vec<u8>>,
    fail_at: u64,
}

impl Read for FailingSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.fail_at.saturating_sub(self.inner.position()) as usize;
        if left == 0 {
            return Err(std::io::Error::other("network down"));
        }
        let len = buf.len().min(left);
        self.inner.read(&mut buf[..len])
    }
}

impl Seek for FailingSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn reading_past_a_failed_download_reports_end_of_stream() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    let source = FailingSource {
        inner: Cursor::new(vec![7; 100]),
        fail_at: 10,
    };
    let mut reader = cache
        .open("archive://item/broken", Box::new(source), false)
        .unwrap();

    let mut data = Vec::new();
    let err = reader.read_to_end(&mut data).unwrap_err();
    assert!(err.to_string().contains("network down"), "{err}");
    assert_eq!(data, vec![7; 10]);

    assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), 100);
    assert_eq!(reader.read(&mut [0; 4]).unwrap(), 0);
    // A failed download must never be advertised as complete.
    assert!(!entry_path(&cache, "archive://item/broken", "complete").exists());
    assert!(
        cache
            .open_existing("archive://item/broken")
            .unwrap()
            .is_none()
    );
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

struct PanickingSource(Cursor<Vec<u8>>);

impl Read for PanickingSource {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        panic!("simulated bug in a source")
    }
}

impl Seek for PanickingSource {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(position)
    }
}

/// Without it the player waits for ever, and the next downloads too.
#[test]
fn a_panic_of_the_source_is_an_error_for_the_reader_1129() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    for key in ["archive://item/one", "archive://item/two"] {
        let source = PanickingSource(Cursor::new(vec![7; 100]));
        let mut reader = cache.open(key, Box::new(source), false).unwrap();
        let err = reader.read(&mut [0; 4]).unwrap_err();
        assert!(err.to_string().contains("internal error"), "{err}");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn seeking_far_ahead_reads_directly_instead_of_waiting_for_the_download() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 64 * 1024 * 1024);
    let body: Vec<u8> = (0..4 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    // ~64 x 64 KiB chunks at 50 ms each: about 3 s to reach the end.
    let source = SlowReader {
        inner: Cursor::new(body.clone()),
        delay: Duration::from_millis(50),
        reads: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    };
    let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let direct_body = body.clone();
    let opens = Arc::clone(&opened);
    let direct: DirectOpener = Box::new(move || {
        opens.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Cursor::new(direct_body.clone())) as Box<dyn SeekRead>)
    });
    let mut reader = cache
        .open_with_direct(
            "archive://item/long.flac",
            Box::new(source),
            Some(direct),
            false,
        )
        .unwrap();

    let started = Instant::now();
    assert_eq!(
        reader.seek(SeekFrom::End(-16)).unwrap(),
        body.len() as u64 - 16
    );
    let mut tail = [0; 16];
    reader.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, &body[body.len() - 16..]);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the tail must not wait for the sequential download"
    );
    assert_eq!(
        opened.load(Ordering::SeqCst),
        1,
        "direct reader opened once, on demand"
    );

    // Back at the start, the cached download serves the bytes again.
    reader.seek(SeekFrom::Start(0)).unwrap();
    let mut head = [0; 16];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &body[..16]);
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn far_read_waits_for_the_download_when_the_direct_reader_fails() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 64 * 1024 * 1024);
    let body: Vec<u8> = (0..2 * 1024 * 1024).map(|i| (i % 241) as u8).collect();
    let source = SlowReader {
        inner: Cursor::new(body.clone()),
        delay: Duration::from_millis(5),
        reads: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    };
    let direct: DirectOpener = Box::new(|| Err(AurisError::other("offline")));
    let mut reader = cache
        .open_with_direct(
            "archive://item/offline",
            Box::new(source),
            Some(direct),
            false,
        )
        .unwrap();

    reader.seek(SeekFrom::End(-8)).unwrap();
    let mut tail = [0; 8];
    reader.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, &body[body.len() - 8..]);
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cancelled_download_is_not_marked_complete() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    let key = "archive://item/skipped";
    let source = SlowReader {
        inner: Cursor::new(vec![3; 512 * 1024]),
        delay: Duration::from_millis(20),
        reads: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    };
    let mut reader = cache.open(key, Box::new(source), false).unwrap();
    let mut head = [0; 1024];
    reader.read_exact(&mut head).unwrap();
    // The listener skips the track: the download stops early.
    drop(reader);

    let deadline = Instant::now() + Duration::from_secs(5);
    while !cache.active.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "download thread never stopped");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!entry_path(&cache, key, "complete").exists());
    assert!(cache.open_existing(key).unwrap().is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cached_reader_tracks_position_across_reads_and_seeks() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let key = "archive://item/seek";
    seed_complete(&cache, key, b"0123456789");
    let mut reader = cache.open_existing(key).unwrap().expect("complete entry");

    let mut buf = [0; 4];
    reader.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"0123");
    assert_eq!(reader.stream_position().unwrap(), 4);

    assert_eq!(reader.seek(SeekFrom::End(-2)).unwrap(), 8);
    assert_eq!(read_all(&mut reader), b"89");

    assert_eq!(reader.seek(SeekFrom::Start(3)).unwrap(), 3);
    assert_eq!(reader.seek(SeekFrom::Current(2)).unwrap(), 5);
    let mut one = [0; 1];
    reader.read_exact(&mut one).unwrap();
    assert_eq!(&one, b"5");

    assert_eq!(reader.seek(SeekFrom::Start(50)).unwrap(), 10);
    assert_eq!(reader.seek(SeekFrom::Current(-100)).unwrap(), 0);
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn progressive_reader_returns_only_downloaded_bytes() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let mut reader = cache
        .open(
            "archive://item/progressive",
            Box::new(Cursor::new(b"abcdefgh".to_vec())),
            false,
        )
        .unwrap();

    let mut head = [0; 3];
    assert_eq!(reader.read(&mut head).unwrap(), 3);
    assert_eq!(&head, b"abc");
    let mut tail = [0; 16];
    let n = reader.read(&mut tail).unwrap();
    assert_eq!(&tail[..n], b"defgh");
    assert_eq!(reader.read(&mut tail).unwrap(), 0);
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

/// In-memory cache sink that fails writes past `fail_write_after` or fails `sync_data`.
struct FailingSink {
    inner: Cursor<Vec<u8>>,
    fail_write_after: Option<u64>,
    fail_sync: bool,
}

impl Read for FailingSink {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for FailingSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(limit) = self.fail_write_after
            && self.inner.position() >= limit
        {
            return Err(std::io::Error::other("disk full"));
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for FailingSink {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl super::reader::CacheSink for FailingSink {
    fn sync_data(&self) -> std::io::Result<()> {
        if self.fail_sync {
            Err(std::io::Error::other("sync I/O error"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn cache_write_failure_falls_back_to_direct_reader_643() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 4 * 1024 * 1024);
    let key = "archive://item/disk-full";
    let body: Vec<u8> = (0..192 * 1024).map(|i| (i % 251) as u8).collect();
    let sink = FailingSink {
        inner: Cursor::new(Vec::new()),
        fail_write_after: Some(64 * 1024),
        fail_sync: false,
    };
    let direct_opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let opens = Arc::clone(&direct_opens);
    let direct_body = body.clone();
    let direct: DirectOpener = Box::new(move || {
        opens.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Cursor::new(direct_body.clone())) as Box<dyn SeekRead>)
    });

    let mut reader = cache
        .open_with_sink(
            key,
            Box::new(Cursor::new(body.clone())),
            Box::new(sink),
            Some(direct),
        )
        .unwrap();

    let got = read_all(&mut reader);
    assert_eq!(got, body);
    assert_eq!(
        direct_opens.load(Ordering::SeqCst),
        1,
        "direct reader must be opened once on cache write failure"
    );
    // Subsequent seeks and reads keep working via direct reader (cache disabled for this track).
    reader.seek(SeekFrom::Start(128 * 1024)).unwrap();
    let mut slice = [0u8; 32];
    reader.read_exact(&mut slice).unwrap();
    assert_eq!(&slice, &body[128 * 1024..128 * 1024 + 32]);
    assert!(!entry_path(&cache, key, "complete").exists());
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cache_sync_failure_falls_back_to_direct_reader_643() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 4 * 1024 * 1024);
    let key = "archive://item/sync-fail";
    let body: Vec<u8> = (0..128 * 1024).map(|i| (i % 199) as u8).collect();
    let sink = FailingSink {
        inner: Cursor::new(Vec::new()),
        fail_write_after: None,
        fail_sync: true,
    };
    let direct_opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let opens = Arc::clone(&direct_opens);
    let direct_body = body.clone();
    let direct: DirectOpener = Box::new(move || {
        opens.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Cursor::new(direct_body.clone())) as Box<dyn SeekRead>)
    });

    let mut reader = cache
        .open_with_sink(
            key,
            Box::new(Cursor::new(body.clone())),
            Box::new(sink),
            Some(direct),
        )
        .unwrap();

    // Give the background download a moment to finish writing and hit sync_data failure.
    std::thread::sleep(Duration::from_millis(50));
    let got = read_all(&mut reader);
    assert_eq!(got, body);
    assert_eq!(direct_opens.load(Ordering::SeqCst), 1);
    assert!(!entry_path(&cache, key, "complete").exists());
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn source_network_error_is_still_propagated_even_with_direct_opener_643() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    let source = FailingSource {
        inner: Cursor::new(vec![7; 100]),
        fail_at: 10,
    };
    let direct_opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let opens = Arc::clone(&direct_opens);
    let direct: DirectOpener = Box::new(move || {
        opens.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Cursor::new(vec![7u8; 100])) as Box<dyn SeekRead>)
    });
    let mut reader = cache
        .open_with_direct(
            "archive://item/net-err",
            Box::new(source),
            Some(direct),
            false,
        )
        .unwrap();

    let mut data = Vec::new();
    let err = reader.read_to_end(&mut data).unwrap_err();
    assert!(err.to_string().contains("network down"), "{err}");
    assert_eq!(direct_opens.load(Ordering::SeqCst), 0);
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn unwritable_cache_file_at_open_falls_back_to_source_643() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    let key = "archive://item/unwritable";
    // Create a directory where the .audio file should be opened for writing.
    fs::create_dir_all(entry_path(&cache, key, "audio")).unwrap();

    let body = b"direct-fallback-bytes".to_vec();
    let mut reader = cache
        .open_with_direct(key, Box::new(Cursor::new(body.clone())), None, false)
        .unwrap();
    assert_eq!(read_all(&mut reader), body);
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}
