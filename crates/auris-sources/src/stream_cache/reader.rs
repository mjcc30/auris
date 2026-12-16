//! Progressive cache reader, direct-read escape hatch, and background downloader.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::SeekRead;

use super::{DirectOpener, DownloadPriority, enforce_quota, release_active};

const COPY_BUFFER_BYTES: usize = 64 * 1024;
const READ_WAIT_TIMEOUT: Duration = Duration::from_secs(45);
/// Reads further than this past the downloaded bytes go to a direct reader
/// instead of waiting for the sequential download (seek, moov atom at the end).
const DIRECT_READ_AHEAD: u64 = 1024 * 1024;

pub(super) struct Shared {
    pub(super) state: Mutex<CacheState>,
    pub(super) changed: Condvar,
    pub(super) cancelled: AtomicBool,
}

pub(super) struct CacheState {
    pub(super) file: File,
    pub(super) downloaded: u64,
    pub(super) size: u64,
    pub(super) done: bool,
    pub(super) error: Option<String>,
}

pub(super) enum ReaderInner {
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
pub(super) struct Direct {
    pub(super) opener: Option<DirectOpener>,
    pub(super) reader: Option<Box<dyn SeekRead>>,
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

pub(super) struct DownloadTask {
    pub(super) active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    pub(super) path: PathBuf,
    pub(super) marker: PathBuf,
    pub(super) root: PathBuf,
    pub(super) quota_bytes: u64,
    pub(super) priority: Arc<DownloadPriority>,
    pub(super) prefetch: bool,
}

pub(super) struct CacheReader {
    pub(super) inner: ReaderInner,
    pub(super) position: u64,
    pub(super) size: u64,
    pub(super) active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    pub(super) path: PathBuf,
    pub(super) root: Option<PathBuf>,
    pub(super) quota_bytes: u64,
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

pub(super) fn download_to_cache(
    mut source: Box<dyn SeekRead>,
    shared: Arc<Shared>,
    task: DownloadTask,
) {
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
