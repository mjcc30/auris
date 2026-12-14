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

const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;
const READ_WAIT_TIMEOUT: Duration = Duration::from_secs(45);
static QUOTA_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CacheInfo {
    pub bytes: u64,
    pub files: usize,
    pub quota_bytes: u64,
}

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

    pub(crate) fn open(
        &self,
        key: &str,
        mut source: Box<dyn SeekRead>,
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
            inner: ReaderInner::Progressive(shared),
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
    Progressive(Arc<Shared>),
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

struct CacheReader {
    inner: ReaderInner,
    position: u64,
    size: u64,
    active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    path: PathBuf,
    root: Option<PathBuf>,
    quota_bytes: u64,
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
            ReaderInner::Progressive(shared) => {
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
                    let (next, timeout) = shared.changed.wait_timeout(state, remaining).unwrap();
                    state = next;
                    if timeout.timed_out()
                        && self.position >= state.downloaded
                        && !state.done
                        && state.error.is_none()
                    {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "timed out waiting for stream cache data",
                        ));
                    }
                }
                if self.position >= state.downloaded {
                    if let Some(error) = &state.error {
                        return Err(std::io::Error::other(error.clone()));
                    }
                    return Ok(0);
                }
                let available = (state.downloaded - self.position) as usize;
                let n = available.min(out.len());
                state.file.seek(SeekFrom::Start(self.position))?;
                let read = state.file.read(&mut out[..n])?;
                self.position += read as u64;
                Ok(read)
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
        if let ReaderInner::Progressive(shared) = &self.inner {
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
}
