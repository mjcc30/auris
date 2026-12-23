//! Request bodies that carry a whole track list (#1016): "play all" sends
//! every track of the list, far past axum's 2 MB default.
//!
//! Only the routes wrapped by [`route`] take such a body. The access token is
//! checked by an outer layer, before any of it is read.

use axum::{
    Json,
    body::{Body, HttpBody},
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

/// A refused body is still read, then thrown away, up to this size.
const MAX_DRAINED: usize = 4 * MAX_LIST_BODY;

pub(crate) fn route(route: MethodRouter<AppState>) -> MethodRouter<AppState> {
    route
        .layer(DefaultBodyLimit::max(MAX_LIST_BODY))
        .layer(middleware::from_fn(limit))
}

/// Answering while the client is still sending resets its connection and loses
/// the answer: a body over the limit is read to its end before the refusal.
async fn limit(req: Request, next: Next) -> Response {
    let (head, body) = req.into_parts();
    let announced = body.size_hint().exact().unwrap_or(0);
    let mut list = Vec::with_capacity(announced.min(MAX_LIST_BODY as u64) as usize);
    let mut size = 0;
    let mut chunks = body.into_data_stream();
    while size <= MAX_DRAINED
        && let Some(chunk) = chunks.next().await
    {
        let Ok(chunk) = chunk else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        size += chunk.len();
        if size <= MAX_LIST_BODY {
            list.extend_from_slice(&chunk);
        } else {
            list = Vec::new();
        }
    }
    if size > MAX_LIST_BODY {
        let error = format!(
            "track list too long: a request is limited to {} MiB",
            MAX_LIST_BODY / (1024 * 1024)
        );
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": error })),
        )
            .into_response();
    }
    next.run(Request::from_parts(head, Body::from(list))).await
}
