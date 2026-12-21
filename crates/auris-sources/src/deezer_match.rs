//! Full-length Deezer tracks (#666): a Deezer track is looked up on the
//! streaming sources with the Spotify matching engine (title, artists,
//! duration, see `spotify_match`); its 30 s preview plays when no reliable
//! copy is found. The Deezer catalog stays the source of the metadata.

use auris_core::{AurisError, Result};
use serde_json::Value;

use crate::SourcesManager;
use crate::spotify_link::SpotifyTrack;

/// Deezer track id of a source path `track/<id>`.
pub(crate) fn track_id(path: &str) -> Option<&str> {
    path.trim_matches('/')
        .strip_prefix("track/")
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// The track a Deezer `/track/<id>` answer describes, as the matching engine
/// wants it: every contributor counts as an artist.
pub(crate) fn wanted(uri: &str, t: &Value) -> Option<SpotifyTrack> {
    let name = |v: &Value| v.get("name").and_then(Value::as_str).map(str::to_string);
    let mut artists: Vec<String> = t
        .get("contributors")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(name).collect())
        .unwrap_or_default();
    if artists.is_empty() {
        artists.extend(t.get("artist").and_then(name));
    }
    Some(SpotifyTrack {
        title: t.get("title")?.as_str()?.to_string(),
        artists,
        album: t
            .get("album")
            .and_then(|a| a.get("title"))
            .and_then(Value::as_str)
            .map(str::to_string),
        duration_ms: t.get("duration").and_then(Value::as_u64).unwrap_or(0) * 1000,
        uri: uri.to_string(),
        year: t
            .get("release_date")
            .and_then(Value::as_str)
            .and_then(|d| d.get(..4)?.parse().ok()),
        audio_preview_url: None,
        cover_url: None,
    })
}

/// URI of a full-length copy of the Deezer track `uri` (id `id`): the one
/// found earlier in this process, else a search of the sources.
pub(crate) async fn full_copy(manager: &SourcesManager, uri: &str, id: &str) -> Result<String> {
    let id = id.to_string();
    let want = async {
        let body = tokio::task::spawn_blocking(move || crate::deezer::track_json(&id))
            .await
            .map_err(|e| AurisError::other(format!("deezer (join): {e}")))??;
        wanted(uri, &body)
            .ok_or_else(|| AurisError::other(format!("deezer: titre sans nom : {uri}")))
    };
    crate::spotify_match::found_copy(manager, uri, want).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const URI: &str = "src://dz/track/3135556";

    #[test]
    fn a_track_path_gives_its_id_666() {
        assert_eq!(track_id("track/3135556"), Some("3135556"));
        assert_eq!(track_id("/track/3135556/"), Some("3135556"));
        assert_eq!(track_id("album/302127"), None);
        assert_eq!(track_id("track/"), None);
        assert_eq!(track_id("track/12a"), None);
    }

    #[test]
    fn the_deezer_answer_names_the_wanted_track_666() {
        // shape of GET api.deezer.com/track/<id>
        let t = json!({
            "id": 3135556,
            "title": "Harder, Better, Faster, Stronger",
            "duration": 224,
            "release_date": "2005-01-24",
            "artist": {"name": "Daft Punk"},
            "contributors": [{"name": "Daft Punk"}, {"name": "Guest"}],
            "album": {"title": "Discovery"},
            "preview": "https://cdnt-preview.dzcdn.net/x.mp3"
        });
        let w = wanted(URI, &t).unwrap();
        assert_eq!(w.title, "Harder, Better, Faster, Stronger");
        assert_eq!(w.artists, ["Daft Punk", "Guest"]);
        assert_eq!(w.album.as_deref(), Some("Discovery"));
        assert_eq!(w.duration_ms, 224_000);
        assert_eq!(w.year, Some(2005));
        assert_eq!(w.uri, URI);
    }

    #[test]
    fn without_contributors_the_main_artist_counts_666() {
        let t = json!({"title": "One More Time", "artist": {"name": "Daft Punk"}});
        let w = wanted(URI, &t).unwrap();
        assert_eq!(w.artists, ["Daft Punk"]);
        assert_eq!((w.duration_ms, w.year, w.album), (0, None, None));
        assert!(wanted(URI, &json!({"artist": {"name": "x"}})).is_none());
    }
}
