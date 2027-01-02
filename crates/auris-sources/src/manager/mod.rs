//! Sources manager: id -> backend registry, URI resolution.

mod catalogue;
mod files;
mod health;
mod open;
pub(crate) mod prepare;
mod replace;
mod unavailable;
mod upnp_servers;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock, Weak};

use auris_core::{
    AurisError, BrowseEntry, MatchOverrides, MutexExt, ResolvedOrigin, ResolvedSource, Result,
    RwLockExt, Source, SourceKind,
};

use crate::http::HttpSource;
use crate::local::{LocalSource, UsbSource};
use crate::radio::RadioSource;
use crate::smb::SmbSource;
use crate::stream_cache::StreamCache;
use crate::upnp::UpnpDevice;
use crate::{SourceBackend, UriRef, resolve_uri};
use catalogue::is_catalogue;
pub(crate) use open::block_on;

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
    /// `spotify:track:<id>` -> playable URI found on the sources (#582).
    pub(crate) spotify_cache: std::sync::Mutex<HashMap<String, String>>,
    /// Held while a Spotify track is searched on the sources (#832).
    pub(crate) spotify_resolving: tokio::sync::Mutex<()>,
    /// Copies chosen by the user, kept by the library (#832). A weak
    /// reference: the library owns the store, so dropping it releases the
    /// sled lock and the data dir can be reopened.
    pub(crate) match_overrides: RwLock<Option<Weak<dyn MatchOverrides>>>,
    /// Order of the kinds searched for a remote track (#844).
    pub(crate) stream_order: RwLock<Vec<&'static str>>,
}

/// #737: at most one Spotify Connect source — the hub starts the first
/// enabled one, so a second source would run with the wrong configuration
/// (its Start button included). The source being replaced (same id) is
/// excluded so `update` can re-add it.
fn check_spotify_unique(sources: &[Source], new: &Source) -> Result<()> {
    if matches!(&new.kind, SourceKind::Spotify { .. })
        && sources
            .iter()
            .any(|s| s.id != new.id && matches!(&s.kind, SourceKind::Spotify { .. }))
    {
        return Err(AurisError::other(
            "une source Spotify Connect existe déjà (une seule est supportée)",
        ));
    }
    Ok(())
}

/// A legacy config may contain duplicate ids: the last occurrence wins.
fn last_wins(sources: Vec<Source>) -> Vec<Source> {
    let mut dedup: Vec<Source> = Vec::new();
    for s in sources {
        if let Some(pos) = dedup.iter().position(|x| x.id == s.id) {
            dedup[pos] = s;
        } else {
            dedup.push(s);
        }
    }
    dedup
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
            spotify_cache: std::sync::Mutex::new(HashMap::new()),
            spotify_resolving: tokio::sync::Mutex::new(()),
            match_overrides: RwLock::new(None),
            stream_order: RwLock::new(auris_core::STREAM_SOURCES.to_vec()),
            data_dir,
        };
        for s in last_wins(sources) {
            mgr.declare(s);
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
            SourceKind::SpotifyProbe => Ok(Arc::new(
                crate::spotify_probe::SpotifyProbeSource::new(src.clone())?,
            )), // #872
            SourceKind::Jamendo { .. } => {
                Ok(Arc::new(crate::jamendo::JamendoSource::new(src.clone())?))
            } // #86
            SourceKind::Youtube { .. } => {
                Ok(Arc::new(crate::youtube::YoutubeSource::new(src.clone())?))
            } // #87
            SourceKind::Spotify { .. } => {
                Ok(Arc::new(crate::spotify::SpotifySource::new(src.clone())?))
            } // #737
        }
    }

    pub fn list(&self) -> Vec<Source> {
        self.sources.read_or_recover().clone()
    }

    /// Where the copies chosen for Spotify tracks are kept (#832). The
    /// manager only holds a weak reference: the library owns the store.
    pub fn set_match_overrides(&self, store: &Arc<dyn MatchOverrides>) {
        *self.match_overrides.write_or_recover() = Some(Arc::downgrade(store));
    }

    pub fn get(&self, id: &str) -> Option<Source> {
        self.sources
            .read_or_recover()
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }

    /// Copy actually played for a `spotify:track:<id>` URI (#833) or a
    /// Deezer track (#666): the user's chosen copy (match memory) first, else
    /// the one found by the automatic search (process cache). Plain reads, no
    /// network; `None` when no copy is known, and at once for any other URI.
    pub fn resolved_copy(&self, uri: &str) -> Option<ResolvedSource> {
        let key = match crate::spotify_match::track_key(uri) {
            Ok(key) => key,
            Err(_) => self.deezer_track_id(uri).map(|_| uri.to_string())?,
        };
        let chosen = self
            .match_overrides
            .read_or_recover()
            .as_ref()
            .and_then(Weak::upgrade)
            .and_then(|o| o.get(&key));
        if let Some(chosen) = chosen {
            return Some(self.describe_resolved(&chosen, ResolvedOrigin::Chosen));
        }
        let found = self.spotify_cache.lock_or_recover().get(&key).cloned()?;
        Some(self.describe_resolved(&found, ResolvedOrigin::Search))
    }

    /// Source id and name of a resolved copy URI (#833).
    fn describe_resolved(&self, target: &str, origin: ResolvedOrigin) -> ResolvedSource {
        let (source_id, source_name) = match resolve_uri(target) {
            Ok(UriRef::Src { source_id, .. }) => {
                let name = self
                    .get(&source_id)
                    .map(|s| s.name)
                    .unwrap_or_else(|| source_id.clone());
                (source_id, name)
            }
            Ok(UriRef::Http(_)) => ("http".into(), "HTTP direct".into()),
            Err(_) => (String::new(), String::new()),
        };
        ResolvedSource {
            uri: target.to_string(),
            source_id,
            source_name,
            origin,
        }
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
        {
            let sources = self.sources.read_or_recover();
            if sources.iter().any(|s| s.id == source.id) {
                return Err(AurisError::other(format!(
                    "une source avec l'id '{}' existe déjà",
                    source.id
                )));
            }
            check_spotify_unique(&sources, &source)?;
        }
        let backend = self.build_backend(&source)?;
        self.backends
            .write_or_recover()
            .insert(source.id.clone(), backend);
        self.sources.write_or_recover().push(source);
        Ok(())
    }

    /// Replaces an existing source (same id) with its new definition.
    pub fn update(&self, source: Source) -> Result<()> {
        if self.get(&source.id).is_none() {
            return Err(AurisError::SourceNotFound(source.id.clone()));
        }
        // Validate the new definition before removing the old one: a rejected
        // edit (invalid Spotify fields, second Spotify source) must not drop
        // the existing source (#737).
        {
            let sources = self.sources.read_or_recover();
            check_spotify_unique(&sources, &source)?;
        }
        let backend = self.build_backend(&source)?;
        self.remove(&source.id)?;
        self.backends
            .write_or_recover()
            .insert(source.id.clone(), backend);
        self.sources.write_or_recover().push(source);
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        {
            let mut s = self.sources.write_or_recover();
            let before = s.len();
            s.retain(|x| x.id != id);
            if s.len() == before {
                return Err(AurisError::SourceNotFound(id.to_string()));
            }
        }
        // after the list: `require_backend` keeps no backend of a source gone from it
        self.backends.write_or_recover().remove(id);
        self.forget_listings(id);
        Ok(())
    }

    /// Drops the cached listings of a source (#248 browse cache).
    fn forget_listings(&self, id: &str) {
        let prefix = format!("src://{id}");
        self.browse_cache
            .lock_or_recover()
            .retain(|uri, _| !uri.starts_with(&prefix));
    }

    /// Enables/disables a source (the backend stays instantiated).
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let mut s = self.sources.write_or_recover();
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
        let mut s = self.sources.write_or_recover();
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
        let mut s = self.sources.write_or_recover();
        let pos = s
            .iter()
            .position(|x| x.id == id)
            .ok_or_else(|| AurisError::SourceNotFound(id.to_string()))?;
        let to = to.min(s.len().saturating_sub(1));
        let src = s.remove(pos);
        s.insert(to, src);
        Ok(())
    }

    /// Searches all enabled sources that support it (Qobuz #25;
    /// other backends return an empty list via the trait default).
    /// A failing source is skipped (no global error).
    pub async fn search_sources(&self, query: &str) -> Vec<BrowseEntry> {
        self.search_sources_filtered(query, &[]).await
    }

    /// Like [`Self::search_sources`], with the filters of #755.
    pub async fn search_sources_filtered(
        &self,
        query: &str,
        filters: &[(String, String)],
    ) -> Vec<BrowseEntry> {
        let mut out = Vec::new();
        for s in self.list().into_iter().filter(|s| s.enabled) {
            if let Some(b) = self.backend(&s.id)
                && let Ok(items) = b.search_filtered(query, filters).await
            {
                self.remember_found(&s.id, &items);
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
                let b = self.require_backend(&source_id)?;
                // Remote catalogs (Deezer, Jamendo, Archive, Qobuz, Tidal, YouTube)
                // are cached briefly: local/USB/SMB/HTTP stay uncached so file
                // changes are visible immediately (#248).
                let cacheable = matches!(
                    self.get(&source_id).map(|s| s.kind),
                    Some(
                        SourceKind::Archive
                            | SourceKind::Deezer
                            | SourceKind::SpotifyProbe
                            | SourceKind::Jamendo { .. }
                            | SourceKind::Qobuz { .. }
                            | SourceKind::Tidal { .. }
                            | SourceKind::Youtube { .. }
                    )
                );
                if cacheable {
                    if let Some((t, entries)) = self.browse_cache.lock_or_recover().get(uri)
                        && t.elapsed() < REMOTE_BROWSE_CACHE_TTL
                    {
                        return Ok(entries.clone());
                    }
                    let entries = b.list(&path).await?;
                    self.browse_cache.lock_or_recover().insert(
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

    /// Absolute local path behind a `src://` URI, if the source is a
    /// local/USB mount. `None` for SMB/HTTP/UPnP/radio and invalid URIs.
    /// Used by the ffmpeg fallback for instant native seek (#54).
    pub fn local_path_for_uri(&self, uri: &str) -> Option<PathBuf> {
        match resolve_uri(uri).ok()? {
            UriRef::Src { source_id, path } => self.backend(&source_id)?.local_path(&path),
            UriRef::Http(_) => None,
        }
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
        let (source_id, path) = crate::parse_src_uri(uri)
            .ok_or_else(|| AurisError::InvalidUri(auris_core::public_link(uri)))?;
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
        let not_found = || {
            let uri = auris_core::public_link(uri);
            AurisError::InvalidUri(format!("entree introuvable: {uri}"))
        };
        // no entry of a catalogue is named like its address, an id: listing
        // the parent would only cost a request (#1134)
        if is_catalogue(&src.kind) {
            return self.listed(uri).ok_or_else(not_found);
        }
        let (dir, name) = match rel.rsplit_once('/') {
            Some((d, n)) => (d.to_string(), n.to_string()),
            None => (String::new(), rel.to_string()),
        };
        let entries = self.browse(&crate::make_uri(&source_id, &dir)).await?;
        entries
            .into_iter()
            .find(|e| e.name == name)
            .ok_or_else(not_found)
    }
}

#[cfg(test)]
mod tests;
