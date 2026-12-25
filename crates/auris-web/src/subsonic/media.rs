//! Playback: `stream`, `download`, `getCoverArt`, `scrobble`,
//! `getNowPlaying`.

use std::collections::HashMap;

use auris_core::Track;
use auris_library::Library;
use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

use super::{
    SUBSONIC_VERSION,
    handlers::Call,
    reply::{fail, ok},
    util::{ByteRange, param, parse_range},
};
use crate::{ApiResult, AppState, file_stream};

pub(super) async fn answer(call: &Call<'_>) -> Option<Response> {
    let (lib, params) = (&call.state.library, call.params);
    Some(match call.method {
        "getNowPlaying" => ok(json!({ "nowPlaying": { "entry": [] } })),
        "scrobble" => scrobble(lib, params),
        "getCoverArt" => cover_art(lib, params),
        "stream" | "download" => stream(call).await,
        _ => return None,
    })
}

fn scrobble(lib: &Library, params: &HashMap<String, String>) -> Response {
    let Some(id) = param(params, "id") else {
        return fail(10, "paramètre id requis");
    };
    if lib.track(id).is_none() {
        return fail(70, "piste introuvable");
    }
    // effective scrobble: recorded in the playback history
    let submission = param(params, "submission").unwrap_or("true") != "false";
    if submission && let Err(e) = lib.record_play(id) {
        return fail(0, &format!("scrobble: {e}"));
    }
    // submission=false = "now playing": acknowledged, nothing to do
    ok(json!({}))
}

fn cover_art(lib: &Library, params: &HashMap<String, String>) -> Response {
    let Some(id) = param(params, "id") else {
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
            Json(json!({ "subsonic-response": { "status": "failed", "version": SUBSONIC_VERSION, "error": { "code": 70, "message": "pas de pochette" } } })),
        )
            .into_response(),
    }
}

async fn stream(call: &Call<'_>) -> Response {
    let Some(id) = param(call.params, "id") else {
        return fail(10, "paramètre id requis");
    };
    let Some(t) = call.state.library.track(id) else {
        return fail(70, "piste introuvable");
    };
    let range = call
        .headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());
    match track_response(call.state, &t, range).await {
        Ok(response) => response,
        Err(e) => fail(70, &format!("lecture impossible: {}", e.0)),
    }
}

/// `stream` and `download`: the file of the track, or the part `range` asks.
async fn track_response(s: &AppState, t: &Track, range: Option<&str>) -> ApiResult<Response> {
    let file = file_stream::open(s, t).await?;
    let content_type = [(header::CONTENT_TYPE, crate::audio_content_type(&t.uri))];
    let Some(len) = file.len else {
        return Ok((content_type, file.body(0, None).await?).into_response());
    };
    let range = range.map_or(ByteRange::Whole, |r| parse_range(r, len));
    let (status, first, count, content_range) = match range {
        ByteRange::Whole => (StatusCode::OK, 0, len, None),
        ByteRange::Part(first, last) => (
            StatusCode::PARTIAL_CONTENT,
            first,
            last - first + 1,
            Some(format!("bytes {first}-{last}/{len}")),
        ),
        ByteRange::Unsatisfiable => (
            StatusCode::RANGE_NOT_SATISFIABLE,
            0,
            0,
            Some(format!("bytes */{len}")),
        ),
    };
    Ok((
        status,
        content_type,
        [
            (header::CONTENT_LENGTH, count.to_string()),
            (header::ACCEPT_RANGES, "bytes".to_string()),
        ],
        content_range.map(|v| [(header::CONTENT_RANGE, v)]),
        file.body(first, Some(count)).await?,
    )
        .into_response())
}
