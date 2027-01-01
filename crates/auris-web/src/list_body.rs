//! Request bodies that carry a whole track list (#1016): playing a list, or
//! adding it to the queue, sends all of it, far past axum's 2 MB default. A
//! backup to restore does too (#1165).
//!
//! Only the routes wrapped by [`route`] or [`limited`] take such a body. The
//! access token is checked by an outer layer, before any of it is read.

use axum::{
    Json,
    body::Body,
    extract::{DefaultBodyLimit, Request},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::MethodRouter,
};
use futures_util::StreamExt;

use crate::AppState;

/// Largest accepted list: about 2 KiB for each of 16,000 tracks.
const MAX_LIST_BODY: usize = 32 * 1024 * 1024;

pub(crate) fn route(route: MethodRouter<AppState>) -> MethodRouter<AppState> {
    limited(route, MAX_LIST_BODY, "track list")
}

/// Accepts a body of `max` bytes; `what` names it in the refusal.
pub(crate) fn limited(
    route: MethodRouter<AppState>,
    max: usize,
    what: &'static str,
) -> MethodRouter<AppState> {
    let limit = move |req: Request, next: Next| limit(req, next, max, what);
    route
        .layer(DefaultBodyLimit::max(max))
        .layer(middleware::from_fn(limit))
}

/// Answering while the client is still sending resets its connection and loses
/// the answer: a body over the limit is read to its end before the refusal.
async fn limit(req: Request, next: Next, max: usize, what: &str) -> Response {
    let (head, body) = req.into_parts();
    // grows with what arrives: an announced length alone takes no memory
    let mut list = Vec::new();
    let mut size = 0;
    let mut chunks = body.into_data_stream();
    // a refused body is still read, then thrown away, up to four times the limit
    while size <= 4 * max
        && let Some(chunk) = chunks.next().await
    {
        let Ok(chunk) = chunk else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        size += chunk.len();
        if size <= max {
            list.extend_from_slice(&chunk);
        } else {
            list = Vec::new();
        }
    }
    if size > max {
        let error = format!(
            "{what} too long: a request is limited to {} MiB",
            max / (1024 * 1024)
        );
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": error })),
        )
            .into_response();
    }
    next.run(Request::from_parts(head, Body::from(list))).await
}
