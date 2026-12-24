//! Deezer source — #85: 30 s excerpts via the public API `api.deezer.com`,
//! no key, no account (open CORS). Playback plays the `preview` field
//! (MP3 30 s) via the seekable HTTP reader.
//!
//! - Search: `GET api.deezer.com/search?q=<q>`
//! - Root: structured tree (#315) — Top albums / Top artistes /
//!   Editorial picks (chart playlists) / Top tracks
//! - Albums: `chart/albums` -> `album/<id>` (album tracks via
//!   `GET /album/<id>`), artists: `chart/artists` -> `artist/<id>` (top
//!   tracks via `GET /artist/<id>/top`), playlists: `chart/playlists` ->
//!   `playlist/<id>`, flat tracks: `chart/tracks`
//! - Playback: `GET api.deezer.com/track/<id>` -> `preview` field.

use async_trait::async_trait;
use auris_core::{
    AudioFormat, AurisError, BrowseEntry, Codec, EntryMeta, Result, Source, SourceKind,
};
use serde_json::Value;

use crate::{SeekRead, SourceBackend, http::HttpSource, make_uri};

const API: &str = "https://api.deezer.com";

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION"), " (deezer)"))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

fn get_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| x.as_u64())
}

/// A Deezer track = one playable entry (`track/<id>`), 30 s excerpt on open.
fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    let id = get_u64(t, "id")?.to_string();
    let title = get_str(t, "title").unwrap_or("Piste");
    let artist = t
        .get("artist")
        .and_then(|a| get_str(a, "name"))
        .unwrap_or("");
    let name = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} — {title}")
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
        // tags known without opening (#833): title, artist, the album when
        // the endpoint gives one (album tracks carry none), the duration
        // and the Deezer page — never invented
        meta: Some(EntryMeta {
            title: title.to_string(),
            artist: artist.to_string(),
            album: t
                .get("album")
                .and_then(|a| get_str(a, "title"))
                .unwrap_or("")
                .to_string(),
            duration_secs: t.get("duration").and_then(|d| d.as_f64()),
            track_number: None,
            year: None,
            external_url: get_str(t, "link").map(str::to_string),
        }),
    })
}

fn get_json(url: &str) -> Result<Value> {
    let resp = http()
        .get(url)
        .send()
        .map_err(|e| AurisError::other(format!("deezer {}", crate::get_error(url, e))))?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .map_err(|e| AurisError::other(format!("deezer (json) {}", crate::get_error(url, e))))?;
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "deezer GET {}: HTTP {status} {}",
            auris_core::public_link(url),
            body.get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("")
        )));
    }
    Ok(body)
}

/// `GET /track/<id>`: the tags and the `preview` of one track (#666).
pub(crate) fn track_json(id: &str) -> Result<Value> {
    get_json(&format!("{API}/track/{id}"))
}

fn tracks_of(body: &Value) -> Vec<Value> {
    // /search -> {"data": [...]} ; /chart/0/tracks -> {"data": [...]} ; /track/<id> has no data
    body.get("data")
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default()
}

/// A path in the Deezer browse tree (#315).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeezerPath {
    Root,
    ChartTracks,
    ChartAlbums,
    Album(u64),
    ChartArtists,
    Artist(u64),
    ChartPlaylists,
    Playlist(u64),
    Search(String),
    Unknown,
}

/// Pure routing of a relative path (`chart/albums`, `album/302127`, ...).
#[doc(hidden)]
pub fn parse_rel(rel: &str) -> DeezerPath {
    let rel = rel.trim_matches('/');
    match rel {
        "" => DeezerPath::Root,
        "chart/tracks" => DeezerPath::ChartTracks,
        "chart/albums" => DeezerPath::ChartAlbums,
        "chart/artists" => DeezerPath::ChartArtists,
        "chart/playlists" => DeezerPath::ChartPlaylists,
        other => {
            if let Some(rest) = other.strip_prefix("album/") {
                rest.parse::<u64>()
                    .ok()
                    .map_or(DeezerPath::Unknown, DeezerPath::Album)
            } else if let Some(rest) = other.strip_prefix("artist/") {
                rest.parse::<u64>()
                    .ok()
                    .map_or(DeezerPath::Unknown, DeezerPath::Artist)
            } else if let Some(rest) = other.strip_prefix("playlist/") {
                rest.parse::<u64>()
                    .ok()
                    .map_or(DeezerPath::Unknown, DeezerPath::Playlist)
            } else if let Some(q) = other.strip_prefix("search/") {
                DeezerPath::Search(crate::percent_decode(q))
            } else {
                DeezerPath::Unknown
            }
        }
    }
}

/// A folder entry in the browse tree.
#[doc(hidden)]
pub fn dir_entry(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, rel),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// Browse root: albums, artists, editorial picks, tracks.
#[doc(hidden)]
pub fn root_dirs(src_id: &str) -> Vec<BrowseEntry> {
    vec![
        dir_entry(src_id, "chart/albums", "Top albums"),
        dir_entry(src_id, "chart/artists", "Top artistes"),
        dir_entry(src_id, "chart/playlists", "Sélections éditoriales"),
        dir_entry(src_id, "chart/tracks", "Top titres"),
    ]
}

/// Album folder `album/<id>`, named "Artist — Title".
#[doc(hidden)]
pub fn album_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_u64(a, "id")?;
    let title = get_str(a, "title").unwrap_or("Album");
    let artist = a
        .get("artist")
        .and_then(|x| get_str(x, "name"))
        .unwrap_or("");
    let name = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} — {title}")
    };
    Some(dir_entry(src_id, &format!("album/{id}"), &name))
}

/// Artist folder `artist/<id>`.
#[doc(hidden)]
pub fn artist_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_u64(a, "id")?;
    let name = get_str(a, "name").unwrap_or("Artiste");
    Some(dir_entry(src_id, &format!("artist/{id}"), name))
}

/// Editorial playlist folder `playlist/<id>`, "Title — N tracks (author)".
#[doc(hidden)]
pub fn playlist_dir(src_id: &str, p: &Value) -> Option<BrowseEntry> {
    let id = get_u64(p, "id")?;
    let title = get_str(p, "title").unwrap_or("Playlist");
    let nb = get_u64(p, "nb_tracks").unwrap_or(0);
    let user = p.get("user").and_then(|u| get_str(u, "name")).unwrap_or("");
    let name = if user.is_empty() {
        format!("{title} — {nb} titres")
    } else {
        format!("{title} — {nb} titres ({user})")
    };
    Some(dir_entry(src_id, &format!("playlist/{id}"), &name))
}

fn search_sync(src_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let body = get_json(&format!("{API}/search?q={}&limit=30", pct(q)))?;
    Ok(tracks_of(&body)
        .iter()
        .filter_map(|t| track_entry(src_id, t))
        .collect())
}

/// Tracks embedded in an album/playlist object (`tracks.data`).
fn nested_tracks(body: &Value) -> Vec<Value> {
    body.get("tracks")
        .and_then(|t| t.get("data"))
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default()
}

fn list_sync(src_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    let tracks_entries = |body: &Value| -> Vec<BrowseEntry> {
        tracks_of(body)
            .iter()
            .filter_map(|t| track_entry(src_id, t))
            .collect()
    };
    match parse_rel(rel) {
        DeezerPath::Root => Ok(root_dirs(src_id)),
        DeezerPath::ChartTracks => {
            let body = get_json(&format!("{API}/chart/0/tracks?limit=50"))?;
            Ok(tracks_entries(&body))
        }
        DeezerPath::ChartAlbums => {
            let body = get_json(&format!("{API}/chart/0/albums?limit=50"))?;
            Ok(tracks_of(&body)
                .iter()
                .filter_map(|a| album_dir(src_id, a))
                .collect())
        }
        DeezerPath::Album(id) => {
            let body = get_json(&format!("{API}/album/{id}"))?;
            Ok(nested_tracks(&body)
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        DeezerPath::ChartArtists => {
            let body = get_json(&format!("{API}/chart/0/artists?limit=50"))?;
            Ok(tracks_of(&body)
                .iter()
                .filter_map(|a| artist_dir(src_id, a))
                .collect())
        }
        DeezerPath::Artist(id) => {
            let body = get_json(&format!("{API}/artist/{id}/top?limit=50"))?;
            Ok(tracks_entries(&body))
        }
        DeezerPath::ChartPlaylists => {
            let body = get_json(&format!("{API}/chart/0/playlists?limit=50"))?;
            Ok(tracks_of(&body)
                .iter()
                .filter_map(|p| playlist_dir(src_id, p))
                .collect())
        }
        DeezerPath::Playlist(id) => {
            let body = get_json(&format!("{API}/playlist/{id}"))?;
            Ok(nested_tracks(&body)
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        DeezerPath::Search(q) => search_sync(src_id, &q),
        DeezerPath::Unknown => Err(AurisError::other(format!(
            "chemin deezer inconnu: {rel_path}"
        ))),
    }
}

/// Deezer source: chart tree (#315) + search + 30 s excerpt playback.
pub struct DeezerSource {
    source: Source,
    http: HttpSource,
}

impl DeezerSource {
    pub fn new(source: Source) -> Result<Self> {
        if !matches!(source.kind, SourceKind::Deezer) {
            return Err(AurisError::other("source non deezer"));
        }
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(DeezerSource { source, http })
    }
}

#[async_trait]
impl SourceBackend for DeezerSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        tokio::task::spawn_blocking(move || list_sync(&src_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("deezer list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let rel = rel_path.trim_matches('/').to_string();
        let track_id = rel
            .strip_prefix("track/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?;
        let body = tokio::task::spawn_blocking({
            let id = track_id.to_string();
            move || track_json(&id)
        })
        .await
        .map_err(|e| AurisError::other(format!("deezer open (join): {e}")))??;
        let preview = get_str(&body, "preview")
            .ok_or_else(|| AurisError::other("deezer: pas d'extrait (preview) pour ce titre"))?;
        Ok(Box::new(self.http.open_url(preview)?))
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let q = query.to_string();
        tokio::task::spawn_blocking(move || search_sync(&src_id, &q))
            .await
            .map_err(|e| AurisError::other(format!("deezer search (join): {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn track_entry_nom_artiste_titre() {
        let t = json!({"id": 3135556, "title": "Harder, Better, Faster, Stronger", "artist": {"name": "Daft Punk"}});
        let e = track_entry("dz", &t).unwrap();
        assert!(e.is_audio);
        assert!(!e.is_dir);
        assert_eq!(e.name, "Daft Punk — Harder, Better, Faster, Stronger");
        assert_eq!(e.uri, "src://dz/track/3135556");
    }

    #[test]
    fn track_entry_remplit_les_meta_833() {
        let t = json!({
            "id": 3135556,
            "title": "Harder, Better, Faster, Stronger",
            "link": "https://www.deezer.com/track/3135556",
            "duration": 224,
            "artist": {"name": "Daft Punk"},
            "album": {"title": "Discovery"}
        });
        let e = track_entry("dz", &t).unwrap();
        let m = e.meta.expect("meta filled (#833)");
        assert_eq!(m.title, "Harder, Better, Faster, Stronger");
        assert_eq!(m.artist, "Daft Punk");
        assert_eq!(m.album, "Discovery");
        assert_eq!(m.duration_secs, Some(224.0));
        assert_eq!(
            m.external_url.as_deref(),
            Some("https://www.deezer.com/track/3135556")
        );
    }

    #[test]
    fn track_entry_sans_album_garde_un_album_vide_833() {
        // album/<id> tracks carry no album object of their own
        let t = json!({
            "id": 3135556,
            "title": "Harder, Better, Faster, Stronger",
            "duration": 224,
            "artist": {"name": "Daft Punk"}
        });
        let e = track_entry("dz", &t).unwrap();
        let m = e.meta.expect("meta filled (#833)");
        assert_eq!(m.album, "");
        assert_eq!(m.artist, "Daft Punk");
        assert_eq!(m.duration_secs, Some(224.0));
        assert_eq!(m.external_url, None);
    }

    #[test]
    fn track_entry_sans_id_rejetee() {
        assert!(track_entry("dz", &json!({"title": "x"})).is_none());
    }

    #[test]
    fn track_entry_format_mp3_extrait_833() {
        // the preview is an MP3 excerpt: the codec is known without opening,
        // the stream parameters are not (#833)
        let t = json!({"id": 3135556, "title": "x", "artist": {"name": "y"}});
        let e = track_entry("dz", &t).unwrap();
        assert_eq!(e.format, Some(AudioFormat::CodecOnly { codec: Codec::Mp3 }));
    }

    #[test]
    fn tracks_of_data() {
        let body = json!({"data": [{"id": 1, "title": "a"}, {"id": 2, "title": "b"}]});
        assert_eq!(tracks_of(&body).len(), 2);
        assert!(tracks_of(&json!({"error": {}})).is_empty());
    }

    #[test]
    fn source_kind_serde() {
        let src: Source =
            serde_json::from_str(r#"{"id":"d","name":"Deezer","enabled":true,"kind":"deezer"}"#)
                .unwrap();
        assert!(matches!(src.kind, SourceKind::Deezer));
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"deezer""#), "{s}");
    }

    #[test]
    fn racine_ou_chemin_inconnu() {
        // "" would go through the network in list_sync; we only test error routing
        assert!(list_sync("dz", "nimportequoi").is_err());
    }
}
