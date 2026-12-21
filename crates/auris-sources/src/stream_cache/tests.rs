use super::*;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

pub(super) fn test_dir() -> PathBuf {
    std::env::temp_dir().join(format!("auris-stream-cache-{}", uuid::Uuid::new_v4()))
}

pub(super) struct SlowReader {
    pub(super) inner: Cursor<Vec<u8>>,
    pub(super) delay: Duration,
    pub(super) reads: Arc<std::sync::atomic::AtomicUsize>,
}

impl Read for SlowReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.delay);
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.reads.fetch_add(1, Ordering::SeqCst);
        }
        Ok(n)
    }
}

impl Seek for SlowReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// Source that blocks every read until the test grants a permit: the
/// download progress is fully controlled by the test, with no wall-clock
/// delay for the two threads to race on (#812).
struct GatedReader {
    inner: Cursor<Vec<u8>>,
    permits: Mutex<std::sync::mpsc::Receiver<()>>,
    reads: Arc<std::sync::atomic::AtomicUsize>,
}

impl Read for GatedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let rx = self.permits.lock().unwrap();
        if rx.recv().is_err() {
            // The test dropped the sender: end the stream so the download
            // thread exits instead of blocking forever.
            return Ok(0);
        }
        drop(rx);
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.reads.fetch_add(1, Ordering::SeqCst);
        }
        Ok(n)
    }
}

impl Seek for GatedReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

pub(super) fn entry_path(cache: &StreamCache, key: &str, ext: &str) -> PathBuf {
    let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
    cache.root.as_ref().unwrap().join(format!("{digest}.{ext}"))
}

/// Writes a complete entry (audio + marker) as a finished download would.
pub(super) fn seed_complete(cache: &StreamCache, key: &str, body: &[u8]) {
    fs::create_dir_all(cache.root.as_ref().unwrap()).unwrap();
    fs::write(entry_path(cache, key, "audio"), body).unwrap();
    fs::write(entry_path(cache, key, "complete"), body.len().to_string()).unwrap();
}

pub(super) fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn read_all(reader: &mut Box<dyn SeekRead>) -> Vec<u8> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data).unwrap();
    data
}

/// Runs `f` on a helper thread: false if it panics or is still blocked after `limit`.
fn finishes_within(limit: Duration, f: impl FnOnce() + Send + 'static) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        f();
        let _ = tx.send(());
    });
    rx.recv_timeout(limit).is_ok()
}

/// Cursor-backed source that records every seek it receives.
struct SeekLog {
    inner: Cursor<Vec<u8>>,
    seeks: Arc<Mutex<Vec<SeekFrom>>>,
}

impl Read for SeekLog {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for SeekLog {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.seeks.lock().unwrap().push(pos);
        self.inner.seek(pos)
    }
}

#[test]
fn streams_while_caching_then_reuses_completed_entry() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
    let body = vec![0x5a; 512 * 1024];
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (permit_tx, permit_rx) = std::sync::mpsc::channel::<()>();
    let source = GatedReader {
        inner: Cursor::new(body.clone()),
        permits: Mutex::new(permit_rx),
        reads: Arc::clone(&reads),
    };
    let mut reader = cache
        .open("archive://item/track", Box::new(source), false)
        .unwrap();

    // One permit releases exactly one 64 KiB chunk of the download: the
    // first read is served while the download is still blocked on the next
    // chunk, with no wall-clock race between the two threads (#812).
    permit_tx.send(()).unwrap();
    let mut first = [0; 16 * 1024];
    assert_eq!(reader.read(&mut first).unwrap(), first.len());
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    assert_eq!(first, body[..first.len()]);

    // Release the remaining 7 chunks (512 KiB = 8 x 64 KiB) and read the rest.
    for _ in 0..7 {
        permit_tx.send(()).unwrap();
    }
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!([first.as_slice(), rest.as_slice()].concat(), body);
    drop(reader);
    wait_for_file(&entry_path(&cache, "archive://item/track", "complete"));

    let mut cached = cache
        .open_existing("archive://item/track")
        .unwrap()
        .expect("complete entry must be found without opening the source");
    let mut cached_body = Vec::new();
    cached.read_to_end(&mut cached_body).unwrap();
    assert_eq!(cached_body, body);
    assert_eq!(cache.info().unwrap().files, 1);
    drop(cached);
    // The download thread writes `.complete` before it releases the entry,
    // and clear() skips active entries: wait for the release first.
    let audio = entry_path(&cache, "archive://item/track", "audio");
    let deadline = Instant::now() + Duration::from_secs(5);
    while cache.is_active(&audio) {
        assert!(Instant::now() < deadline, "entry never released");
        std::thread::sleep(Duration::from_millis(10));
    }
    cache.clear().unwrap();
    assert_eq!(cache.info().unwrap().bytes, 0);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn evicts_least_recently_used_entries_over_quota() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 8);

    for key in ["archive://item/first", "archive://item/second"] {
        let mut reader = cache
            .open(
                key,
                Box::new(Cursor::new(vec![key.as_bytes()[15]; 8])),
                false,
            )
            .unwrap();
        let mut data = Vec::new();
        reader.read_to_end(&mut data).unwrap();
        assert_eq!(data.len(), 8);
        // Until the download thread releases the entry, the quota check of
        // the drop below would skip it; wait for the reader's mark alone.
        let audio = entry_path(&cache, key, "audio");
        let deadline = Instant::now() + Duration::from_secs(5);
        while cache.active.lock().unwrap().get(&audio).copied() > Some(1) {
            assert!(Instant::now() < deadline, "download thread never finished");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(reader);
        std::thread::sleep(Duration::from_millis(10));
    }

    let info = cache.info().unwrap();
    assert_eq!(info.files, 1);
    assert_eq!(info.bytes, 8);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn default_quota_is_two_gib_and_missing_root_disables_the_cache() {
    let dir = test_dir();
    let cache = StreamCache::new(Some(dir.clone()));
    assert!(cache.enabled());
    // The cache directory does not exist yet: empty, not an error.
    assert_eq!(
        cache.info().unwrap(),
        CacheInfo {
            bytes: 0,
            files: 0,
            quota_bytes: 2_147_483_648,
        }
    );
    cache.clear().unwrap();

    let no_root = StreamCache::new(None);
    assert!(!no_root.enabled());
    assert_eq!(no_root.info().unwrap().quota_bytes, 2_147_483_648);
    assert!(!dir.exists());
}

#[test]
fn completed_entry_is_reused_without_resuming_the_source() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let key = "archive://item/reuse";
    let mut first = cache
        .open(key, Box::new(Cursor::new(b"original".to_vec())), false)
        .unwrap();
    assert_eq!(read_all(&mut first), b"original");
    drop(first);
    wait_for_file(&entry_path(&cache, key, "complete"));

    let seeks = Arc::new(Mutex::new(Vec::new()));
    let source = SeekLog {
        inner: Cursor::new(b"replaced".to_vec()),
        seeks: Arc::clone(&seeks),
    };
    let mut second = cache.open(key, Box::new(source), false).unwrap();
    assert_eq!(read_all(&mut second), b"original");
    // Only the size probe + rewind: the source is never resumed or read.
    assert_eq!(
        *seeks.lock().unwrap(),
        vec![SeekFrom::End(0), SeekFrom::Start(0)]
    );
    drop(second);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn full_size_file_without_marker_is_adopted_as_complete() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let key = "archive://item/interrupted";
    fs::create_dir_all(cache.root.as_ref().unwrap()).unwrap();
    fs::write(entry_path(&cache, key, "audio"), b"resumed!").unwrap();

    let mut reader = cache
        .open(key, Box::new(Cursor::new(b"fresh!!!".to_vec())), false)
        .unwrap();
    assert_eq!(read_all(&mut reader), b"resumed!");
    assert_eq!(
        fs::read_to_string(entry_path(&cache, key, "complete")).unwrap(),
        "8"
    );
    drop(reader);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn oversized_partial_file_is_discarded_and_downloaded_again() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let key = "archive://item/stale";
    fs::create_dir_all(cache.root.as_ref().unwrap()).unwrap();
    fs::write(entry_path(&cache, key, "audio"), b"stale-stale!").unwrap();

    let mut reader = cache
        .open(key, Box::new(Cursor::new(b"fresh!!!".to_vec())), false)
        .unwrap();
    assert_eq!(read_all(&mut reader), b"fresh!!!");
    drop(reader);
    wait_for_file(&entry_path(&cache, key, "complete"));
    assert_eq!(
        fs::read(entry_path(&cache, key, "audio")).unwrap(),
        b"fresh!!!"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn clear_keeps_entries_that_are_being_read() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let key = "archive://item/playing";
    seed_complete(&cache, key, b"playing");

    let reader = cache.open_existing(key).unwrap().expect("complete entry");
    // Opening refreshes the LRU access stamp.
    assert!(entry_path(&cache, key, "access").exists());
    cache.clear().unwrap();
    assert_eq!(cache.info().unwrap().files, 1);

    drop(reader);
    cache.clear().unwrap();
    assert_eq!(cache.info().unwrap().files, 0);
    assert!(!entry_path(&cache, key, "complete").exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn clear_and_info_report_an_unreadable_cache_directory() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    let root = cache.root.clone().unwrap();
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    // A file where the cache directory should be: read_dir fails, not NotFound.
    fs::write(&root, b"not a directory").unwrap();

    assert!(cache.clear().is_err());
    assert!(cache.info().is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn clear_reports_entries_it_cannot_remove() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 1024);
    // A directory named like an entry: remove_file fails with a non-NotFound error.
    fs::create_dir_all(cache.root.as_ref().unwrap().join("blocked.audio")).unwrap();

    assert!(cache.clear().is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn dropping_a_cached_reader_enforces_the_quota() {
    let dir = test_dir();
    let cache = StreamCache::with_limit(dir.clone(), 8);
    let key = "archive://item/oversized";
    seed_complete(&cache, key, &[1; 16]);

    let mut reader = cache.open_existing(key).unwrap().expect("complete entry");
    assert_eq!(read_all(&mut reader).len(), 16);
    // Still active while read: the quota cannot evict it yet.
    assert_eq!(cache.info().unwrap().files, 1);
    drop(reader);

    assert_eq!(cache.info().unwrap().files, 0);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn download_priority_lets_prefetch_and_playback_alternate() {
    assert!(finishes_within(Duration::from_secs(5), || {
        let priority = DownloadPriority::default();
        drop(priority.acquire(true));
        drop(priority.acquire(false));
        drop(priority.acquire(true));
    }));
}

#[test]
fn prefetch_yields_to_a_waiting_playback_download() {
    let priority = Arc::new(DownloadPriority::default());
    priority.state.lock().unwrap().playback_waiters = 1;
    let (tx, rx) = std::sync::mpsc::channel();
    let prefetcher = Arc::clone(&priority);
    let waiter = std::thread::spawn(move || {
        let _guard = prefetcher.acquire(true);
        tx.send(()).unwrap();
    });

    assert!(
        rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "prefetch must wait while playback is queued"
    );
    priority.state.lock().unwrap().playback_waiters = 0;
    priority.changed.notify_all();
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    waiter.join().unwrap();
}

#[test]
fn download_priority_runs_one_download_at_a_time() {
    let priority = Arc::new(DownloadPriority::default());
    let guard = priority.acquire(false);
    let (tx, rx) = std::sync::mpsc::channel();
    let contender = Arc::clone(&priority);
    let waiter = std::thread::spawn(move || {
        let _guard = contender.acquire(false);
        tx.send(()).unwrap();
    });

    assert!(
        rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "a second download must wait for the first one"
    );
    drop(guard);
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    waiter.join().unwrap();
}

#[test]
fn downloads_go_on_after_a_panic_in_a_lock_holder_615() {
    let priority = DownloadPriority::default();
    std::thread::scope(|s| {
        let holder = s.spawn(|| {
            let _state = priority.state.lock().unwrap();
            panic!("simulated poison");
        });
        assert!(holder.join().is_err());
    });
    assert!(priority.state.is_poisoned());

    // the guard also locks when dropped
    drop(priority.acquire(false));
    drop(priority.acquire(true));
}
