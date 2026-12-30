//! Subsonic API (server) (#79 + #103):
//! `GET|POST /rest/{method}[.view]` backed by the library, so that existing
//! Subsonic clients (DSub, Ultrasonic, Symfonium, play:Sub…) connect
//! to Auris as to a personal server.
//!
//! - Answers in XML (default), `f=json` or `f=jsonp` + `callback`, in the
//!   OpenSubsonic envelope (#1086). On application error, HTTP 200 +
//!   `status:"failed"` (Subsonic convention); a missing cover is a 404.
//!   `stream` and `getCoverArt` answer in binary.
//! - Authentication (#103): if `system.access_token` is configured (#97),
//!   each call must present this token as the password: `p=<token>`,
//!   `p=enc:<hex>`, `t=md5(token + s)` with `s=<salt>`, `access_token`, or an
//!   `Authorization: Bearer <token>` header (`u` is free).
//!   Without a configured token, the API stays open like the rest of the server.
//!   `getOpenSubsonicExtensions` is always public, as OpenSubsonic requires.
//!   JSONP is refused without a configured token: any web page can load a
//!   script, so it would read the library. So is a request of a page of
//!   another site, as in the REST API (#589); apps are not web pages.
//! - `stream` sends the file, or converts it with ffmpeg when `format`,
//!   `maxBitRate` or `timeOffset` ask for it (#1086); `download` never does.
//! - Switched off (`settings.network.subsonic_server`, #1087), every call is
//!   refused before anything is read or written.
//! - Write support: `scrobble` (playback history), `star`/`unstar`
//!   (track/album/artist favorites, repeated ids), `createPlaylist`,
//!   `updatePlaylist`, `deletePlaylist` (#840), `savePlayQueue` (the queue of
//!   the apps, never the one Auris plays), `startScan`, `setRating`,
//!   `createBookmark`, `deleteBookmark` (#1086).
//!   Any other method answers `failed` code 0.

mod albums;
mod auth;
mod bookmarks;
mod browse;
mod handlers;
mod info;
mod lyrics;
mod media;
mod places;
mod play_queue;
mod playlists;
mod reply;
mod serialize;
mod stars;
mod system;
mod transcode;
mod util;
mod xml;

use axum::{Router, routing::get};

use crate::AppState;

pub(crate) use media::file_response;

pub(super) const SUBSONIC_VERSION: &str = "1.16.1";

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/rest/{method}",
        get(handlers::handle).post(handlers::handle),
    )
}
