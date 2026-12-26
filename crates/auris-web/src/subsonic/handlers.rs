//! Request handler: parameter merging, authentication and dispatch of every
//! `/rest/{method}` call (#79 + #103). The methods live in one module per
//! domain, each answering its own names.

use std::collections::HashMap;

use auris_core::RwLockExt;
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::Response,
};

use super::{
    albums,
    auth::credentials_ok,
    bookmarks, browse, info, lyrics, media, play_queue, playlists,
    reply::{Format, Reply, fail},
    stars, system,
    util::urldecode,
};
use crate::AppState;

/// Name and versions of an OpenSubsonic extension.
pub(super) type Extension = (&'static str, &'static [u32]);

/// Extensions of every domain. `formPost` is the form reading of `handle`.
pub(super) const EXTENSIONS: [&[Extension]; 3] =
    [&[("formPost", &[1])], media::EXTENSIONS, lyrics::EXTENSIONS];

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
    let format = match Format::requested(&params) {
        Ok(format) => format,
        Err(refusal) => return *refusal,
    };
    // #1087: switched off, every method stops here, the public one included
    if !s.settings.read_or_recover().network.subsonic_server {
        return fail(0, "The Subsonic API is switched off on this server").render(&format);
    }
    // a page of another site must not use the browser of someone at home (#589):
    // it does not know a token, so only a server without one has to refuse it
    if crate::auth::configured_token(&s).is_none() {
        // any page can load a script from here
        if matches!(format, Format::Jsonp(_)) {
            return fail(0, "JSONP needs an access token on this server").render(&Format::Json);
        }
        if foreign(&headers) {
            let refusal = Reply::Failed {
                status: StatusCode::FORBIDDEN,
                code: 50,
                message: "Origin not allowed".into(),
            };
            return refusal.render(&format);
        }
    }
    let reply = if authorized(&s, method, &params, &headers) {
        dispatch(&Call {
            state: &s,
            method,
            params: &params,
            pairs: &pairs,
            headers: &headers,
        })
        .await
    } else {
        fail(40, "Wrong username or password")
    };
    reply.render(&format)
}

/// Sent by a page of another site. Every method answers a GET, and the GET of a
/// picture or a link has no `Origin`, only `Sec-Fetch-Site`.
fn foreign(headers: &HeaderMap) -> bool {
    !crate::auth::same_origin(headers)
        || headers
            .get("sec-fetch-site")
            .is_some_and(|site| site == "cross-site")
}

/// Configured access token (#103) -> must be presented (p/t/access_token or
/// Bearer), otherwise the API is open like the rest of the server (#97).
fn authorized(
    s: &AppState,
    method: &str,
    params: &HashMap<String, String>,
    headers: &HeaderMap,
) -> bool {
    // OpenSubsonic: a client reads it before it knows how to authenticate
    if method == "getOpenSubsonicExtensions" {
        return true;
    }
    let Some(want) = crate::auth::configured_token(s) else {
        return true;
    };
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    credentials_ok(params, bearer, &want)
}

/// The first module that knows the method answers.
async fn dispatch(call: &Call<'_>) -> Reply {
    let answer = system::answer(call)
        .or_else(|| browse::answer(call))
        .or_else(|| albums::answer(call))
        .or_else(|| playlists::answer(call))
        .or_else(|| stars::answer(call))
        .or_else(|| play_queue::answer(call))
        .or_else(|| lyrics::answer(call))
        .or_else(|| bookmarks::answer(call));
    if let Some(answer) = answer {
        return answer;
    }
    // the modules that wait for something
    if let Some(answer) = info::answer(call).await {
        return answer;
    }
    media::answer(call)
        .await
        .unwrap_or_else(|| fail(0, &format!("Unknown method: {}", call.method)))
}
