//! Matching of Spotify tracks (#582 step 2): finds a playable copy of a track
//! read by [`crate::spotify_link`] in the library or on a streaming source.
//! A copy must hold the title and one of the artists, last about as long, and
//! not be another version (live, remix…) unless the Spotify title says so.
//! A track missing from the library is queued as `spotify:track:<id>` and
//! looked up on the sources only when the player opens it (#582 step 3).

mod rules;
#[cfg(test)]
mod tests;

use auris_core::{AurisError, BrowseEntry, Result, SourceKind, Track};

use crate::SourcesManager;
use crate::spotify_link::{LinkKind, SpotifyEntity, SpotifyTrack, fetch, parse_link};
use rules::{accepts, archive_query, rank, search_query};

/// Queue tracks of a Spotify link: the library copy when `library` (a search
/// of the library by text) has one, else a `spotify:track:<id>` track named
/// after Spotify, looked up on the sources when it is played.
pub fn queue_tracks(entity: &SpotifyEntity, library: impl Fn(&str) -> Vec<Track>) -> Vec<Track> {
    entity
        .tracks
        .iter()
        .filter(|t| !t.uri.is_empty())
        .map(|t| {
            library(&search_query(t))
                .into_iter()
                .find(|copy| accepts(t, copy))
                .unwrap_or_else(|| spotify_track(t))
        })
        .collect()
}

fn spotify_track(t: &SpotifyTrack) -> Track {
    let mut q = Track::new(t.uri.clone(), "spotify".into());
    q.title = t.title.clone();
    if let Some(first) = t.artists.first() {
        q.artist = t.artists.join(", ");
        q.album_artist = first.clone();
    }
    if let Some(album) = &t.album {
        q.album = album.clone();
    }
    q.duration_secs = (t.duration_ms > 0).then(|| t.duration_ms as f64 / 1000.0);
    q.external_url = t
        .uri
        .strip_prefix("spotify:track:")
        .map(|id| format!("https://open.spotify.com/track/{id}"));
    q.finalize_keys();
    q
}

/// Playable URI behind a `spotify:track:<id>` URI: read on open.spotify.com,
/// then found with [`find`]. Remembered for the life of the process.
// shortcut: the cache only grows (about 100 bytes a track); bound it if a
// process ever plays tens of thousands of different Spotify tracks.
pub(crate) async fn playable_uri(manager: &SourcesManager, uri: &str) -> Result<String> {
    if let Some(hit) = manager.spotify_cache.lock().unwrap().get(uri) {
        return Ok(hit.clone());
    }
    let link = parse_link(uri)
        .filter(|l| l.kind == LinkKind::Track)
        .ok_or_else(|| AurisError::InvalidUri(uri.to_string()))?;
    let entity = tokio::task::spawn_blocking(move || fetch(&link))
        .await
        .map_err(|e| AurisError::other(format!("spotify (join): {e}")))??;
    let want = entity
        .tracks
        .first()
        .ok_or_else(|| AurisError::other(format!("piste Spotify vide : {uri}")))?;
    let found = find(manager, want).await.ok_or_else(|| {
        AurisError::other(format!(
            "« {} » introuvable sur Qobuz, Tidal, archive.org ou YouTube",
            want.title
        ))
    })?;
    manager
        .spotify_cache
        .lock()
        .unwrap()
        .insert(uri.to_string(), found.clone());
    Ok(found)
}

/// URI of the first copy found on Qobuz, Tidal, archive.org and YouTube, in that order.
// shortcut: one search per source, in sequence (about 2.5 s on YouTube);
// fine for the track being opened, too slow to resolve a playlist upfront.
async fn find(manager: &SourcesManager, want: &SpotifyTrack) -> Option<String> {
    let mut sources: Vec<(u8, auris_core::Source)> = manager
        .list()
        .into_iter()
        .filter(|s| s.enabled)
        .filter_map(|s| rank(&s.kind).map(|r| (r, s)))
        .collect();
    sources.sort_by_key(|(r, _)| *r); // stable: same kind keeps the configured order
    let query = search_query(want);
    for (_, source) in sources {
        let id = source.id;
        let entries = if matches!(source.kind, SourceKind::Youtube { .. }) {
            // web search whatever the source setting: YouTube Music listings
            // carry neither the artist nor the duration
            let (id, query) = (id.clone(), query.clone());
            tokio::task::spawn_blocking(move || crate::youtube::search_sync(&id, &query, false))
                .await
                .ok()
                .and_then(Result::ok)
        } else if matches!(source.kind, SourceKind::Archive) {
            // search results are items: their files are listed
            let (id, query) = (id.clone(), archive_query(want));
            tokio::task::spawn_blocking(move || crate::archive::match_files_sync(&id, &query))
                .await
                .ok()
                .and_then(Result::ok)
        } else if let Some(backend) = manager.backend(&id) {
            backend.search(&query).await.ok()
        } else {
            None
        };
        if let Some(uri) = entries.and_then(|e| pick(want, &id, e)) {
            return Some(uri);
        }
    }
    None
}

/// URI of the first playable copy among the search results of one source.
fn pick(want: &SpotifyTrack, source_id: &str, entries: Vec<BrowseEntry>) -> Option<String> {
    entries
        .into_iter()
        .filter(|e| e.is_audio && !e.is_dir)
        .map(|e| Track::from_entry(e, source_id.to_string()))
        .find(|t| accepts(want, t))
        .map(|t| t.uri)
}
