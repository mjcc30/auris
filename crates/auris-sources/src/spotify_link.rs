//! Spotify links (#582): parse `open.spotify.com/…` and `spotify:…` links and
//! read their public metadata (titles, artists, durations) without an account:
//! through the web player API (`spotify_web`, #832) for lists, from
//! the embed page `open.spotify.com/embed/<kind>/<id>` otherwise. No audio is read
//! from Spotify: the tracks are matched on the other sources afterwards.

use auris_core::{AurisError, Result};
use serde_json::Value;

/// What a Spotify link points to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    Track,
    Album,
    Playlist,
    Artist,
}

impl LinkKind {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            "playlist" => Some(Self::Playlist),
            "artist" => Some(Self::Artist),
            _ => None,
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Playlist => "playlist",
            Self::Artist => "artist",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyLink {
    pub kind: LinkKind,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyTrack {
    pub title: String,
    pub artists: Vec<String>,
    /// Known for an album link only: the embed track list has no album.
    pub album: Option<String>,
    pub duration_ms: u64,
    pub uri: String,
    /// Release year from the embed's `releaseDate` (#833), when present.
    pub year: Option<u32>,
    /// 30 s MP3 preview URL (`audioPreview.url`, p.scdn.co) — #872.
    pub audio_preview_url: Option<String>,
    /// Cover art read from the embed's `visualIdentity.image` (#870): the
    /// track's own for a track link, the album's inherited by its tracks.
    /// Absent for playlist/artist links — their entity image is not a track
    /// cover, and per-track covers live on the public web page (#872).
    pub cover_url: Option<String>,
}

/// A resolved link: the entity name and its tracks (one for a track link;
/// the top tracks for an artist).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyEntity {
    pub kind: LinkKind,
    pub name: String,
    pub tracks: Vec<SpotifyTrack>,
    /// Entity-level cover art URL (largest `visualIdentity.image` or
    /// `coverArt.sources` entry) — #872. Not per-track in lists.
    pub cover_url: Option<String>,
    /// Who the header of the album view names (#852): the album's artists,
    /// a playlist's owner; none for an artist (its name already is).
    pub artist: Option<String>,
    /// Release year of an album, for the header of its view (#852).
    pub year: Option<u32>,
}

pub(crate) fn is_spotify_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `https://open.spotify.com/(intl-xx/)(embed/)<kind>/<id>?si=…` or
/// `spotify:<kind>:<id>`, for tracks, albums, playlists and artists.
pub fn parse_link(input: &str) -> Option<SpotifyLink> {
    let input = input.trim();
    let (kind, id) = if let Some(rest) = input.strip_prefix("spotify:") {
        let mut parts = rest.split(':');
        let (kind, id) = (parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        (kind.to_string(), id.to_string())
    } else {
        let url = url::Url::parse(input).ok()?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str() != Some("open.spotify.com") {
            return None;
        }
        let mut segs: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
        if segs.first().is_some_and(|s| s.starts_with("intl-")) {
            segs.remove(0);
        }
        if segs.first() == Some(&"embed") {
            segs.remove(0);
        }
        match segs.as_slice() {
            [kind, id] => (kind.to_string(), id.to_string()),
            _ => return None,
        }
    };
    let kind = LinkKind::parse(&kind)?;
    is_spotify_id(&id).then_some(SpotifyLink { kind, id })
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Year of a `releaseDate` (#833): `{ "isoString": "1987-11-09T00:00:00Z" }`,
/// a plain `"1987-11-09"` string or a bare number.
pub(crate) fn release_year(v: Option<&Value>) -> Option<u32> {
    let v = v?;
    if let Some(y) = v.as_u64().and_then(|y| u32::try_from(y).ok()) {
        return Some(y);
    }
    let s = v
        .get("isoString")
        .and_then(Value::as_str)
        .or_else(|| v.as_str())?;
    s.get(..4)?.parse().ok()
}

/// 30 s MP3 preview URL from an `audioPreview` object (#872):
/// `{ "url": "https://p.scdn.co/mp3-preview/…", "format": "MP3_96" }`.
fn audio_preview_url(v: Option<&Value>) -> Option<String> {
    v?.get("url")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .map(str::to_string)
}

/// Largest cover art URL from `visualIdentity.image` (array of
/// `{url, width, height}`) or `coverArt.sources` (#872).
fn cover_url(entity: &Value) -> Option<String> {
    let pick_largest = |key: &str| -> Option<String> {
        entity
            .get(key)
            .and_then(|v| v.get("image").or_else(|| v.get("sources")))
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .filter_map(|img| {
                        let url = img.get("url")?.as_str()?;
                        let w = img.get("width").and_then(Value::as_u64).unwrap_or(0);
                        Some((w, url))
                    })
                    .max_by_key(|(w, _)| *w)
                    .map(|(_, url)| url.to_string())
            })
    };
    pick_largest("visualIdentity").or_else(|| pick_largest("coverArt"))
}

/// Cover art of an embed entity (#870): `visualIdentity.image` lists several
/// sizes (64/300/640 px measured on the live page 2026-12-20) — the largest
/// source wins. Only track and album entities call this: a playlist's or
/// artist's own image is not a track cover.
fn cover_image(entity: &Value) -> Option<String> {
    entity
        .get("visualIdentity")?
        .get("image")?
        .as_array()?
        .iter()
        .filter_map(|img| {
            let url = img.get("url")?.as_str()?;
            let w = img.get("maxWidth").and_then(Value::as_u64).unwrap_or(0);
            let h = img.get("maxHeight").and_then(Value::as_u64).unwrap_or(0);
            Some((w * h, url))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, url)| url.to_string())
}

fn bad(why: &str) -> AurisError {
    AurisError::other(format!("page Spotify inattendue : {why}"))
}

/// The `__NEXT_DATA__` JSON of an embed page.
fn next_data(html: &str) -> Result<Value> {
    let start = html
        .find("<script id=\"__NEXT_DATA__\"")
        .and_then(|i| html[i..].find('>').map(|j| i + j + 1))
        .ok_or_else(|| bad("pas de __NEXT_DATA__"))?;
    let end = html[start..]
        .find("</script>")
        .ok_or_else(|| bad("script non fermé"))?;
    serde_json::from_str(&html[start..start + end]).map_err(|e| bad(&e.to_string()))
}

/// The anonymous web player token an embed page carries, read the way
/// Nuclear's spotify-account-sync plugin does (#852).
fn session_token(data: &Value) -> Option<String> {
    data.pointer("/props/pageProps/state/settings/session/accessToken")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// Reads the `__NEXT_DATA__` JSON of an embed page.
pub fn parse_embed(html: &str) -> Result<SpotifyEntity> {
    read_entity(&next_data(html)?)
}

fn read_entity(data: &Value) -> Result<SpotifyEntity> {
    let entity = data
        .pointer("/props/pageProps/state/data/entity")
        .ok_or_else(|| bad("pas d'entité"))?;
    let kind = entity
        .get("type")
        .and_then(Value::as_str)
        .and_then(LinkKind::parse)
        .ok_or_else(|| bad("type non pris en charge"))?;
    let name = text(entity, "name");
    let tracks = if kind == LinkKind::Track {
        let artists = entity
            .get("artists")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|x| text(x, "name")).collect())
            .unwrap_or_default();
        vec![SpotifyTrack {
            title: name.clone(),
            artists,
            album: None,
            duration_ms: entity.get("duration").and_then(Value::as_u64).unwrap_or(0),
            uri: text(entity, "uri"),
            year: release_year(entity.get("releaseDate")),
            audio_preview_url: audio_preview_url(entity.get("audioPreview")),
            cover_url: cover_image(entity),
        }]
    } else {
        let album = (kind == LinkKind::Album).then(|| name.clone());
        // an album's release date applies to its tracks; a playlist's does not
        let inherited_year = if kind == LinkKind::Album {
            release_year(entity.get("releaseDate"))
        } else {
            None
        };
        // same for the cover: an album's tracks share the album cover, a
        // playlist's tracks get none from the embed page (#870)
        let inherited_cover = if kind == LinkKind::Album {
            cover_image(entity)
        } else {
            None
        };
        entity
            .get("trackList")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|t| {
                t.get("entityType")
                    .and_then(Value::as_str)
                    .unwrap_or("track")
                    == "track"
            })
            .map(|t| SpotifyTrack {
                title: text(t, "title"),
                // shortcut: the embed joins artists in one string, so a name holding
                // a comma is split; the official Web API (#582 step 4) gives the list.
                artists: text(t, "subtitle")
                    .split(',')
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .map(String::from)
                    .collect(),
                album: album.clone(),
                duration_ms: t.get("duration").and_then(Value::as_u64).unwrap_or(0),
                uri: text(t, "uri"),
                year: release_year(t.get("releaseDate")).or(inherited_year),
                audio_preview_url: audio_preview_url(t.get("audioPreview")),
                cover_url: inherited_cover.clone(),
            })
            .collect()
    };
    Ok(SpotifyEntity {
        kind,
        name,
        tracks,
        cover_url: cover_image(entity).or_else(|| cover_url(entity)),
        // the embed page names no album artist apart from its tracks'
        artist: None,
        year: (kind == LinkKind::Album)
            .then(|| release_year(entity.get("releaseDate")))
            .flatten(),
    })
}

fn embed_url(link: &SpotifyLink) -> String {
    format!(
        "https://open.spotify.com/embed/{}/{}",
        link.kind.path(),
        link.id
    )
}

/// A downloaded embed page: a refused link (private, removed) is an error.
fn read_page(url: &str, status: reqwest::StatusCode, html: String) -> Result<String> {
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "spotify GET {url}: HTTP {status} (lien privé ou introuvable ?)"
        )));
    }
    Ok(html)
}

/// Reads a link the way Nuclear does (#852): one embed page gives the entity
/// and an anonymous token; albums, playlists and artists are then read whole
/// through the web player API, the embed page staying the fallback.
pub fn fetch(link: &SpotifyLink) -> Result<SpotifyEntity> {
    fetch_with(link, download_embed, crate::spotify_web::fetch)
}

fn fetch_with(
    link: &SpotifyLink,
    embed: impl FnOnce(&SpotifyLink) -> Result<String>,
    web: impl FnOnce(&SpotifyLink, &str) -> Result<SpotifyEntity>,
) -> Result<SpotifyEntity> {
    let data = next_data(&embed(link)?)?;
    let page = read_entity(&data)?;
    let Some(token) = session_token(&data).filter(|_| link.kind != LinkKind::Track) else {
        return Ok(page);
    };
    match web(link, &token) {
        Ok(mut full) => {
            // the web API has no 30 s previews: keep the embed page's (#872)
            for t in full
                .tracks
                .iter_mut()
                .filter(|t| t.audio_preview_url.is_none())
            {
                t.audio_preview_url = page
                    .tracks
                    .iter()
                    .find(|p| p.uri == t.uri)
                    .and_then(|p| p.audio_preview_url.clone());
            }
            Ok(full)
        }
        Err(e) => {
            tracing::warn!("spotify web player API: {e}; embed page used instead");
            Ok(page)
        }
    }
}

/// Downloads the embed page of a link: at most 100 playlist tracks and an
/// artist's top 10 on their own.
fn download_embed(link: &SpotifyLink) -> Result<String> {
    let url = embed_url(link);
    let resp = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!(
            "auris/",
            env!("CARGO_PKG_VERSION"),
            " (spotify-link)"
        ))
        .build()
        .map_err(|e| AurisError::other(format!("client HTTP : {e}")))?
        .get(&url)
        .send()
        .map_err(|e| AurisError::other(format!("spotify GET {url}: {e}")))?;
    let status = resp.status();
    let html = resp
        .text()
        .map_err(|e| AurisError::other(format!("spotify GET {url}: {e}")))?;
    read_page(&url, status, html)
}

#[cfg(test)]
#[path = "spotify_link_tests.rs"]
mod tests;
