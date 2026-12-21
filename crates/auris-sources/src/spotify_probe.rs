//! Spotify probe source — #872: 30 s previews via the public embed pages
//! (`open.spotify.com/embed/<kind>/<id>`), no account. Analogue of the
//! Deezer probe (#85): browse a shared track/album/playlist/artist link,
//! play the 30 s MP3 `audioPreview` (`https://p.scdn.co/mp3-preview/…`).
//!
//! - Root: help entry (no discovery without an account — paste a Spotify
//!   link in Search, then the "30 s previews" button browses it here)
//! - `track/<id>`: the single track (playable 30 s preview)
//! - `album/<id>`: all album tracks
//! - `playlist/<id>`: playlist tracks (50 max — embed hard cap)
//! - `artist/<id>`: artist top tracks (10 max — embed hard cap)
//! - Playback: `audioPreview.url` via the seekable HTTP reader, like
//!   Deezer's `preview` field. A stale cached preview URL is evicted and
//!   refetched once on open failure (review iter 2).
//! - Covers: the entity cover (`visualIdentity`/`coverArt`) is cached per
//!   browse path and served by `cover_url` (/api/browse/cover). No search,
//!   no full playback.

use async_trait::async_trait;
use auris_core::{
    AudioFormat, AurisError, BrowseEntry, Codec, EntryMeta, Result, Source, SourceKind,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::http::HttpSource;
use crate::spotify_link::{self, LinkKind, SpotifyEntity, SpotifyLink, SpotifyTrack};
use crate::{SeekRead, SourceBackend, make_uri};

/// Fetches an embed page (injectable for tests).
type EmbedFetcher = Arc<dyn Fn(&SpotifyLink) -> Result<SpotifyEntity> + Send + Sync>;
/// Opens a preview URL as a seekable stream (injectable for tests).
type StreamOpener = Arc<dyn Fn(&str) -> Result<Box<dyn SeekRead>> + Send + Sync>;

/// A path in the Spotify probe browse tree (#872).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbePath {
    Root,
    Track(String),
    Album(String),
    Playlist(String),
    Artist(String),
    Unknown,
}

/// Pure routing of a relative path (`track/<id>`, `album/<id>`, ...).
#[doc(hidden)]
pub fn parse_rel(rel: &str) -> ProbePath {
    let rel = rel.trim_matches('/');
    match rel {
        "" => ProbePath::Root,
        other => {
            if let Some(rest) = other.strip_prefix("track/") {
                ProbePath::Track(rest.to_string())
            } else if let Some(rest) = other.strip_prefix("album/") {
                ProbePath::Album(rest.to_string())
            } else if let Some(rest) = other.strip_prefix("playlist/") {
                ProbePath::Playlist(rest.to_string())
            } else if let Some(rest) = other.strip_prefix("artist/") {
                ProbePath::Artist(rest.to_string())
            } else {
                ProbePath::Unknown
            }
        }
    }
}

/// Browse URI of a Spotify link on the probe source (#872): the Search view
/// offers it so the 30 s previews of a pasted link are reachable.
pub fn browse_uri(source_id: &str, link: &SpotifyLink) -> String {
    make_uri(source_id, &format!("{}/{}", link.kind.path(), link.id))
}

/// Extract the Spotify ID from a `spotify:<kind>:<id>` URI.
fn spotify_id_from_uri(uri: &str) -> Option<String> {
    spotify_link::parse_link(uri).map(|l| l.id)
}

/// A playable track entry (`track/<id>`), 30 s excerpt on open (#872).
fn track_entry(src_id: &str, t: &SpotifyTrack) -> Option<BrowseEntry> {
    let id = spotify_id_from_uri(&t.uri)?;
    let artist = t.artists.join(", ");
    let name = if artist.is_empty() {
        t.title.clone()
    } else {
        format!("{artist} — {}", t.title)
    };
    Some(BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("track/{id}")),
        is_dir: false,
        size: None,
        // the preview is an MP3 excerpt: the codec is known without
        // opening, the stream parameters are not (#833)
        format: Some(AudioFormat::CodecOnly { codec: Codec::Mp3 }),
        is_audio: true,
        meta: Some(EntryMeta {
            title: t.title.clone(),
            artist,
            album: t.album.clone().unwrap_or_default(),
            duration_secs: (t.duration_ms > 0).then(|| t.duration_ms as f64 / 1000.0),
            track_number: None,
            year: t.year,
            external_url: Some(format!("https://open.spotify.com/track/{id}")),
        }),
    })
}

/// Fetch an embed page and populate the preview + cover caches (#872).
fn fetch_entity(
    link: &SpotifyLink,
    rel: &str,
    previews: &Mutex<HashMap<String, String>>,
    covers: &Mutex<HashMap<String, String>>,
    fetch: &EmbedFetcher,
) -> Result<SpotifyEntity> {
    let entity = fetch(link)?;
    for t in &entity.tracks {
        if let (Some(tid), Some(url)) = (spotify_id_from_uri(&t.uri), t.audio_preview_url.as_ref())
        {
            previews.lock().unwrap().insert(tid, url.clone());
        }
    }
    if let Some(cover) = entity.cover_url.clone() {
        let mut covers = covers.lock().unwrap();
        covers.insert(rel.to_string(), cover.clone());
        // A track or album cover describes its tracks; a playlist or artist
        // cover does not — those tracks are covered lazily, one embed page
        // each, on the first cover request (#872).
        if matches!(entity.kind, LinkKind::Track | LinkKind::Album) {
            for t in &entity.tracks {
                if let Some(tid) = spotify_id_from_uri(&t.uri) {
                    covers.insert(format!("track/{tid}"), cover.clone());
                }
            }
        }
    }
    Ok(entity)
}

/// Preview URL of a track: the cache populated by `list`, else one embed
/// fetch, cached (#872).
fn preview_url_sync(
    track_id: &str,
    previews: &Mutex<HashMap<String, String>>,
    fetch: &EmbedFetcher,
) -> Result<String> {
    if let Some(url) = previews.lock().unwrap().get(track_id) {
        return Ok(url.clone());
    }
    let link = SpotifyLink {
        kind: LinkKind::Track,
        id: track_id.to_string(),
    };
    let entity = fetch(&link)?;
    let url = entity
        .tracks
        .first()
        .and_then(|t| t.audio_preview_url.clone())
        .ok_or_else(|| {
            AurisError::other("spotify probe: pas d'extrait (audioPreview) pour ce titre")
        })?;
    previews
        .lock()
        .unwrap()
        .insert(track_id.to_string(), url.clone());
    Ok(url)
}

/// Opens the 30 s preview of a track. On failure the cached URL is evicted
/// and retried once with a fresh embed fetch — a stale URL (removed track,
/// p.scdn.co rotation) must not fail every play for the life of the process
/// (#872, review iter 2; pattern of spotify_match::open).
fn open_sync(
    track_id: &str,
    previews: &Mutex<HashMap<String, String>>,
    fetch: &EmbedFetcher,
    open_url: &StreamOpener,
) -> Result<Box<dyn SeekRead>> {
    let url = preview_url_sync(track_id, previews, fetch)?;
    match open_url(&url) {
        Ok(stream) => Ok(stream),
        Err(first) => {
            previews.lock().unwrap().remove(track_id);
            let fresh = preview_url_sync(track_id, previews, fetch)?;
            open_url(&fresh).map_err(|e| {
                AurisError::other(format!(
                    "spotify probe: extrait illisible ({first} ; nouvelle URL : {e})"
                ))
            })
        }
    }
}

/// Help entry of the probe root (#872): the real entry point is the Search
/// view, which offers the "30 s previews" button on a pasted link.
const ROOT_HELP: &str = "Collez un lien Spotify (piste, album, playlist ou artiste) dans la \
                         Recherche, puis cliquez « Écouter les extraits 30 s » pour le parcourir \
                         ici — extraits 30 s, sans compte (#872). Limites : 50 pistes par \
                         playlist, 10 titres par artiste.";

fn list_sync(
    src_id: &str,
    rel_path: &str,
    previews: &Mutex<HashMap<String, String>>,
    covers: &Mutex<HashMap<String, String>>,
    fetch: &EmbedFetcher,
) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    let tracks_of = |link: SpotifyLink| -> Result<Vec<BrowseEntry>> {
        let entity = fetch_entity(&link, rel, previews, covers, fetch)?;
        Ok(entity
            .tracks
            .iter()
            .filter_map(|t| track_entry(src_id, t))
            .collect())
    };
    match parse_rel(rel) {
        ProbePath::Root => Ok(vec![BrowseEntry {
            name: ROOT_HELP.to_string(),
            uri: make_uri(src_id, ""),
            is_dir: false,
            size: None,
            format: None,
            is_audio: false,
            meta: None,
        }]),
        ProbePath::Track(id) => tracks_of(SpotifyLink {
            kind: LinkKind::Track,
            id,
        }),
        ProbePath::Album(id) => tracks_of(SpotifyLink {
            kind: LinkKind::Album,
            id,
        }),
        ProbePath::Playlist(id) => tracks_of(SpotifyLink {
            kind: LinkKind::Playlist,
            id,
        }),
        ProbePath::Artist(id) => tracks_of(SpotifyLink {
            kind: LinkKind::Artist,
            id,
        }),
        ProbePath::Unknown => Err(AurisError::other(format!(
            "chemin spotify probe inconnu: {rel_path}"
        ))),
    }
}

/// Spotify probe source: browse shared links + 30 s preview playback (#872).
pub struct SpotifyProbeSource {
    source: Source,
    /// Spotify track ID -> 30 s preview URL, populated by `list` (#872).
    preview_cache: Arc<Mutex<HashMap<String, String>>>,
    /// Browse rel path -> cover URL, populated by `list` and `cover_url` (#872).
    cover_cache: Arc<Mutex<HashMap<String, String>>>,
    fetch: EmbedFetcher,
    open_url: StreamOpener,
}

impl SpotifyProbeSource {
    pub fn new(source: Source) -> Result<Self> {
        if !matches!(source.kind, SourceKind::SpotifyProbe) {
            return Err(AurisError::other("source non spotify probe"));
        }
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(SpotifyProbeSource {
            source,
            preview_cache: Arc::new(Mutex::new(HashMap::new())),
            cover_cache: Arc::new(Mutex::new(HashMap::new())),
            fetch: Arc::new(spotify_link::fetch),
            open_url: Arc::new(move |url| {
                http.open_url(url).map(|f| Box::new(f) as Box<dyn SeekRead>)
            }),
        })
    }
}

#[async_trait]
impl SourceBackend for SpotifyProbeSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        let previews = self.preview_cache.clone();
        let covers = self.cover_cache.clone();
        let fetch = self.fetch.clone();
        tokio::task::spawn_blocking(move || list_sync(&src_id, &rel, &previews, &covers, &fetch))
            .await
            .map_err(|e| AurisError::other(format!("spotify probe list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let rel = rel_path.trim_matches('/').to_string();
        let track_id = rel
            .strip_prefix("track/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?
            .to_string();
        let previews = self.preview_cache.clone();
        let fetch = self.fetch.clone();
        let open_url = self.open_url.clone();
        tokio::task::spawn_blocking(move || open_sync(&track_id, &previews, &fetch, &open_url))
            .await
            .map_err(|e| AurisError::other(format!("spotify probe open (join): {e}")))?
    }

    /// Cover of a browse path (#872): served from the cache populated by
    /// `list`; on a miss, one embed fetch (jamendo pattern #246) then cached.
    /// Called by the blocking cover route (/api/browse/cover), never from
    /// the real-time audio path.
    fn cover_url(&self, rel_path: &str) -> Option<String> {
        let rel = rel_path.trim_matches('/');
        if let Some(url) = self.cover_cache.lock().unwrap().get(rel) {
            return Some(url.clone());
        }
        let link = match parse_rel(rel) {
            ProbePath::Track(id) => SpotifyLink {
                kind: LinkKind::Track,
                id,
            },
            ProbePath::Album(id) => SpotifyLink {
                kind: LinkKind::Album,
                id,
            },
            ProbePath::Playlist(id) => SpotifyLink {
                kind: LinkKind::Playlist,
                id,
            },
            ProbePath::Artist(id) => SpotifyLink {
                kind: LinkKind::Artist,
                id,
            },
            ProbePath::Root | ProbePath::Unknown => return None,
        };
        fetch_entity(
            &link,
            rel,
            &self.preview_cache,
            &self.cover_cache,
            &self.fetch,
        )
        .ok()
        .and_then(|e| e.cover_url)
    }

    fn browse_keeps_non_audio(&self) -> bool {
        // the root help entry is a non-audio row (#872)
        true
    }
}

#[cfg(test)]
#[path = "spotify_probe_tests.rs"]
mod tests;
