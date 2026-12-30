//! ZIP exports: a file or folder of a source, or an album of the library.

use axum::{
    Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use tokio::runtime::Handle;

use auris_core::{AurisError, ZipWriter};
use auris_sources::SourcesManager;

use crate::{ApiResult, AppState, offload_io, util::zip_download_name};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/export", get(get_export))
        .route("/api/library/albums/{id}/export", get(get_album_export))
}

#[derive(Deserialize)]
struct ExportQuery {
    uri: String,
    name: Option<String>,
}

/// Builds the ZIP archive (stored) of a source URI: file or folder.
async fn build_zip_from_uri(sources: &SourcesManager, uri: &str) -> Result<Vec<u8>, AurisError> {
    let entry = sources.stat(uri).await?;
    let mut z = ZipWriter::new();
    if entry.is_dir {
        // prefix to strip for internal names: src://<id>/<dir_rel>/
        let (src_id, dir_rel) = auris_sources::parse_src_uri(uri)
            .ok_or_else(|| AurisError::InvalidUri(uri.to_string()))?;
        let prefix = format!("src://{}/{}/", src_id, dir_rel.trim_matches('/'));
        let files = sources.walk_all(uri).await?;
        for f in files {
            let rel = f.uri.strip_prefix(&prefix).unwrap_or(&f.uri);
            let name = format!("{}/{}", entry.name, rel);
            let reader = sources.open_uri(&f.uri).await?;
            z.add_stream(&name, reader, f.size)
                .map_err(AurisError::Io)?;
        }
    } else {
        let reader = sources.open_uri(uri).await?;
        z.add_stream(&entry.name, reader, entry.size)
            .map_err(AurisError::Io)?;
    }
    Ok(z.finish())
}

pub(crate) fn zip_response(bytes: Vec<u8>, name: &str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\"").as_str(),
            ),
        ],
        bytes,
    )
        .into_response()
}

/// ZIP export of a file or folder from a source (download).
async fn get_export(
    State(s): State<AppState>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    let (sources, uri, handle) = (s.sources.clone(), q.uri.clone(), Handle::current());
    let bytes = offload_io(move || handle.block_on(build_zip_from_uri(&sources, &uri))).await?;
    let base = s
        .sources
        .stat(&q.uri)
        .await
        .map(|e| e.name)
        .unwrap_or_else(|_| "export".into());
    let name = q
        .name
        .map(|n| format!("{n}.zip"))
        .unwrap_or_else(|| zip_download_name(&base));
    Ok(zip_response(bytes, &name))
}

/// ZIP export of a library album (all its tracks).
async fn get_album_export(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (album, tracks) = s
        .library
        .album(&id)
        .ok_or_else(|| AurisError::AlbumNotFound(id.clone()))?;
    let folder = format!("{} - {}", album.artist, album.title);
    let name = zip_download_name(&folder);
    let handle = Handle::current();
    let bytes = offload_io(move || {
        let mut z = ZipWriter::new();
        for t in &tracks {
            let file_name = t.uri.rsplit('/').next().unwrap_or(&t.uri);
            let reader = handle.block_on(s.sources.open_uri(&t.uri))?;
            z.add_stream(&format!("{folder}/{file_name}"), reader, t.size_bytes)
                .map_err(AurisError::Io)?;
        }
        Ok(z.finish())
    })
    .await?;
    Ok(zip_response(bytes, &name))
}
