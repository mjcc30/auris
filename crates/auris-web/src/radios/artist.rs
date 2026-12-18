//! Editorial selection and artist radio (#78).

use std::collections::HashMap;
use std::time::Duration;

use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, PlayerState, Track};

use super::directory::{DirStation, dir_get, dir_get_sync, parse_stations, pct};
use super::radio_track;
use crate::{ApiResult, AppState};

/// Editorial selection section: a genre and its best radios.
#[derive(Debug, Serialize)]
pub struct DirSection {
    pub name: String,
    pub stations: Vec<DirStation>,
}

/// Featured genres in the "Auris Selection" (editorial tile, #78).
const SELECTION_TAGS: &[&str] = &[
    "jazz",
    "classical",
    "rock",
    "news",
    "france",
    "world",
    "ambient",
    "electronic",
];

/// `GET /api/radios/selection` — editorial picks per genre, sorted by
/// radio-browser votes, deduplicated across sections. The per-tag directory
/// calls are fetched concurrently: sequentially they stacked up to several
/// seconds of radio-browser.info latency (#248).
pub async fn get_selection() -> ApiResult<Json<Vec<DirSection>>> {
    let fetches: Vec<_> = SELECTION_TAGS
        .iter()
        .map(|tag| {
            let path = format!(
                "/stations/bytagexact/{}?hidebroken=true&order=votes&reverse=true&limit=8",
                pct(tag)
            );
            async move { (*tag, dir_get(&path, 1800).await) }
        })
        .collect();
    let fetched = futures_util::future::join_all(fetches).await;
    let mut out: Vec<DirSection> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (tag, body) in fetched {
        let body = body?;
        let mut stations = parse_stations(&body)?;
        stations.retain(|st| seen.insert(st.url.clone()));
        if !stations.is_empty() {
            out.push(DirSection {
                name: tag.to_string(),
                stations,
            });
        }
    }
    Ok(Json(out))
}

/// MusicBrainz API base (artist tags, no key).
const MB_BASE: &str = "https://musicbrainz.org/ws/2";

/// Blocking GET on MusicBrainz (User-Agent mandatory on the MB side).
fn mb_fetch(path: &str) -> auris_core::Result<String> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!(
            "auris/",
            env!("CARGO_PKG_VERSION"),
            " (https://auris.audio)"
        ))
        .build()
        .map_err(|e| AurisError::other(format!("client musicbrainz: {e}")))?;
    let url = format!("{MB_BASE}{path}");
    let resp = client
        .get(&url)
        .send()
        .map_err(|e| AurisError::other(format!("musicbrainz {path}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AurisError::other(format!(
            "musicbrainz {path}: HTTP {}",
            resp.status()
        )));
    }
    resp.text()
        .map_err(|e| AurisError::other(format!("musicbrainz {path}: {e}")))
}

#[derive(Debug, Deserialize)]
struct MbTag {
    name: String,
    #[serde(default)]
    count: i64,
}

#[derive(Debug, Deserialize)]
struct MbArtist {
    #[serde(default)]
    tags: Vec<MbTag>,
}

#[derive(Debug, Deserialize)]
struct MbSearch {
    #[serde(default)]
    artists: Vec<MbArtist>,
}

/// Response of `GET /api/radios/artist?name=…`: selected genre + radios of that genre.
#[derive(Debug, Serialize)]
pub struct ArtistRadio {
    pub artist: String,
    pub tag: String,
    pub stations: Vec<DirStation>,
}

/// Response of `POST /api/radios/artist-radio`: the radio is started.
#[derive(Debug, Serialize)]
pub struct ArtistRadioPlayed {
    pub artist: String,
    pub tag: String,
    pub count: i64,
    pub state: PlayerState,
}

/// Resolves an artist to a music genre (MusicBrainz tags) then to
/// web radios of that genre (radio-browser, sorted by votes). Blocking: call
/// via `crate::offload_io`.
fn resolve_artist_radio(name: &str) -> auris_core::Result<ArtistRadio> {
    let q = format!(
        "/artist/?query=artist:%22{}%22&fmt=json&limit=3&inc=tags",
        pct(name)
    );
    let body = mb_fetch(&q)?;
    let parsed: MbSearch = serde_json::from_str(&body)
        .map_err(|e| AurisError::other(format!("musicbrainz artist: {e}")))?;
    // artist tags, sorted by relevance (MB count), lowercase
    let mut tags: Vec<(String, i64)> = parsed
        .artists
        .iter()
        .flat_map(|a| a.tags.iter())
        .map(|t| (t.name.trim().to_lowercase(), t.count))
        .filter(|(n, _)| !n.is_empty())
        .collect();
    tags.sort_by_key(|a| std::cmp::Reverse(a.1));
    let mut seen = std::collections::HashSet::new();
    tags.retain(|(n, _)| seen.insert(n.clone()));
    tags.truncate(8);
    // first tag with enough radios in the directory
    for (tag, _) in &tags {
        let path = format!(
            "/stations/bytagexact/{}?hidebroken=true&order=votes&reverse=true&limit=12",
            pct(tag)
        );
        if let Ok(body) = dir_get_sync(&path, 300)
            && let Ok(stations) = parse_stations(&body)
            && stations.len() >= 3
        {
            return Ok(ArtistRadio {
                artist: name.to_string(),
                tag: tag.clone(),
                stations,
            });
        }
    }
    Err(AurisError::other(format!(
        "aucune radio trouvée pour l'artiste « {name} »"
    )))
}

/// `GET /api/radios/artist?name=…` — stations of the artist's genre (#78).
pub async fn get_artist_radio(
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<ArtistRadio>> {
    let name = q.get("name").cloned().unwrap_or_default();
    let n = name.clone();
    let radio = crate::offload_io(move || resolve_artist_radio(&n)).await?;
    Ok(Json(radio))
}

#[derive(Debug, Deserialize)]
pub struct ArtistRadioBody {
    pub name: String,
}

/// `POST /api/radios/artist-radio {"name": "…"}` — starts a contextual radio
/// : the queue becomes the best radios of the artist's genre (#78).
pub async fn post_artist_radio(
    State(s): State<AppState>,
    Json(b): Json<ArtistRadioBody>,
) -> ApiResult<Json<ArtistRadioPlayed>> {
    let name = b.name.trim().to_string();
    if name.is_empty() {
        return Err(AurisError::InvalidUri("name requis".into()).into());
    }
    let n = name.clone();
    let radio = crate::offload_io(move || resolve_artist_radio(&n)).await?;
    let count = radio.stations.len() as i64;
    let tracks: Vec<Track> = radio
        .stations
        .iter()
        .take(8)
        .map(|st| radio_track(&st.name, &st.url))
        .collect();
    s.engine.play_queue(tracks, 0);
    Ok(Json(ArtistRadioPlayed {
        artist: radio.artist,
        tag: radio.tag,
        count,
        state: s.engine.state(),
    }))
}
