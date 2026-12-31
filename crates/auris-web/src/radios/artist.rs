//! Editorial selection and artist radio (#78).

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use auris_core::{AurisError, MutexExt, PlayerState, Track};

use super::directory::{DIR_BASE, DirStation, dir_get, dir_get_sync, parse_stations, pct};
use super::radio_track;
use crate::mix::split_genres;
use crate::{ApiResult, AppState, artistinfo, lastfm};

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
    let mut seen: HashSet<String> = HashSet::new();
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

/// Genres kept for one artist, which is also the number of directory calls made
/// to find a radio for them, and the radios a genre must give.
const MAX_GENRES: usize = 8;
const MIN_STATIONS: usize = 3;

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

/// Genres of the artist's tracks in the library, the most frequent first. The
/// track artist decides; the album artist only when no track of that artist
/// has a genre.
fn library_genres(tracks: &[Track], name: &str) -> Vec<String> {
    let want = name.trim().to_lowercase();
    let genres_of = |credit: fn(&Track) -> &str| {
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for t in tracks.iter().filter(|t| credit(t).to_lowercase() == want) {
            for genre in split_genres(t.genre.as_deref()) {
                *count.entry(genre).or_default() += 1;
            }
        }
        let mut ranked: Vec<(String, usize)> = count.into_iter().collect();
        ranked.sort_by_key(|(_, n)| Reverse(*n));
        ranked.truncate(MAX_GENRES);
        ranked.into_iter().map(|(genre, _)| genre).collect()
    };
    let own: Vec<String> = genres_of(|t| &t.artist);
    if own.is_empty() {
        genres_of(|t| &t.album_artist)
    } else {
        own
    }
}

/// Tags of the artist that a MusicBrainz search found, the most voted first.
fn artist_tags(search: &Value, name: &str) -> Vec<String> {
    let Some((id, _)) = artistinfo::pick_artist(search, name) else {
        return Vec::new();
    };
    let mut tags: Vec<(String, i64)> = search["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["id"] == id.as_str())
        .flat_map(|a| a["tags"].as_array().into_iter().flatten())
        .filter_map(|t| {
            let tag = t["name"].as_str()?.trim().to_lowercase();
            Some((tag, t["count"].as_i64().unwrap_or(0)))
        })
        .filter(|(tag, _)| !tag.is_empty())
        .collect();
    tags.sort_by_key(|(_, votes)| Reverse(*votes));
    tags.truncate(MAX_GENRES);
    tags.into_iter().map(|(tag, _)| tag).collect()
}

/// The parts of a genre such as `rap/hip hop`. The directory writes R&B `rnb`.
fn genre_parts(genre: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for part in genre.split(['/', ',', '|', '\n', '\r']) {
        let part = part.replace('&', " & ");
        let words: Vec<&str> = part.split_whitespace().collect();
        let part = format!(" {} ", words.join(" ")).replace(" r & b ", " rnb ");
        parts.extend(part.split('&').map(|p| p.trim().to_string()));
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// The tags to look for in the directory (#1132): the genres as they are, then
/// their parts, then the parts without their first words, the longest first
/// (`speed metal` -> `metal`).
fn directory_tags(genres: Vec<String>) -> Vec<String> {
    let parts: Vec<String> = genres.iter().flat_map(|g| genre_parts(g)).collect();
    let mut wider: Vec<String> = parts
        .iter()
        .flat_map(|p| p.match_indices(' ').map(|(i, _)| p[i + 1..].to_string()))
        .collect();
    wider.sort_by_key(|tag| Reverse(tag.matches(' ').count()));
    let mut seen = HashSet::new();
    genres
        .into_iter()
        .chain(parts)
        .chain(wider)
        .filter(|tag| seen.insert(tag.clone()))
        .take(MAX_GENRES)
        .collect()
}

/// The radios of a genre, from the directory. Blocking.
fn genre_stations(s: &AppState, genre: &str) -> auris_core::Result<Vec<DirStation>> {
    let path = format!(
        "/stations/bytagexact/{}?hidebroken=true&order=votes&reverse=true&limit=12",
        pct(genre)
    );
    let body = match &s.ext_http {
        // replaced in the tests
        Some(get) => get(&format!("{DIR_BASE}{path}"))
            .map_err(|status| AurisError::other(format!("radio-browser {path}: {status:?}")))?,
        None => dir_get_sync(&path, 300)?,
    };
    parse_stations(&body)
}

/// The first genre with enough radios. `genres` runs on the blocking thread
/// too, as it may read the whole library. `Err`: a directory call failed and no
/// genre gave a radio; the second failure ends the search, as each one may last
/// until its timeout.
async fn first_radio(
    s: &AppState,
    name: &str,
    genres: impl FnOnce(&AppState) -> Vec<String> + Send + 'static,
) -> Result<Option<ArtistRadio>, String> {
    let (state, artist) = (s.clone(), name.to_string());
    crate::offload_io(move || {
        let mut failure = None;
        for tag in directory_tags(genres(&state)) {
            match genre_stations(&state, &tag) {
                Ok(stations) if stations.len() >= MIN_STATIONS => {
                    return Ok(Some(ArtistRadio {
                        artist,
                        tag,
                        stations,
                    }));
                }
                Ok(_) => {}
                Err(e) if failure.is_some() => return Err(e),
                Err(e) => failure = Some(e),
            }
        }
        failure.map_or(Ok(None), Err)
    })
    .await
    .map_err(|e| {
        tracing::warn!("artist radio {name:?}: {e}");
        "L'annuaire des radios ne répond pas, réessayez dans un moment.".to_string()
    })
}

/// Web radios of an artist's genre (radio-browser, sorted by votes). The genre
/// comes from the library; MusicBrainz is asked only when the library has no
/// genre with enough radios (#1132). `Err`: a sentence for the page.
async fn resolve_artist_radio(s: &AppState, name: &str) -> Result<ArtistRadio, String> {
    let none = || format!("Aucune radio trouvée pour l'artiste « {name} ».");
    let wanted = name.to_string();
    let own = move |s: &AppState| library_genres(&s.library.shared_tracks(), &wanted);
    if let Some(radio) = first_radio(s, name, own).await? {
        return Ok(radio);
    }
    if !lastfm::mb_enabled(s) {
        return Err(none());
    }
    let mb = lastfm::mb_cache(s);
    let key = name.trim().to_lowercase();
    let kept = mb.radio_genres.lock_or_recover().get(&key).cloned();
    let genres = match kept {
        Some(genre) => vec![genre],
        None => {
            let search = mb.client.artist_search(name).await.map_err(|e| {
                tracing::warn!("artist radio {name:?}: {e}");
                format!(
                    "MusicBrainz n'a pas donné le genre de « {name} », réessayez dans un moment."
                )
            })?;
            artist_tags(&search, name)
        }
    };
    let radio = first_radio(s, name, move |_| genres)
        .await?
        .ok_or_else(none)?;
    mb.radio_genres
        .lock_or_recover()
        .insert(key, radio.tag.clone());
    Ok(radio)
}

/// A refusal shown as it is by the page: no error prefix, no detail.
type Refusal = (StatusCode, Json<Value>);

fn refusal(sentence: String) -> Refusal {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": sentence })))
}

/// `GET /api/radios/artist?name=…` — stations of the artist's genre (#78).
pub async fn get_artist_radio(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<ArtistRadio>, Refusal> {
    let name = q.get("name").cloned().unwrap_or_default();
    let radio = resolve_artist_radio(&s, &name).await.map_err(refusal)?;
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
) -> Result<Json<ArtistRadioPlayed>, Refusal> {
    let name = b.name.trim().to_string();
    if name.is_empty() {
        return Err(refusal(
            AurisError::InvalidUri("name requis".into()).to_string(),
        ));
    }
    let radio = resolve_artist_radio(&s, &name).await.map_err(refusal)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artist_tags_ignore_the_other_artists_of_the_answer_1132() {
        let search = json!({"artists": [
            {"id": "1", "name": "Nirvana Tribute", "tags": [{"name": "polka", "count": 90}]},
            {"id": "2", "name": "Nirvana", "tags": [
                {"name": "rock", "count": 3},
                {"name": "Grunge", "count": 20},
            ]},
            {"id": "3", "name": "Nirvana", "tags": [{"name": "psychedelic", "count": 50}]},
        ]});
        assert_eq!(artist_tags(&search, "nirvana"), ["grunge", "rock"]);
    }

    #[test]
    fn a_tag_is_asked_once_and_line_breaks_separate_genres_1132() {
        let tags = |genres: &[&str]| directory_tags(genres.iter().map(|g| g.to_string()).collect());
        assert_eq!(
            tags(&["rap/hip hop", "hip hop/rap"]),
            ["rap/hip hop", "hip hop/rap", "rap", "hip hop", "hop"]
        );
        assert_eq!(
            tags(&["zeuhl\r\nr&b & soul"])[1..],
            ["zeuhl", "rnb", "soul"]
        );
        assert_eq!(tags(&["/ & |"]), ["/ & |"]);
        assert!(tags(&[]).is_empty());
    }
}
