//! SMB/CIFS source: direct access to a NAS share (Synology, QNAP, TrueNAS...).
//!
//! All I/O goes through a dedicated worker thread that owns the SMB client
//! and a current_thread tokio runtime. `SmbFile` exposes a synchronous Read+Seek
//! to the playback engine via ranged `read_at` requests.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind, is_audio_file};

use crate::{SeekRead, SourceBackend, make_uri};

mod worker;

use worker::Worker;

const MAX_READ: u32 = 512 * 1024;

/// Rejects relative paths that would escape the share root
/// (anti path-traversal `../`). Pub so it can be fuzzed (see `fuzz/`).
pub fn safe_rel(rel: &str) -> Result<String> {
    let rel = rel.trim_matches('/');
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains('\\') || seg.contains(':') {
            return Err(AurisError::InvalidUri(format!(
                "chemin relatif invalide: {rel}"
            )));
        }
    }
    Ok(rel.to_string())
}

/// True if the SMB error means "the folder already exists".
fn is_already_exists(e: &AurisError) -> bool {
    let m = e.to_string().to_uppercase();
    m.contains("ALREADY_EXISTS") || m.contains("COLLISION") || m.contains("EXISTS")
}

fn join_path(base: &str, rel: &str) -> String {
    let rel = rel.trim_matches('/');
    if base.is_empty() {
        rel.to_string()
    } else if rel.is_empty() {
        base.to_string()
    } else {
        format!("{}/{}", base, rel)
    }
}

/// Seekable SMB file (synchronous Read + Seek, bridge to the async worker).
pub struct SmbFile {
    worker: Arc<Worker>,
    handle: u64,
    size: u64,
    pos: u64,
}

impl Read for SmbFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let len = std::cmp::min(buf.len() as u64, self.size - self.pos).min(MAX_READ as u64) as u32;
        let data = self
            .worker
            .call_read(self.handle, self.pos, len)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let n = data.len();
        buf[..n].copy_from_slice(&data);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SmbFile {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new = match pos {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(o) => self.size as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        self.pos = new.clamp(0, self.size as i128) as u64;
        Ok(self.pos)
    }
}

impl Drop for SmbFile {
    fn drop(&mut self) {
        self.worker.call_close(self.handle);
    }
}

pub struct SmbSource {
    source: Source,
    base_path: String,
    worker: Arc<Worker>,
}

impl SmbSource {
    pub fn new(source: Source) -> Result<Self> {
        let (host, share, user, password, base_path) = match &source.kind {
            SourceKind::Smb {
                host,
                share,
                user,
                password,
                base_path,
            } => (
                host.clone(),
                share.clone(),
                user.clone(),
                password.clone(),
                base_path.clone(),
            ),
            _ => return Err(AurisError::other("source non smb")),
        };
        let worker = Arc::new(Worker::spawn(&host, &share, &user, &password, &base_path)?);
        Ok(SmbSource {
            source,
            base_path,
            worker,
        })
    }
}

#[async_trait]
impl SourceBackend for SmbSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let entries = self.worker.call_list(rel_path.to_string())?;
        let base = join_path(&self.base_path, rel_path);
        let mut out = Vec::new();
        for (name, size, is_dir) in entries {
            if name.starts_with('.') {
                continue;
            }
            let rel = if base.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", base, name)
            };
            out.push(BrowseEntry {
                name,
                uri: make_uri(&self.source.id, &rel),
                is_dir,
                size: if is_dir { None } else { Some(size) },
                format: None,
                is_audio: !is_dir && is_audio_file(&rel),
                meta: None,
            });
        }
        out.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
        Ok(out)
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let (handle, size) = self.worker.call_open(rel_path.to_string())?;
        Ok(Box::new(SmbFile {
            worker: self.worker.clone(),
            handle,
            size,
            pos: 0,
        }))
    }

    async fn size(&self, rel_path: &str) -> Result<Option<u64>> {
        // via a lightweight open: we list the parent and look for the name
        let (dir, name) = match rel_path.rsplit_once('/') {
            Some((d, n)) => (d.to_string(), n.to_string()),
            None => (String::new(), rel_path.to_string()),
        };
        let entries = self.worker.call_list(dir)?;
        Ok(entries
            .into_iter()
            .find(|(n, _, is_dir)| *n == name && !is_dir)
            .map(|(_, s, _)| s))
    }

    fn writable(&self) -> bool {
        true
    }

    async fn mkdir_p(&self, rel_path: &str) -> Result<()> {
        let rel = safe_rel(rel_path)?;
        let mut prefix = String::new();
        for seg in rel.split('/') {
            if seg.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            match self.worker.call_mkdir(prefix.clone()) {
                Ok(()) => {}
                Err(e) if is_already_exists(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    async fn put(
        &self,
        rel_path: &str,
        mut reader: Box<dyn Read + Send>,
        _size: Option<u64>,
    ) -> Result<u64> {
        let rel = safe_rel(rel_path)?;
        // create the parents if needed
        if let Some((dir, _)) = rel.rsplit_once('/') {
            let mut prefix = String::new();
            for seg in dir.split('/') {
                if seg.is_empty() {
                    continue;
                }
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(seg);
                if let Err(e) = self.worker.call_mkdir(prefix.clone())
                    && !is_already_exists(&e)
                {
                    return Err(e);
                }
            }
        }
        let handle = self.worker.call_open_write(rel)?;
        let mut buf = vec![0u8; MAX_READ as usize];
        loop {
            let n = reader.read(&mut buf).map_err(|e| {
                self.worker.call_close_write(handle);
                AurisError::other(format!("lecture source: {e}"))
            })?;
            if n == 0 {
                break;
            }
            if let Err(e) = self.worker.call_write_chunk(handle, buf[..n].to_vec()) {
                self.worker.call_close_write(handle);
                return Err(e);
            }
        }
        self.worker.call_finish_write(handle)
    }
}
