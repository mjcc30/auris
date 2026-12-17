//! Sources manager: id -> backend registry, URI resolution.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use auris_core::{AurisError, BrowseEntry, Result, Source, SourceHealth, SourceKind};

use crate::http::HttpSource;
use crate::local::{LocalSource, UsbSource};
use crate::radio::RadioSource;
use crate::smb::SmbSource;
use crate::stream_cache::{DirectOpener, StreamCache};
use crate::transfer::{CopyReport, copy_uri, join_rel};
use crate::upnp::{self, UpnpDevice};
use crate::ziparch;
use crate::{SeekRead, SourceBackend, UriRef, resolve_uri};

/// Runs a future to completion on the current thread, outside any runtime:
/// the stream-cache direct reader is opened from the synchronous decoder.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut cx = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        std::thread::park();
    }
}

/// SSDP discovery cache validity duration (avoids an M-SEARCH on every
/// navigation into a UPnP folder).
const UPNP_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);

/// Max duration of a source health probe (#117).
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// Bytes read from the playback excerpt during a probe (#117).
const PROBE_READ_BYTES: usize = 256 * 1024;

/// TTL of the in-memory browse cache for remote catalog sources (#248):
/// each listing of Deezer/Jamendo/Archive/... costs ~1 s of HTTP, and the UI
/// re-navigates to the same folders constantly.
const REMOTE_BROWSE_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(60);

pub struct SourcesManager {
    sources: RwLock<Vec<Source>>,
    backends: RwLock<HashMap<String, Arc<dyn SourceBackend>>>,
    http: Arc<HttpSource>,
    upnp_cache: std::sync::Mutex<Option<(std::time::Instant, Vec<UpnpDevice>)>>,
    browse_cache: std::sync::Mutex<HashMap<String, (std::time::Instant, Vec<BrowseEntry>)>>,
    /// Data directory, used e.g. to load OAuth session files (#290).
    data_dir: Option<std::path::PathBuf>,
    stream_cache: StreamCache,
}

impl SourcesManager {
    pub fn new(sources: Vec<Source>) -> Result<Self> {
        Self::with_data_dir(sources, None)
    }

    pub fn with_data_dir(
        sources: Vec<Source>,
        data_dir: Option<std::path::PathBuf>,
    ) -> Result<Self> {
        let http_src = Source {
            id: "__http__".into(),
            name: "HTTP direct".into(),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        };
        let http = Arc::new(HttpSource::new(http_src)?);
        let mgr = SourcesManager {
            sources: RwLock::new(Vec::new()),
            backends: RwLock::new(HashMap::new()),
            http,
            upnp_cache: std::sync::Mutex::new(None),
            browse_cache: std::sync::Mutex::new(HashMap::new()),
            stream_cache: StreamCache::new(data_dir.clone()),
            data_dir,
        };
        // A legacy config may contain duplicate ids: the last occurrence wins.
        let mut dedup: Vec<Source> = Vec::new();
        for s in sources {
            if let Some(pos) = dedup.iter().position(|x| x.id == s.id) {
                dedup[pos] = s;
            } else {
                dedup.push(s);
            }
        }
        for s in dedup {
            mgr.add(s)?;
        }
        Ok(mgr)
    }

    fn build_backend(&self, src: &Source) -> Result<Arc<dyn SourceBackend>> {
        match &src.kind {
            SourceKind::Local { .. } => Ok(Arc::new(LocalSource::new(src.clone())?)),
            SourceKind::Usb { .. } => Ok(Arc::new(UsbSource::new(src.clone())?)),
            SourceKind::Smb { .. } => Ok(Arc::new(SmbSource::new(src.clone())?)),
            SourceKind::Http { .. } => Ok(Arc::new(HttpSource::new(src.clone())?)),
            SourceKind::Upnp { .. } => Ok(Arc::new(crate::upnp::UpnpSource::new(src.clone())?)), // ContentDirectory + http playback of the <res> elements
            SourceKind::Radio { .. } => Ok(Arc::new(RadioSource::new(src.clone())?)),
            SourceKind::LineIn { .. } => {
                Ok(Arc::new(crate::linein::LineInSource::new(src.clone())?))
            } // live audio input capture (#75)
            SourceKind::Qobuz { .. } => Ok(Arc::new(crate::qobuz::QobuzSource::new_with_data_dir(
                src.clone(),
                self.data_dir.as_deref(),
            )?)),
            SourceKind::Tidal { .. } => Ok(Arc::new(crate::tidal::TidalSource::new_with_data_dir(
                src.clone(),
                self.data_dir.as_deref(),
            )?)),
            SourceKind::Archive => Ok(Arc::new(crate::archive::ArchiveSource::new(src.clone())?)), // #84
            SourceKind::Deezer => Ok(Arc::new(crate::deezer::DeezerSource::new(src.clone())?)), // #85
            SourceKind::Jamendo { .. } => {
                Ok(Arc::new(crate::jamendo::JamendoSource::new(src.clone())?))
            } // #86
            SourceKind::Youtube { .. } => {
                Ok(Arc::new(crate::youtube::YoutubeSource::new(src.clone())?))
            } // #87
        }
    }

    pub fn list(&self) -> Vec<Source> {
        self.sources.read().unwrap().clone()
    }

    pub fn get(&self, id: &str) -> Option<Source> {
        self.sources
            .read()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }

    /// Applies the persisted remote-stream cache preference.
    pub fn set_stream_cache_enabled(&self, enabled: bool) {
        self.stream_cache.set_enabled(enabled);
    }

    pub fn stream_cache_enabled(&self) -> bool {
        self.stream_cache.enabled()
    }

    /// Returns (cached bytes, file count, quota bytes).
    pub fn stream_cache_info(&self) -> Result<(u64, usize, u64)> {
        let info = self.stream_cache.info()?;
        Ok((info.bytes, info.files, info.quota_bytes))
    }

    /// Removes inactive stream-cache entries.
    pub fn clear_stream_cache(&self) -> Result<()> {
        self.stream_cache.clear()
    }

    /// Whether this URI should wait for a short initial buffer before playback.
    pub fn should_preroll(&self, uri: &str) -> bool {
        if !self.stream_cache.enabled() {
            return false;
        }
        let Ok(UriRef::Src { source_id, .. }) = resolve_uri(uri) else {
            return false;
        };
        matches!(
            self.get(&source_id).map(|source| source.kind),
            Some(SourceKind::Archive)
        )
    }

    pub fn add(&self, source: Source) -> Result<()> {
        if self
            .sources
            .read()
            .unwrap()
            .iter()
            .any(|s| s.id == source.id)
        {
            return Err(AurisError::other(format!(
                "une source avec l'id '{}' existe déjà",
                source.id
            )));
        }
        let backend = self.build_backend(&source)?;
        self.backends
            .write()
            .unwrap()
            .insert(source.id.clone(), backend);
        self.sources.write().unwrap().push(source);
        Ok(())
    }

    /// Replaces an existing source (same id) with its new definition.
    pub fn update(&self, source: Source) -> Result<()> {
        if self.get(&source.id).is_none() {
            return Err(AurisError::SourceNotFound(source.id.clone()));
        }
        self.remove(&source.id)?;
        self.add(source)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.backends.write().unwrap().remove(id);
        // drop cached listings of this source (#248 browse cache)
        let prefix = format!("src://{id}");
        self.browse_cache
            .lock()
            .unwrap()
            .retain(|uri, _| !uri.starts_with(&prefix));
        let mut s = self.sources.write().unwrap();
        let before = s.len();
        s.retain(|x| x.id != id);
        if s.len() == before {
            return Err(AurisError::SourceNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Enables/disables a source (the backend stays instantiated).
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let mut s = self.sources.write().unwrap();
        let src = s
            .iter_mut()
            .find(|x| x.id == id)
            .ok_or_else(|| AurisError::SourceNotFound(id.to_string()))?;
        src.enabled = enabled;
        Ok(())
    }

    /// Moves a source within the source order (dir = -1 up, +1 down).
    /// The order serves as try priority when several sources are candidates (#117).
    /// No-op if the source is already at the top/bottom.
    pub fn move_source(&self, id: &str, dir: i32) -> Result<()> {
        let mut s = self.sources.write().unwrap();
        let pos = s
            .iter()
            .position(|x| x.id == id)
            .ok_or_else(|| AurisError::SourceNotFound(id.to_string()))?;
        let new_pos = pos as i64 + dir as i64;
        if new_pos < 0 || new_pos as usize >= s.len() {
            return Ok(());
        }
        let src = s.remove(pos);
        s.insert(new_pos as usize, src);
        Ok(())
    }

    /// Moves a source to an absolute position in the order (drag & drop, #464).
    /// `to` is clamped to the last position; unknown id is an error.
    pub fn move_source_to(&self, id: &str, to: usize) -> Result<()> {
        let mut s = self.sources.write().unwrap();
        let pos = s
            .iter()
            .position(|x| x.id == id)
            .ok_or_else(|| AurisError::SourceNotFound(id.to_string()))?;
        let to = to.min(s.len().saturating_sub(1));
        let src = s.remove(pos);
        s.insert(to, src);
        Ok(())
    }

    /// Health probe of a source (#117): lists the root (`src://id/`), then
    /// opens the first audio file found and reads up to 256 KiB. Any
    /// error (timeout, IO) becomes a `SourceHealth { ok: false }`.
    pub async fn probe(&self, id: &str) -> SourceHealth {
        use std::io::Read as _;
        let checked_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let fail = |detail: String, latency_ms: Option<u64>| SourceHealth {
            source_id: id.to_string(),
            ok: false,
            latency_ms,
            bytes_read: None,
            detail,
            checked_at,
        };
        let src = match self.get(id) {
            Some(s) => s,
            None => return fail("source inconnue".into(), None),
        };
        if !src.enabled {
            return fail("source désactivée".into(), None);
        }
        let start = std::time::Instant::now();
        let root_uri = format!("src://{id}/");
        let entries = match tokio::time::timeout(PROBE_TIMEOUT, self.browse(&root_uri)).await {
            Err(_) => {
                return fail(
                    format!(
                        "listing racine: délai de {} s dépassé",
                        PROBE_TIMEOUT.as_secs()
                    ),
                    None,
                );
            }
            Ok(Err(e)) => return fail(format!("listing racine: {e}"), None),
            Ok(Ok(e)) => e,
        };
        let latency_ms = Some(start.elapsed().as_millis() as u64);
        let Some(audio) = entries.iter().find(|e| e.is_audio && !e.is_dir) else {
            return SourceHealth {
                source_id: id.to_string(),
                ok: true,
                latency_ms,
                bytes_read: None,
                detail: "listing OK, aucun fichier audio à la racine".into(),
                checked_at,
            };
        };
        let read = async {
            let mut reader = self.open_uri(&audio.uri).await?;
            let mut buf = vec![0u8; 64 * 1024];
            let mut total = 0u64;
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total >= PROBE_READ_BYTES as u64 {
                    break;
                }
            }
            Ok::<u64, AurisError>(total)
        };
        match tokio::time::timeout(PROBE_TIMEOUT, read).await {
            Err(_) => fail(
                format!(
                    "lecture extrait: délai de {} s dépassé",
                    PROBE_TIMEOUT.as_secs()
                ),
                latency_ms,
            ),
            Ok(Err(e)) => fail(format!("lecture extrait: {e}"), latency_ms),
            Ok(Ok(total)) => SourceHealth {
                source_id: id.to_string(),
                ok: true,
                latency_ms,
                bytes_read: Some(total),
                detail: format!("OK, {total} octets lus sur « {} »", audio.name),
                checked_at,
            },
        }
    }

    pub fn backend(&self, id: &str) -> Option<Arc<dyn SourceBackend>> {
        self.backends.read().unwrap().get(id).cloned()
    }

    /// Searches all enabled sources that support it (Qobuz #25;
    /// other backends return an empty list via the trait default).
    /// A failing source is skipped (no global error).
    pub async fn search_sources(&self, query: &str) -> Vec<BrowseEntry> {
        let mut out = Vec::new();
        for s in self.list().into_iter().filter(|s| s.enabled) {
            if let Some(b) = self.backend(&s.id)
                && let Ok(items) = b.search(query).await
            {
                out.extend(items);
            }
        }
        out
    }

    /// Lists the content of a URI (`src://id/folder`, `upnp://...`, or playlist URL).
    pub async fn browse(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        if uri.starts_with("upnp://") {
            return self.browse_upnp(uri);
        }
        match resolve_uri(uri)? {
            UriRef::Src { source_id, path } => {
                let b = self
                    .backend(&source_id)
                    .ok_or_else(|| AurisError::SourceNotFound(source_id.clone()))?;
                // Remote catalogs (Deezer, Jamendo, Archive, Qobuz, Tidal, YouTube)
                // are cached briefly: local/USB/SMB/HTTP stay uncached so file
                // changes are visible immediately (#248).
                let cacheable = matches!(
                    self.get(&source_id).map(|s| s.kind),
                    Some(
                        SourceKind::Archive
                            | SourceKind::Deezer
                            | SourceKind::Jamendo { .. }
                            | SourceKind::Qobuz { .. }
                            | SourceKind::Tidal { .. }
                            | SourceKind::Youtube { .. }
                    )
                );
                if cacheable {
                    if let Some((t, entries)) = self.browse_cache.lock().unwrap().get(uri)
                        && t.elapsed() < REMOTE_BROWSE_CACHE_TTL
                    {
                        return Ok(entries.clone());
                    }
                    let entries = b.list(&path).await?;
                    self.browse_cache.lock().unwrap().insert(
                        uri.to_string(),
                        (std::time::Instant::now(), entries.clone()),
                    );
                    return Ok(entries);
                }
                b.list(&path).await
            }
            UriRef::Http(url) => self.http.list_url(&url).await,
        }
    }

    /// Opens a URI for seekable playback.
    pub async fn open_uri(&self, uri: &str) -> Result<Box<dyn SeekRead>> {
        self.open_uri_with_priority(uri, false).await
    }

    /// Opens a URI for the lower-priority next-track preloader.
    pub async fn open_uri_prefetch(&self, uri: &str) -> Result<Box<dyn SeekRead>> {
        self.open_uri_with_priority(uri, true).await
    }

    async fn open_uri_with_priority(&self, uri: &str, prefetch: bool) -> Result<Box<dyn SeekRead>> {
        match resolve_uri(uri)? {
            UriRef::Src { source_id, path } => {
                let b = self
                    .backend(&source_id)
                    .ok_or_else(|| AurisError::SourceNotFound(source_id.clone()))?;
                let is_archive = matches!(
                    self.get(&source_id).map(|source| source.kind),
                    Some(SourceKind::Archive)
                );
                if is_archive && let Some(reader) = self.stream_cache.open_existing(uri)? {
                    return Ok(reader);
                }
                let reader = b.open(&path).await?;
                if is_archive {
                    // Far seeks read straight from Archive.org instead of waiting
                    // for the sequential download; opened only when needed.
                    let direct: DirectOpener = Box::new(move || block_on(b.open(&path)));
                    self.stream_cache
                        .open_with_direct(uri, reader, Some(direct), prefetch)
                } else {
                    Ok(reader)
                }
            }
            UriRef::Http(url) => {
                let f = self.http.open_url(&url)?;
                if f.size() == 0 {
                    // no Content-Length: live stream (webradio), not a
                    // file — switch to the endless stream reader
                    // (in a dedicated thread: the blocking reqwest client does
                    // not support being created/destroyed in this async context)
                    drop(f);
                    Ok(Box::new(crate::live::open_live_offthread(&url)?))
                } else {
                    Ok(Box::new(f))
                }
            }
        }
    }

    /// Absolute local path behind a `src://` URI, if the source is a
    /// local/USB mount. `None` for SMB/HTTP/UPnP/radio and invalid URIs.
    /// Used by the ffmpeg fallback for instant native seek (#54).
    pub fn local_path_for_uri(&self, uri: &str) -> Option<PathBuf> {
        match resolve_uri(uri).ok()? {
            UriRef::Src { source_id, path } => self.backend(&source_id)?.local_path(&path),
            UriRef::Http(_) => None,
        }
    }

    /// UPnP discovery of LAN media servers, cached
    /// (`UPNP_CACHE_TTL`) to avoid re-sending M-SEARCH on every browse.
    pub fn discover_upnp(&self) -> Vec<UpnpDevice> {
        {
            let cache = self.upnp_cache.lock().unwrap();
            if let Some((t, devs)) = &*cache
                && t.elapsed() < UPNP_CACHE_TTL
            {
                return devs.clone();
            }
        }
        self.refresh_upnp()
    }

    /// Forces a fresh SSDP discovery and updates the cache.
    pub fn refresh_upnp(&self) -> Vec<UpnpDevice> {
        let devs = upnp::discover(std::time::Duration::from_secs(2));
        *self.upnp_cache.lock().unwrap() = Some((std::time::Instant::now(), devs.clone()));
        devs
    }

    /// Finds the device and object_id of a `upnp://<location>[/<object_id>]` URI.
    /// UPnP object_ids contain '/': we match by prefix on the location of
    /// discovered devices (source of truth), then fall back to
    /// parse_upnp_uri. If no device is cached, a forced discovery is
    /// attempted once.
    fn resolve_upnp_uri(&self, uri: &str) -> Result<(UpnpDevice, String)> {
        let mut devs = self.discover_upnp();
        for attempt in 0..2 {
            for dev in &devs {
                let root = format!("upnp://{}", dev.location);
                if uri == root {
                    return Ok((dev.clone(), "0".to_string()));
                }
                if let Some(object_id) = uri.strip_prefix(&format!("{}/", root)) {
                    return Ok((dev.clone(), object_id.to_string()));
                }
            }
            if attempt == 0 && devs.is_empty() {
                devs = self.refresh_upnp();
            } else {
                break;
            }
        }
        let (loc, object_id) =
            upnp::parse_upnp_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.into()))?;
        let dev = devs
            .into_iter()
            .find(|d| d.location == loc)
            .ok_or_else(|| AurisError::Network(format!("serveur UPnP introuvable: {loc}")))?;
        Ok((dev, object_id))
    }

    /// Browse UPnP: uri = `upnp://<location>/<object_id>` ("0" = root).
    pub fn browse_upnp(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        let (dev, object_id) = self.resolve_upnp_uri(uri)?;
        upnp::browse(&dev, &object_id)
    }

    /// `stat` of a UPnP URI (BrowseMetadata on the object itself).
    pub fn stat_upnp(&self, uri: &str) -> Result<BrowseEntry> {
        let (dev, object_id) = self.resolve_upnp_uri(uri)?;
        upnp::stat(&dev, &object_id)
    }

    pub fn http_source(&self) -> Arc<HttpSource> {
        self.http.clone()
    }

    /// `stat` of a URI (`src://id/path` or `upnp://<location>/<object_id>`).
    /// For `src://`, finds the entry by listing the parent; the root ("")
    /// is a virtual folder named after the source. For `upnp://`,
    /// BrowseMetadata on the object itself.
    pub async fn stat(&self, uri: &str) -> Result<BrowseEntry> {
        if uri.starts_with("upnp://") {
            return self.stat_upnp(uri);
        }
        let (source_id, path) =
            crate::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.into()))?;
        let src = self
            .get(&source_id)
            .ok_or_else(|| AurisError::SourceNotFound(source_id.clone()))?;
        let rel = path.trim_matches('/');
        if rel.is_empty() {
            return Ok(BrowseEntry {
                name: src.name.clone(),
                uri: uri.to_string(),
                is_dir: true,
                size: None,
                format: None,
                is_audio: false,
                meta: None,
            });
        }
        // The backend may stat directly (e.g. UPnP object_id); otherwise
        // fall back to listing the parent + match by name.
        let backend = self.backend(&source_id);
        if let Some(b) = &backend
            && let Some(entry) = b.stat(rel).await?
        {
            return Ok(entry);
        }
        let (dir, name) = match rel.rsplit_once('/') {
            Some((d, n)) => (d.to_string(), n.to_string()),
            None => (String::new(), rel.to_string()),
        };
        let entries = self.browse(&crate::make_uri(&source_id, &dir)).await?;
        entries
            .into_iter()
            .find(|e| e.name == name)
            .ok_or_else(|| AurisError::InvalidUri(format!("entree introuvable: {uri}")))
    }

    /// Recursive walk of a source folder: all audio files
    /// (useful for "play all" of a folder from the browser).
    pub async fn walk_audio(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        let all = self.walk_all(uri).await?;
        Ok(all.into_iter().filter(|e| e.is_audio).collect())
    }

    /// Recursive walk of a source folder: all files (audio or not,
    /// useful for ZIP export of a full folder with covers).
    pub async fn walk_all(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        let mut out = Vec::new();
        let mut stack = vec![(uri.to_string(), 0usize)];
        while let Some((u, depth)) = stack.pop() {
            if depth > 12 {
                continue;
            }
            match self.browse(&u).await {
                Ok(entries) => {
                    for e in entries {
                        if e.is_dir {
                            stack.push((e.uri.clone(), depth + 1));
                        } else {
                            out.push(e);
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!("walk_all {u}: {err}");
                }
            }
        }
        out.sort_by(|a, b| a.uri.cmp(&b.uri));
        Ok(out)
    }

    /// Copies a file or folder from one source to a folder of another
    /// source (import). `to` = destination folder `src://dst/...`.
    pub async fn copy(&self, from: &str, to: &str) -> Result<CopyReport> {
        copy_uri(self, from, to).await
    }

    /// Extracts a ZIP archive of a local/USB source into a folder named
    /// after the archive, next to it (#152). `on_progress(bytes_done,
    /// bytes_total)` is called after each chunk. Blocking IO: runs in
    /// `spawn_blocking`.
    pub async fn extract_archive(
        &self,
        uri: &str,
        on_progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<ziparch::ExtractReport> {
        let (source_id, path) =
            crate::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.into()))?;
        let backend = self
            .backend(&source_id)
            .ok_or_else(|| AurisError::SourceNotFound(source_id.clone()))?;
        let rel = path.trim_matches('/');
        let arc = backend
            .local_path(rel)
            .filter(|p| {
                p.to_str()
                    .map(ziparch::is_supported_archive)
                    .unwrap_or(false)
            })
            .ok_or_else(|| AurisError::other(format!("archive .zip introuvable pour {uri}")))?;
        let stem = arc
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".to_string());
        let dest = arc
            .parent()
            .map(|p| p.join(stem))
            .ok_or_else(|| AurisError::other("archive sans dossier parent"))?;
        let arc2 = arc.clone();
        let dest2 = dest.clone();
        tokio::task::spawn_blocking(move || {
            ziparch::extract_archive(&arc2, &dest2, |done, total| on_progress(done, total))
                .map_err(AurisError::other)
        })
        .await
        .map_err(|e| AurisError::other(format!("extract join: {e}")))?
    }

    /// Lists the sources we can copy to (writable).
    pub fn writable_sources(&self) -> Vec<Source> {
        self.list()
            .into_iter()
            .filter(|s| s.kind.is_writable() && s.enabled)
            .collect()
    }

    /// Relative path of a src:// URI with respect to a folder root.
    pub fn rel_join(dir: &str, name: &str) -> String {
        join_rel(dir, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mgr_with(names: &[&str]) -> SourcesManager {
        let sources: Vec<Source> = names
            .iter()
            .map(|n| {
                let mut s = Source::new_local(n, "/tmp");
                s.id = n.to_string();
                s
            })
            .collect();
        SourcesManager::new(sources).unwrap()
    }

    #[test]
    fn move_source_reordonne() {
        let m = mgr_with(&["a", "b", "c"]);
        m.move_source("c", -1).unwrap();
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["a", "c", "b"]);
        m.move_source("a", -1).unwrap(); // already at the top: no-op
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["a", "c", "b"]);
        m.move_source("a", 1).unwrap();
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["c", "a", "b"]);
        m.move_source("b", 1).unwrap(); // already at the bottom: no-op
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["c", "a", "b"]);
        assert!(m.move_source("zzz", 1).is_err());
    }

    #[test]
    fn move_source_to_reordonne_464() {
        let m = mgr_with(&["a", "b", "c"]);
        // drag & drop (#464): "c" dropped at position 0
        m.move_source_to("c", 0).unwrap();
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["c", "a", "b"]);
        m.move_source_to("c", 2).unwrap();
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
        m.move_source_to("a", 99).unwrap(); // clamped at the end
        let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["b", "c", "a"]);
        assert!(m.move_source_to("zzz", 0).is_err());
    }

    #[tokio::test]
    async fn probe_source_inconnue_ou_desactivee() {
        let m = mgr_with(&["a"]);
        let h = m.probe("inconnue").await;
        assert!(!h.ok);
        assert_eq!(h.detail, "source inconnue");
        m.set_enabled("a", false).unwrap();
        let h = m.probe("a").await;
        assert!(!h.ok);
        assert_eq!(h.detail, "source désactivée");
        assert!(h.latency_ms.is_none());
    }

    #[tokio::test]
    async fn browse_cache_remote_hit_then_invalidated_on_remove() {
        let mut s = Source::new_local("dz", "/tmp");
        s.id = "dz".into();
        s.kind = SourceKind::Deezer;
        let m = SourcesManager::new(vec![s]).unwrap();
        let uri = "src://dz";
        let entry = BrowseEntry {
            name: "x".into(),
            uri: "src://dz/track/1".into(),
            is_dir: false,
            size: None,
            format: None,
            is_audio: true,
            meta: None,
        };
        // seed the cache: browse must return it without any network call
        m.browse_cache.lock().unwrap().insert(
            uri.to_string(),
            (std::time::Instant::now(), vec![entry.clone()]),
        );
        let got = m.browse(uri).await.unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "x");
        // removing the source drops its cached listings
        m.remove("dz").unwrap();
        assert!(m.browse_cache.lock().unwrap().get(uri).is_none());
    }

    #[tokio::test]
    async fn browse_cache_ignores_local_sources() {
        let m = mgr_with(&["a"]);
        let _ = m.browse("src://a").await.unwrap();
        assert!(m.browse_cache.lock().unwrap().is_empty());
    }

    #[test]
    fn archive_preroll_requires_an_enabled_disk_cache() {
        let source = Source {
            id: "archive".into(),
            name: "Internet Archive".into(),
            kind: SourceKind::Archive,
            enabled: true,
        };
        let root =
            std::env::temp_dir().join(format!("auris-source-cache-{}", uuid::Uuid::new_v4()));
        let sources = SourcesManager::with_data_dir(vec![source], Some(root)).unwrap();

        assert!(sources.should_preroll("src://archive/file/item/track.mp3"));
        assert!(!sources.should_preroll("https://archive.org/download/item/track.mp3"));
        sources.set_stream_cache_enabled(false);
        assert!(!sources.should_preroll("src://archive/file/item/track.mp3"));
    }

    #[test]
    fn stream_cache_settings_info_and_clear_go_through_the_disk_cache() {
        let root =
            std::env::temp_dir().join(format!("auris-source-cache-{}", uuid::Uuid::new_v4()));
        let sources = SourcesManager::with_data_dir(vec![], Some(root.clone())).unwrap();
        assert!(sources.stream_cache_enabled());
        sources.set_stream_cache_enabled(false);
        assert!(!sources.stream_cache_enabled());
        sources.set_stream_cache_enabled(true);

        let cache_dir = root.join("cache").join("streams");
        std::fs::create_dir_all(&cache_dir).unwrap();
        std::fs::write(cache_dir.join("a.audio"), [0u8; 3]).unwrap();
        std::fs::write(cache_dir.join("b.audio"), [0u8; 4]).unwrap();
        std::fs::write(cache_dir.join("a.complete"), "3").unwrap();
        assert_eq!(
            sources.stream_cache_info().unwrap(),
            (7, 2, 2 * 1024 * 1024 * 1024)
        );

        sources.clear_stream_cache().unwrap();
        assert_eq!(
            sources.stream_cache_info().unwrap(),
            (0, 0, 2 * 1024 * 1024 * 1024)
        );
        assert!(!cache_dir.join("a.complete").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn block_on_drives_a_future_that_wakes_itself() {
        struct YieldOnce(bool);
        impl std::future::Future for YieldOnce {
            type Output = u8;
            fn poll(
                mut self: std::pin::Pin<&mut Self>,
                cx: &mut std::task::Context<'_>,
            ) -> std::task::Poll<u8> {
                if self.0 {
                    return std::task::Poll::Ready(42);
                }
                self.0 = true;
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        }
        assert_eq!(block_on(YieldOnce(false)), 42);
    }

    #[test]
    fn stream_cache_is_disabled_without_a_data_dir() {
        let sources = SourcesManager::new(vec![]).unwrap();
        assert!(!sources.stream_cache_enabled());
        assert_eq!(
            sources.stream_cache_info().unwrap(),
            (0, 0, 2 * 1024 * 1024 * 1024)
        );
    }
}
