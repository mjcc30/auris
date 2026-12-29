//! Routes of the DLNA speaker: public, UPnP has no standard auth mechanism (#97).

use axum::{
    Router,
    routing::{get, post},
};

use super::{get_desc, get_scpd, post_avtransport, post_rendering};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/dlna/desc.xml", get(get_desc))
        .route("/dlna/scpd/{name}", get(get_scpd))
        .route("/dlna/avtransport", post(post_avtransport))
        .route("/dlna/rendering", post(post_rendering))
}
