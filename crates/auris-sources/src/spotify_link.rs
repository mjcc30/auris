//! Spotify links (#582): parse `open.spotify.com/…` and `spotify:…` links and
//! read their public metadata (titles, artists, durations) from the embed page
//! `open.spotify.com/embed/<kind>/<id>`, without an account. No audio is read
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
}

fn is_spotify_id(id: &str) -> bool {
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
fn release_year(v: Option<&Value>) -> Option<u32> {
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

/// Reads the `__NEXT_DATA__` JSON of an embed page.
pub fn parse_embed(html: &str) -> Result<SpotifyEntity> {
    let bad = |why: &str| AurisError::other(format!("page Spotify inattendue : {why}"));
    let start = html
        .find("<script id=\"__NEXT_DATA__\"")
        .and_then(|i| html[i..].find('>').map(|j| i + j + 1))
        .ok_or_else(|| bad("pas de __NEXT_DATA__"))?;
    let end = html[start..]
        .find("</script>")
        .ok_or_else(|| bad("script non fermé"))?;
    let data: Value =
        serde_json::from_str(&html[start..start + end]).map_err(|e| bad(&e.to_string()))?;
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
    })
}

fn embed_url(link: &SpotifyLink) -> String {
    format!(
        "https://open.spotify.com/embed/{}/{}",
        link.kind.path(),
        link.id
    )
}

/// Reads a downloaded embed page: a refused link (private, removed) is an error.
fn read_page(url: &str, status: reqwest::StatusCode, html: &str) -> Result<SpotifyEntity> {
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "spotify GET {url}: HTTP {status} (lien privé ou introuvable ?)"
        )));
    }
    parse_embed(html)
}

/// Downloads and reads the embed page of a link.
// shortcut: the embed page lists at most 50 playlist tracks and an artist's
// top 10; the official Web API (#582 step 4) lifts that limit.
pub fn fetch(link: &SpotifyLink) -> Result<SpotifyEntity> {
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
    read_page(&url, status, &html)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "4cOdK2wGLETKBW3PvgPWqT";

    fn link(kind: LinkKind) -> Option<SpotifyLink> {
        Some(SpotifyLink {
            kind,
            id: ID.into(),
        })
    }

    #[test]
    fn parses_web_links_and_uris() {
        let url = format!("https://open.spotify.com/track/{ID}");
        assert_eq!(parse_link(&url), link(LinkKind::Track));
        let url = format!("https://open.spotify.com/intl-fr/album/{ID}?si=abc123");
        assert_eq!(parse_link(&url), link(LinkKind::Album));
        let url = format!("  https://open.spotify.com/embed/playlist/{ID}  ");
        assert_eq!(parse_link(&url), link(LinkKind::Playlist));
        assert_eq!(
            parse_link(&format!("spotify:artist:{ID}")),
            link(LinkKind::Artist)
        );
    }

    #[test]
    fn rejects_other_links() {
        for bad in [
            format!("https://example.com/track/{ID}"),
            format!("https://open.spotify.com/show/{ID}"),
            "https://open.spotify.com/track/too-short".to_string(),
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPW-T".to_string(),
            format!("spotify:track:{ID}:extra"),
            format!("spotify:episode:{ID}"),
            String::new(),
        ] {
            assert_eq!(parse_link(&bad), None, "{bad}");
        }
    }

    fn page(entity: serde_json::Value) -> String {
        let data =
            serde_json::json!({"props": {"pageProps": {"state": {"data": {"entity": entity}}}}});
        format!(
            "<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{data}</script></html>"
        )
    }

    #[test]
    fn reads_a_track_page() {
        // visualIdentity.image measured on the live embed page 2026-12-20:
        // 64/300/640 px sources, the largest wins (#870)
        let html = page(serde_json::json!({
            "type": "track", "name": "Never Gonna Give You Up", "uri": "spotify:track:t1",
            "artists": [{"name": "Rick Astley"}, {"name": "Guest"}], "duration": 213560,
            "releaseDate": {"isoString": "1987-11-09T00:00:00Z"},
            "audioPreview": {"url": "https://p.scdn.co/mp3-preview/abc123", "format": "MP3_96"},
            "visualIdentity": {"image": [
                {"url": "https://img/64", "maxWidth": 64, "maxHeight": 64},
                {"url": "https://img/640", "maxWidth": 640, "maxHeight": 640},
                {"url": "https://img/300", "maxWidth": 300, "maxHeight": 300}
            ]}
        }));
        let e = parse_embed(&html).unwrap();
        assert_eq!(
            (e.kind, e.name.as_str()),
            (LinkKind::Track, "Never Gonna Give You Up")
        );
        assert_eq!(
            e.tracks,
            vec![SpotifyTrack {
                title: "Never Gonna Give You Up".into(),
                artists: vec!["Rick Astley".into(), "Guest".into()],
                album: None,
                duration_ms: 213560,
                uri: "spotify:track:t1".into(),
                year: Some(1987),
                audio_preview_url: Some("https://p.scdn.co/mp3-preview/abc123".into()),
                cover_url: Some("https://img/640".into()),
            }]
        );
        // the largest cover image is picked (#872)
        assert_eq!(e.cover_url.as_deref(), Some("https://img/640"));
    }

    #[test]
    fn album_tracks_inherit_the_album_cover_870() {
        // measured 2026-12-20: an album embed's trackList entries carry no
        // image of their own; the album cover applies to every track
        let html = page(serde_json::json!({
            "type": "album", "name": "Whenever You Need Somebody",
            "visualIdentity": {"image": [
                {"url": "https://img/640", "maxWidth": 640, "maxHeight": 640}
            ]},
            "trackList": [
                {"uri": "spotify:track:a1", "title": "T1", "subtitle": "Rick Astley",
                 "duration": 213573, "entityType": "track"},
                {"uri": "spotify:track:a2", "title": "T2", "subtitle": "Rick Astley",
                 "duration": 200000, "entityType": "track"}
            ]
        }));
        let e = parse_embed(&html).unwrap();
        assert_eq!(e.tracks.len(), 2);
        assert_eq!(e.tracks[0].cover_url.as_deref(), Some("https://img/640"));
        assert_eq!(e.tracks[1].cover_url.as_deref(), Some("https://img/640"));
    }

    #[test]
    fn playlist_tracks_get_no_cover_from_the_embed_870() {
        // measured 2026-12-20: the embed playlist page carries only the
        // playlist's own cover (coverArt / visualIdentity) — trackList entries
        // have no image. Per-track covers live on the public web page (#872),
        // so nothing is propagated here rather than the playlist cover.
        let html = page(serde_json::json!({
            "type": "playlist", "name": "Top",
            "coverArt": {"sources": [{"url": "https://img/pl"}]},
            "visualIdentity": {"image": [
                {"url": "https://img/pl640", "maxWidth": 640, "maxHeight": 640}
            ]},
            "trackList": [
                {"uri": "spotify:track:p1", "title": "VOGUE", "subtitle": "Don Toliver",
                 "duration": 187906, "entityType": "track"}
            ]
        }));
        let e = parse_embed(&html).unwrap();
        assert_eq!(e.tracks[0].cover_url, None);
    }

    #[test]
    fn no_visual_identity_means_no_cover_870() {
        let html =
            page(serde_json::json!({"type": "track", "name": "x", "uri": "spotify:track:t1"}));
        let e = parse_embed(&html).unwrap();
        assert_eq!(e.tracks[0].cover_url, None);
        // an empty image list is not a cover either
        let html = page(serde_json::json!({
            "type": "track", "name": "x", "uri": "spotify:track:t1",
            "visualIdentity": {"image": []}
        }));
        let e = parse_embed(&html).unwrap();
        assert_eq!(e.tracks[0].cover_url, None);
    }

    #[test]
    fn reads_album_and_playlist_track_lists() {
        let html = page(serde_json::json!({
            "type": "album", "name": "Whenever You Need Somebody",
            "releaseDate": {"isoString": "1987-11-09T00:00:00Z"},
            "coverArt": {"sources": [
                {"url": "https://i.scdn.co/image/ab67616d0000b273aa", "width": 300, "height": 300},
                {"url": "https://i.scdn.co/image/ab67616d0000b273bb", "width": 640, "height": 640}
            ]},
            "trackList": [
                {"uri": "spotify:track:a1", "title": "Never Gonna Give You Up",
                 "subtitle": "Rick Astley", "duration": 213573, "entityType": "track",
                 "audioPreview": {"url": "https://p.scdn.co/mp3-preview/album1", "format": "MP3_96"}}
            ]
        }));
        let e = parse_embed(&html).unwrap();
        assert_eq!(e.kind, LinkKind::Album);
        assert_eq!(
            e.tracks[0].album.as_deref(),
            Some("Whenever You Need Somebody")
        );
        // the album's release date applies to its tracks (#833)
        assert_eq!(e.tracks[0].year, Some(1987));
        // each track carries its own audioPreview (#872)
        assert_eq!(
            e.tracks[0].audio_preview_url.as_deref(),
            Some("https://p.scdn.co/mp3-preview/album1")
        );
        // coverArt.sources is used when visualIdentity is absent (#872)
        assert_eq!(
            e.cover_url.as_deref(),
            Some("https://i.scdn.co/image/ab67616d0000b273bb")
        );

        // playlists join the artists with ",<no-break space>" and may hold episodes
        let html = page(serde_json::json!({
            "type": "playlist", "name": "Top", "trackList": [
                {"uri": "spotify:track:p1", "title": "VOGUE", "subtitle": "Don Toliver,\u{a0}Tame Impala",
                 "duration": 187906, "entityType": "track",
                 "audioPreview": {"url": "https://p.scdn.co/mp3-preview/pl1", "format": "MP3_96"}},
                {"uri": "spotify:episode:e1", "title": "Talk", "subtitle": "Host",
                 "duration": 1000, "entityType": "episode"}
            ]
        }));
        let e = parse_embed(&html).unwrap();
        assert_eq!(e.tracks.len(), 1, "episodes are skipped");
        assert_eq!(e.tracks[0].artists, vec!["Don Toliver", "Tame Impala"]);
        assert_eq!(e.tracks[0].album, None);
        // a playlist has no release date to inherit
        assert_eq!(e.tracks[0].year, None);
        assert_eq!(
            e.tracks[0].audio_preview_url.as_deref(),
            Some("https://p.scdn.co/mp3-preview/pl1")
        );
        // no cover art in this minimal playlist page
        assert_eq!(e.cover_url, None);
    }

    #[test]
    fn unexpected_page_is_an_error() {
        assert!(parse_embed("<html>no data</html>").is_err());
        assert!(parse_embed(&page(serde_json::json!({"type": "show", "name": "x"}))).is_err());
    }

    #[test]
    fn embed_url_names_the_kind() {
        for (kind, path) in [
            (LinkKind::Track, "track"),
            (LinkKind::Album, "album"),
            (LinkKind::Playlist, "playlist"),
            (LinkKind::Artist, "artist"),
        ] {
            assert_eq!(
                embed_url(&link(kind).unwrap()),
                format!("https://open.spotify.com/embed/{path}/{ID}")
            );
        }
    }

    #[test]
    fn refused_page_is_an_error() {
        let html = page(serde_json::json!({"type": "track", "name": "x"}));
        assert!(read_page("u", reqwest::StatusCode::OK, &html).is_ok());
        assert!(read_page("u", reqwest::StatusCode::NOT_FOUND, &html).is_err());
    }

    /// Live check of the embed page format: `cargo test -p auris-sources -- --ignored spotify`.
    #[test]
    #[ignore = "network: open.spotify.com"]
    fn live_embed_page_still_parses() {
        let e =
            fetch(&parse_link(&format!("https://open.spotify.com/track/{ID}")).unwrap()).unwrap();
        assert_eq!(e.kind, LinkKind::Track);
        assert_eq!(e.tracks[0].artists, vec!["Rick Astley"]);
        assert!(e.tracks[0].duration_ms > 200_000);
        // the public cover art is read from visualIdentity.image (#870)
        assert!(
            e.tracks[0]
                .cover_url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://") && u.contains("spotifycdn.com")),
            "{:?}",
            e.tracks[0].cover_url
        );
    }
}
