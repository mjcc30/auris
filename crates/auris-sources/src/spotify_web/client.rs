//! Spotify web player GraphQL API (`pathfinder`, #832): albums, playlists and
//! artists read with the persisted queries of open.spotify.com, under the
//! anonymous token. Gives the full track lists the embed page cuts.

use auris_core::{AurisError, Result};
use serde_json::{Value, json};

use crate::spotify_link::{LinkKind, SpotifyEntity, SpotifyLink, SpotifyTrack, release_year};

pub(crate) const PATHFINDER_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";

/// A persisted query: its name and the sha256 of its text, both taken from
/// the web player bundle (they change when Spotify ships a new query text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Op {
    pub(crate) name: &'static str,
    pub(crate) hash: &'static str,
}

const GET_ALBUM: Op = Op {
    name: "getAlbum",
    hash: "0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f",
};
const FETCH_PLAYLIST: Op = Op {
    name: "fetchPlaylist",
    hash: "9d10e82a075b6d371a5a8161fc8b1b802ca55971d52bb79d127a0251a432c57e",
};
const ARTIST_OVERVIEW: Op = Op {
    name: "queryArtistOverview",
    hash: "eafb1620d783ece118e72fbfede2b0064483e029d3c1aafafa1c2de0e25a89e7",
};

/// Page sizes the web player itself asks for.
const ALBUM_PAGE: usize = 50;
const PLAYLIST_PAGE: usize = 100;
/// Bound on the pages read for one link (10 000 playlist tracks).
const MAX_PAGES: usize = 100;

/// Request body of a persisted query.
pub(crate) fn query_body(op: Op, variables: Value) -> Value {
    json!({
        "operationName": op.name,
        "variables": variables,
        "extensions": {"persistedQuery": {"version": 1, "sha256Hash": op.hash}},
    })
}

/// One page of a track list.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Page {
    pub(crate) name: String,
    /// Items in the whole list, tracks or not.
    pub(crate) total: usize,
    /// Items in this page, tracks or not: the offset of the next page.
    pub(crate) items: usize,
    pub(crate) tracks: Vec<SpotifyTrack>,
    /// Header of the album view (#852), see [`SpotifyEntity`].
    pub(crate) artist: Option<String>,
    pub(crate) year: Option<u32>,
    pub(crate) cover_url: Option<String>,
}

fn text(v: &Value, pointer: &str) -> String {
    v.pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// The largest image of a `sources` list (`[{url, width, height}]`); the
/// first one when none has a size (artist top tracks, playlist images).
fn largest(sources: Option<&Value>) -> Option<String> {
    let mut best: Option<(u64, &str)> = None;
    for s in sources?.as_array()? {
        let Some(url) = s
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        let width = s.get("width").and_then(Value::as_u64).unwrap_or(0);
        if best.is_none_or(|(w, _)| width > w) {
            best = Some((width, url));
        }
    }
    best.map(|(_, url)| url.to_string())
}

/// Names joined the way the album view shows them, `None` when empty.
fn joined(names: Vec<String>) -> Option<String> {
    (!names.is_empty()).then(|| names.join(", "))
}

fn artist_names(v: &Value) -> Vec<String> {
    v.pointer("/artists/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|a| text(a, "/profile/name"))
        .filter(|a| !a.is_empty())
        .collect()
}

/// A pathfinder track (`album` when the track has no `albumOfTrack`).
fn track(t: &Value, album: Option<&str>) -> SpotifyTrack {
    let artists = artist_names(t);
    let duration_ms = [
        "/duration/totalMilliseconds",
        "/trackDuration/totalMilliseconds",
    ]
    .iter()
    .find_map(|p| t.pointer(p).and_then(Value::as_u64))
    .unwrap_or(0);
    let own_album = text(t, "/albumOfTrack/name");
    SpotifyTrack {
        title: text(t, "/name"),
        artists,
        album: if own_album.is_empty() {
            album.map(String::from)
        } else {
            Some(own_album)
        },
        duration_ms,
        uri: text(t, "/uri"),
        year: release_year(t.pointer("/albumOfTrack/date")),
        // pathfinder answers carry no 30 s preview (measured 2026-12-21)
        audio_preview_url: None,
        cover_url: largest(t.pointer("/albumOfTrack/coverArt/sources")),
    }
}

/// The entity under `data/<key>`; an error when Spotify answers `NotFound`,
/// `GenericError`… instead of the entity.
fn entity<'a>(v: &'a Value, key: &str, typename: &str) -> Result<&'a Value> {
    let e = v
        .pointer(&format!("/data/{key}"))
        .filter(|e| !e.is_null())
        .ok_or_else(|| AurisError::other(format!("spotify {key} : réponse inattendue")))?;
    match e.get("__typename").and_then(Value::as_str) {
        Some(t) if t != typename => Err(AurisError::other(format!(
            "spotify {key} : {t} (lien privé ou introuvable ?)"
        ))),
        _ => Ok(e),
    }
}

fn count(v: &Value, pointer: &str) -> usize {
    v.pointer(pointer).and_then(Value::as_u64).unwrap_or(0) as usize
}

pub(crate) fn parse_album(v: &Value) -> Result<Page> {
    let album = entity(v, "albumUnion", "Album")?;
    let name = text(album, "/name");
    let year = release_year(album.get("date"));
    let cover_url = largest(album.pointer("/coverArt/sources"));
    let items = album
        .pointer("/tracksV2/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Ok(Page {
        total: count(album, "/tracksV2/totalCount"),
        items: items.len(),
        // an album's tracks share its date and cover
        tracks: items
            .iter()
            .filter_map(|i| i.get("track"))
            .map(|t| SpotifyTrack {
                year,
                cover_url: cover_url.clone(),
                ..track(t, Some(&name))
            })
            .collect(),
        artist: joined(artist_names(album)),
        year,
        cover_url,
        name,
    })
}

pub(crate) fn parse_playlist(v: &Value) -> Result<Page> {
    let playlist = entity(v, "playlistV2", "Playlist")?;
    let items = playlist
        .pointer("/content/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Ok(Page {
        name: text(playlist, "/name"),
        total: count(playlist, "/content/totalCount"),
        items: items.len(),
        // `itemV2` in the current query, `item` in older ones; episodes and
        // local files are skipped
        tracks: items
            .iter()
            .filter_map(|i| i.get("itemV2").or_else(|| i.get("item")))
            .filter_map(|i| i.get("data"))
            .filter(|d| d.get("__typename").and_then(Value::as_str) == Some("Track"))
            .map(|d| track(d, None))
            .collect(),
        artist: Some(text(playlist, "/ownerV2/data/name")).filter(|o| !o.is_empty()),
        year: None,
        cover_url: largest(playlist.pointer("/images/items/0/sources")),
    })
}

pub(crate) fn parse_artist(v: &Value) -> Result<Page> {
    let artist = entity(v, "artistUnion", "Artist")?;
    let items = artist
        .pointer("/discography/topTracks/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Ok(Page {
        name: text(artist, "/profile/name"),
        total: items.len(),
        items: items.len(),
        tracks: items
            .iter()
            .filter_map(|i| i.get("track"))
            .map(|t| track(t, None))
            .collect(),
        artist: None,
        year: None,
        cover_url: largest(artist.pointer("/visuals/avatarImage/sources")),
    })
}

type Parser = fn(&Value) -> Result<Page>;

/// The entity named by the first page of its list.
fn entity_of(kind: LinkKind, first: Page) -> SpotifyEntity {
    SpotifyEntity {
        kind,
        name: first.name,
        tracks: first.tracks,
        cover_url: first.cover_url,
        artist: first.artist,
        year: first.year,
    }
}

/// Reads a whole album, playlist or artist through `query`, page after page.
pub(crate) fn fetch_with(
    link: &SpotifyLink,
    mut query: impl FnMut(Op, Value) -> Result<Value>,
) -> Result<SpotifyEntity> {
    let uri = format!("spotify:{}:{}", link.kind.path(), link.id);
    let (op, page_size, parse): (Op, usize, Parser) = match link.kind {
        LinkKind::Album => (GET_ALBUM, ALBUM_PAGE, parse_album),
        LinkKind::Playlist => (FETCH_PLAYLIST, PLAYLIST_PAGE, parse_playlist),
        LinkKind::Artist => {
            let page = parse_artist(&query(
                ARTIST_OVERVIEW,
                json!({"uri": uri, "locale": "", "includePrerelease": true}),
            )?)?;
            return Ok(entity_of(link.kind, page));
        }
        LinkKind::Track => {
            return Err(AurisError::other(
                "spotify pathfinder : piste seule non lue ici",
            ));
        }
    };
    let mut entity: Option<SpotifyEntity> = None;
    let mut offset = 0;
    for _ in 0..MAX_PAGES {
        let page = parse(&query(
            op,
            json!({"uri": uri, "locale": "", "offset": offset, "limit": page_size,
                   "enableWatchFeedEntrypoint": false}),
        )?)?;
        let (items, total) = (page.items, page.total);
        match entity.as_mut() {
            Some(e) => e.tracks.extend(page.tracks),
            None => entity = Some(entity_of(link.kind, page)),
        }
        offset += items;
        if items == 0 || offset >= total {
            break;
        }
    }
    entity.ok_or_else(|| AurisError::other("spotify pathfinder : aucune page lue"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "1ATL5GLyefJaxhQzSPVrLX";

    fn link(kind: LinkKind) -> SpotifyLink {
        SpotifyLink {
            kind,
            id: ID.into(),
        }
    }

    fn artists(names: &[&str]) -> Value {
        json!({"items": names.iter().map(|n| json!({"profile": {"name": n}, "uri": "spotify:artist:x"})).collect::<Vec<_>>()})
    }

    /// An album page shaped like the real `getAlbum` answer.
    fn album_page(total: usize, offset: usize, len: usize) -> Value {
        let items: Vec<Value> = (offset..offset + len)
            .map(|i| {
                json!({"uid": format!("u{i}"), "track": {
                    "name": format!("T{i}"), "uri": format!("spotify:track:t{i}"),
                    "artists": artists(&["Drake", "JAŸ-Z"]),
                    "duration": {"totalMilliseconds": 200_000 + i}, "trackNumber": i + 1
                }})
            })
            .collect();
        // header fields as measured on the live answer, 2026-12-21 (#852)
        json!({"data": {"albumUnion": {"__typename": "Album", "name": "Scorpion",
            "artists": artists(&["Drake"]),
            "date": {"isoString": "2018-06-29T00:00:00Z", "precision": "DAY"},
            "coverArt": {"sources": [
                {"url": "https://i.scdn.co/image/a300", "width": 300, "height": 300},
                {"url": "https://i.scdn.co/image/a640", "width": 640, "height": 640},
                {"url": "https://i.scdn.co/image/a64", "width": 64, "height": 64}
            ]},
            "tracksV2": {"totalCount": total, "items": items}}}})
    }

    #[test]
    fn query_body_names_the_persisted_query() {
        let body = query_body(GET_ALBUM, json!({"uri": "u"}));
        assert_eq!(body["operationName"], "getAlbum");
        assert_eq!(body["variables"]["uri"], "u");
        assert_eq!(body["extensions"]["persistedQuery"]["version"], 1);
        assert_eq!(
            body["extensions"]["persistedQuery"]["sha256Hash"],
            GET_ALBUM.hash
        );
    }

    #[test]
    fn reads_an_album_page() {
        let page = parse_album(&album_page(25, 10, 1)).unwrap();
        assert_eq!(
            (page.name.as_str(), page.total, page.items),
            ("Scorpion", 25, 1)
        );
        assert_eq!(
            page.tracks,
            vec![SpotifyTrack {
                title: "T10".into(),
                artists: vec!["Drake".into(), "JAŸ-Z".into()],
                album: Some("Scorpion".into()),
                duration_ms: 200_010,
                uri: "spotify:track:t10".into(),
                // the album's date and cover apply to its tracks (#852)
                year: Some(2018),
                // pathfinder has no 30 s preview (measured 2026-12-21)
                audio_preview_url: None,
                cover_url: Some("https://i.scdn.co/image/a640".into()),
            }]
        );
        // header of the album view (#852): artist, year, largest cover
        assert_eq!(page.artist.as_deref(), Some("Drake"));
        assert_eq!(page.year, Some(2018));
        assert_eq!(
            page.cover_url.as_deref(),
            Some("https://i.scdn.co/image/a640")
        );
    }

    #[test]
    fn reads_a_playlist_page_and_skips_episodes() {
        let v = json!({"data": {"playlistV2": {"__typename": "Playlist", "name": "All Out 2000s",
        "ownerV2": {"data": {"__typename": "User", "name": "Spotify"}},
        "images": {"items": [{"sources": [
            {"url": "https://i.scdn.co/image/pl", "width": null, "height": null}
        ]}]},
        "content": {"totalCount": 150, "items": [
            {"uid": "a", "itemV2": {"__typename": "TrackResponseWrapper", "data": {
                "__typename": "Track", "name": "Oops!...I Did It Again",
                "uri": "spotify:track:p1", "artists": artists(&["Britney Spears"]),
                "albumOfTrack": {"name": "Oops!... I Did It Again", "uri": "spotify:album:x",
                    "date": {"isoString": "2000-05-16T00:00:00Z", "precision": "DAY"},
                    "coverArt": {"sources": [
                        {"url": "https://i.scdn.co/image/o300", "width": 300, "height": 300},
                        {"url": "https://i.scdn.co/image/o640", "width": 640, "height": 640}
                    ]}},
                "trackDuration": {"totalMilliseconds": 211_160}}}},
            {"uid": "b", "item": {"data": {"__typename": "Track", "name": "Old",
                "uri": "spotify:track:p2", "artists": artists(&["A"]),
                "trackDuration": {"totalMilliseconds": 1}}}},
            {"uid": "c", "itemV2": {"data": {"__typename": "Episode", "name": "Talk",
                "uri": "spotify:episode:e1"}}}
        ]}}}});
        let page = parse_playlist(&v).unwrap();
        assert_eq!((page.total, page.items), (150, 3));
        assert_eq!(page.tracks.len(), 2, "the episode is skipped");
        let t = &page.tracks[0];
        assert_eq!(t.artists, vec!["Britney Spears"]);
        assert_eq!(t.album.as_deref(), Some("Oops!... I Did It Again"));
        assert_eq!(t.duration_ms, 211_160);
        assert_eq!(page.tracks[1].album, None);
        // each playlist track carries its own album's date and cover (#852)
        assert_eq!(t.year, Some(2000));
        assert_eq!(t.cover_url.as_deref(), Some("https://i.scdn.co/image/o640"));
        let old = &page.tracks[1];
        assert_eq!((old.year, old.cover_url.as_deref()), (None, None));
        // header: the owner, the playlist's own image, no year
        assert_eq!(page.artist.as_deref(), Some("Spotify"));
        assert_eq!(
            page.cover_url.as_deref(),
            Some("https://i.scdn.co/image/pl")
        );
        assert_eq!(page.year, None);
    }

    #[test]
    fn reads_the_top_tracks_of_an_artist() {
        let v = json!({"data": {"artistUnion": {"__typename": "Artist", "profile": {"name": "Drake"},
            "visuals": {"avatarImage": {"sources": [
                {"url": "https://i.scdn.co/image/d640", "width": 640, "height": 640},
                {"url": "https://i.scdn.co/image/d160", "width": 160, "height": 160}
            ]}},
            "discography": {"topTracks": {"items": [{"uid": "u", "track": {
                "name": "One Dance", "uri": "spotify:track:1zi7xx7UVEFkmKfv06H8x0",
                "artists": artists(&["Drake", "Wizkid", "Kyla"]),
                // measured 2026-12-21: top-track covers carry no size, largest first
                "albumOfTrack": {"uri": "spotify:album:40GMAhriYJRO1rsY4YdrZb",
                    "coverArt": {"sources": [
                        {"url": "https://i.scdn.co/image/t300"},
                        {"url": "https://i.scdn.co/image/t64"}
                    ]}},
                "duration": {"totalMilliseconds": 173_986}}}]}}}}});
        let page = parse_artist(&v).unwrap();
        assert_eq!(page.name, "Drake");
        assert_eq!(page.tracks[0].title, "One Dance");
        assert_eq!(page.tracks[0].artists.len(), 3);
        assert_eq!(page.tracks[0].album, None, "no album name in the answer");
        // an unsized cover list keeps its first entry (#852)
        assert_eq!(
            page.tracks[0].cover_url.as_deref(),
            Some("https://i.scdn.co/image/t300")
        );
        assert_eq!(
            page.cover_url.as_deref(),
            Some("https://i.scdn.co/image/d640")
        );
        // the artist is the entity itself: no separate header artist
        assert_eq!((page.artist, page.year), (None, None));
    }

    #[test]
    fn an_error_answer_is_an_error() {
        let not_found = json!({"data": {"playlistV2": {"__typename": "NotFound", "message": "x"}}});
        assert!(parse_playlist(&not_found).is_err());
        assert!(parse_album(&json!({"data": {"albumUnion": null}})).is_err());
        assert!(parse_artist(&json!({"errors": [{"message": "PersistedQueryNotFound"}]})).is_err());
    }

    #[test]
    fn reads_every_page_of_an_album() {
        let mut offsets = Vec::new();
        let e = fetch_with(&link(LinkKind::Album), |op, vars| {
            assert_eq!(op, GET_ALBUM);
            assert_eq!(vars["uri"], format!("spotify:album:{ID}"));
            assert_eq!(vars["limit"], ALBUM_PAGE);
            let offset = vars["offset"].as_u64().unwrap() as usize;
            offsets.push(offset);
            Ok(album_page(120, offset, ALBUM_PAGE.min(120 - offset)))
        })
        .unwrap();
        assert_eq!(offsets, vec![0, 50, 100]);
        assert_eq!((e.kind, e.name.as_str()), (LinkKind::Album, "Scorpion"));
        assert_eq!(e.tracks.len(), 120);
        assert_eq!(e.tracks[119].title, "T119");
        // the header of the first page names the entity (#852)
        assert_eq!(
            (e.artist.as_deref(), e.year, e.cover_url.as_deref()),
            (
                Some("Drake"),
                Some(2018),
                Some("https://i.scdn.co/image/a640")
            )
        );
    }

    #[test]
    fn stops_on_an_empty_page() {
        let mut calls = 0;
        let e = fetch_with(&link(LinkKind::Album), |_, _| {
            calls += 1;
            Ok(album_page(500, 0, if calls == 1 { 2 } else { 0 }))
        })
        .unwrap();
        assert_eq!((calls, e.tracks.len()), (2, 2));
    }

    #[test]
    fn a_failed_page_fails_the_link() {
        let r = fetch_with(&link(LinkKind::Playlist), |_, _| {
            Err(AurisError::other("HTTP 429"))
        });
        assert!(r.is_err());
        assert!(fetch_with(&link(LinkKind::Track), |_, _| unreachable!()).is_err());
    }

    #[test]
    fn an_artist_is_one_overview_query() {
        let mut ops = Vec::new();
        fetch_with(&link(LinkKind::Artist), |op, vars| {
            ops.push(op);
            assert_eq!(vars["uri"], format!("spotify:artist:{ID}"));
            Ok(json!({"data": {"artistUnion": {"__typename": "Artist",
                "profile": {"name": "Drake"}, "discography": {"topTracks": {"items": []}}}}}))
        })
        .unwrap();
        assert_eq!(ops, vec![ARTIST_OVERVIEW]);
    }
}
