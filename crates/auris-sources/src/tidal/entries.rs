//! Tidal JSON -> browse entries (folders, tracks, pages, feeds).

use auris_core::BrowseEntry;
use serde_json::Value;

use super::json::{get_f64, get_str, get_u64, unwrap_item};
use super::quality::format_for_quality;
use crate::make_uri;

// ---------- navigation helpers (pure, testable) ----------

pub(super) fn dir(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, rel),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

fn track_name(t: &Value) -> String {
    let t = unwrap_item(t);
    let artist = t
        .get("artist")
        .and_then(|a| get_str(a, "name"))
        .unwrap_or_default();
    let title = get_str(t, "title").unwrap_or_default();
    let dur = get_f64(t, "duration").unwrap_or(0.0);
    format!(
        "{}. {} — {} ({:02}:{:02})",
        get_u64(t, "trackNumber").unwrap_or(0),
        artist,
        title,
        (dur / 60.0) as u32,
        (dur % 60.0) as u32
    )
}

pub(super) fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    let t = unwrap_item(t);
    let id = get_u64(t, "id").map(|n| n.to_string())?;
    let quality = get_str(t, "audioQuality").unwrap_or_else(|| "LOSSLESS".into());
    Some(BrowseEntry {
        name: track_name(t),
        uri: make_uri(src_id, &format!("track/{id}")),
        is_dir: false,
        size: None,
        format: Some(format_for_quality(&quality)),
        is_audio: true,
        meta: None,
    })
}

pub(super) fn album_dir(src_id: &str, album: &Value) -> BrowseEntry {
    let id = get_u64(album, "id")
        .map(|n| n.to_string())
        .unwrap_or_default();
    let title = get_str(album, "title").unwrap_or_else(|| "Album".into());
    let artist = album
        .get("artist")
        .and_then(|a| get_str(a, "name"))
        .unwrap_or_default();
    let name = if artist.is_empty() {
        title
    } else {
        format!("{title} — {artist}")
    };
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("album/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

pub(super) fn artist_dir(src_id: &str, artist: &Value) -> BrowseEntry {
    let id = get_u64(artist, "id")
        .map(|n| n.to_string())
        .unwrap_or_default();
    let name = get_str(artist, "name").unwrap_or_else(|| "Artiste".into());
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("artist/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// Item collection: `{"albums": {"items": [...]}}` (search/favorites) or
/// `{"items": [...]}` directly (albums/{id}/items, playlists/{uuid}/items).
pub(super) fn items_of<'a>(body: &'a Value, collection: &str) -> &'a [Value] {
    match body.get(collection) {
        Some(Value::Array(a)) => a.as_slice(),
        Some(c) => c
            .get("items")
            .and_then(|i| i.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]),
        None => &[],
    }
}

/// Editorial page behind an Explorer section (#290, #514): rel -> (v1 page, label).
/// Page names confirmed against live clients (music_assistant, hifi-api);
/// `videos` and `mix` are the web player's own pages (tidal.com/view/pages/*).
pub(super) fn section_page(rel: &str) -> Option<(&'static str, &'static str)> {
    let key = rel.strip_prefix("explorer/").unwrap_or(rel);
    Some(match key {
        "explore" => ("explore", "Explorer"),
        "new" => ("explore_new_music", "Nouveautés"),
        "top" => ("explore_top_music", "Top"),
        "videos" => ("mymusic_recommended_videos", "Vidéos recommandées"),
        "allvideos" => ("videos", "Toutes les vidéos"),
        "mixpage" => ("mix", "Mix"),
        "hires" => ("hi_res", "Hi-Res"),
        _ => return None,
    })
}

/// Flattens `rows[].modules[]` of a `/v1/pages/*` answer.
pub(super) fn page_modules(body: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    if let Some(rows) = body.get("rows").and_then(|r| r.as_array()) {
        for row in rows {
            if let Some(modules) = row.get("modules").and_then(|m| m.as_array()) {
                out.extend(modules.iter());
            }
        }
    }
    out
}

/// Items of a page module: `pagedList.items` (unwrap `{type, item}`),
/// else `highlights[].item`, else a type-named array (albums/tracks/…).
pub(super) fn module_items(m: &Value) -> Vec<&Value> {
    if let Some(items) = m
        .get("pagedList")
        .and_then(|p| p.get("items"))
        .and_then(|i| i.as_array())
    {
        return items.iter().map(unwrap_item).collect();
    }
    if let Some(highlights) = m.get("highlights").and_then(|h| h.as_array()) {
        return highlights
            .iter()
            .filter_map(|h| h.get("item"))
            .map(unwrap_item)
            .collect();
    }
    for key in [
        "albums",
        "tracks",
        "artists",
        "playlists",
        "videos",
        "mixes",
    ] {
        if let Some(a) = m.get(key).and_then(|v| v.as_array()) {
            return a.iter().map(unwrap_item).collect();
        }
    }
    Vec::new()
}

/// Maps a v1 page item to a browse entry (#290). Videos are listed for display
/// parity but not playable (audio-only player); mixes are skipped.
pub(super) fn item_entry(src_id: &str, it: &Value) -> Option<BrowseEntry> {
    let ty = get_str(it, "type").unwrap_or_default().to_uppercase();
    match ty.as_str() {
        "TRACK" => track_entry(src_id, it),
        "ALBUM" => Some(album_dir(src_id, it)),
        "ARTIST" => Some(artist_dir(src_id, it)),
        "PLAYLIST" => {
            let uuid = get_str(it, "uuid")?;
            let name = get_str(it, "title").unwrap_or_else(|| "Playlist".into());
            Some(dir(src_id, &format!("playlist/{uuid}"), &name))
        }
        "VIDEO" => {
            let id = get_u64(it, "id")?;
            let name = get_str(it, "title").unwrap_or_else(|| "Vidéo".into());
            Some(BrowseEntry {
                name,
                uri: make_uri(src_id, &format!("video/{id}")),
                is_dir: false,
                size: None,
                format: None,
                is_audio: false,
                meta: None,
            })
        }
        _ => {
            // No explicit type: heuristics on the item fields.
            if get_str(it, "uuid").is_some() {
                return item_entry(src_id, &with_type(it, "PLAYLIST"));
            }
            if it.get("duration").is_some() && it.get("trackNumber").is_some() {
                return track_entry(src_id, it);
            }
            if it.get("numberOfTracks").is_some() {
                return Some(album_dir(src_id, it));
            }
            if it.get("name").is_some() && get_u64(it, "id").is_some() {
                return Some(artist_dir(src_id, it));
            }
            None
        }
    }
}

/// Clones `it` with a `type` field added (heuristic reclassification).
fn with_type(it: &Value, ty: &str) -> Value {
    let mut v = it.clone();
    v.as_object_mut().unwrap().insert("type".into(), ty.into());
    v
}

/// Entries of a home feed answer (#514): v2 `home/feed/static` shape
/// (`items[].items[].{type, data}`) or the v1 `pages/home` shape (`rows[].modules[]`).
pub(super) fn home_feed_entries(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    if let Some(modules) = body.get("items").and_then(|i| i.as_array()) {
        for m in modules {
            if let Some(items) = m.get("items").and_then(|i| i.as_array()) {
                for it in items {
                    let ty = get_str(it, "type").unwrap_or_default();
                    if let Some(data) = it.get("data")
                        && let Some(e) = item_entry(src_id, &with_type(data, &ty))
                    {
                        out.push(e);
                    }
                }
            }
        }
        return out;
    }
    for m in page_modules(body) {
        for it in module_items(m) {
            if let Some(e) = item_entry(src_id, it) {
                out.push(e);
            }
        }
    }
    out
}

/// Entries of the social activity feed (v2 `feed/activities`, #514): each
/// activity wraps one followable object (album / track / playlist / video / artist).
pub(super) fn activity_entries(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    if let Some(acts) = body.get("activities").and_then(|a| a.as_array()) {
        for a in acts {
            if let Some(fa) = a.get("followableActivity") {
                for key in ["album", "track", "playlist", "video", "artist"] {
                    if let Some(sub) = fa.get(key) {
                        let ty = key.to_uppercase();
                        if let Some(e) = item_entry(src_id, &with_type(sub, &ty)) {
                            out.push(e);
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Entries of a v2 my-collection folders answer (#514): `trn:playlist:{uuid}`
/// becomes a playlist dir, `trn:folder:{id}` a sub-folder dir under `rel_base`.
pub(super) fn folder_entries(src_id: &str, rel_base: &str, body: &Value) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    for it in items_of(body, "items") {
        let trn = get_str(it, "trn").unwrap_or_default();
        let name = get_str(it, "name").unwrap_or_else(|| "Dossier".into());
        if let Some(uuid) = trn.strip_prefix("trn:playlist:") {
            out.push(dir(src_id, &format!("playlist/{uuid}"), &name));
        } else if let Some(id) = trn.strip_prefix("trn:folder:") {
            out.push(dir(src_id, &format!("{rel_base}/folder/{id}"), &name));
        }
    }
    out
}

/// Favorite mixes (v2 `favorites/mixes`, #514) — listed for display parity,
/// not playable (audio-only player, like videos).
pub(super) fn mix_entries(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    items_of(body, "items")
        .iter()
        .filter_map(|m| {
            let id = get_str(m, "id")?;
            let title = get_str(m, "title").unwrap_or_else(|| "Mix".into());
            Some(BrowseEntry {
                name: title,
                uri: make_uri(src_id, &format!("mix/{id}")),
                is_dir: false,
                size: None,
                format: None,
                is_audio: false,
                meta: None,
            })
        })
        .collect()
}
