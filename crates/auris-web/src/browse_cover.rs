//! Folder cover resolution for the Browse view (`GET /api/browse/cover`).

use std::io::Read as _;

use auris_core::{AurisError, BrowseEntry};
use auris_sources::{SourcesManager, UriRef, resolve_uri};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::util::content_type_for_image;
use crate::{AppState, BrowseQuery, offload_io};

/// Recognized image extensions for a folder cover.
const COVER_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Priority cover file names (cover.jpg, folder.jpg...).
const COVER_NAMES: [&str; 6] = ["cover", "folder", "front", "albumart", "art", "thumb"];

/// Folder cover (Browse view): image file in the folder
/// (cover.jpg, folder.jpg...), otherwise embedded cover of the first
/// audio file. `None` if none.
async fn browse_cover(
    sources: &SourcesManager,
    uri: &str,
) -> auris_core::Result<Option<(Vec<u8>, &'static str)>> {
    // Source-provided cover URL (e.g. archive.org item thumbnail #246): one
    // cheap GET, instead of one metadata probe + audio probe per list entry.
    if let Ok(UriRef::Src { source_id, path }) = resolve_uri(uri)
        && let Some(b) = sources.backend(&source_id)
        && let Some(url) = b.cover_url(&path)
    {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        let resp = client
            .get(&url)
            .send()
            .map_err(|e| auris_core::AurisError::Network(format!("cover GET {url}: {e}")))?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        let ct_hdr = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let buf = resp
            .bytes()
            .map_err(|e| auris_core::AurisError::Network(format!("cover GET {url}: {e}")))?;
        let ct = if ct_hdr.starts_with("image/") {
            // keep only the static mime part
            match ct_hdr.split(';').next().unwrap_or("").trim() {
                "image/png" => "image/png",
                "image/webp" => "image/webp",
                "image/gif" => "image/gif",
                _ => "image/jpeg",
            }
        } else {
            content_type_for_image(&url, &buf)
        };
        return Ok(Some((buf.to_vec(), ct)));
    }
    let entries = sources.browse(uri).await?;
    let files: Vec<&BrowseEntry> = entries.iter().filter(|e| !e.is_dir).collect();
    let ext_of =
        |e: &BrowseEntry| -> String { e.name.rsplit('.').next().unwrap_or("").to_lowercase() };
    let img = COVER_NAMES
        .iter()
        .find_map(|want| {
            files.iter().copied().find(|e| {
                let lower = e.name.to_lowercase();
                let stem = lower.rsplit('.').next().unwrap_or(lower.as_str());
                stem == *want && COVER_EXTS.contains(&ext_of(e).as_str())
            })
        })
        .or_else(|| {
            files
                .iter()
                .copied()
                .find(|e| COVER_EXTS.contains(&ext_of(e).as_str()))
        });
    if let Some(e) = img {
        let r = sources.open_uri(&e.uri).await?;
        let mut buf = Vec::new();
        std::io::Read::take(r, 15 * 1024 * 1024)
            .read_to_end(&mut buf)
            .map_err(|e| AurisError::other(format!("lecture pochette: {e}")))?;
        let ct = content_type_for_image(&e.name, &buf);
        return Ok(Some((buf, ct)));
    }
    let audio = files
        .iter()
        .copied()
        .filter(|e| e.is_audio)
        .min_by_key(|e| e.name.to_lowercase());
    if let Some(e) = audio {
        let ext = ext_of(e);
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

pub(crate) async fn get_browse_cover(
    State(s): State<AppState>,
    Query(q): Query<BrowseQuery>,
) -> Response {
    let sources = s.sources.clone();
    let uri = q.uri.clone();
    let handle = tokio::runtime::Handle::current();
    // browse + open the 1st audio file + metadata probe:
    // all blocking -> outside async workers.
    let res = offload_io(move || handle.block_on(browse_cover(&sources, &uri))).await;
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
