//! Full Spotify track lists without an account (#832, #852): the web player's
//! GraphQL API ([`client`]) under the anonymous token the embed page carries.
//! Behaviour of the Nuclear plugin `nuclear-plugin-spotify-account-sync`
//! (examined with REA, 2026-12-21): no login, no TOTP, no third-party secret.
//! [`crate::spotify_link`] falls back on the embed page when this fails.

mod client;

use auris_core::{AurisError, Result};
use serde_json::Value;

use crate::spotify_link::{SpotifyEntity, SpotifyLink};

/// Headers Nuclear sends with the anonymous token.
const HEADERS: &[(&str, &str)] = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) \
         Chrome/124.0.0.0 Mobile Safari/537.36",
    ),
    ("Accept-Language", "en-US,en;q=0.9"),
];

fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| AurisError::other(format!("client HTTP : {e}")))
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

/// One persisted query under `token`.
fn query(
    http: &reqwest::blocking::Client,
    token: &str,
    op: client::Op,
    variables: Value,
) -> Result<Value> {
    let mut req = http
        .post(client::PATHFINDER_URL)
        .bearer_auth(token)
        .json(&client::query_body(op, variables));
    for (k, v) in HEADERS {
        req = req.header(*k, *v);
    }
    let resp = req
        .send()
        .map_err(|e| AurisError::other(format!("spotify {}: {e}", op.name)))?;
    if !resp.status().is_success() {
        return Err(http_error(op.name, &resp));
    }
    let v: Value = resp
        .json()
        .map_err(|e| AurisError::other(format!("spotify {}: {e}", op.name)))?;
    // an unknown hash answers 200 with `errors` and no `data`
    if v.get("data").is_none_or(Value::is_null) {
        let why = v.pointer("/errors/0/message").and_then(Value::as_str);
        return Err(AurisError::other(format!(
            "spotify {}: {}",
            op.name,
            why.unwrap_or("réponse sans données")
        )));
    }
    Ok(v)
}

/// The whole album, playlist or artist top tracks of a link.
pub(crate) fn fetch(link: &SpotifyLink, token: &str) -> Result<SpotifyEntity> {
    let http = http_client()?;
    client::fetch_with(link, |op, variables| query(&http, token, op, variables))
}

#[cfg(test)]
mod tests {
    use crate::spotify_link::{LinkKind, fetch, parse_link};

    /// Live check of the embed token and the persisted queries, end to end:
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
        // header of the album view (#852)
        assert_eq!(
            (album.artist.as_deref(), album.year),
            (Some("Drake"), Some(2018))
        );
        assert!(
            album
                .cover_url
                .is_some_and(|u| u.starts_with("https://i.scdn.co/"))
        );
        // the embed page's 30 s previews are kept on the full list (#872)
        assert!(album.tracks.iter().any(|t| t.audio_preview_url.is_some()));
        // beyond the embed page's 100 tracks: read through the web API
        let playlist =
            fetch(&parse_link("spotify:playlist:37i9dQZF1DX4o1oenSJRJd").unwrap()).unwrap();
        assert!(playlist.tracks.len() > 100, "{}", playlist.tracks.len());
        let artist = fetch(&parse_link("spotify:artist:3TVXtAsR1Inumwj472S9r4").unwrap()).unwrap();
        assert_eq!(artist.name, "Drake");
        assert!(!artist.tracks.is_empty());
    }
}
