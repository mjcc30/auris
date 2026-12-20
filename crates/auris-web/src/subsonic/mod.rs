//! Subsonic API (server) (#79 + #103):
//! `GET|POST /rest/{method}[.view]` backed by the library, so that existing
//! Subsonic clients (DSub, Ultrasonic, Symfonium, play:Sub…) connect
//! to Auris as to a personal server.
//!
//! - JSON responses only (`f=json`, default): `{"subsonic-response": {…}}`.
//!   On application error, HTTP 200 + `status:"failed"` (Subsonic
//!   convention). `stream` and `getCoverArt` answer in binary.
//! - Authentication (#103): if `system.access_token` is configured (#97),
//!   each call must present this token — as parameter `p`, `t` or
//!   `access_token`, or as `Authorization: Bearer <token>` header (Navidrome
//!   style: the token plays the role of the password, `u`/`s` are free).
//!   Without a configured token, the API stays open like the rest of the server.
//! - Write support: `scrobble` (playback history), `star`/`unstar`
//!   (track/album/artist favorites), `getStarred2`, `getRandomSongs`.
//!   The rest of the writes (createPlaylist…) answers `failed` code 0.

mod albums;
mod handlers;
mod reply;
mod serialize;
mod util;

use axum::{Router, routing::get};

use crate::AppState;

pub(super) const SUBSONIC_VERSION: &str = "1.16.1";

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/rest/{method}",
        get(handlers::handle).post(handlers::handle),
    )
}
