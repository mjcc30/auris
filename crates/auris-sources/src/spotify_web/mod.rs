//! Full Spotify track lists without an account (#832): the web player's
//! anonymous token ([`token`]) and its GraphQL API ([`client`]). Approach of
//! the Nuclear plugin `nuclear-plugin-spotify-playlist-import` (AGPL-3.0).
//! [`crate::spotify_link`] falls back on the embed page when this fails.

mod client;
mod token;

use auris_core::{AurisError, Result};
use serde_json::Value;

use crate::spotify_link::{SpotifyEntity, SpotifyLink};

/// Headers of the web player: Spotify refuses the token to other clients.
const BROWSER_HEADERS: &[(&str, &str)] = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
         Chrome/131.0.0.0 Safari/537.36",
    ),
    ("Accept", "application/json"),
    ("Accept-Language", "en-US,en;q=0.9"),
    ("Origin", "https://open.spotify.com"),
    ("Referer", "https://open.spotify.com/"),
    ("app-platform", "WebPlayer"),
];

fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| AurisError::other(format!("client HTTP : {e}")))
}

fn with_headers(
    mut req: reqwest::blocking::RequestBuilder,
    headers: &[(&str, &str)],
) -> reqwest::blocking::RequestBuilder {
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    req
}

/// Error of a refused answer; a 429 names its `Retry-After`.
fn http_error(what: &str, resp: &reqwest::blocking::Response) -> AurisError {
    let status = resp.status();
    let retry = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(|s| format!(" (réessayer dans {s} s)"))
        .unwrap_or_default();
    AurisError::other(format!("spotify {what}: HTTP {status}{retry}"))
}

fn read_json(what: &str, resp: reqwest::blocking::Response) -> Result<Value> {
    if !resp.status().is_success() {
        return Err(http_error(what, &resp));
    }
    resp.json()
        .map_err(|e| AurisError::other(format!("spotify {what}: {e}")))
}

fn get_json(
    http: &reqwest::blocking::Client,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<Value> {
    let resp = with_headers(http.get(url), headers)
        .send()
        .map_err(|e| AurisError::other(format!("spotify GET {url}: {e}")))?;
    read_json(url, resp)
}

/// One persisted query; a token refused before its expiry is renewed once.
fn query(http: &reqwest::blocking::Client, op: client::Op, variables: Value) -> Result<Value> {
    let body = client::query_body(op, variables);
    for attempt in 0..2 {
        let access = token::access_token(http)?;
        let resp = with_headers(http.post(client::PATHFINDER_URL), BROWSER_HEADERS)
            .bearer_auth(access)
            .json(&body)
            .send()
            .map_err(|e| AurisError::other(format!("spotify {}: {e}", op.name)))?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
            token::invalidate();
            continue;
        }
        let v = read_json(op.name, resp)?;
        // an unknown hash answers 200 with `errors` and no `data`
        if v.get("data").is_none_or(Value::is_null) {
            let why = v.pointer("/errors/0/message").and_then(Value::as_str);
            return Err(AurisError::other(format!(
                "spotify {}: {}",
                op.name,
                why.unwrap_or("réponse sans données")
            )));
        }
        return Ok(v);
    }
    Err(AurisError::other(format!(
        "spotify {}: jeton refusé",
        op.name
    )))
}

/// The whole album, playlist or artist top tracks of a link.
pub(crate) fn fetch(link: &SpotifyLink) -> Result<SpotifyEntity> {
    let http = http_client()?;
    client::fetch_with(link, |op, variables| query(&http, op, variables))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spotify_link::{LinkKind, parse_link};

    /// Live check of the token and the persisted queries:
    /// `cargo test -p auris-sources -- --ignored spotify_web`.
    #[test]
    #[ignore = "network: open.spotify.com, api-partner.spotify.com"]
    fn live_spotify_web_reads_full_lists() {
        let album = fetch(&parse_link("spotify:album:1ATL5GLyefJaxhQzSPVrLX").unwrap()).unwrap();
        assert_eq!(
            (album.kind, album.name.as_str()),
            (LinkKind::Album, "Scorpion")
        );
        assert_eq!(album.tracks.len(), 25);
        let playlist =
            fetch(&parse_link("spotify:playlist:37i9dQZF1DX4o1oenSJRJd").unwrap()).unwrap();
        assert!(playlist.tracks.len() > 100, "{}", playlist.tracks.len());
        let artist = fetch(&parse_link("spotify:artist:3TVXtAsR1Inumwj472S9r4").unwrap()).unwrap();
        assert_eq!(artist.name, "Drake");
        assert!(!artist.tracks.is_empty());
    }
}
