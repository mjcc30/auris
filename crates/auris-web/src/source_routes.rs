//! Source management routes (`/api/sources*`): list, add, edit, enable,
//! reorder and remove sources, plus health probes and the playback test.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;

use auris_core::{AurisError, Source, SourceHealth};

use crate::{ApiError, ApiResult, AppState, ToggleBody, offload_io};

pub(crate) async fn get_sources(State(s): State<AppState>) -> Json<Vec<Source>> {
    Json(s.sources.list())
}
pub(crate) async fn post_source(
    State(s): State<AppState>,
    Json(src): Json<Source>,
) -> ApiResult<Json<Source>> {
    s.sources.add(src.clone())?;
    s.persist_sources();
    Ok(Json(src))
}
pub(crate) async fn delete_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    s.sources.remove(&id)?;
    s.health.forget(&id);
    s.persist_sources();
    Ok(Json(serde_json::json!({ "removed": id })))
}

/// `GET /api/sources/health` — latest known health probes (#117).
pub(crate) async fn get_source_health(State(s): State<AppState>) -> Json<Vec<SourceHealth>> {
    Json(s.health.list())
}

/// `POST /api/sources/{id}/probe` — immediate probe of a source (#117):
/// root listing + read of a snippet, result persisted.
pub(crate) async fn probe_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<SourceHealth>> {
    let sources = s.sources.clone();
    let handle = tokio::runtime::Handle::current();
    let h = offload_io(move || Ok(handle.block_on(sources.probe(&id)))).await?;
    s.health.record(h.clone());
    Ok(Json(h))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestPlaybackBody {
    /// Explicit track id (`src://<id>/track/<id>` tail). When absent, the
    /// first audio entry of the source favorites is probed (#538).
    #[serde(default)]
    track_id: Option<String>,
}

/// `POST /api/sources/{id}/test-playback` — resolves one track's signed
/// stream URL server-side to verify the source credentials (#538, Qobuz
/// « Tester la lecture »). The signed URL itself is never returned.
pub(crate) async fn test_playback(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<TestPlaybackBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let backend = s
        .sources
        .backend(&id)
        .ok_or_else(|| ApiError(AurisError::SourceNotFound(id.clone())))?;
    let (track_id, track_name) = match b.track_id {
        Some(t) if !t.trim().is_empty() => (t.trim().to_string(), None),
        _ => {
            let sources = s.sources.clone();
            let handle = tokio::runtime::Handle::current();
            let uri = format!("src://{id}/favorites/tracks");
            let entries = offload_io(move || handle.block_on(sources.browse(&uri))).await?;
            let entry = entries.iter().find(|e| e.is_audio).ok_or_else(|| {
                ApiError(AurisError::other(
                    "aucune piste audio dans les favoris pour le test de lecture".to_string(),
                ))
            })?;
            let tid = entry
                .uri
                .rsplit('/')
                .next()
                .filter(|x| !x.is_empty())
                .ok_or_else(|| ApiError(AurisError::other("uri de piste invalide".to_string())))?
                .to_string();
            (tid, Some(entry.name.clone()))
        }
    };
    let (url, format) = backend.test_track(&track_id).await.map_err(ApiError)?;
    if url.trim().is_empty() {
        return Err(ApiError(AurisError::other(
            "la source a renvoyé une URL de lecture vide".to_string(),
        )));
    }
    Ok(Json(serde_json::json!({
        "ok": true,
        "track_id": track_id,
        "track": track_name,
        "format": format,
        "url_ok": true,
    })))
}

#[derive(Deserialize)]
pub(crate) struct MoveBody {
    /// -1 = up, +1 = down in the source order (#117). Legacy; prefer `to`.
    #[serde(default)]
    dir: Option<i32>,
    /// Target index of the source order — drag & drop (#464). Wins over `dir`.
    #[serde(default)]
    to: Option<usize>,
}

/// `POST /api/sources/{id}/move` — reorders sources (try priority, #117).
/// Accepts `to` (absolute index, drag & drop #464) or legacy `dir` (+-1).
pub(crate) async fn move_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<MoveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    match (b.to, b.dir) {
        (Some(to), _) => s.sources.move_source_to(&id, to)?,
        (None, Some(dir)) => s.sources.move_source(&id, dir)?,
        (None, None) => {
            return Err(ApiError(AurisError::other(
                "corps vide : attendu `to` (index) ou `dir` (+-1)".to_string(),
            )));
        }
    }
    s.persist_sources();
    let order: Vec<String> = s.sources.list().iter().map(|x| x.id.clone()).collect();
    Ok(Json(serde_json::json!({ "id": id, "order": order })))
}
pub(crate) async fn put_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(mut src): Json<Source>,
) -> ApiResult<Json<Source>> {
    if src.id != id {
        return Err(
            AurisError::other("l'id du corps doit correspondre a l'URL".to_string()).into(),
        );
    }
    src.id = id.clone();
    s.sources.update(src.clone())?;
    // the address/params changed: the previous health probe is stale (#314)
    s.health.forget(&id);
    s.persist_sources();
    // re-probe in the background so the badge reflects the new address
    let sources = s.sources.clone();
    let health = s.health.clone();
    tokio::spawn(async move {
        let h = sources.probe(&id).await;
        health.record(h);
    });
    Ok(Json(src))
}
pub(crate) async fn patch_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    s.sources.set_enabled(&id, b.enabled)?;
    s.persist_sources();
    Ok(Json(serde_json::json!({ "id": id, "enabled": b.enabled })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_body_to_optionnel_464() {
        // legacy `dir` alone (#117) is still accepted
        let b: MoveBody = serde_urlencoded::from_str("dir=-1").unwrap();
        assert_eq!(b.dir, Some(-1));
        assert!(b.to.is_none());
        // to = index cible du drag & drop (#464), prioritaire sur dir
        let b: MoveBody = serde_urlencoded::from_str("to=2").unwrap();
        assert_eq!(b.to, Some(2));
        assert!(b.dir.is_none());
        let b: MoveBody = serde_urlencoded::from_str("dir=1&to=0").unwrap();
        assert_eq!(b.dir, Some(1));
        assert_eq!(b.to, Some(0));
    }
}
