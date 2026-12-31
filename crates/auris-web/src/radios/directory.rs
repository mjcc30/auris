//! radio-browser.info directory: genres, countries, stations, play by URL.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, MutexExt, PlayerState};

use super::radio_track;
use crate::{ApiResult, AppState};

/// Server of the public radio-browser.info directory (mirror de1).
pub(super) const DIR_BASE: &str = "https://de1.api.radio-browser.info/json";

/// Directory entries exposed to the UI.
#[derive(Debug, Serialize)]
pub struct DirTag {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Serialize)]
pub struct DirCountry {
    pub name: String,
    pub code: String,
    pub count: i64,
}

#[derive(Debug, Serialize)]
pub struct DirStation {
    pub id: String,
    pub name: String,
    pub url: String,
    pub favicon: String,
    pub bitrate: i64,
    pub codec: String,
    pub tags: String,
    pub country: String,
    pub votes: i64,
}

// raw radio-browser API forms (optional fields -> default)
#[derive(Debug, Deserialize)]
struct RawTag {
    name: String,
    #[serde(default)]
    stationcount: i64,
}

#[derive(Debug, Deserialize)]
struct RawCountry {
    name: String,
    #[serde(default)]
    iso_3166_1: String,
    #[serde(default)]
    stationcount: i64,
}

#[derive(Debug, Deserialize)]
struct RawStation {
    #[serde(default)]
    stationuuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    url_resolved: String,
    #[serde(default)]
    favicon: String,
    #[serde(default)]
    bitrate: i64,
    #[serde(default)]
    codec: String,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    votes: i64,
}

/// Memory cache of directory responses: path -> (timestamp, body).
static DIR_CACHE: LazyLock<Mutex<HashMap<String, (i64, String)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Minimal percent-encoding for values in query strings.
pub(super) fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Blocking GET on the directory (to be called via `crate::offload_io`).
fn dir_fetch(path: &str) -> auris_core::Result<String> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!(
            "auris/",
            env!("CARGO_PKG_VERSION"),
            " (radio-browser.info)"
        ))
        .build()
        .map_err(|e| AurisError::other(format!("client radio-browser: {e}")))?;
    let url = format!("{DIR_BASE}{path}");
    let resp = client
        .get(&url)
        .send()
        .map_err(|e| AurisError::other(format!("radio-browser {path}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AurisError::other(format!(
            "radio-browser {path}: HTTP {}",
            resp.status()
        )));
    }
    resp.text()
        .map_err(|e| AurisError::other(format!("radio-browser {path}: {e}")))
}

/// Blocking GET on the directory with memory cache (TTL in seconds).
/// Called from `dir_get` (async, via `offload_io`) or directly in a
/// blocking task (artist radio resolution #78).
pub(super) fn dir_get_sync(path: &str, ttl: i64) -> auris_core::Result<String> {
    if let Some((ts, body)) = DIR_CACHE.lock_or_recover().get(path)
        && now_secs() - *ts < ttl
    {
        return Ok(body.clone());
    }
    let body = dir_fetch(path)?;
    DIR_CACHE
        .lock_or_recover()
        .insert(path.to_string(), (now_secs(), body.clone()));
    Ok(body)
}

/// GET on the directory with memory cache (TTL in seconds).
pub(super) async fn dir_get(path: &str, ttl: i64) -> ApiResult<String> {
    let p = path.to_string();
    crate::offload_io(move || dir_get_sync(&p, ttl)).await
}

/// `GET /api/radios/dir/genres` — tags sorted by station count.
pub async fn get_dir_genres() -> ApiResult<Json<Vec<DirTag>>> {
    let body = dir_get("/tags?order=stationcount&reverse=true&limit=150", 900).await?;
    let raw: Vec<RawTag> = serde_json::from_str(&body)
        .map_err(|e| AurisError::other(format!("radio-browser tags: {e}")))?;
    Ok(Json(
        raw.into_iter()
            .filter(|t| !t.name.trim().is_empty())
            .map(|t| DirTag {
                name: t.name,
                count: t.stationcount,
            })
            .collect(),
    ))
}

/// `GET /api/radios/dir/countries` — countries sorted by station count.
pub async fn get_dir_countries() -> ApiResult<Json<Vec<DirCountry>>> {
    let body = dir_get("/countries?order=stationcount&reverse=true&limit=250", 900).await?;
    let raw: Vec<RawCountry> = serde_json::from_str(&body)
        .map_err(|e| AurisError::other(format!("radio-browser countries: {e}")))?;
    Ok(Json(
        raw.into_iter()
            .filter(|c| !c.iso_3166_1.trim().is_empty())
            .map(|c| DirCountry {
                name: c.name,
                code: c.iso_3166_1,
                count: c.stationcount,
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
pub struct DirStationsQuery {
    kind: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    limit: Option<i64>,
}

/// `GET /api/radios/dir/stations?kind=top|popular|genre|country|search&value=…&limit=…`
pub async fn get_dir_stations(
    Query(q): Query<DirStationsQuery>,
) -> ApiResult<Json<Vec<DirStation>>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let v = q.value.trim();
    let path = match q.kind.as_str() {
        "top" => format!("/stations/topvote/{limit}?hidebroken=true&order=votes&reverse=true"),
        "popular" => {
            format!("/stations/search?hidebroken=true&order=clickcount&reverse=true&limit={limit}")
        }
        "genre" => {
            if v.is_empty() {
                return Err(AurisError::InvalidUri("value (genre) requis".into()).into());
            }
            format!(
                "/stations/bytagexact/{}?hidebroken=true&order=clickcount&reverse=true&limit={limit}",
                pct(v)
            )
        }
        "country" => {
            if v.is_empty() {
                return Err(AurisError::InvalidUri("value (code pays) requis".into()).into());
            }
            format!(
                "/stations/search?countrycode={}&hidebroken=true&order=clickcount&reverse=true&limit={limit}",
                pct(v)
            )
        }
        "search" => {
            if v.is_empty() {
                return Err(AurisError::InvalidUri("value (recherche) requis".into()).into());
            }
            format!(
                "/stations/search?name={}&hidebroken=true&order=clickcount&reverse=true&limit={limit}",
                pct(v)
            )
        }
        other => {
            return Err(AurisError::InvalidUri(format!(
                "kind inconnu (top|popular|genre|country|search) : {other}"
            ))
            .into());
        }
    };
    let body = dir_get(&path, 300).await?;
    Ok(Json(parse_stations(&body)?))
}

/// Turns raw radio-browser JSON into usable stations.
pub(super) fn parse_stations(body: &str) -> auris_core::Result<Vec<DirStation>> {
    let raw: Vec<RawStation> = serde_json::from_str(body)
        .map_err(|e| AurisError::other(format!("radio-browser stations: {e}")))?;
    Ok(raw
        .into_iter()
        .filter_map(|s| {
            let url = if s.url_resolved.trim().is_empty() {
                s.url
            } else {
                s.url_resolved
            };
            if s.name.trim().is_empty() || url.trim().is_empty() {
                return None;
            }
            Some(DirStation {
                id: s.stationuuid,
                name: s.name,
                url,
                favicon: s.favicon,
                bitrate: s.bitrate,
                codec: s.codec,
                tags: s.tags,
                country: s.country,
                votes: s.votes,
            })
        })
        .collect())
}

#[derive(Debug, Deserialize)]
pub struct PlayUrlBody {
    pub name: String,
    pub url: String,
}

/// `POST /api/radios/play-url` — directly plays a stream URL (directory…).
pub async fn post_play_url(
    State(s): State<AppState>,
    Json(b): Json<PlayUrlBody>,
) -> ApiResult<Json<PlayerState>> {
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
    let t = radio_track(&name, &url);
    s.engine.play_queue(vec![t], 0);
    Ok(Json(s.engine.state()))
}
