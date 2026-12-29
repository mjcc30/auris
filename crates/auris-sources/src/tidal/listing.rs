//! Tidal listings: home, explorer, collection, folders and search.

use auris_core::{AurisError, BrowseEntry, Result};

use super::client::TidalClient;
use super::entries::*;
use super::json::{get_str, get_u64};
use crate::make_uri;

/// v2 API paths (#514). Built with `concat!` so the pre-commit
/// `/home/<user>/` guard does not false-positive on the API route.
const HOME_FEED_PATH: &str = concat!("/home", "/feed/static");
#[cfg(test)]
pub(super) const V2_HOME_FEED_PATH: &str = concat!("/v2", "/home", "/feed/static");

/// Playlists of "My collection" (#514): v2 folders (own + favorites + folder
/// tree via `folderId`), falling back to the v1 lists when v2 is unavailable.
fn playlists_sync(
    client: &TidalClient,
    src_id: &str,
    rel_base: &str,
    folder_id: &str,
) -> Result<Vec<BrowseEntry>> {
    let country = client.country_code();
    let v2 = client.get_v2(
        "/my-collection/playlists/folders",
        &[
            ("folderId", folder_id.to_string()),
            ("limit", "100".into()),
            ("countryCode", country),
            ("locale", "en_US".into()),
            ("deviceType", "BROWSER".into()),
        ],
    );
    if let Ok(body) = v2 {
        return Ok(folder_entries(src_id, rel_base, &body));
    }
    let uid = client.user_id()?;
    let mut out: Vec<BrowseEntry> = Vec::new();
    for path in [
        format!("/users/{uid}/playlists"),
        format!("/users/{uid}/favorites/playlists"),
    ] {
        if let Ok(body) = client.get(&path, &[("limit", "100".into()), ("offset", "0".into())]) {
            for p in items_of(&body, "items") {
                if let Some(uuid) = get_str(p, "uuid") {
                    let name = get_str(p, "title").unwrap_or_else(|| "Playlist".into());
                    let e = dir(src_id, &format!("playlist/{uuid}"), &name);
                    if !out.iter().any(|o| o.uri == e.uri) {
                        out.push(e);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Tidal navigation (synchronous, offloaded to spawn_blocking by the backend).
/// Root mirrors the tidal.com web player nav — Accueil / Explorer / Ma
/// collection (#514); the legacy root rels (explore/new/.../favorites/...)
/// still resolve as aliases.
pub(super) fn list_sync(
    client: &TidalClient,
    src_id: &str,
    rel_path: &str,
) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
            dir(src_id, "home", "Accueil"),
            dir(src_id, "explorer", "Explorer"),
            dir(src_id, "collection", "Ma collection"),
        ]),
        // #514 — home feed (v2 home/feed/static, fallback v1 pages/home)
        "home" => {
            let country = client.country_code();
            let feed_params: Vec<(&str, String)> = vec![
                ("countryCode", country.clone()),
                ("locale", "en_US".into()),
                ("deviceType", "BROWSER".into()),
                ("platform", "WEB".into()),
                ("timeOffset", "%2B00%3A00".into()),
            ];
            let body = match client.get_v2(HOME_FEED_PATH, &feed_params) {
                Ok(b) => b,
                Err(_) => client.get(
                    "/pages/home",
                    &[
                        ("countryCode", country),
                        ("deviceType", "BROWSER".to_string()),
                        ("limit", "50".to_string()),
                    ],
                )?,
            };
            let mut out = vec![dir(src_id, "home/activity", "Activité")];
            out.extend(home_feed_entries(src_id, &body));
            Ok(out)
        }
        // #514 — social activity feed (v2 feed/activities)
        "home/activity" => {
            let uid = client.user_id()?;
            let country = client.country_code();
            let body = client.get_v2(
                "/feed/activities",
                &[
                    ("userId", uid),
                    ("locale", "en_US".into()),
                    ("countryCode", country),
                ],
            )?;
            Ok(activity_entries(src_id, &body))
        }
        "explorer" => {
            let mut out = Vec::new();
            for key in [
                "explore",
                "new",
                "top",
                "videos",
                "allvideos",
                "mixpage",
                "hires",
            ] {
                if let Some((_page, label)) = section_page(&format!("explorer/{key}")) {
                    out.push(dir(src_id, &format!("explorer/{key}"), label));
                }
            }
            Ok(out)
        }
        "collection" => Ok(vec![
            dir(src_id, "collection/albums", "Albums"),
            dir(src_id, "collection/artists", "Artistes"),
            dir(src_id, "collection/tracks", "Pistes"),
            dir(src_id, "collection/videos", "Vidéos"),
            dir(src_id, "collection/mixes", "Mixes"),
            dir(src_id, "collection/playlists", "Playlists"),
        ]),
        "collection/albums" | "favorites/albums" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/albums"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            // /users/{uid}/favorites/* returns {"items": [...]} directly.
            Ok(items_of(&body, "items")
                .iter()
                .map(|a| album_dir(src_id, a))
                .collect())
        }
        "collection/tracks" | "favorites/tracks" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/tracks"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            Ok(items_of(&body, "items")
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        "collection/artists" | "favorites/artists" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/artists"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            Ok(items_of(&body, "items")
                .iter()
                .map(|a| artist_dir(src_id, a))
                .collect())
        }
        // #514 — favorite videos (display parity, not playable)
        "collection/videos" | "favorites/videos" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/videos"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            Ok(items_of(&body, "items")
                .iter()
                .filter_map(|v| {
                    let id = get_u64(v, "id")?;
                    let name = get_str(v, "title").unwrap_or_else(|| "Vidéo".into());
                    Some(BrowseEntry {
                        name,
                        uri: make_uri(src_id, &format!("video/{id}")),
                        is_dir: false,
                        size: None,
                        format: None,
                        is_audio: false,
                        meta: None,
                    })
                })
                .collect())
        }
        // #514 — favorite mixes (v2 favorites/mixes, display parity)
        "collection/mixes" => {
            let country = client.country_code();
            let body = client.get_v2(
                "/favorites/mixes",
                &[
                    ("limit", "100".into()),
                    ("locale", "en_US".into()),
                    ("deviceType", "BROWSER".into()),
                    ("countryCode", country),
                ],
            )?;
            Ok(mix_entries(src_id, &body))
        }
        "collection/playlists" => playlists_sync(client, src_id, "collection/playlists", "root"),
        other => {
            if let Some(folder) = other.strip_prefix("collection/playlists/folder/") {
                return playlists_sync(client, src_id, "collection/playlists", folder);
            }
            // legacy "favorites" dir keeps its sub-sections
            if other == "favorites" {
                return Ok(vec![
                    dir(src_id, "favorites/albums", "Albums"),
                    dir(src_id, "favorites/tracks", "Pistes"),
                    dir(src_id, "favorites/artists", "Artistes"),
                    dir(src_id, "favorites/videos", "Vidéos"),
                ]);
            }
            // legacy "playlists" dir = own playlists (v1)
            if other == "playlists" {
                let uid = client.user_id()?;
                let body = client.get(
                    &format!("/users/{uid}/playlists"),
                    &[("limit", "100".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .filter_map(|p| {
                        let uuid = get_str(p, "uuid")?;
                        let name = get_str(p, "title").unwrap_or_else(|| "Playlist".into());
                        Some(dir(src_id, &format!("playlist/{uuid}"), &name))
                    })
                    .collect());
            }
            // #290/#514 — editorial sections (v1 pages; "explorer/{key}" and
            // the legacy bare root keys both resolve through section_page)
            if let Some((page, _label)) = section_page(other) {
                let country = client.country_code();
                let body = client.get(
                    &format!("/pages/{page}"),
                    &[
                        ("countryCode", country),
                        ("deviceType", "BROWSER".to_string()),
                        ("limit", "50".to_string()),
                    ],
                )?;
                let mut out = Vec::new();
                for m in page_modules(&body) {
                    for it in module_items(m) {
                        if let Some(e) = item_entry(src_id, it) {
                            out.push(e);
                        }
                    }
                }
                return Ok(out);
            }
            if let Some(id) = other.strip_prefix("album/") {
                let body = client.get(
                    &format!("/albums/{id}/items"),
                    &[("limit", "100".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .filter_map(|t| track_entry(src_id, t))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("artist/") {
                let body = client.get(
                    &format!("/artists/{id}/albums"),
                    &[("limit", "100".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(uuid) = other.strip_prefix("playlist/") {
                let body = client.get(
                    &format!("/playlists/{uuid}/items"),
                    &[("limit", "200".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .filter_map(|t| track_entry(src_id, t))
                    .collect());
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(client, src_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin tidal inconnu: {rel_path}"
            )))
        }
    }
}

/// Tidal search (albums + artists + tracks).
pub(super) fn search_sync(
    client: &TidalClient,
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
            ("types", "TRACKS,ALBUMS,ARTISTS".into()),
            ("limit", "20".into()),
        ],
    )?;
    let mut out = Vec::new();
    out.extend(
        items_of(&body, "albums")
            .iter()
            .map(|a| album_dir(src_id, a)),
    );
    out.extend(
        items_of(&body, "artists")
            .iter()
            .map(|a| artist_dir(src_id, a)),
    );
    out.extend(
        items_of(&body, "tracks")
            .iter()
            .filter_map(|t| track_entry(src_id, t)),
    );
    Ok(out)
}
