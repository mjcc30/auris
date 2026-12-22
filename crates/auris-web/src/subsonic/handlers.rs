//! Request handler: authentication, parameter merging and method dispatch
//! for every `/rest/{method}` call (#79 + #103).

use std::collections::HashMap;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use super::{
    SUBSONIC_VERSION,
    albums::album_list,
    auth::credentials_ok,
    playlists,
    reply::{fail, ok},
    serialize::{album_json, artist_json, child},
    stars::{self, Stars},
    util::{get_usize, param, parse_range, urldecode},
};
use crate::{AppState, stream_track_bytes};

pub(super) async fn handle(
    State(s): State<AppState>,
    Path(method): Path<String>,
    Query(mut pairs): Query<Vec<(String, String)>>,
    http_method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // merge query string + form-urlencoded body (POST)
    if http_method == Method::POST {
        let ct = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if ct.starts_with("application/x-www-form-urlencoded") {
            for pair in String::from_utf8_lossy(&body).split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    pairs.push((urldecode(k), urldecode(v)));
                }
            }
        }
    }
    // single-value view (the last value wins); `pairs` keeps the repeated ones
    let params: HashMap<String, String> = pairs.iter().cloned().collect();
    // `/rest/ping.view` -> method "ping"
    let method = method.split('.').next().unwrap_or("").to_string();
    if param(&params, "f").map(|f| f != "json").unwrap_or(false) {
        return fail(0, "seul f=json est supporté");
    }
    // auth (#103): configured access token -> must be presented (p/t/access_token
    // or Bearer), otherwise the API is open like the rest of the server (#97)
    if let Some(want) = crate::auth::configured_token(&s) {
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        if !credentials_ok(&params, bearer, &want) {
            return fail(40, "token d'accès requis (p=… ou t=…&s=… ou Bearer)");
        }
    }
    let lib = s.library.clone();
    match method.as_str() {
        "ping" => ok(json!({})),
        "getLicense" => ok(json!({ "license": { "valid": true, "email": "auris@localhost" } })),
        "getMusicFolders" => ok(json!({
            "musicFolders": { "musicFolder": [ { "id": 0, "name": "Bibliothèque" } ] }
        })),
        "getScanStatus" => {
            let st = lib.scan_status();
            ok(json!({
                "scanStatus": { "scanning": st.running, "count": lib.track_count() }
            }))
        }
        "getGenres" => {
            let genres: Vec<Value> = lib
                .genres()
                .iter()
                .map(|g| json!({ "value": g.name, "albumCount": g.album_count, "songCount": g.track_count }))
                .collect();
            ok(json!({ "genres": { "genre": genres } }))
        }
        "getArtists" => {
            let stars = Stars::load(&lib);
            let artists = lib.artists();
            let mut by_index: HashMap<String, Vec<Value>> = HashMap::new();
            for a in &artists {
                let c = a
                    .name
                    .trim_start()
                    .chars()
                    .next()
                    .map(|c| c.to_ascii_uppercase().to_string())
                    .unwrap_or_else(|| "#".into());
                let key = if c
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_alphabetic())
                    .unwrap_or(false)
                {
                    c
                } else {
                    "#".into()
                };
                by_index
                    .entry(key)
                    .or_default()
                    .push(artist_json(a, None, &stars));
            }
            let mut index: Vec<Value> = by_index
                .into_iter()
                .map(|(name, artist)| json!({ "name": name, "artist": artist }))
                .collect();
            index.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            ok(json!({ "artists": { "ignoredArticles": "", "index": index } }))
        }
        "getArtist" => {
            let Some(id) = param(&params, "id") else {
                return fail(10, "paramètre id requis");
            };
            let Some((a, albums)) = lib.artist(id) else {
                return fail(30, "artiste introuvable");
            };
            let stars = Stars::load(&lib);
            let albums: Vec<Value> = albums.iter().map(|a| album_json(a, None, &stars)).collect();
            ok(json!({ "artist": artist_json(&a, Some(albums), &stars) }))
        }
        "getAlbumList" | "getAlbumList2" => album_list(&s, &params),
        "getAlbum" => {
            let Some(id) = param(&params, "id") else {
                return fail(10, "paramètre id requis");
            };
            let Some((a, tracks)) = lib.album(id) else {
                return fail(30, "album introuvable");
            };
            let stars = Stars::load(&lib);
            let mut songs: Vec<Value> = tracks.iter().map(|t| child(t, &stars)).collect();
            songs.sort_by_key(|c| {
                (
                    c["discNumber"].as_u64().unwrap_or(1),
                    c["track"].as_u64().unwrap_or(0),
                )
            });
            ok(json!({ "album": album_json(&a, Some(songs), &stars) }))
        }
        "getSong" => {
            let Some(id) = param(&params, "id") else {
                return fail(10, "paramètre id requis");
            };
            let Some(t) = lib.track(id) else {
                return fail(30, "piste introuvable");
            };
            let stars = Stars::load(&lib);
            ok(json!({ "song": child(&t, &stars) }))
        }
        "search3" => {
            let stars = Stars::load(&lib);
            let q = param(&params, "query").unwrap_or("");
            let res = lib.search_grouped(q, None);
            let ac = get_usize(&params, "artistCount", 20);
            let alc = get_usize(&params, "albumCount", 20);
            let sc = get_usize(&params, "songCount", 50);
            ok(json!({
                "searchResult3": {
                    "artist": res.artists.items.into_iter().take(ac).map(|a| artist_json(&a, None, &stars)).collect::<Vec<_>>(),
                    "album": res.albums.items.into_iter().take(alc).map(|a| album_json(&a, None, &stars)).collect::<Vec<_>>(),
                    "song": res.tracks.items.into_iter().take(sc).map(|t| child(&t, &stars)).collect::<Vec<_>>(),
                }
            }))
        }
        "getSongsByGenre" => {
            let stars = Stars::load(&lib);
            let genre = param(&params, "genre").unwrap_or("");
            let offset = get_usize(&params, "offset", 0);
            let count = get_usize(&params, "count", 50);
            let tracks = lib.tracks_filtered(Some(genre), None);
            let songs: Vec<Value> = tracks
                .into_iter()
                .skip(offset)
                .take(count)
                .map(|t| child(&t, &stars))
                .collect();
            ok(json!({ "songsByGenre": { "song": songs } }))
        }
        "getPlaylists" => playlists::list(&lib),
        "getPlaylist" => playlists::get(&lib, &params),
        "createPlaylist" => playlists::create(&lib, &params, &pairs),
        "updatePlaylist" => playlists::update(&lib, &params, &pairs),
        "deletePlaylist" => playlists::delete(&lib, &params),
        "getNowPlaying" => ok(json!({ "nowPlaying": { "entry": [] } })),
        // --- write #103 ---
        "scrobble" => {
            let Some(id) = param(&params, "id") else {
                return fail(10, "paramètre id requis");
            };
            let submission = param(&params, "submission").unwrap_or("true") != "false";
            if submission {
                // effective scrobble: recorded in the playback history
                if lib.track(id).is_none() {
                    return fail(30, "piste introuvable");
                }
                if let Err(e) = lib.record_play(id) {
                    return fail(0, &format!("scrobble: {e}"));
                }
            }
            // submission=false = "now playing": acknowledged, nothing to do
            ok(json!({}))
        }
        "star" => stars::star(&lib, &pairs, true),
        "unstar" => stars::star(&lib, &pairs, false),
        "getStarred" => stars::starred(&lib, "starred"),
        "getStarred2" => stars::starred(&lib, "starred2"),
        "getRandomSongs" => {
            let stars = Stars::load(&lib);
            let size = get_usize(&params, "size", 50);
            let genre = param(&params, "genre");
            let mut tracks = lib.tracks_filtered(genre, None);
            // pseudo-random draw (seed = time) enough for a client
            let seed = chrono::Utc::now().timestamp() as u64;
            tracks.sort_by_key(|t| {
                let mut h = seed;
                for b in t.id.bytes() {
                    h = h.wrapping_mul(31).wrapping_add(b as u64);
                }
                h
            });
            let songs: Vec<Value> = tracks
                .into_iter()
                .take(size)
                .map(|t| child(&t, &stars))
                .collect();
            ok(json!({ "randomSongs": { "song": songs } }))
        }
        "getCoverArt" => {
            let Some(id) = param(&params, "id") else {
                return fail(10, "paramètre id requis");
            };
            match lib.cover(id) {
                Some(bytes) => (
                    StatusCode::OK,
                    [
                        (header::CONTENT_TYPE, "image/jpeg"),
                        (header::CONTENT_LENGTH, bytes.len().to_string().as_str()),
                    ],
                    bytes,
                )
                    .into_response(),
                None => (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "subsonic-response": { "status": "failed", "version": SUBSONIC_VERSION, "error": { "code": 30, "message": "pas de pochette" } } })),
                )
                    .into_response(),
            }
        }
        "stream" | "download" => {
            let Some(id) = param(&params, "id") else {
                return fail(10, "paramètre id requis");
            };
            let Some(t) = lib.track(id) else {
                return fail(30, "piste introuvable");
            };
            return match stream_track_bytes(&s, &t).await {
                Ok(bytes) => {
                    let ct = crate::audio_content_type(&t.uri);
                    let len = bytes.len() as u64;
                    if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
                        && let Some((start, end)) = parse_range(range, len)
                    {
                        let end = end.min(len.saturating_sub(1));
                        let start = start.min(end);
                        let slice = bytes[start as usize..=(end as usize)].to_vec();
                        return (
                            StatusCode::PARTIAL_CONTENT,
                            [
                                (header::CONTENT_TYPE, ct),
                                (header::CONTENT_LENGTH, slice.len().to_string().as_str()),
                                (
                                    header::CONTENT_RANGE,
                                    format!("bytes {start}-{end}/{len}").as_str(),
                                ),
                                (header::ACCEPT_RANGES, "bytes"),
                            ],
                            slice,
                        )
                            .into_response();
                    }
                    (
                        StatusCode::OK,
                        [
                            (header::CONTENT_TYPE, ct),
                            (header::CONTENT_LENGTH, len.to_string().as_str()),
                            (header::ACCEPT_RANGES, "bytes"),
                        ],
                        bytes,
                    )
                        .into_response()
                }
                Err(e) => fail(70, &format!("lecture impossible: {e}")),
            };
        }
        other => fail(0, &format!("méthode Subsonic non supportée en v1: {other}")),
    }
}
