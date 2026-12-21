mod reader;

#[cfg(test)]
mod purge_tests;
#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use auris_core::{AurisError, MutexExt, Result};
use sha2::{Digest, Sha256};

use crate::SeekRead;

use reader::{
    CacheReader, CacheSink, CacheState, Direct, DownloadPriority, DownloadTask, PurgeOnDrop,
    ReaderInner, Shared, download_to_cache,
};

const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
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
    pub(super) fn with_limit(data_dir: PathBuf, quota_bytes: u64) -> Self {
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
    pub(super) fn open(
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
            if let Err(e) = file.set_len(0) {
                tracing::warn!("truncate stream cache {}: {e}", path.display());
                return Ok(source);
            }
            downloaded = 0;
        }
        if source.seek(SeekFrom::Start(downloaded)).is_err() {
            if let Err(e) = file.set_len(0) {
                tracing::warn!("reset stream cache {}: {e}", path.display());
                let _ = source.seek(SeekFrom::Start(0));
                return Ok(source);
            }
            downloaded = 0;
            source
                .seek(SeekFrom::Start(0))
                .map_err(|e| AurisError::other(format!("stream cache source seek: {e}")))?;
        }

        if downloaded == size {
            if let Err(e) = fs::write(&complete_path, size.to_string()) {
                tracing::warn!("complete stream cache {}: {e}", complete_path.display());
                drop(file);
                purge_entry_files(&path);
                let _ = source.seek(SeekFrom::Start(0));
                return Ok(source);
            }
            touch(&access_path);
            return self.open_cached(path, size);
        }

        self.start_progressive(
            path,
            complete_path,
            access_path,
            root.clone(),
            Box::new(file),
            downloaded,
            size,
            source,
            direct,
            prefetch,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn start_progressive(
        &self,
        path: PathBuf,
        complete_path: PathBuf,
        access_path: PathBuf,
        root: PathBuf,
        sink: Box<dyn CacheSink>,
        downloaded: u64,
        size: u64,
        source: Box<dyn SeekRead>,
        direct: Option<DirectOpener>,
        prefetch: bool,
    ) -> Result<Box<dyn SeekRead>> {
        let shared = Arc::new(Shared {
            state: Mutex::new(CacheState {
                file: sink,
                downloaded,
                size,
                done: false,
                error: None,
                cache_error: None,
            }),
            changed: Condvar::new(),
            cancelled: AtomicBool::new(false),
            purge: PurgeOnDrop {
                armed: AtomicBool::new(false),
                path: path.clone(),
            },
        });
        self.mark_active(&path);
        self.mark_active(&path);
        touch(&access_path);
        let writer_shared = Arc::clone(&shared);
        let task = DownloadTask {
            active: Arc::clone(&self.active),
            path: path.clone(),
            marker: complete_path,
            root,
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

    #[cfg(test)]
    fn open_with_sink(
        &self,
        key: &str,
        mut source: Box<dyn SeekRead>,
        sink: Box<dyn CacheSink>,
        direct: Option<DirectOpener>,
    ) -> Result<Box<dyn SeekRead>> {
        let root = self.root.clone().unwrap();
        fs::create_dir_all(&root).unwrap();
        let size = source.seek(SeekFrom::End(0)).unwrap();
        source.seek(SeekFrom::Start(0)).unwrap();
        let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
        let path = root.join(format!("{digest}.audio"));
        let complete_path = root.join(format!("{digest}.complete"));
        let access_path = root.join(format!("{digest}.access"));
        self.start_progressive(
            path,
            complete_path,
            access_path,
            root,
            sink,
            0,
            size,
            source,
            direct,
            false,
        )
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
            .lock_or_recover()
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
        self.active.lock_or_recover().contains_key(path)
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

pub(super) fn purge_entry_files(audio_path: &Path) {
    for ext in ["audio", "complete", "access"] {
        let _ = fs::remove_file(audio_path.with_extension(ext));
    }
}

pub(super) fn release_active(active: &Mutex<HashMap<PathBuf, usize>>, path: &Path) {
    let mut active = active.lock_or_recover();
    if let Some(count) = active.get_mut(path) {
        *count -= 1;
        if *count == 0 {
            active.remove(path);
        }
    }
}

pub(super) fn enforce_quota(
    root: &Path,
    quota_bytes: u64,
    active: &Mutex<HashMap<PathBuf, usize>>,
) {
    let _quota_guard = QUOTA_LOCK.lock_or_recover();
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
        if active.lock_or_recover().contains_key(&path) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            let _ = fs::remove_file(path.with_extension("complete"));
            let _ = fs::remove_file(path.with_extension("access"));
            total = total.saturating_sub(size);
        }
    }
}
