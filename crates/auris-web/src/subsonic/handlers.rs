//! Request handler: parameter merging, authentication and dispatch of every
//! `/rest/{method}` call (#79 + #103). The methods live in one module per
//! domain, each answering its own names.

use std::collections::HashMap;

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, Method, header},
    response::Response,
};

use super::{
    albums,
    auth::credentials_ok,
    browse, media, playlists,
    reply::fail,
    stars, system,
    util::{param, urldecode},
};
use crate::AppState;

/// One authenticated call, as the domain modules see it.
pub(super) struct Call<'a> {
    pub(super) state: &'a AppState,
    /// Without its `.view` suffix.
    pub(super) method: &'a str,
    /// Single-value view (the last value wins).
    pub(super) params: &'a HashMap<String, String>,
    /// Every parameter in request order, repeated ones included.
    pub(super) pairs: &'a [(String, String)],
    pub(super) headers: &'a HeaderMap,
}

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
    let params: HashMap<String, String> = pairs.iter().cloned().collect();
    // `/rest/ping.view` -> method "ping"
    let method = method.split('.').next().unwrap_or("");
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
    dispatch(&Call {
        state: &s,
        method,
        params: &params,
        pairs: &pairs,
        headers: &headers,
    })
    .await
}

/// The first module that knows the method answers.
async fn dispatch(call: &Call<'_>) -> Response {
    let answer = system::answer(call)
        .or_else(|| browse::answer(call))
        .or_else(|| albums::answer(call))
        .or_else(|| playlists::answer(call))
        .or_else(|| stars::answer(call));
    match answer {
        Some(answer) => answer,
        None => media::answer(call).await.unwrap_or_else(|| {
            fail(
                0,
                &format!("méthode Subsonic non supportée en v1: {}", call.method),
            )
        }),
    }
}
