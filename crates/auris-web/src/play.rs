//! Player transport: resolves a URI (file, folder, URL) or a queue into
//! tracks and hands them to the engine (play now, add, play next).

use std::sync::Arc;

use axum::{Json, extract::State};
use serde::Deserialize;

use auris_core::{AurisError, BrowseEntry, Track};
use auris_sources::SourcesManager;

use crate::{ApiResult, AppState, offload_io};

#[derive(Deserialize)]
pub(crate) struct PlayBody {
    uri: Option<String>,
    track_id: Option<String>,
    queue: Option<Vec<Track>>,
    index: Option<usize>,
    /// Display name sent by the UI (#145) — otherwise fallback to the URI segment.
    title: Option<String>,
}

/// Display title of a track added by URI (#145): the `title` sent by
/// the UI (name of the "Browse" entry, e.g. "Adele — Skyfall" for a
/// Deezer source) when present, otherwise fallback to the last URI segment.
pub(crate) fn display_title(uri: &str, title: &Option<String>) -> String {
    if let Some(s) = title.as_deref().map(str::trim)
        && !s.is_empty()
    {
        return s.to_string();
    }
    uri.rsplit('/')
        .next()
        .unwrap_or(uri)
        .split(['?', '#'])
        .next()
        .unwrap_or(uri)
        .to_string()
}

#[derive(Deserialize)]
pub(crate) struct QueueAddBody {
    pub(crate) uri: String,
    /// Display name sent by the UI (#145).
    pub(crate) title: Option<String>,
}

pub(crate) async fn post_play(
    State(s): State<AppState>,
    Json(body): Json<PlayBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    if let Some(queue) = body.queue {
        let idx = body.index.unwrap_or(0);
        // Adopts the real library Tracks when the uri is scanned:
        // the id of the current track must stay the library one,
        // otherwise "Share" returns "track not found".
        let queue = queue
            .into_iter()
            .map(|t| s.library.get_by_uri(&t.uri).unwrap_or(t))
            .collect::<Vec<_>>();
        // Records played tracks into the library: id lookups
        // (lyrics / infos / share / cover) must land on the
        // track, even if it comes from Browse and was not scanned.
        // http(s) URIs (web radios) are NOT recorded: they are
        // not scanned files.
        for t in &queue {
            if !auris_sources::is_http_uri(&t.uri) {
                let _ = s.library.upsert_track(t);
            }
        }
        s.engine.play_queue(queue, idx);
    } else if let Some(track_id) = body.track_id {
        let t = s
            .library
            .track(&track_id)
            .ok_or_else(|| AurisError::TrackNotFound(track_id.clone()))?;
        s.engine.play_queue(vec![t], 0);
    } else if let Some(uri) = body.uri {
        // a folder is played as "play all": queue filled with its audio files
        let sources = s.sources.clone();
        let uri_stat = uri.clone();
        let handle = tokio::runtime::Handle::current();
        let is_dir = offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
            .await
            .unwrap_or(false);
        if is_dir {
            let tracks = browse_tracks_offload(&s.sources, &uri).await?;
            if tracks.is_empty() {
                return Err(AurisError::other("dossier sans fichier audio".to_string()).into());
            }
            let tracks = tracks
                .into_iter()
                .map(|t| s.library.get_by_uri(&t.uri).unwrap_or(t))
                .collect::<Vec<_>>();
            for t in &tracks {
                if !auris_sources::is_http_uri(&t.uri) {
                    let _ = s.library.upsert_track(t);
                }
            }
            s.engine.play_queue(tracks, 0);
            return Ok(Json(s.engine.state()));
        }
        // file: library track if scanned, otherwise playback by uri
        if let Some(t) = s.library.get_by_uri(&uri) {
            s.engine.play_queue(vec![t], 0);
        } else if auris_sources::is_http_uri(&uri) {
            // direct http(s) URL (web radio / remote file): playback by
            // uri without library upsert (not a scanned file)
            let mut t = Track::new(uri.clone(), "http".into());
            t.title = display_title(&uri, &body.title);
            t.finalize_keys();
            s.engine.play_queue(vec![t], 0);
        } else {
            // unscanned track: we create and record it so that
            // id lookups (lyrics / infos / share) work afterwards
            let source_id = auris_sources::parse_src_uri(&uri)
                .map(|(id, _)| id)
                .unwrap_or_default();
            let mut t = Track::new(uri.clone(), source_id);
            t.title = display_title(&uri, &body.title);
            t.finalize_keys();
            let _ = s.library.upsert_track(&t);
            s.engine.play_queue(vec![t], 0);
        }
    } else {
        return Err(AurisError::InvalidUri("uri, track_id ou queue requis".into()).into());
    }
    Ok(Json(s.engine.state()))
}

/// Builds a playable track from a browse entry.
fn track_from_entry(e: BrowseEntry) -> Track {
    let source_id = auris_sources::parse_src_uri(&e.uri)
        .map(|(id, _)| id)
        .unwrap_or_default();
    let mut t = Track::new(e.uri.clone(), source_id);
    t.title = e.name.clone();
    t.size_bytes = e.size;
    t.finalize_keys();
    t
}

/// Builds playable tracks from the audio files of a folder.
/// Recursive browsing (blocking disk/network IO, sometimes slow
/// on a NAS) runs outside async workers to keep the UI responsive.
pub(crate) async fn browse_tracks_offload(
    sources: &Arc<SourcesManager>,
    dir_uri: &str,
) -> ApiResult<Vec<Track>> {
    let sources = sources.clone();
    let uri = dir_uri.to_string();
    let handle = tokio::runtime::Handle::current();
    let entries = offload_io(move || handle.block_on(sources.walk_audio(&uri))).await?;
    Ok(entries.into_iter().map(track_from_entry).collect())
}

/// Adds a URI (file, folder or URL) to the queue.
pub(crate) async fn post_queue_add(
    State(s): State<AppState>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    // an http(s) URL is never a folder: skip the network stat
    let is_dir = if auris_sources::is_http_uri(&b.uri) {
        false
    } else {
        let sources = s.sources.clone();
        let uri_stat = b.uri.clone();
        let handle = tokio::runtime::Handle::current();
        offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
            .await
            .unwrap_or(false)
    };
    if is_dir {
        for t in browse_tracks_offload(&s.sources, &b.uri).await? {
            s.engine.enqueue(t);
        }
        return Ok(Json(s.engine.state()));
    }
    let source_id = auris_sources::parse_src_uri(&b.uri)
        .map(|(id, _)| id)
        .unwrap_or_default();
    let mut t = Track::new(b.uri.clone(), source_id);
    t.title = display_title(&b.uri, &b.title);
    t.finalize_keys();
    s.engine.enqueue(t);
    Ok(Json(s.engine.state()))
}

/// "Play next": inserts a URI (file, folder or URL) right after the
/// current track in the queue.
pub(crate) async fn post_queue_add_next(
    State(s): State<AppState>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    // an http(s) URL is never a folder: skip the network stat
    let is_dir = if auris_sources::is_http_uri(&b.uri) {
        false
    } else {
        let sources = s.sources.clone();
        let uri_stat = b.uri.clone();
        let handle = tokio::runtime::Handle::current();
        offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
            .await
            .unwrap_or(false)
    };
    if is_dir {
        let tracks = browse_tracks_offload(&s.sources, &b.uri).await?;
        for t in &tracks {
            if !auris_sources::is_http_uri(&t.uri) {
                let _ = s.library.upsert_track(t);
            }
        }
        s.engine.enqueue_next(tracks);
        return Ok(Json(s.engine.state()));
    }
    let source_id = auris_sources::parse_src_uri(&b.uri)
        .map(|(id, _)| id)
        .unwrap_or_default();
    let mut t = Track::new(b.uri.clone(), source_id);
    t.title = display_title(&b.uri, &b.title);
    t.finalize_keys();
    if !auris_sources::is_http_uri(&t.uri) {
        let _ = s.library.upsert_track(&t);
    }
    s.engine.enqueue_next(vec![t]);
    Ok(Json(s.engine.state()))
}
