//! Jamendo listings: explore tree and search.

use auris_core::{AurisError, BrowseEntry, Result};

use super::api::*;
use super::entries::*;

pub(super) fn list_sync(src_id: &str, client_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        // root = explore tree (#249)
        "" => Ok(vec![
            dir_entry(src_id, "albums", "Albums"),
            dir_entry(src_id, "artists", "Artistes"),
            dir_entry(src_id, "genres", "Genres"),
            dir_entry(src_id, "playlists", "Playlists"),
            dir_entry(src_id, "latest", "Derniers titres"),
        ]),
        // latest published tracks (no `order=`: returns 0 results, #156)
        "latest" => {
            let body = get_json(client_id, &root_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        "albums" => {
            let body = get_json(client_id, &albums_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|a| album_dir(src_id, a))
                .collect())
        }
        "artists" => {
            let body = get_json(client_id, &artists_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|a| artist_dir(src_id, a))
                .collect())
        }
        "genres" => {
            let body = get_json(client_id, &genres_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|g| genre_dir(src_id, g))
                .collect())
        }
        "playlists" => {
            let body = get_json(client_id, &playlists_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|p| playlist_dir(src_id, p))
                .collect())
        }
        other => {
            if let Some(id) = other.strip_prefix("album/") {
                let body = get_json(client_id, &album_tracks_url(id))?;
                let rs = results_of(&body);
                let artist = rs.first().and_then(|a| get_str(a, "artist_name"));
                return Ok(embedded_tracks_named(src_id, &body, artist));
            }
            if let Some(id) = other.strip_prefix("artist/") {
                let body = get_json(client_id, &artist_tracks_url(id))?;
                let rs = results_of(&body);
                let artist = rs.first().and_then(|a| get_str(a, "name"));
                return Ok(embedded_tracks_named(src_id, &body, artist));
            }
            if let Some(tag) = other.strip_prefix("genre/") {
                let body = get_json(client_id, &genre_tracks_url(&crate::percent_decode(tag)))?;
                return Ok(results_of(&body)
                    .iter()
                    .filter_map(|t| track_entry(src_id, t))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("playlist/") {
                let body = get_json(client_id, &playlist_tracks_url(id))?;
                return Ok(embedded_tracks_named(src_id, &body, None));
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(src_id, client_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin jamendo inconnu: {rel_path}"
            )))
        }
    }
}

pub(super) fn search_sync(src_id: &str, client_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<BrowseEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let urls = search_index_urls(q);
    // 1) matching artists -> their embedded tracks
    if let Ok(body) = get_json(client_id, &urls[0]) {
        for a in results_of(&body).iter().take(5) {
            let Some(aid) = get_str(a, "id") else {
                continue;
            };
            let aname = get_str(a, "name");
            if let Ok(tb) = get_json(client_id, &artist_tracks_url(aid)) {
                for t in embedded_tracks(&tb) {
                    if let Some(id) = get_str(&t, "id")
                        && seen.insert(id.to_string())
                        && let Some(e) = track_entry_artist(src_id, &t, aname)
                    {
                        out.push(e);
                    }
                    if out.len() >= 30 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    // 2) matching albums -> their embedded tracks
    if let Ok(body) = get_json(client_id, &urls[1]) {
        for a in results_of(&body).iter().take(5) {
            let Some(alid) = get_str(a, "id") else {
                continue;
            };
            let aname = get_str(a, "artist_name");
            if let Ok(tb) = get_json(client_id, &album_tracks_url(alid)) {
                for t in embedded_tracks(&tb) {
                    if let Some(id) = get_str(&t, "id")
                        && seen.insert(id.to_string())
                        && let Some(e) = track_entry_artist(src_id, &t, aname)
                    {
                        out.push(e);
                    }
                    if out.len() >= 30 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    Ok(out)
}
