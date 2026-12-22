//! `POST /api/server/{stop,reload}` (#896): the `auris` command line controls
//! the server process. Not to be confused with `/api/system/{reboot,shutdown}`,
//! which act on the whole machine.

use std::net::{IpAddr, SocketAddr};

use axum::{
    Json, Router,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{Next, from_fn},
    response::{IntoResponse, Response},
    routing::post,
};

use crate::{AppState, ServerControl};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/server/stop", post(post_stop))
        .route("/api/server/reload", post(post_reload))
        .route_layer(from_fn(local_only))
}

/// Headers a browser or a reverse proxy adds, and the command line never
/// sends. They only ever refuse a request: none of them is trusted.
const NOT_THE_COMMAND_LINE: [&str; 6] = [
    "origin",
    "sec-fetch-site",
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-real-ip",
];

/// Why a request may not control the server, `None` when it may.
fn refusal(peer: Option<IpAddr>, headers: &HeaderMap) -> Option<&'static str> {
    // `to_canonical`: a dual-stack socket sees 127.0.0.1 as ::ffff:127.0.0.1
    if !peer.is_some_and(|ip| ip.to_canonical().is_loopback()) {
        return Some("only reachable from the machine that runs Auris");
    }
    if NOT_THE_COMMAND_LINE
        .iter()
        .any(|h| headers.contains_key(*h))
    {
        return Some("not reachable from a browser or through a proxy");
    }
    // DNS rebinding: a page's own domain pointed at 127.0.0.1
    let local_host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| {
            h.parse::<SocketAddr>().is_ok_and(|a| a.ip().is_loopback())
                || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
                || h.split(':').next() == Some("localhost")
        });
    (!local_host).then_some("the Host header must be a loopback address")
}

async fn local_only(req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    match refusal(peer, req.headers()) {
        None => next.run(req).await,
        Some(why) => error(StatusCode::FORBIDDEN, why),
    }
}

fn error(status: StatusCode, why: impl std::fmt::Display) -> Response {
    let body = Json(serde_json::json!({ "error": why.to_string() }));
    (status, body).into_response()
}

fn unavailable() -> Response {
    let why = "server control is not available";
    error(StatusCode::SERVICE_UNAVAILABLE, why)
}

async fn post_stop(State(s): State<AppState>) -> Response {
    match &s.control {
        Some(ServerControl { stop, .. }) => Json(stop()).into_response(),
        None => unavailable(),
    }
}

async fn post_reload(State(s): State<AppState>) -> Response {
    let Some(ServerControl { reload, .. }) = s.control.clone() else {
        return unavailable();
    };
    // reads the disk and rebuilds the changed sources
    match tokio::task::spawn_blocking(move || reload(&s)).await {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(why)) => error(StatusCode::BAD_REQUEST, why),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(peer: &str, host: Option<&str>) -> bool {
        let mut headers = HeaderMap::new();
        if let Some(h) = host {
            headers.insert(header::HOST, h.parse().unwrap());
        }
        refusal(Some(peer.parse().unwrap()), &headers).is_some()
    }

    #[test]
    fn every_loopback_form_is_local_896() {
        for peer in ["127.0.0.1", "127.8.8.8", "::1", "::ffff:127.0.0.1"] {
            assert!(!refused(peer, Some("127.0.0.1:3000")), "{peer}");
        }
        for peer in ["192.0.2.10", "::ffff:192.0.2.10", "2001:db8::1", "0.0.0.0"] {
            assert!(refused(peer, Some("127.0.0.1:3000")), "{peer}");
        }
    }

    #[test]
    fn the_host_must_be_a_loopback_name_896() {
        for host in ["127.0.0.1", "[::1]:3000", "localhost", "localhost:3000"] {
            assert!(!refused("127.0.0.1", Some(host)), "{host}");
        }
        for host in ["192.0.2.10:3000", "evil.example", "localhost.evil.example"] {
            assert!(refused("127.0.0.1", Some(host)), "{host}");
        }
        assert!(refused("127.0.0.1", None));
    }
}
