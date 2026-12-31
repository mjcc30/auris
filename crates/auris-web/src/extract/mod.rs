//! ZIP extraction of local/USB archives (#152): `POST /api/sources/{id}/extract`
//! decompresses the archive next to the .zip file (folder named after it),
//! reporting progress over socket.io (`extract` event) and pollable via
//! `GET /api/sources/{id}/extract/status`.

use std::sync::{Arc, Mutex};

use auris_core::MutexExt;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use crate::{ApiResult, AppState, offload_io};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sources/{id}/extract", post(post_extract)) // #152 ZIP extract
        .route("/api/sources/{id}/extract/status", get(get_extract_status))
}

/// Progress of a running (or last) extraction. One at a time: the hub holds
/// the latest state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractProgress {
    pub uri: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct ExtractHub {
    state: Mutex<Option<ExtractProgress>>,
}

impl ExtractHub {
    pub fn set(&self, p: ExtractProgress) {
        *self.state.lock_or_recover() = Some(p);
    }
    pub fn get(&self) -> Option<ExtractProgress> {
        self.state.lock_or_recover().clone()
    }
}

#[derive(Deserialize)]
pub struct ExtractBody {
    pub uri: String,
}

pub async fn post_extract(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ExtractBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if s.sources.backend(&id).is_none() {
        return Err(crate::ApiError(auris_core::AurisError::SourceNotFound(id)));
    }
    let uri = b.uri.clone();
    let uri_out = uri.clone();
    let hub = s.extract.clone();
    let socketio = s.socketio.clone();
    let sources = s.sources.clone();
    let handle = tokio::runtime::Handle::current();
    let report = offload_io(move || {
        let hub2 = hub.clone();
        let socketio2 = socketio.clone();
        let uri2 = uri.clone();
        let cb: Arc<dyn Fn(u64, u64) + Send + Sync> = Arc::new(move |done, total| {
            let p = ExtractProgress {
                uri: uri2.clone(),
                bytes_done: done,
                bytes_total: total,
                done: false,
                error: None,
            };
            hub2.set(p.clone());
            socketio2.broadcast(&format!("42{}", serde_json::json!(["extract", p])));
        });
        handle.block_on(sources.extract_archive(&uri, cb))
    })
    .await;
    match report {
        Ok(rep) => {
            s.extract.set(ExtractProgress {
                uri: uri_out.clone(),
                bytes_done: rep.bytes,
                bytes_total: rep.bytes,
                done: true,
                error: None,
            });
            s.socketio.broadcast(&format!(
                "42{}",
                serde_json::json!(["extract", s.extract.get().unwrap()])
            ));
            Ok(Json(serde_json::json!({
                "archive": rep.archive,
                "dest": rep.dest,
                "files": rep.files,
                "bytes": rep.bytes,
            })))
        }
        Err(e) => {
            s.extract.set(ExtractProgress {
                uri: uri_out,
                bytes_done: 0,
                bytes_total: 0,
                done: true,
                error: Some(e.to_string()),
            });
            Err(e)
        }
    }
}

pub async fn get_extract_status(
    State(s): State<AppState>,
    Path(_id): Path<String>,
) -> ApiResult<Json<Option<ExtractProgress>>> {
    Ok(Json(s.extract.get()))
}

#[cfg(test)]
mod tests;
