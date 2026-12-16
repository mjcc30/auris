use super::tests::{SlowReader, entry_path, read_all, seed_complete, test_dir};
use super::*;
use std::io::{Cursor, Read, Seek, SeekFrom};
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
