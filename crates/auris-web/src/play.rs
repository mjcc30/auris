//! Player transport: resolves a URI (file, folder, URL) or a queue into
//! tracks and hands them to the engine (play now, add, play next).

use axum::{Json, extract::State};
use serde::Deserialize;

use auris_core::{AurisError, BrowseEntry, SourceKind, Track};
use auris_library::Library;

use crate::{ApiError, ApiResult, AppState, offload_io};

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

/// The queue with the tracks of the library where the uri is scanned: the id of
/// the current track must stay the library one, otherwise "Share" returns
/// "track not found". The others are recorded: id lookups (lyrics / infos /
/// share / cover) must land on the track, even if it comes from Browse. http(s)
/// URIs (web radios) and Spotify tracks (#582, found on a source only when
/// played) are NOT recorded: they are not files.
fn in_library(library: &Library, mut queue: Vec<Track>) -> Vec<Track> {
    let mut new = Vec::new();
    for t in &mut queue {
        match library.get_by_uri(&t.uri) {
            Some(known) => *t = known,
            None if not_a_file(&t.uri) => {}
            None => new.push(t),
        }
    }
    let _ = library.upsert_tracks(new);
    queue
}

pub(crate) async fn post_play(
    State(s): State<AppState>,
    Json(body): Json<PlayBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    if let Some(queue) = body.queue {
        let idx = body.index.unwrap_or(0);
        let queue = in_library(&s.library, queue);
        s.engine.play_queue(queue, idx);
    } else if let Some(track_id) = body.track_id {
        let t = s
            .library
            .track(&track_id)
            .ok_or_else(|| AurisError::TrackNotFound(track_id.clone()))?;
        s.engine.play_queue(vec![t], 0);
    } else if let Some(uri) = body.uri {
        // a folder is played as "play all": queue filled with its audio files
        let tracks = player_tracks(&s, &uri, &body.title).await?;
        if tracks.is_empty() {
            return Err(no_track());
        }
        s.engine.play_queue(tracks, 0);
    } else {
        return Err(AurisError::InvalidUri("uri, track_id ou queue requis".into()).into());
    }
    Ok(Json(s.engine.state()))
}

fn source_id_of(uri: &str) -> String {
    auris_sources::parse_src_uri(uri)
        .map(|(id, _)| id)
        .unwrap_or_default()
}

/// Track for a browse entry, keeping the library's id (share, lyrics and
/// cover lookups use it). The source's tags win over an older library
/// copy, which may hold only a display name (#714).
fn adopt(s: &AppState, e: BrowseEntry) -> Track {
    let old = s.library.get_by_uri(&e.uri);
    match old {
        Some(old) if e.meta.is_none() => old,
        old => {
            let id = source_id_of(&e.uri);
            // a Jamendo playlist names no album: the one already known stays
            let no_album = e.meta.as_ref().is_some_and(|m| m.album.is_empty());
            let mut t = Track::from_entry(e, id);
            if let Some(old) = old {
                t.id = old.id;
                t.has_cover = old.has_cover;
                t.added_at = old.added_at;
                if no_album {
                    t.album = old.album;
                    t.album_artist = old.album_artist;
                    t.track_number = old.track_number;
                    t.disc_number = old.disc_number;
                    t.finalize_keys();
                }
            }
            t
        }
    }
}

/// The library track of an address, else one named after the UI title (#145).
fn named(s: &AppState, uri: &str, title: &Option<String>) -> Track {
    s.library.get_by_uri(uri).unwrap_or_else(|| {
        let mut t = Track::new(uri.to_string(), source_id_of(uri));
        t.title = display_title(uri, title);
        t.finalize_keys();
        t
    })
}

/// Whether the address of a catalogue or of archive.org is that of one track.
fn names_a_track(uri: &str) -> bool {
    auris_sources::parse_src_uri(uri).is_some_and(|(_, path)| {
        let path = path.trim_start_matches('/');
        ["track/", "video/", "file/"]
            .iter()
            .any(|kind| path.starts_with(kind))
    })
}

fn no_track() -> ApiError {
    AurisError::Unplayable("Aucun titre à lire dans ce dossier.".into()).into()
}

/// A catalogue's folder, or an address `stat` does not know, listed (#1134):
/// only its own tracks, in the order of the list. A walk would sort them by
/// id, and go through the whole catalogue from a page of folders.
async fn listed_tracks(s: &AppState, uri: &str, title: &Option<String>) -> ApiResult<Vec<Track>> {
    let sources = s.sources.clone();
    let dir = uri.to_string();
    let handle = tokio::runtime::Handle::current();
    let listed = offload_io(move || handle.block_on(sources.browse(&dir))).await;
    let failed = listed.as_ref().err().map(ToString::to_string);
    let tracks: Vec<Track> = listed
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.is_audio)
        .map(|e| adopt(s, e))
        .collect();
    if !tracks.is_empty() {
        return Ok(tracks);
    }
    // a single track that cannot be checked is still tried
    if names_a_track(uri) {
        return Ok(vec![named(s, uri, title)]);
    }
    let Some(why) = failed else {
        return Err(no_track());
    };
    // the reason may hold an address: it goes to the log, not to the page
    tracing::warn!("play {}: {why}", auris_core::public_link(uri));
    Err(AurisError::Unplayable(
        "Impossible d'ouvrir ce dossier : vérifiez la source ou réessayez plus tard.".into(),
    )
    .into())
}

/// Resolves a URI into tracks, recorded in the library: a folder gives
/// its audio files (recursive; none when empty), a file its track — with
/// the source's tags when it has some (#714), else the library track,
/// else a track named after the UI title (#145). The folder of an online
/// service or an archive.org page of items: see [`listed_tracks`].
pub(crate) async fn resolve_uri_tracks(
    s: &AppState,
    uri: &str,
    title: &Option<String>,
) -> ApiResult<Vec<Track>> {
    resolve(s, uri, title, false).await
}

/// [`resolve_uri_tracks`]; `strict` (the Volumio apps, #1139) refuses what is
/// not there or not audio instead of trying it.
async fn resolve(
    s: &AppState,
    uri: &str,
    title: &Option<String>,
    strict: bool,
) -> ApiResult<Vec<Track>> {
    let sources = s.sources.clone();
    let uri_stat = uri.to_string();
    let handle = tokio::runtime::Handle::current();
    let stat = offload_io(move || handle.block_on(sources.stat(&uri_stat))).await;
    let catalogue = s.sources.in_catalogue(uri);
    // elsewhere `stat` knows every folder: what it does not know is tried as a file
    let listable = catalogue || s.sources.kind_of(uri) == Some(SourceKind::Archive);
    let entry = match stat {
        Ok(e) if strict && !e.is_dir && !e.is_audio => {
            let why = "uri non résolvable en piste audio (dossier ?)";
            return Err(AurisError::other(why).into());
        }
        Err(e) if strict && !listable => return Err(e),
        stat => stat.ok(),
    };
    let mut tracks = match entry {
        // without tags nor a UI title, the entry's name is the title (#1139)
        Some(e) if !e.is_dir && (e.meta.is_some() || title.is_none()) => vec![adopt(s, e)],
        Some(e) if !e.is_dir => vec![named(s, uri, title)],
        Some(_) if !catalogue => {
            let sources = s.sources.clone();
            let dir = uri.to_string();
            let handle = tokio::runtime::Handle::current();
            // Recursive browsing (blocking disk/network IO, sometimes slow
            // on a NAS) runs outside async workers to keep the UI responsive.
            let walked = offload_io(move || handle.block_on(sources.walk_audio(&dir))).await?;
            // archive.org that does not answer walks to nothing (#1134); an
            // empty folder of files adds nothing, as it always did
            if walked.is_empty() && listable {
                return Err(no_track());
            }
            walked.into_iter().map(|e| adopt(s, e)).collect()
        }
        None if !listable => vec![named(s, uri, title)],
        _ => listed_tracks(s, uri, title).await?,
    };
    let _ = s.library.upsert_tracks(&mut tracks);
    Ok(tracks)
}

/// A direct http(s) URL (web radio, remote file) or a Spotify track (#582,
/// found on a source only when played): played by uri, never recorded.
fn not_a_file(uri: &str) -> bool {
    auris_sources::is_http_uri(uri) || uri.starts_with("spotify:")
}

/// Tracks for the player: a URI that is not a file is played as is.
async fn player_tracks(s: &AppState, uri: &str, title: &Option<String>) -> ApiResult<Vec<Track>> {
    if not_a_file(uri) {
        let source = if auris_sources::is_http_uri(uri) {
            "http"
        } else {
            "spotify"
        };
        let mut t = Track::new(uri.to_string(), source.into());
        t.title = display_title(uri, title);
        t.finalize_keys();
        return Ok(vec![t]);
    }
    resolve_uri_tracks(s, uri, title).await
}

/// The tracks a Volumio app's address stands for (#1139), or `None` for one
/// taken as it is: not `src://`, or of a source that only names a stream.
async fn app_tracks(s: &AppState, uri: &str) -> ApiResult<Option<Vec<Track>>> {
    if !auris_sources::is_src_uri(uri) {
        return Ok(None);
    }
    match s.sources.kind_of(uri) {
        None => Err(AurisError::SourceNotFound(source_id_of(uri)).into()),
        // nothing to list there, and its address is not one to record
        Some(SourceKind::Radio { .. } | SourceKind::LineIn { .. } | SourceKind::Http { .. }) => {
            Ok(None)
        }
        Some(_) => resolve(s, uri, &None, true).await.map(Some),
    }
}

/// "Replace and play" of the Volumio API (#1139): what the web page would
/// queue, else the address itself, unless no longer `wanted` once found.
/// Returns the address that starts.
pub(crate) async fn play_for_app(
    s: &AppState,
    uri: &str,
    wanted: impl Fn() -> bool,
) -> ApiResult<String> {
    let Some(tracks) = app_tracks(s, uri).await? else {
        if wanted() {
            s.engine.play_uri(uri);
        }
        return Ok(uri.to_string());
    };
    let first = tracks.first().map(|t| t.uri.clone()).ok_or_else(no_track)?;
    if wanted() {
        s.engine.play_queue(tracks, 0);
    }
    Ok(first)
}

/// "Add to queue" of the Volumio API (#1139): as above; an address taken as it
/// is must be a `src://` one or that of a web radio.
pub(crate) async fn add_for_app(s: &AppState, uri: &str) -> ApiResult<()> {
    let tracks = match app_tracks(s, uri).await? {
        Some(tracks) => tracks,
        None => {
            auris_sources::resolve_uri(uri)?;
            let mut t = Track::new(uri.to_string(), source_id_of(uri));
            // a line-in has a name and a format of its own
            if matches!(s.sources.kind_of(uri), Some(SourceKind::LineIn { .. }))
                && let Ok(e) = s.sources.stat(uri).await
            {
                t.title = e.name;
                t.format = e.format;
            }
            vec![t]
        }
    };
    s.engine.enqueue_all(tracks);
    Ok(())
}

/// Adds a URI (file, folder or URL) to the queue.
pub(crate) async fn post_queue_add(
    State(s): State<AppState>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    s.engine
        .enqueue_all(player_tracks(&s, &b.uri, &b.title).await?);
    Ok(Json(s.engine.state()))
}

/// "Play next": inserts a URI (file, folder or URL) right after the
/// current track in the queue.
pub(crate) async fn post_queue_add_next(
    State(s): State<AppState>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    let tracks = player_tracks(&s, &b.uri, &b.title).await?;
    s.engine.enqueue_next(tracks);
    Ok(Json(s.engine.state()))
}
