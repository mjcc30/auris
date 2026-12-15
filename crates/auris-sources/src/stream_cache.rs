use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use auris_core::{AurisError, Result};
use sha2::{Digest, Sha256};

use crate::SeekRead;
use crate::stream_progress::{Probe, Progress};

const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;
const READ_WAIT_TIMEOUT: Duration = Duration::from_secs(45);
/// Reads further than this past the downloaded bytes go to a direct reader
/// instead of waiting for the sequential download (seek, moov atom at the end).
const DIRECT_READ_AHEAD: u64 = 1024 * 1024;
static QUOTA_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CacheInfo {
    pub bytes: u64,
    pub files: usize,
    pub quota_bytes: u64,
}

/// Opens a second, independent reader on the same remote file. Called at most
/// once, on the first read far ahead of the download.
pub(crate) type DirectOpener = Box<dyn FnOnce() -> Result<Box<dyn SeekRead>> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct StreamCache {
    root: Option<PathBuf>,
    quota_bytes: u64,
    enabled: Arc<AtomicBool>,
    active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    priority: Arc<DownloadPriority>,
}

impl StreamCache {
    pub(crate) fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            root: data_dir.map(|dir| dir.join("cache").join("streams")),
            quota_bytes: DEFAULT_QUOTA_BYTES,
            enabled: Arc::new(AtomicBool::new(true)),
            active: Arc::new(Mutex::new(HashMap::new())),
            priority: Arc::new(DownloadPriority::default()),
        }
    }

    #[cfg(test)]
    fn with_limit(data_dir: PathBuf, quota_bytes: u64) -> Self {
        Self {
            root: Some(data_dir.join("cache").join("streams")),
            quota_bytes,
            enabled: Arc::new(AtomicBool::new(true)),
            active: Arc::new(Mutex::new(HashMap::new())),
            priority: Arc::new(DownloadPriority::default()),
        }
    }

    pub(crate) fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
    }

    pub(crate) fn enabled(&self) -> bool {
        self.root.is_some() && self.enabled.load(Ordering::SeqCst)
    }

    pub(crate) fn open_existing(&self, key: &str) -> Result<Option<Box<dyn SeekRead>>> {
        if !self.enabled() {
            return Ok(None);
        }
        let Some(root) = self.root.as_ref() else {
            return Ok(None);
        };
        let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
        let path = root.join(format!("{digest}.audio"));
        let complete_path = root.join(format!("{digest}.complete"));
        let access_path = root.join(format!("{digest}.access"));
        let Ok(marker) = fs::read_to_string(&complete_path) else {
            return Ok(None);
        };
        let Some(size) = marker.trim().parse::<u64>().ok() else {
            return Ok(None);
        };
        if !fs::metadata(&path).is_ok_and(|metadata| metadata.len() == size) {
            return Ok(None);
        }
        touch(&access_path);
        self.open_cached(path, size).map(Some)
    }

    #[cfg(test)]
    fn open(
        &self,
        key: &str,
        source: Box<dyn SeekRead>,
        prefetch: bool,
    ) -> Result<Box<dyn SeekRead>> {
        self.open_with_direct(key, source, None, prefetch)
    }

    pub(crate) fn open_with_direct(
        &self,
        key: &str,
        mut source: Box<dyn SeekRead>,
        direct: Option<DirectOpener>,
        prefetch: bool,
    ) -> Result<Box<dyn SeekRead>> {
        let Some(root) = self.root.as_ref() else {
            return Ok(source);
        };
        if !self.enabled() {
            return Ok(source);
        }
        let size = source
            .seek(SeekFrom::End(0))
            .map_err(|e| AurisError::other(format!("stream cache size: {e}")))?;
        source
            .seek(SeekFrom::Start(0))
            .map_err(|e| AurisError::other(format!("stream cache rewind: {e}")))?;
        if size == 0 {
            return Ok(source);
        }

        let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
        let path = root.join(format!("{digest}.audio"));
        let complete_path = root.join(format!("{digest}.complete"));
        let access_path = root.join(format!("{digest}.access"));
        if let Ok(marker) = fs::read_to_string(&complete_path)
            && marker.trim().parse::<u64>().ok() == Some(size)
            && fs::metadata(&path).is_ok_and(|m| m.len() == size)
        {
            touch(&access_path);
            return self.open_cached(path, size);
        }

        if let Err(e) = fs::create_dir_all(root) {
            tracing::warn!("stream cache directory {}: {e}", root.display());
            return Ok(source);
        }

        let file = match OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!("stream cache file {}: {e}", path.display());
                return Ok(source);
            }
        };
        let mut downloaded = file.metadata().map(|m| m.len()).unwrap_or(0);
        if downloaded > size {
            file.set_len(0)
                .map_err(|e| AurisError::other(format!("truncate stream cache: {e}")))?;
            downloaded = 0;
        }
        if source.seek(SeekFrom::Start(downloaded)).is_err() {
            file.set_len(0)
                .map_err(|e| AurisError::other(format!("reset stream cache: {e}")))?;
            downloaded = 0;
            source
                .seek(SeekFrom::Start(0))
                .map_err(|e| AurisError::other(format!("stream cache source seek: {e}")))?;
        }

        if downloaded == size {
            fs::write(&complete_path, size.to_string())
                .map_err(|e| AurisError::other(format!("complete stream cache: {e}")))?;
            touch(&access_path);
            return self.open_cached(path, size);
        }

        let shared = Arc::new(Shared {
            state: Mutex::new(CacheState {
                file,
                downloaded,
                size,
                done: false,
                error: None,
            }),
            changed: Condvar::new(),
            cancelled: AtomicBool::new(false),
            started: Instant::now(),
            started_at: downloaded,
        });
        self.mark_active(&path);
        self.mark_active(&path);
        touch(&access_path);
        let writer_shared = Arc::clone(&shared);
        let task = DownloadTask {
            active: Arc::clone(&self.active),
            path: path.clone(),
            marker: complete_path.clone(),
            root: root.clone(),
            quota_bytes: self.quota_bytes,
            priority: Arc::clone(&self.priority),
            prefetch,
        };
        let spawn = std::thread::Builder::new()
            .name("auris-stream-cache".into())
            .spawn(move || download_to_cache(source, writer_shared, task));
        if let Err(e) = spawn {
            release_active(&self.active, &path);
            release_active(&self.active, &path);
            return Err(AurisError::other(format!("spawn stream cache: {e}")));
        }

        Ok(Box::new(CacheReader {
            inner: ReaderInner::Progressive(
                shared,
                Direct {
                    opener: direct,
                    reader: None,
                },
            ),
            position: 0,
            size,
            active: Arc::clone(&self.active),
            path,
            root: root_for_cache(self.root.as_deref()),
            quota_bytes: self.quota_bytes,
        }))
    }

    fn open_cached(&self, path: PathBuf, size: u64) -> Result<Box<dyn SeekRead>> {
        let file = File::open(&path).map_err(|e| {
            AurisError::other(format!("open cached stream {}: {e}", path.display()))
        })?;
        self.mark_active(&path);
        Ok(Box::new(CacheReader {
            inner: ReaderInner::Cached(file),
            position: 0,
            size,
            active: Arc::clone(&self.active),
            root: root_for_cache(self.root.as_deref()),
            quota_bytes: self.quota_bytes,
            path,
        }))
    }

    fn mark_active(&self, path: &Path) {
        *self
            .active
            .lock()
            .unwrap()
            .entry(path.to_path_buf())
            .or_default() += 1;
    }

    pub(crate) fn info(&self) -> Result<CacheInfo> {
        let Some(root) = &self.root else {
            return Ok(CacheInfo {
                bytes: 0,
                files: 0,
                quota_bytes: self.quota_bytes,
            });
        };
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CacheInfo {
                    bytes: 0,
                    files: 0,
                    quota_bytes: self.quota_bytes,
                });
            }
            Err(e) => return Err(AurisError::other(format!("read stream cache: {e}"))),
        };
        let mut info = CacheInfo {
            bytes: 0,
            files: 0,
            quota_bytes: self.quota_bytes,
        };
        for entry in entries {
            let entry = entry.map_err(|e| AurisError::other(format!("read stream cache: {e}")))?;
            if entry.path().extension().is_some_and(|ext| ext == "audio") {
                let metadata = entry
                    .metadata()
                    .map_err(|e| AurisError::other(format!("stat stream cache: {e}")))?;
                info.bytes = info.bytes.saturating_add(metadata.len());
                info.files += 1;
            }
        }
        Ok(info)
    }

    pub(crate) fn clear(&self) -> Result<()> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(AurisError::other(format!("read stream cache: {e}"))),
        };
        for entry in entries {
            let entry = entry.map_err(|e| AurisError::other(format!("read stream cache: {e}")))?;
            let path = entry.path();
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("audio" | "complete" | "access")
            ) {
                continue;
            }
            let audio_path = path.with_extension("audio");
            if self.is_active(&audio_path) {
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(AurisError::other(format!(
                        "remove stream cache {}: {e}",
                        path.display()
                    )));
                }
            }
        }
        Ok(())
    }

    fn is_active(&self, path: &Path) -> bool {
        self.active.lock().unwrap().contains_key(path)
    }
}

fn root_for_cache(root: Option<&Path>) -> Option<PathBuf> {
    root.map(Path::to_path_buf)
}

fn touch(path: &Path) {
    if let Err(e) = fs::write(
        path,
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .to_string(),
    ) {
        tracing::warn!("update stream cache access time {}: {e}", path.display());
    }
}

struct Shared {
    state: Mutex<CacheState>,
    changed: Condvar,
    cancelled: AtomicBool,
    started: Instant,
    started_at: u64,
}

struct CacheState {
    file: File,
    downloaded: u64,
    size: u64,
    done: bool,
    error: Option<String>,
}

#[derive(Default)]
struct DownloadPriority {
    state: Mutex<DownloadPriorityState>,
    changed: Condvar,
}

#[derive(Default)]
struct DownloadPriorityState {
    busy: bool,
    playback_waiters: usize,
}

impl DownloadPriority {
    fn acquire(&self, prefetch: bool) -> DownloadPriorityGuard<'_> {
        let mut state = self.state.lock().unwrap();
        if !prefetch {
            state.playback_waiters += 1;
        }
        while state.busy || (prefetch && state.playback_waiters > 0) {
            state = self.changed.wait(state).unwrap();
        }
        if !prefetch {
            state.playback_waiters -= 1;
        }
        state.busy = true;
        DownloadPriorityGuard { priority: self }
    }
}

struct DownloadPriorityGuard<'a> {
    priority: &'a DownloadPriority,
}

impl Drop for DownloadPriorityGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.priority.state.lock().unwrap();
        state.busy = false;
        self.priority.changed.notify_all();
    }
}

enum ReaderInner {
    Cached(File),
    Progressive(Arc<Shared>, Direct),
}

impl Shared {
    fn far_ahead(&self, position: u64) -> bool {
        let state = self.state.lock().unwrap();
        !state.done && position > state.downloaded.saturating_add(DIRECT_READ_AHEAD)
    }
}

/// Lazily opened reader for reads far ahead of the sequential download.
struct Direct {
    opener: Option<DirectOpener>,
    reader: Option<Box<dyn SeekRead>>,
}

impl Direct {
    /// `None` when no direct reader is available: the caller waits for the download.
    fn read_at(&mut self, position: u64, out: &mut [u8]) -> std::io::Result<Option<usize>> {
        if self.reader.is_none() {
            let Some(open) = self.opener.take() else {
                return Ok(None);
            };
            match open() {
                Ok(reader) => self.reader = Some(reader),
                Err(e) => {
                    tracing::warn!("stream cache direct reader: {e}");
                    return Ok(None);
                }
            }
        }
        let Some(reader) = self.reader.as_mut() else {
            return Ok(None);
        };
        reader.seek(SeekFrom::Start(position))?;
        reader.read(out).map(Some)
    }
}

struct DownloadTask {
    active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    path: PathBuf,
    marker: PathBuf,
    root: PathBuf,
    quota_bytes: u64,
    priority: Arc<DownloadPriority>,
    prefetch: bool,
}

pub(crate) struct CacheReader {
    inner: ReaderInner,
    position: u64,
    size: u64,
    active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    path: PathBuf,
    root: Option<PathBuf>,
    quota_bytes: u64,
}

impl CacheReader {
    /// Live download progress, `None` once the entry is fully on disk.
    pub(crate) fn probe(&self) -> Option<Probe> {
        let ReaderInner::Progressive(shared, _) = &self.inner else {
            return None;
        };
        let shared = Arc::clone(shared);
        Some(Arc::new(move || {
            let state = shared.state.lock().unwrap();
            Progress {
                downloaded: state.downloaded,
                size: state.size,
                started_at: shared.started_at,
                elapsed: shared.started.elapsed(),
                done: state.done,
            }
        }))
    }
}

impl Read for CacheReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() || self.position >= self.size {
            return Ok(0);
        }
        match &mut self.inner {
            ReaderInner::Cached(file) => {
                let n = file.read(out)?;
                self.position += n as u64;
                Ok(n)
            }
            ReaderInner::Progressive(shared, direct) => {
                if shared.far_ahead(self.position)
                    && let Some(n) = direct.read_at(self.position, out)?
                {
                    self.position += n as u64;
                    return Ok(n);
                }
                let deadline = Instant::now() + READ_WAIT_TIMEOUT;
                let mut state = shared.state.lock().unwrap();
                while self.position >= state.downloaded && !state.done && state.error.is_none() {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "timed out waiting for stream cache data",
                        ));
                    }
                    // On timeout the loop re-checks the condition, then `remaining`
                    // is zero and the TimedOut error above is returned.
                    state = shared.changed.wait_timeout(state, remaining).unwrap().0;
                }
                if self.position >= state.downloaded {
                    if let Some(error) = &state.error {
                        return Err(std::io::Error::other(error.clone()));
                    }
                    return Ok(0);
                }
                let available = (state.downloaded - self.position) as usize;
                let n = available.min(out.len());
                // Every byte below `downloaded` is already on disk.
                state.file.seek(SeekFrom::Start(self.position))?;
                state.file.read_exact(&mut out[..n])?;
                self.position += n as u64;
                Ok(n)
            }
        }
    }
}

impl Seek for CacheReader {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let next = match from {
            SeekFrom::Start(position) => position as i128,
            SeekFrom::End(offset) => self.size as i128 + offset as i128,
            SeekFrom::Current(offset) => self.position as i128 + offset as i128,
        };
        self.position = next.clamp(0, self.size as i128) as u64;
        if let ReaderInner::Cached(file) = &mut self.inner {
            file.seek(SeekFrom::Start(self.position))?;
        }
        Ok(self.position)
    }
}

impl Drop for CacheReader {
    fn drop(&mut self) {
        if let ReaderInner::Progressive(shared, _) = &self.inner {
            shared.cancelled.store(true, Ordering::SeqCst);
            shared.changed.notify_all();
        }
        release_active(&self.active, &self.path);
        if let Some(root) = &self.root {
            enforce_quota(root, self.quota_bytes, &self.active);
        }
    }
}

fn download_to_cache(mut source: Box<dyn SeekRead>, shared: Arc<Shared>, task: DownloadTask) {
    let DownloadTask {
        active,
        path,
        marker,
        root,
        quota_bytes,
        priority,
        prefetch,
    } = task;
    let mut buffer = vec![0; COPY_BUFFER_BYTES];
    let mut failure = None;
    loop {
        if shared.cancelled.load(Ordering::SeqCst) {
            break;
        }
        let remaining = {
            let state = shared.state.lock().unwrap();
            state.size.saturating_sub(state.downloaded)
        };
        if remaining == 0 {
            break;
        }
        let read_len = buffer.len().min(remaining as usize);
        let _priority = priority.acquire(prefetch);
        match source.read(&mut buffer[..read_len]) {
            Ok(0) => {
                failure = Some("source ended before the expected stream size".to_string());
                break;
            }
            Ok(read) => {
                let mut state = shared.state.lock().unwrap();
                let offset = state.downloaded;
                if let Err(e) = state
                    .file
                    .seek(SeekFrom::Start(offset))
                    .and_then(|_| state.file.write_all(&buffer[..read]))
                {
                    failure = Some(format!("write stream cache: {e}"));
                    break;
                }
                state.downloaded += read as u64;
                shared.changed.notify_all();
            }
            Err(e) => {
                failure = Some(format!("download stream cache: {e}"));
                break;
            }
        }
    }

    {
        let mut state = shared.state.lock().unwrap();
        if failure.is_none() && state.downloaded == state.size {
            if let Err(e) = state.file.sync_data() {
                failure = Some(format!("sync stream cache: {e}"));
            } else if let Err(e) = fs::write(&marker, state.size.to_string()) {
                tracing::warn!("write stream cache marker {}: {e}", marker.display());
            }
        }
        state.error = failure;
        state.done = true;
        shared.changed.notify_all();
    }
    release_active(&active, &path);
    enforce_quota(&root, quota_bytes, &active);
}

fn release_active(active: &Mutex<HashMap<PathBuf, usize>>, path: &Path) {
    let mut active = active.lock().unwrap();
    if let Some(count) = active.get_mut(path) {
        *count -= 1;
        if *count == 0 {
            active.remove(path);
        }
    }
}

fn enforce_quota(root: &Path, quota_bytes: u64, active: &Mutex<HashMap<PathBuf, usize>>) {
    let _quota_guard = QUOTA_LOCK.lock().unwrap();
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut files = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "audio") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let access = path.with_extension("access");
        let modified = fs::metadata(&access)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(metadata.len());
        files.push((modified, metadata.len(), path));
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    for (_, size, path) in files {
        if total <= quota_bytes {
            break;
        }
        if active.lock().unwrap().contains_key(&path) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            let _ = fs::remove_file(path.with_extension("complete"));
            let _ = fs::remove_file(path.with_extension("access"));
            total = total.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read, Seek, SeekFrom};
    use std::time::Duration;

    fn test_dir() -> PathBuf {
        std::env::temp_dir().join(format!("auris-stream-cache-{}", uuid::Uuid::new_v4()))
    }

    struct SlowReader {
        inner: Cursor<Vec<u8>>,
        delay: Duration,
        reads: Arc<std::sync::atomic::AtomicUsize>,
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

    #[test]
    fn streams_while_caching_then_reuses_completed_entry() {
        let dir = test_dir();
        let cache = StreamCache::with_limit(dir.clone(), 1024 * 1024);
        let body = vec![0x5a; 512 * 1024];
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let source = SlowReader {
            inner: Cursor::new(body.clone()),
            delay: Duration::from_millis(30),
            reads: Arc::clone(&reads),
        };
        let mut reader = cache
            .open("archive://item/track", Box::new(source), false)
            .unwrap();

        let mut first = [0; 16 * 1024];
        assert_eq!(reader.read(&mut first).unwrap(), first.len());
        // Progressive read must return before the entire 512 KiB (8 x 64 KiB) download completes.
        assert!(reads.load(Ordering::SeqCst) < 8);
        assert_eq!(first, body[..first.len()]);

        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        assert_eq!([first.as_slice(), rest.as_slice()].concat(), body);
        drop(reader);

        let mut cached = cache
            .open_existing("archive://item/track")
            .unwrap()
            .expect("complete entry must be found without opening the source");
        let mut cached_body = Vec::new();
        cached.read_to_end(&mut cached_body).unwrap();
        assert_eq!(cached_body, body);
        assert_eq!(cache.info().unwrap().files, 1);
        drop(cached);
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
            drop(reader);
            std::thread::sleep(Duration::from_millis(10));
        }

        let info = cache.info().unwrap();
        assert_eq!(info.files, 1);
        assert_eq!(info.bytes, 8);
        let _ = fs::remove_dir_all(dir);
    }

    fn entry_path(cache: &StreamCache, key: &str, ext: &str) -> PathBuf {
        let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
        cache.root.as_ref().unwrap().join(format!("{digest}.{ext}"))
    }

    /// Writes a complete entry (audio + marker) as a finished download would.
    fn seed_complete(cache: &StreamCache, key: &str, body: &[u8]) {
        fs::create_dir_all(cache.root.as_ref().unwrap()).unwrap();
        fs::write(entry_path(cache, key, "audio"), body).unwrap();
        fs::write(entry_path(cache, key, "complete"), body.len().to_string()).unwrap();
    }

    fn wait_for_file(path: &Path) {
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

    fn read_all(reader: &mut Box<dyn SeekRead>) -> Vec<u8> {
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
}
