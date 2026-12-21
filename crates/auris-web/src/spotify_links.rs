//! Spotify links (#582): `POST /api/spotify/resolve` reads a Spotify link and
//! returns queue tracks. Library copies are used as is; the other tracks keep
//! a `spotify:track:<id>` URI that the sources resolve when it is played.
//! #832: `GET /api/spotify/candidates` lists the copies found for a track,
//! `PUT`/`DELETE /api/spotify/match` keep or forget the one the user chose.

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, MatchCandidate, MatchChoice, Source, SourceKind, Track};
use auris_sources::{spotify_link, spotify_match, spotify_probe};

use crate::{ApiResult, AppState, offload_io};

#[derive(Deserialize)]
struct ResolveBody {
    url: String,
}

#[derive(Serialize)]
struct LinkTracks {
    kind: spotify_link::LinkKind,
    name: String,
    tracks: Vec<Track>,
    /// Browse URI of the same link on the Spotify probe source (30 s
    /// previews), when one is configured and enabled (#872).
    #[serde(skip_serializing_if = "Option::is_none")]
    probe_uri: Option<String>,
    /// Header of the album view (#852): cover, artist (album artists or
    /// playlist owner) and release year, when Spotify gives them.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    year: Option<u32>,
}

impl LinkTracks {
    fn new(
        entity: spotify_link::SpotifyEntity,
        tracks: Vec<Track>,
        probe_uri: Option<String>,
    ) -> Self {
        LinkTracks {
            kind: entity.kind,
            name: entity.name,
            tracks,
            probe_uri,
            cover_url: entity.cover_url,
            artist: entity.artist,
            year: entity.year,
        }
    }
}

/// Browse URI of `link` on the first enabled Spotify probe source (#872):
/// the Search view offers it so the 30 s previews of a pasted link are
/// reachable end to end.
fn probe_browse_uri(sources: &[Source], link: &spotify_link::SpotifyLink) -> Option<String> {
    sources
        .iter()
        .find(|s| s.enabled && matches!(s.kind, SourceKind::SpotifyProbe))
        .map(|s| spotify_probe::browse_uri(&s.id, link))
}

async fn post_resolve(
    State(s): State<AppState>,
    Json(b): Json<ResolveBody>,
) -> ApiResult<Json<LinkTracks>> {
    let link = spotify_link::parse_link(&b.url)
        .ok_or_else(|| AurisError::InvalidUri(format!("lien Spotify non reconnu : {}", b.url)))?;
    let probe_uri = probe_browse_uri(&s.sources.list(), &link);
    let entity = offload_io(move || spotify_link::fetch(&link)).await?;
    let tracks = spotify_match::queue_tracks(&entity, |q| s.library.search(q));
    Ok(Json(LinkTracks::new(entity, tracks, probe_uri)))
}

#[derive(Deserialize)]
struct TrackQuery {
    uri: String,
}

async fn get_candidates(
    State(s): State<AppState>,
    Query(q): Query<TrackQuery>,
) -> ApiResult<Json<Vec<MatchCandidate>>> {
    Ok(Json(spotify_match::candidates(&s.sources, &q.uri).await?))
}

async fn put_match(
    State(s): State<AppState>,
    Json(b): Json<MatchChoice>,
) -> ApiResult<Json<MatchChoice>> {
    spotify_match::remember_choice(&s.sources, &b.uri, &b.chosen)?;
    Ok(Json(MatchChoice {
        uri: b.uri,
        chosen: b.chosen.trim().to_string(),
    }))
}

async fn delete_match(
    State(s): State<AppState>,
    Query(q): Query<TrackQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let removed = spotify_match::forget_choice(&s.sources, &q.uri)?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spotify/resolve", post(post_resolve))
        .route("/api/spotify/candidates", get(get_candidates))
        .route("/api/spotify/match", put(put_match).delete(delete_match))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str, kind: SourceKind, enabled: bool) -> Source {
        Source {
            id: id.into(),
            name: id.into(),
            kind,
            enabled,
        }
    }

    #[test]
    fn resolve_answer_carries_the_album_header_852() {
        let entity = spotify_link::SpotifyEntity {
            kind: spotify_link::LinkKind::Album,
            name: "Scorpion".into(),
            tracks: Vec::new(),
            cover_url: Some("https://i.scdn.co/image/a640".into()),
            artist: Some("Drake".into()),
            year: Some(2018),
        };
        let v = serde_json::to_value(LinkTracks::new(entity, Vec::new(), None)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind": "album", "name": "Scorpion", "tracks": [],
                "cover_url": "https://i.scdn.co/image/a640", "artist": "Drake", "year": 2018})
        );
        // unknown header fields are left out, as probe_uri is
        let bare = spotify_link::SpotifyEntity {
            kind: spotify_link::LinkKind::Playlist,
            name: "Top".into(),
            tracks: Vec::new(),
            cover_url: None,
            artist: None,
            year: None,
        };
        let v = serde_json::to_value(LinkTracks::new(bare, Vec::new(), None)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind": "playlist", "name": "Top", "tracks": []})
        );
    }

    #[test]
    fn probe_browse_uri_si_une_sonde_active_existe_872() {
        let link =
            spotify_link::parse_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M")
                .unwrap();
        let sources = vec![
            source("dz", SourceKind::Deezer, true),
            source("spp", SourceKind::SpotifyProbe, true),
        ];
        assert_eq!(
            probe_browse_uri(&sources, &link).as_deref(),
            Some("src://spp/playlist/37i9dQZF1DXcBWIGoYBM5M")
        );
        // a disabled probe is not offered
        let sources = vec![source("spp", SourceKind::SpotifyProbe, false)];
        assert_eq!(probe_browse_uri(&sources, &link), None);
        // no probe source: nothing to offer
        assert_eq!(probe_browse_uri(&[], &link), None);
        assert_eq!(
            probe_browse_uri(&[source("dz", SourceKind::Deezer, true)], &link),
            None
        );
    }
}
