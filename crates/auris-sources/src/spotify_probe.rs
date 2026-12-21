//! Spotify probe source — #872: 30 s previews via the public embed pages
//! (`open.spotify.com/embed/<kind>/<id>`), no account. Analogue of the
//! Deezer probe (#85): browse a shared track/album/playlist/artist link,
//! play the 30 s MP3 `audioPreview` (
//! `https://p.scdn.co/mp3-preview/…`).
//!
//! - Root: help entry (no discovery without an account — paste a
//!   Spotify link in Search to resolve it, then browse here)
//! - `track/<id>`: the single track (playable 30 s preview)
//! - `album/<id>`: all album tracks
//! - `playlist/<id>`: playlist tracks (50 max — embed hard cap)
//! - `artist/<id>`: artist top tracks (10 max — embed hard cap)
//! - Playback: `audioPreview.url` via the seekable HTTP reader, like
//!   Deezer's `preview` field. No search, no full playback.

use async_trait::async_trait;
use auris_core::{
    AudioFormat, AurisError, BrowseEntry, Codec, EntryMeta, Result, Source, SourceKind,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::http::HttpSource;
use crate::spotify_link::{self, LinkKind, SpotifyEntity, SpotifyLink, SpotifyTrack};
use crate::{SeekRead, SourceBackend, make_uri};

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

/// Fetch an embed page and populate the preview cache (#872).
fn fetch_entity(
    link: &SpotifyLink,
    cache: &Mutex<HashMap<String, String>>,
) -> Result<SpotifyEntity> {
    let entity = spotify_link::fetch(link)?;
    for t in &entity.tracks {
        if let (Some(tid), Some(url)) = (spotify_id_from_uri(&t.uri), t.audio_preview_url.as_ref())
        {
            cache.lock().unwrap().insert(tid, url.clone());
        }
    }
    Ok(entity)
}

fn list_sync(
    src_id: &str,
    rel_path: &str,
    cache: &Mutex<HashMap<String, String>>,
) -> Result<Vec<BrowseEntry>> {
    match parse_rel(rel_path) {
        ProbePath::Root => Ok(vec![BrowseEntry {
            name: "Paste a Spotify link (track, album, playlist or artist) in Search to browse \
                   this source — 30 s previews, no account (#872). Caps: 50 playlist tracks, \
                   10 artist top tracks."
                .to_string(),
            uri: make_uri(src_id, ""),
            is_dir: false,
            size: None,
            format: None,
            is_audio: false,
            meta: None,
        }]),
        ProbePath::Track(id) => {
            let link = SpotifyLink {
                kind: LinkKind::Track,
                id,
            };
            let entity = fetch_entity(&link, cache)?;
            Ok(entity
                .tracks
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        ProbePath::Album(id) => {
            let link = SpotifyLink {
                kind: LinkKind::Album,
                id,
            };
            let entity = fetch_entity(&link, cache)?;
            Ok(entity
                .tracks
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        ProbePath::Playlist(id) => {
            let link = SpotifyLink {
                kind: LinkKind::Playlist,
                id,
            };
            let entity = fetch_entity(&link, cache)?;
            Ok(entity
                .tracks
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        ProbePath::Artist(id) => {
            let link = SpotifyLink {
                kind: LinkKind::Artist,
                id,
            };
            let entity = fetch_entity(&link, cache)?;
            Ok(entity
                .tracks
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        ProbePath::Unknown => Err(AurisError::other(format!(
            "chemin spotify probe inconnu: {rel_path}"
        ))),
    }
}

/// Spotify probe source: browse shared links + 30 s preview playback (#872).
pub struct SpotifyProbeSource {
    source: Source,
    http: HttpSource,
    /// Spotify track ID -> 30 s preview URL, populated by `list` (#872).
    preview_cache: Arc<Mutex<HashMap<String, String>>>,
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
            http,
            preview_cache: Arc::new(Mutex::new(HashMap::new())),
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
        let cache = self.preview_cache.clone();
        tokio::task::spawn_blocking(move || list_sync(&src_id, &rel, &cache))
            .await
            .map_err(|e| AurisError::other(format!("spotify probe list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let rel = rel_path.trim_matches('/').to_string();
        let track_id = rel
            .strip_prefix("track/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?
            .to_string();
        // Preview URL from the cache (populated by `list`), else fetch the
        // track's embed page (#872).
        let cached = self.preview_cache.lock().unwrap().get(&track_id).cloned();
        let preview_url = match cached {
            Some(url) => url,
            None => {
                let link = SpotifyLink {
                    kind: LinkKind::Track,
                    id: track_id.clone(),
                };
                let entity = tokio::task::spawn_blocking(move || spotify_link::fetch(&link))
                    .await
                    .map_err(|e| AurisError::other(format!("spotify probe open (join): {e}")))??;
                let url = entity
                    .tracks
                    .first()
                    .and_then(|t| t.audio_preview_url.clone())
                    .ok_or_else(|| {
                        AurisError::other(
                            "spotify probe: pas d'extrait (audioPreview) pour ce titre",
                        )
                    })?;
                self.preview_cache
                    .lock()
                    .unwrap()
                    .insert(track_id, url.clone());
                url
            }
        };
        Ok(Box::new(self.http.open_url(&preview_url)?))
    }

    fn browse_keeps_non_audio(&self) -> bool {
        // the root help entry is a non-audio row (#872)
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "4cOdK2wGLETKBW3PvgPWqT";

    #[test]
    fn parse_rel_routes_paths() {
        assert_eq!(parse_rel(""), ProbePath::Root);
        assert_eq!(parse_rel("/"), ProbePath::Root);
        assert_eq!(parse_rel("track/abc"), ProbePath::Track("abc".to_string()));
        assert_eq!(parse_rel("album/abc"), ProbePath::Album("abc".to_string()));
        assert_eq!(
            parse_rel("playlist/abc"),
            ProbePath::Playlist("abc".to_string())
        );
        assert_eq!(
            parse_rel("artist/abc"),
            ProbePath::Artist("abc".to_string())
        );
        assert_eq!(parse_rel("unknown/abc"), ProbePath::Unknown);
        // "track/" trims to "track" — no id, so unknown
        assert_eq!(parse_rel("track/"), ProbePath::Unknown);
    }

    #[test]
    fn track_entry_builds_playable_entry_872() {
        let t = SpotifyTrack {
            title: "Never Gonna Give You Up".into(),
            artists: vec!["Rick Astley".into()],
            album: Some("Whenever You Need Somebody".into()),
            duration_ms: 213_560,
            uri: format!("spotify:track:{ID}"),
            year: Some(1987),
            audio_preview_url: Some("https://p.scdn.co/mp3-preview/abc".into()),
        };
        let e = track_entry("sp", &t).unwrap();
        assert!(e.is_audio);
        assert!(!e.is_dir);
        assert_eq!(e.name, "Rick Astley — Never Gonna Give You Up");
        assert_eq!(e.uri, format!("src://sp/track/{ID}"));
        assert_eq!(e.format, Some(AudioFormat::CodecOnly { codec: Codec::Mp3 }));
        let m = e.meta.expect("meta filled (#833)");
        assert_eq!(m.title, "Never Gonna Give You Up");
        assert_eq!(m.artist, "Rick Astley");
        assert_eq!(m.album, "Whenever You Need Somebody");
        assert_eq!(m.duration_secs, Some(213.56));
        assert_eq!(m.year, Some(1987));
        assert_eq!(
            m.external_url.as_deref(),
            Some(format!("https://open.spotify.com/track/{ID}").as_str())
        );
    }

    #[test]
    fn track_entry_sans_uri_rejetee() {
        let t = SpotifyTrack {
            title: "x".into(),
            artists: vec![],
            album: None,
            duration_ms: 0,
            uri: String::new(),
            year: None,
            audio_preview_url: None,
        };
        assert!(track_entry("sp", &t).is_none());
    }

    #[test]
    fn track_entry_multi_artistes_joints() {
        let t = SpotifyTrack {
            title: "VOGUE".into(),
            artists: vec!["Don Toliver".into(), "Tame Impala".into()],
            album: None,
            duration_ms: 187_906,
            uri: format!("spotify:track:{ID}"),
            year: None,
            audio_preview_url: None,
        };
        let e = track_entry("sp", &t).unwrap();
        assert_eq!(e.name, "Don Toliver, Tame Impala — VOGUE");
        let m = e.meta.unwrap();
        assert_eq!(m.artist, "Don Toliver, Tame Impala");
        assert_eq!(m.album, "");
    }

    #[test]
    fn source_kind_serde() {
        let src: Source = serde_json::from_str(
            r#"{"id":"sp","name":"Spotify (30 s)","enabled":true,"kind":"spotifyprobe"}"#,
        )
        .unwrap();
        assert!(matches!(src.kind, SourceKind::SpotifyProbe));
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"spotifyprobe""#), "{s}");
    }

    #[test]
    fn racine_ou_chemin_inconnu() {
        let cache = Mutex::new(HashMap::new());
        // Root returns the help entry without network
        let entries = list_sync("sp", "", &cache).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].is_audio);
        assert!(!entries[0].is_dir);
        // Unknown path is an error
        assert!(list_sync("sp", "nimportequoi", &cache).is_err());
    }

    #[test]
    fn spotify_id_from_uri_extrait_id() {
        assert_eq!(
            spotify_id_from_uri(&format!("spotify:track:{ID}")),
            Some(ID.to_string())
        );
        assert_eq!(
            spotify_id_from_uri(&format!("https://open.spotify.com/track/{ID}")),
            Some(ID.to_string())
        );
        assert_eq!(spotify_id_from_uri("not-a-spotify-uri"), None);
        assert_eq!(spotify_id_from_uri(""), None);
    }
}
