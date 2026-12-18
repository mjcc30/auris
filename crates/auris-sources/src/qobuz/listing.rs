//! Qobuz listings: discover, magazine, favorites, folders and search.

use auris_core::{AurisError, BrowseEntry, Result};
use serde_json::Value;

use super::client::QobuzClient;
use super::entries::*;

/// Magazine front-page buckets: first matching `section_slug` wins
/// (`/news/editor-picks` counts as editor-picks, not plain news).
pub(super) const STORY_SECTIONS: [(&str, &str); 7] = [
    ("editor-picks", "À la une"),
    ("news", "Actualités"),
    ("interviews", "Interviews"),
    ("hi-fi", "Hi-Fi"),
    ("panoramas", "Panoramas"),
    ("videos", "Vidéos"),
    ("other", "Autres"),
];

pub(super) fn story_bucket(s: &Value) -> &'static str {
    let slugs: Vec<&str> = s
        .get("section_slugs")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    for (slug, _) in STORY_SECTIONS.iter().take(STORY_SECTIONS.len() - 1) {
        if slugs.iter().any(|s| s.contains(&format!("/{slug}"))) {
            return slug;
        }
    }
    "other"
}

/// Album sections of the web-player discover page (#510):
/// (rel path, label, discover/* endpoint, album/getFeatured fallback type).
pub(super) const DISCOVER_SECTIONS: [(&str, &str, &str, &str); 8] = [
    (
        "discover/new-releases",
        "Nouveautés",
        "/discover/newReleases",
        "new-releases",
    ),
    (
        "discover/best-sellers",
        "Meilleures ventes",
        "",
        "best-sellers",
    ),
    (
        "discover/most-streamed",
        "Les plus écoutés",
        "/discover/mostStreamed",
        "most-streamed",
    ),
    (
        "discover/editor-picks",
        "Sélections de la rédaction",
        "",
        "editor-picks",
    ),
    (
        "discover/press-awards",
        "Distinctions de la presse",
        "/discover/pressAward",
        "press-awards",
    ),
    (
        "discover/ideal-discography",
        "Discothèque idéale",
        "/discover/idealDiscography",
        "ideal-discography",
    ),
    (
        "discover/qobuzissims",
        "Qobuzissims",
        "/discover/qobuzissims",
        "qobuzissims",
    ),
    (
        "discover/album-of-the-week",
        "Album de la semaine",
        "/discover/albumOfTheWeek",
        "",
    ),
];

/// One discover album section (#510): web-player `discover/*` endpoint
/// first, `album/getFeatured` fallback when the endpoint is absent/failed.
pub(super) fn discover_section(
    client: &QobuzClient,
    src_id: &str,
    rel: &str,
) -> Result<Vec<BrowseEntry>> {
    let (_, _, disc, featured) = DISCOVER_SECTIONS
        .iter()
        .find(|(p, ..)| *p == rel)
        .ok_or_else(|| AurisError::other(format!("chemin qobuz inconnu: {rel}")))?;
    if !disc.is_empty()
        && let Ok(body) = client.get(disc, &[("limit", "50".into()), ("offset", "0".into())])
    {
        return Ok(items_of(&body, "albums")
            .into_iter()
            .map(|a| album_dir(src_id, a))
            .collect());
    }
    let body = client.get(
        "/album/getFeatured",
        &[
            ("type", featured.to_string()),
            ("limit", "50".into()),
            ("offset", "0".into()),
        ],
    )?;
    Ok(items_of(&body, "albums")
        .into_iter()
        .map(|a| album_dir(src_id, a))
        .collect())
}

/// Editorial playlists (`discover/playlists`, optionally filtered by
/// `tag_slug`), with `playlist/getFeatured` fallback (#510).
pub(super) fn editorial_playlists(
    client: &QobuzClient,
    src_id: &str,
    tag_slug: Option<&str>,
) -> Result<Vec<BrowseEntry>> {
    let mut params = vec![("limit", "50".into()), ("offset", "0".into())];
    if let Some(slug) = tag_slug {
        params.push(("tag_slug", slug.to_string()));
    }
    if let Ok(body) = client.get("/discover/playlists", &params) {
        return Ok(items_of(&body, "playlists")
            .into_iter()
            .filter_map(|p| playlist_dir(src_id, p, true))
            .collect());
    }
    let body = client.get(
        "/playlist/getFeatured",
        &[("type", "editor-picks".into()), ("limit", "50".into())],
    )?;
    Ok(items_of(&body, "playlists")
        .into_iter()
        .filter_map(|p| playlist_dir(src_id, p, true))
        .collect())
}

/// New releases of followed artists + labels ("followed releases"
/// on play.qobuz.com/discover, #510).
pub(super) fn followed_releases(client: &QobuzClient, src_id: &str) -> Result<Vec<BrowseEntry>> {
    let mut out = Vec::new();
    for kind in ["artists", "labels"] {
        if let Ok(body) = client.get(
            "/favorite/getNewReleases",
            &[("type", kind.into()), ("limit", "50".into())],
        ) {
            out.extend(
                items_of(&body, kind)
                    .into_iter()
                    .map(|a| album_dir(src_id, a)),
            );
        }
    }
    Ok(dedup_entries(out))
}

/// Stories of one magazine front-page bucket (#510).
pub(super) fn story_section(
    client: &QobuzClient,
    src_id: &str,
    bucket: &str,
) -> Result<Vec<BrowseEntry>> {
    let body = client.get(
        "/story/search",
        &[
            ("query", "a".into()),
            ("limit", "200".into()),
            ("offset", "0".into()),
        ],
    )?;
    Ok(items_of(&body, "stories")
        .into_iter()
        .filter(|s| story_bucket(s) == bucket)
        .filter_map(|s| story_entry(src_id, s))
        .collect())
}

/// One favorites category of the personal library (play.qobuz.com
/// /user-library, #510). `playlists` goes through `getUserPlaylists`
/// (`favorite/getUserFavorites` rejects it), the other types through
/// `favorite/getUserFavorites` (`favorite/get` 503s on labels/awards).
pub(super) fn favorites_listing(
    client: &QobuzClient,
    src_id: &str,
    kind: &str,
) -> Result<Vec<BrowseEntry>> {
    let (_, uid) = client.ensure_session()?;
    if kind == "playlists" {
        let body = client.get(
            "/playlist/getUserPlaylists",
            &[
                ("user_id", uid),
                ("limit", "100".into()),
                ("offset", "0".into()),
            ],
        )?;
        return Ok(items_of(&body, "playlists")
            .into_iter()
            .filter_map(|p| playlist_dir(src_id, p, false))
            .collect());
    }
    let body = client.get(
        "/favorite/getUserFavorites",
        &[
            ("user_id", uid),
            ("type", kind.into()),
            ("limit", "200".into()),
        ],
    )?;
    Ok(match kind {
        "albums" => items_of(&body, "albums")
            .into_iter()
            .map(|a| album_dir(src_id, a))
            .collect(),
        "artists" => items_of(&body, "artists")
            .into_iter()
            .map(|a| artist_dir(src_id, a))
            .collect(),
        "tracks" => items_of(&body, "tracks")
            .into_iter()
            .filter_map(|t| {
                let id = get_str(t, "id")?;
                Some(track_entry(
                    src_id,
                    &id,
                    &track_name(t),
                    track_format(t),
                    track_meta(t, None),
                ))
            })
            .collect(),
        "labels" => items_of(&body, "labels")
            .into_iter()
            .filter_map(|l| label_dir(src_id, l))
            .collect(),
        "awards" => items_of(&body, "awards")
            .into_iter()
            .filter_map(|a| award_dir(src_id, a))
            .collect(),
        "articles" => items_of(&body, "articles")
            .into_iter()
            .filter_map(|s| story_entry(src_id, s))
            .collect(),
        _ => return Err(AurisError::other(format!("favoris qobuz inconnus: {kind}"))),
    })
}

/// Qobuz navigation (synchronous, offloaded to spawn_blocking by the
/// backend). Tree mirrors play.qobuz.com (#510): root = Discover /
/// Magazine / Favorites / My playlists (French labels, as before).
pub(super) fn list_sync(
    client: &QobuzClient,
    src_id: &str,
    rel_path: &str,
) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
            dir(src_id, "discover", "Découvrir"),
            dir(src_id, "magazine", "Magazine"),
            dir(src_id, "favorites", "Favoris"),
            dir(src_id, "playlists", "Mes playlists"),
        ]),
        "discover" => {
            let mut out: Vec<BrowseEntry> = DISCOVER_SECTIONS
                .iter()
                .map(|(p, label, ..)| dir(src_id, p, label))
                .collect();
            out.push(dir(src_id, "discover/followed-releases", "Sorties suivies"));
            out.push(dir(src_id, "discover/playlists", "Playlists Qobuz"));
            out.push(dir(src_id, "discover/tags", "Tags"));
            Ok(out)
        }
        "discover/followed-releases" => followed_releases(client, src_id),
        "discover/playlists" => editorial_playlists(client, src_id, None),
        "discover/tags" => {
            let body = client.get("/playlist/getTags", &[("limit", "200".into())])?;
            Ok(body
                .get("tags")
                .and_then(|t| t.as_array())
                .map(|tags| {
                    tags.iter()
                        .filter(|t| {
                            t.get("is_discover")
                                .and_then(|d| d.as_bool())
                                .unwrap_or(false)
                        })
                        .filter_map(|t| tag_dir(src_id, t))
                        .collect()
                })
                .unwrap_or_default())
        }
        "magazine" => Ok(vec![
            dir(src_id, "magazine/stories", "Stories"),
            dir(src_id, "magazine/awards", "Distinctions de la presse"),
        ]),
        "magazine/stories" => Ok(STORY_SECTIONS
            .iter()
            .map(|(slug, label)| dir(src_id, &format!("magazine/stories/{slug}"), label))
            .collect()),
        "magazine/awards" => {
            let body = client.get("/award/explore", &[("limit", "50".into())])?;
            Ok(items_of(&body, "awards")
                .into_iter()
                .filter_map(|a| award_dir(src_id, a))
                .collect())
        }
        "favorites" => Ok(vec![
            dir(src_id, "favorites/albums", "Albums"),
            dir(src_id, "favorites/artists", "Artistes"),
            dir(src_id, "favorites/tracks", "Pistes"),
            dir(src_id, "favorites/playlists", "Playlists"),
            dir(src_id, "favorites/labels", "Labels"),
            dir(src_id, "favorites/awards", "Récompenses"),
            dir(src_id, "favorites/articles", "Articles"),
        ]),
        "playlists" => favorites_listing(client, src_id, "playlists"),
        other => {
            if let Some(rest) = other.strip_prefix("discover/") {
                if let Some(slug) = rest.strip_prefix("tag/") {
                    return editorial_playlists(client, src_id, Some(slug));
                }
                return discover_section(client, src_id, other);
            }
            if let Some(bucket) = other.strip_prefix("magazine/stories/") {
                return story_section(client, src_id, bucket);
            }
            if let Some(kind) = other.strip_prefix("favorites/") {
                return favorites_listing(client, src_id, kind);
            }
            if let Some(id) = other.strip_prefix("album/") {
                // #538: /album/get rejects extra=tracks (HTTP 400) — tracks
                // are part of the default response, only `limit` is needed.
                let body = client.get(
                    "/album/get",
                    &[("album_id", id.to_string()), ("limit", "200".into())],
                )?;
                // the album cover doubles as track cover until track/get runs
                if let Some(img) = image_of(&body)
                    && let Some(tracks) = body
                        .get("tracks")
                        .and_then(|t| t.get("items"))
                        .and_then(|i| i.as_array())
                {
                    for t in tracks {
                        if let Some(tid) = get_str(t, "id") {
                            cache_cover("track", &tid, Some(img.clone()));
                        }
                    }
                }
                return Ok(album_tracks(src_id, &body));
            }
            if let Some(id) = other.strip_prefix("artist/") {
                let body = client.get(
                    "/artist/get",
                    &[
                        ("artist_id", id.to_string()),
                        ("extra", "albums".into()),
                        ("limit", "100".into()),
                    ],
                )?;
                cache_cover("artist", id, image_of(&body));
                return Ok(items_of(&body, "albums")
                    .into_iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("playlist/") {
                let body = client.get(
                    "/playlist/get",
                    &[
                        ("playlist_id", id.to_string()),
                        ("extra", "tracks".into()),
                        ("limit", "500".into()),
                    ],
                )?;
                cache_cover("playlist", id, playlist_image_of(&body));
                return Ok(items_of(&body, "tracks")
                    .into_iter()
                    .filter_map(|t| playlist_track_entry(src_id, t))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("label/") {
                let body = client.get(
                    "/label/getAlbums",
                    &[("label_id", id.to_string()), ("limit", "100".into())],
                )?;
                return Ok(items_of(&body, "albums")
                    .into_iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("award/") {
                let body = client.get(
                    "/award/getAlbums",
                    &[("award_id", id.to_string()), ("limit", "100".into())],
                )?;
                return Ok(items_of(&body, "awards")
                    .into_iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(client, src_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin qobuz inconnu: {rel_path}"
            )))
        }
    }
}

/// Qobuz search (albums + artists + tracks).
pub(super) fn search_sync(
    client: &QobuzClient,
    src_id: &str,
    query: &str,
) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let body = client.get(
        "/search",
        &[
            ("query", q.to_string()),
            ("limit", "20".into()),
            ("type", "albums,artists,tracks".into()),
        ],
    )?;
    let mut out = Vec::new();
    if let Some(albums) = body
        .get("albums")
        .and_then(|a| a.get("items"))
        .and_then(|i| i.as_array())
    {
        out.extend(albums.iter().map(|a| album_dir(src_id, a)));
    }
    if let Some(artists) = body
        .get("artists")
        .and_then(|a| a.get("items"))
        .and_then(|i| i.as_array())
    {
        out.extend(artists.iter().map(|a| artist_dir(src_id, a)));
    }
    if let Some(tracks) = body
        .get("tracks")
        .and_then(|a| a.get("items"))
        .and_then(|i| i.as_array())
    {
        out.extend(tracks.iter().filter_map(|t| {
            let id = get_str(t, "id")?;
            Some(track_entry(
                src_id,
                &id,
                &track_name(t),
                track_format(t),
                track_meta(t, None),
            ))
        }));
    }
    // magazine articles matching the query (story/search requires a query)
    if let Ok(sb) = client.get(
        "/story/search",
        &[
            ("query", q.to_string()),
            ("limit", "10".into()),
            ("offset", "0".into()),
        ],
    ) {
        out.extend(
            items_of(&sb, "stories")
                .into_iter()
                .filter_map(|s| story_entry(src_id, s)),
        );
    }
    Ok(out)
}

/// Entry of a single track (`track/<id>`), so playing it from search or a
/// card carries its tags (#714). Other paths: `None` (parent listing).
pub(super) fn stat_sync(
    client: &QobuzClient,
    src_id: &str,
    rel: &str,
) -> Result<Option<BrowseEntry>> {
    let Some(id) = rel.strip_prefix("track/") else {
        return Ok(None);
    };
    let t = client.get("/track/get", &[("track_id", id.to_string())])?;
    if let Some(album) = t.get("album") {
        cache_cover("track", id, image_of(album));
    }
    Ok(Some(track_entry(
        src_id,
        id,
        &track_name(&t),
        track_format(&t),
        track_meta(&t, None),
    )))
}
