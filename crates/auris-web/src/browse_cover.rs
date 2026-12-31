//! Folder cover resolution for the Browse view (`GET /api/browse/cover`).

use std::io::Read as _;

use auris_core::{AurisError, BrowseEntry};
use auris_sources::{SourcesManager, UriRef, resolve_uri};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::util::content_type_for_image;
use crate::{AppState, offload_io, source_routes::BrowseQuery};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/browse/cover", get(get_browse_cover))
}

/// Recognized image extensions for a folder cover.
const COVER_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Priority cover file names (cover.jpg, folder.jpg...).
const COVER_NAMES: [&str; 6] = ["cover", "folder", "front", "albumart", "art", "thumb"];
/// Maximum number of disc subfolders probed for a multi-disc album cover (#670).
const MAX_DISC_PROBES: usize = 4;

const DISC_MARKERS: [&str; 8] = [
    "disque", "volume", "disc", "disk", "side", "face", "vol", "cd",
];

/// Returns a natural sort key `(disc_number, lower_name)` if `name` is a
/// multi-disc album subfolder (`CD1`, `CD 2`, `Disc 1`, `Vol. 1`, `Side A`…),
/// or `None` for ordinary folders (`1970`, `Disco`, `Black Sabbath`, `Scans`…).
fn disc_dir_key(name: &str) -> Option<(u32, String)> {
    let lower = name.trim().to_lowercase();
    let marker = DISC_MARKERS.iter().find(|&&m| lower.starts_with(m))?;
    let after = &lower[marker.len()..];
    let sep_len = after
        .bytes()
        .take_while(|b| matches!(b, b' ' | b'.' | b'_' | b'-'))
        .count();
    let has_sep = sep_len > 0;
    let rest = &after[sep_len..];
    if rest.is_empty() {
        return None;
    }
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let tail = &rest[digits.len()..];
        let boundary = tail.is_empty()
            || tail
                .chars()
                .next()
                .is_some_and(|c| !c.is_ascii_alphanumeric());
        if boundary {
            let num = digits.parse::<u32>().unwrap_or(u32::MAX);
            return Some((num, lower));
        }
        return None;
    }
    // Single-letter disc/side suffix ("Side A", "Face B", "CD A") requires a separator
    // so ordinary words like "Disco", "CDs", or "Volcano" never match.
    if has_sep {
        let mut chars = rest.chars();
        let letter = chars.next()?;
        if letter.is_ascii_alphabetic() && chars.next().is_none_or(|c| !c.is_ascii_alphanumeric()) {
            return Some((u32::from(letter as u8), lower));
        }
    }
    None
}

fn file_ext(entry: &BrowseEntry) -> String {
    entry
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_lowercase())
        .unwrap_or_default()
}

fn pick_cover_image<'a>(files: &[&'a BrowseEntry]) -> Option<&'a BrowseEntry> {
    COVER_NAMES
        .iter()
        .find_map(|want| {
            files.iter().copied().find(|e| {
                let lower = e.name.to_lowercase();
                let Some((stem, ext)) = lower.rsplit_once('.') else {
                    return false;
                };
                stem == *want && COVER_EXTS.contains(&ext)
            })
        })
        .or_else(|| {
            files
                .iter()
                .copied()
                .find(|e| COVER_EXTS.contains(&file_ext(e).as_str()))
        })
}

/// A cover, from a file or a remote service, is read up to 15 MiB.
fn read_cover(from: impl std::io::Read) -> auris_core::Result<Vec<u8>> {
    let mut buf = Vec::new();
    from.take(15 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| AurisError::other(format!("lecture pochette: {e}")))?;
    Ok(buf)
}

/// Resolves a cover image from a single folder's entries: priority image file
/// first, then any image file, then embedded cover of the first audio file.
async fn cover_from_entries(
    sources: &SourcesManager,
    entries: &[BrowseEntry],
) -> auris_core::Result<Option<(Vec<u8>, &'static str)>> {
    let files: Vec<&BrowseEntry> = entries.iter().filter(|e| !e.is_dir).collect();
    if let Some(e) = pick_cover_image(&files) {
        let buf = read_cover(sources.open_uri(&e.uri).await?)?;
        let ct = content_type_for_image(&e.name, &buf);
        return Ok(Some((buf, ct)));
    }
    let audio = files
        .iter()
        .copied()
        .filter(|e| e.is_audio)
        .min_by_key(|e| e.name.to_lowercase());
    if let Some(e) = audio {
        let ext = file_ext(e);
        let r = sources.open_uri(&e.uri).await?;
        if let Ok((meta, _, _)) = auris_player::probe_meta(r, &ext)
            && let Some(c) = meta.cover
        {
            let ct = content_type_for_image(&e.name, &c);
            return Ok(Some((c, ct)));
        }
    }
    Ok(None)
}

/// Source-provided cover URL (e.g. archive.org item thumbnail #246): one cheap
/// GET, instead of one metadata probe + audio probe per list entry.
fn cover_address(sources: &SourcesManager, uri: &str) -> Option<String> {
    match resolve_uri(uri) {
        Ok(UriRef::Src { source_id, path }) => sources.backend(&source_id)?.cover_url(&path),
        _ => None,
    }
}

/// The picture at `url`. Not to be called inside `block_on`: its blocking
/// client panics there in a debug build.
fn remote_cover(url: &str) -> auris_core::Result<Option<(Vec<u8>, &'static str)>> {
    // the address comes from the service: checked as any fetched one (#1138)
    let checked = auris_core::check_fetch_url(url)?;
    let failed = |e| AurisError::Network(format!("cover {}", auris_sources::get_error(url, e)));
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10))
        .redirect(auris_sources::redirect_policy())
        .build()
        .map_err(failed)?;
    let resp = client.get(checked).send().map_err(failed)?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let ct_hdr = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let buf = read_cover(resp)?;
    let ct = if ct_hdr.starts_with("image/") {
        // keep only the static mime part
        match ct_hdr.split(';').next().unwrap_or("").trim() {
            "image/png" => "image/png",
            "image/webp" => "image/webp",
            "image/gif" => "image/gif",
            _ => "image/jpeg",
        }
    } else {
        content_type_for_image(url, &buf)
    };
    Ok(Some((buf, ct)))
}

/// Folder cover (Browse view): image file or embedded audio cover in the
/// folder, else cover of the first disc subfolder (`CD1`, `Disc 1`…) for
/// multi-disc albums (#670). `None` if none.
async fn browse_cover(
    sources: &SourcesManager,
    uri: &str,
) -> auris_core::Result<Option<(Vec<u8>, &'static str)>> {
    let entries = sources.browse(uri).await?;
    if let Some(cover) = cover_from_entries(sources, &entries).await? {
        return Ok(Some(cover));
    }
    // Multi-disc album folder (#670): fall back to disc subfolders (CD1, Disc 1…)
    // sorted in natural disc order, capped to bound remote NAS/SMB round-trips.
    let mut disc_dirs: Vec<((u32, String), &BrowseEntry)> = entries
        .iter()
        .filter(|e| e.is_dir)
        .filter_map(|e| disc_dir_key(&e.name).map(|k| (k, e)))
        .collect();
    disc_dirs.sort_by(|(a, _), (b, _)| a.cmp(b));
    for (_, dir) in disc_dirs.into_iter().take(MAX_DISC_PROBES) {
        if let Ok(sub_entries) = sources.browse(&dir.uri).await
            && let Some(cover) = cover_from_entries(sources, &sub_entries).await?
        {
            return Ok(Some(cover));
        }
    }
    Ok(None)
}

pub(crate) async fn get_browse_cover(
    State(s): State<AppState>,
    Query(q): Query<BrowseQuery>,
) -> Response {
    let sources = s.sources.clone();
    let uri = q.uri.clone();
    let handle = tokio::runtime::Handle::current();
    // browse + open the 1st audio file + metadata probe:
    // all blocking -> outside async workers.
    let res = offload_io(move || match cover_address(&sources, &uri) {
        Some(url) => remote_cover(&url),
        None => handle.block_on(browse_cover(&sources, &uri)),
    })
    .await;
    match res {
        Ok(Some((bytes, ct))) => {
            (StatusCode::OK, [(header::CONTENT_TYPE, ct)], bytes).into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "pas de pochette pour ce dossier"})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.0.to_string()})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_dir_key_reconnait_les_dossiers_de_disques_670() {
        for name in [
            "CD1",
            "CD 1",
            "CD01",
            "cd-2",
            "CD 1 - Studio",
            "Disc 1",
            "Disc2",
            "Disk 3",
            "Disque 1",
            "Vol. 1",
            "Volume 2 (Live)",
            "Side A",
            "Face B",
            "CD A",
        ] {
            assert!(
                disc_dir_key(name).is_some(),
                "expected disc dir match for {name:?}"
            );
        }
        // Natural numeric order: CD2 before CD10
        assert!(disc_dir_key("CD2").unwrap() < disc_dir_key("CD10").unwrap());
        assert!(disc_dir_key("Disc 1").unwrap() < disc_dir_key("Disc 2").unwrap());
    }

    #[test]
    fn disc_dir_key_rejette_les_dossiers_ordinaires_670() {
        for name in [
            "1970",
            "Black Sabbath",
            "AC-DC",
            "Disco",
            "CDs",
            "Volcano",
            "Sidewalk",
            "Volume Control",
            "Artwork",
            "Scans",
            "CD",
            "Disc",
        ] {
            assert!(
                disc_dir_key(name).is_none(),
                "expected non-disc folder for {name:?}"
            );
        }
    }

    #[test]
    fn pick_cover_image_prefere_cover_sur_back() {
        let mk = |name: &str| BrowseEntry {
            name: name.into(),
            uri: format!("src://local/{name}"),
            is_dir: false,
            is_audio: false,
            size: None,
            format: None,
            meta: None,
        };
        let back = mk("back.jpg");
        let cover = mk("Cover.PNG");
        let files = [&back, &cover];
        assert_eq!(pick_cover_image(&files).unwrap().name, "Cover.PNG");
    }
}
