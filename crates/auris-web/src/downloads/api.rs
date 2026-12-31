//! REST endpoints of `/api/downloads`.

use auris_core::{AurisError, BrowseEntry, Track};
use axum::extract::{Path as AxumPath, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use super::paths::safe_join;
use super::{DownloadJob, JobStatus, local_downloads_root, sanitize_file_name};
use crate::{ApiResult, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/downloads", get(get_list).post(post_enqueue))
        .route("/api/downloads/{id}", delete(delete_job))
        .route("/api/downloads/{id}/action", post(post_action))
}

#[derive(Debug, Deserialize)]
pub struct EnqueueBody {
    pub uri: String,
}

/// `POST /api/downloads` {uri} — enqueues a track for download (#116).
pub async fn post_enqueue(
    State(s): State<AppState>,
    Json(b): Json<EnqueueBody>,
) -> ApiResult<Json<DownloadJob>> {
    let uri = b.uri.trim().to_string();
    if uri.is_empty() {
        return Err(AurisError::other("uri requis").into());
    }
    // metadata: library if the track is there, otherwise source stat
    let (title, artist, album, source_id) = match s.library.get_by_uri(&uri) {
        Some(t) => (t.title, t.artist, t.album, t.source_id),
        None => {
            let st = s
                .sources
                .stat(&uri)
                .await
                .map_err(|e| AurisError::other(format!("stat: {e}")))?;
            let sid = auris_sources::parse_src_uri(&uri)
                .map(|(id, _)| id)
                .unwrap_or_default();
            let (title, artist, album) = entry_tags(st);
            (title, artist, album, sid)
        }
    };
    let file_name = sanitize_file_name(&artist, &title, &uri);
    let job = DownloadJob {
        id: uuid::Uuid::new_v4().to_string(),
        uri,
        source_id,
        title,
        artist,
        album,
        file_name,
        status: JobStatus::Queued,
        total_bytes: None,
        done_bytes: 0,
        error: None,
        created_at: chrono::Utc::now().timestamp(),
        finished_at: None,
    };
    let job = s.downloads.enqueue(job)?;
    Ok(Json(job))
}

/// (title, artist, album) of a job: the source's tags, else the file name.
fn entry_tags(e: BrowseEntry) -> (String, String, String) {
    match e.meta {
        Some(m) => (m.title, m.artist, m.album),
        None => (
            e.name.trim_end_matches(|c: char| !c.is_ascii()).to_string(),
            String::new(),
            String::new(),
        ),
    }
}

/// `GET /api/downloads` — job list (UI polling, with progress).
pub async fn get_list(State(s): State<AppState>) -> Json<Value> {
    let jobs = s.downloads.list();
    let v: Vec<Value> = jobs
        .iter()
        .map(|j| {
            serde_json::json!({
                "id": j.id, "uri": j.uri, "source_id": j.source_id,
                "title": j.title, "artist": j.artist, "album": j.album,
                "file_name": j.file_name, "status": j.status,
                "total_bytes": j.total_bytes, "done_bytes": j.done_bytes,
                "progress": j.progress(), "error": j.error,
                "created_at": j.created_at, "finished_at": j.finished_at,
            })
        })
        .collect();
    Json(serde_json::json!({ "jobs": v }))
}

#[derive(Debug, Deserialize)]
pub struct ActionBody {
    pub action: String,
}

/// `POST /api/downloads/{id}/action` {action: pause|resume|retry|cancel}.
pub async fn post_action(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(b): Json<ActionBody>,
) -> ApiResult<Json<Value>> {
    match b.action.as_str() {
        "pause" => s.downloads.pause(&id)?,
        "resume" => s.downloads.resume(&id)?,
        "retry" => s.downloads.retry(&id)?,
        "cancel" => s.downloads.cancel(&id)?,
        other => return Err(AurisError::other(format!("action inconnue: {other}")).into()),
    }
    let job = s.downloads.list().into_iter().find(|j| j.id == id);
    Ok(Json(serde_json::json!({ "ok": true, "job": job })))
}

/// `DELETE /api/downloads/{id}` — deletes the job (and the downloaded file if finished).
pub async fn delete_job(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    if let Some(j) = s.downloads.list().into_iter().find(|j| j.id == id)
        && let Some(root) = local_downloads_root(&s)
    {
        auris_sources::folder_answers(root.parent().unwrap_or(&root)).await?;
        if let Some(part) = safe_join(&root, &format!(".{id}.part")) {
            let _ = std::fs::remove_file(part);
        }
        if j.status == JobStatus::Done
            && let Some(f) = safe_join(&root, &j.file_name)
        {
            let _ = std::fs::remove_file(f);
        }
    }
    s.downloads.remove(&id)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Extracts a track's metadata for the file name (test).
pub fn job_from_track(t: &Track) -> DownloadJob {
    DownloadJob {
        id: uuid::Uuid::new_v4().to_string(),
        file_name: sanitize_file_name(&t.artist, &t.title, &t.uri),
        uri: t.uri.clone(),
        source_id: t.source_id.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        status: JobStatus::Queued,
        total_bytes: None,
        done_bytes: 0,
        error: None,
        created_at: chrono::Utc::now().timestamp(),
        finished_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::EntryMeta;

    fn entry(name: &str, meta: Option<EntryMeta>) -> BrowseEntry {
        BrowseEntry {
            name: name.into(),
            uri: format!("src://a/{name}"),
            is_dir: false,
            size: None,
            format: None,
            is_audio: true,
            meta,
        }
    }

    #[test]
    fn tags_come_from_the_source_else_the_file_name() {
        let meta = EntryMeta {
            title: "So What".into(),
            artist: "Miles".into(),
            album: "Kind of Blue".into(),
            ..Default::default()
        };
        let (t, a, al) = entry_tags(entry("01.flac", Some(meta)));
        assert_eq!(
            (t.as_str(), a.as_str(), al.as_str()),
            ("So What", "Miles", "Kind of Blue")
        );
        let (t, a, _) = entry_tags(entry("01.flac", None));
        assert_eq!((t.as_str(), a.as_str()), ("01.flac", ""));
    }
}
