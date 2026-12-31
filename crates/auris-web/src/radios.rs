//! Web radios: favorites persisted (`<data-dir>/radios.json`), radios built into
//! Auris and `kind = "radio"` sources from the config, + direct playback.
//!
//! Radio playback goes through the stream's HTTP URI: `SourcesManager`
//! automatically switches to the live stream player when there is no
//! `Content-Length` (see `auris_sources::live`), and the engine marks the track
//! `is_live` (unknown duration, infinite playback, ICY `StreamTitle` metadata).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use axum::{
    Json, Router,
    extract::{Path as AxumPath, State},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, PlayerState, RadioEntry, RadioOrigin, SourceKind, Track, json_store};

use crate::{ApiResult, AppState};

mod artist;
mod directory;

pub use artist::*;
pub use directory::*;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/radios", get(get_radios).post(post_radio))
        .route("/api/radios/dir/genres", get(get_dir_genres))
        .route("/api/radios/dir/countries", get(get_dir_countries))
        .route("/api/radios/dir/stations", get(get_dir_stations))
        .route("/api/radios/selection", get(get_selection))
        .route("/api/radios/artist", get(get_artist_radio))
        .route("/api/radios/artist-radio", post(post_artist_radio))
        .route("/api/radios/play-url", post(post_play_url))
        .route("/api/radios/{id}", delete(delete_radio))
        .route("/api/radios/{id}/play", post(post_radio_play))
}

/// Radios shipped with Auris: (id, name, stream URL).
pub const BUILTIN: &[(&str, &str, &str)] = &[
    ("fip", "FIP", "https://icecast.radiofrance.fr/fip-hifi.aac"),
    (
        "france-inter",
        "France Inter",
        "https://icecast.radiofrance.fr/franceinter-hifi.aac",
    ),
    (
        "france-musique",
        "France Musique",
        "https://icecast.radiofrance.fr/francemusique-hifi.aac",
    ),
    (
        "radio-paradise",
        "Radio Paradise (MP3 128)",
        "https://stream.radioparadise.com/mp3-128",
    ),
    (
        "bbc-radio-3",
        "BBC Radio 3",
        "https://stream.live.vc.bbcmedia.co.uk/bbc_radio_three",
    ),
    (
        "somafm-groove-salad",
        "SomaFM Groove Salad",
        "https://ice1.somafm.com/groovesalad-128-mp3",
    ),
];

/// Response of `GET /api/radios`.
#[derive(Debug, Serialize, Deserialize)]
pub struct RadioList {
    pub favorites: Vec<RadioEntry>,
    pub builtin: Vec<RadioEntry>,
    pub sources: Vec<RadioEntry>,
}

/// Favorites persistence file (`<data-dir>/radios.json`).
#[derive(Debug, Default, Serialize, Deserialize)]
struct FavoritesFile {
    #[serde(default)]
    radios: Vec<RadioEntry>,
}

fn favorites_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("radios.json")
}

fn load_favorites(data_dir: &Path) -> auris_core::Result<Vec<RadioEntry>> {
    json_store::load::<FavoritesFile>(&favorites_path(data_dir)).map(|f| f.radios)
}

fn save_favorites(data_dir: &Path, radios: &[RadioEntry]) -> auris_core::Result<()> {
    let f = FavoritesFile {
        radios: radios.to_vec(),
    };
    json_store::save(&favorites_path(data_dir), &f)
}

/// Lists all radios: favorites + built-in + radio sources from the config.
pub fn list_radios(s: &AppState) -> RadioList {
    // an unreadable file is logged by the load; the other radios stay listed
    let favorites = load_favorites(&s.data_dir).unwrap_or_default();
    let builtin = BUILTIN
        .iter()
        .map(|(id, name, url)| RadioEntry {
            id: format!("builtin-{id}"),
            name: name.to_string(),
            url: url.to_string(),
            origin: RadioOrigin::Builtin,
        })
        .collect();
    let sources = s
        .sources
        .list()
        .into_iter()
        .filter_map(|src| {
            if let SourceKind::Radio { url } = &src.kind {
                Some(RadioEntry {
                    id: format!("src-{}", src.id),
                    name: src.name.clone(),
                    url: url.clone(),
                    origin: RadioOrigin::Source,
                })
            } else {
                None
            }
        })
        .collect();
    RadioList {
        favorites,
        builtin,
        sources,
    }
}

fn find_radio(s: &AppState, id: &str) -> Option<RadioEntry> {
    let l = list_radios(s);
    l.favorites
        .iter()
        .chain(&l.builtin)
        .chain(&l.sources)
        .find(|r| r.id == id)
        .cloned()
}

pub async fn get_radios(State(s): State<AppState>) -> Json<RadioList> {
    Json(list_radios(&s))
}

#[derive(Debug, Deserialize)]
pub struct NewRadio {
    pub name: String,
    pub url: String,
}

pub async fn post_radio(
    State(s): State<AppState>,
    Json(b): Json<NewRadio>,
) -> ApiResult<Json<RadioList>> {
    let name = b.name.trim().to_string();
    let url = b.url.trim().to_string();
    if name.is_empty() {
        return Err(AurisError::InvalidUri("nom de la radio requis".into()).into());
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(
            AurisError::InvalidUri(format!("URL invalide (http(s) attendu) : {url}")).into(),
        );
    }
    let mut favs = load_favorites(&s.data_dir)?;
    if favs.iter().any(|r| r.url == url) {
        return Err(AurisError::other("radio déjà dans les favoris").into());
    }
    // deterministic id derived from the URL (duplicate URLs are rejected above)
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    favs.push(RadioEntry {
        id: format!("fav-{:016x}", h.finish()),
        name,
        url,
        origin: RadioOrigin::Favorite,
    });
    save_favorites(&s.data_dir, &favs)?;
    Ok(Json(list_radios(&s)))
}

pub async fn delete_radio(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<RadioList>> {
    let mut favs = load_favorites(&s.data_dir)?;
    let before = favs.len();
    favs.retain(|r| r.id != id);
    if favs.len() == before {
        return Err(
            AurisError::other(format!("radio introuvable parmi les favoris : {id}")).into(),
        );
    }
    save_favorites(&s.data_dir, &favs)?;
    Ok(Json(list_radios(&s)))
}

/// Builds the "radio" track for a stream URL (no library upsert).
fn radio_track(name: &str, url: &str) -> Track {
    let source_id = auris_sources::parse_src_uri(url)
        .map(|(id, _)| id)
        .unwrap_or_else(|| "radio".to_string());
    let mut t = Track::new(url.to_string(), source_id);
    t.title = name.to_string();
    t.artist = "Radio web".into();
    t.album = name.to_string();
    t.album_artist = "Radio web".into();
    t.finalize_keys();
    t
}

/// Starts playing a radio (replaces the queue with this single track).
pub async fn post_radio_play(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<PlayerState>> {
    let r = find_radio(&s, &id)
        .ok_or_else(|| AurisError::other(format!("radio introuvable : {id}")))?;
    let t = radio_track(&r.name, &r.url);
    s.engine.play_queue(vec![t], 0);
    Ok(Json(s.engine.state()))
}
