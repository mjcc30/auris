//! Matching of Spotify tracks (#582 step 2): finds a playable copy of a track
//! read by [`crate::spotify_link`] in the library or on a streaming source.
//! A copy must hold the title and one of the artists, last about as long, and
//! not be another version (live, remix…) unless the Spotify title says so.
//! A track missing from the library is queued as `spotify:track:<id>` and
//! looked up on the sources only when the player opens it (#582 step 3).
//! The copy a user picks among the candidates is kept on this machine and
//! played from then on, without searching again (#832).

mod rules;
mod search;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Weak};

use auris_core::{
    AurisError, MatchCandidate, MatchOverrides, MutexExt, Result, RwLockExt, Track, public_link,
};

use crate::manager::prepare::{cancel_flag, check_wanted};
use crate::spotify_link::{LinkKind, SpotifyEntity, SpotifyTrack, fetch, parse_link};
use crate::{SeekRead, SourcesManager, UriRef, resolve_uri};
use rules::{accepts, search_query};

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
    match &t.album {
        Some(album) => q.album = album.clone(),
        // unknown album stays empty rather than « Album inconnu » (#833):
        // the UI hides it, and no album is ever invented
        None => q.album = String::new(),
    }
    q.year = t.year;
    q.duration_secs = (t.duration_ms > 0).then(|| t.duration_ms as f64 / 1000.0);
    q.external_url = t
        .uri
        .strip_prefix("spotify:track:")
        .map(|id| format!("https://open.spotify.com/track/{id}"));
    q.cover_url = t.cover_url.clone();
    q.finalize_keys();
    q
}

impl SourcesManager {
    /// Applies the search order of remote tracks (`sources.stream_order`, #844).
    pub fn set_stream_order(&self, order: Vec<&'static str>) {
        let mut current = self.stream_order.write_or_recover();
        if *current != order {
            *current = order;
            // copies found under the old order are looked up again
            self.spotify_cache.lock_or_recover().clear();
        }
    }
}

/// `spotify:track:<id>` of a Spotify track URI or link: the key of the caches.
pub(crate) fn track_key(uri: &str) -> Result<String> {
    parse_link(uri)
        .filter(|l| l.kind == LinkKind::Track)
        .map(|l| format!("spotify:track:{}", l.id))
        .ok_or_else(|| AurisError::InvalidUri(public_link(uri)))
}

fn overrides(manager: &SourcesManager) -> Option<Arc<dyn MatchOverrides>> {
    manager
        .match_overrides
        .read_or_recover()
        .as_ref()
        .and_then(Weak::upgrade)
}

fn store(manager: &SourcesManager) -> Result<Arc<dyn MatchOverrides>> {
    overrides(manager).ok_or_else(|| {
        AurisError::other("mémoire des correspondances indisponible (bibliothèque non ouverte)")
    })
}

/// The Spotify track behind `key`, read on open.spotify.com.
async fn spotify_track_info(key: &str) -> Result<SpotifyTrack> {
    let link = parse_link(key).ok_or_else(|| AurisError::InvalidUri(key.to_string()))?;
    let entity = crate::blocking(move || fetch(&link)).await??;
    entity
        .tracks
        .into_iter()
        .next()
        .ok_or_else(|| AurisError::other(format!("piste Spotify vide : {key}")))
}

/// Playable URI behind a `spotify:track:<id>` URI: the copy the user chose,
/// else the one found on the sources (remembered for the life of the process).
// shortcut: the cache only grows (about 100 bytes a track); bound it if a
// process ever plays tens of thousands of different Spotify tracks.
pub(crate) async fn playable_uri(manager: &SourcesManager, uri: &str) -> Result<String> {
    let key = track_key(uri)?;
    if let Some(chosen) = overrides(manager).and_then(|o| o.get(&key)) {
        let shown = public_link(&chosen);
        tracing::info!("spotify: {key} -> {shown} (copie choisie, aucune recherche)");
        return Ok(chosen);
    }
    found_copy(manager, &key, spotify_track_info(&key)).await
}

/// Copy found on the sources for the track `key` (a Spotify or Deezer track,
/// #666): the one found earlier in this process, else a search for `want`,
/// which is only awaited (read over the network) when nothing is known.
pub(crate) async fn found_copy(
    manager: &SourcesManager,
    key: &str,
    want: impl std::future::Future<Output = Result<SpotifyTrack>>,
) -> Result<String> {
    if let Some(hit) = manager.spotify_cache.lock_or_recover().get(key) {
        return Ok(hit.clone());
    }
    check_wanted(&cancel_flag())?;
    let want = want.await?;
    tracing::info!("matching: recherche de « {} » ({key})", want.title);
    let found = search::find(manager, &want)
        .await
        .map_err(|miss| AurisError::other(miss.message(&want.title)))?;
    let shown = public_link(&found);
    tracing::info!("matching: {key} -> {shown} (trouvé par recherche)");
    manager
        .spotify_cache
        .lock_or_recover()
        .insert(key.to_string(), found.clone());
    Ok(found)
}

/// Opens the copy of a `spotify:track:<id>` URI. A chosen file that is missing
/// gives way to a search; the choice stays for the day it is back.
pub(crate) async fn open(
    manager: &SourcesManager,
    uri: &str,
    prefetch: bool,
) -> Result<Box<dyn SeekRead>> {
    let key = track_key(uri)?;
    // the searches only are one at a time: a copy on Deezer has its own (#1170)
    let mut target = manager.spotify_target(uri).await?;
    let mut opened = manager.open_uri_with_priority(&target, prefetch).await;
    let chosen = overrides(manager).and_then(|o| o.get(&key));
    if let Err(e) = &opened
        && chosen.as_ref() == Some(&target)
        && may_be_a_file(manager, &target)
    {
        let shown = public_link(&target);
        tracing::warn!("spotify: chosen copy {shown} not opened ({e}), another one is searched");
        target = {
            let _one_at_a_time = manager.spotify_resolving.lock().await;
            found_copy(manager, &key, spotify_track_info(&key)).await?
        };
        opened = manager.open_uri_with_priority(&target, prefetch).await;
    }
    opened.map_err(|e| {
        // the copy is gone (source removed, video deleted): look again next time
        manager.spotify_cache.lock_or_recover().remove(&key);
        search::open_error(&target, e)
    })
}

/// Of a source of files, or of one that was removed.
fn may_be_a_file(manager: &SourcesManager, uri: &str) -> bool {
    match resolve_uri(uri) {
        Ok(UriRef::Src { source_id, .. }) => {
            let source = manager.get(&source_id);
            source.is_none_or(|s| s.kind.is_scannable())
        }
        _ => false,
    }
}

/// Copies of a Spotify track on the sources, to choose from (#832).
pub async fn candidates(manager: &SourcesManager, uri: &str) -> Result<Vec<MatchCandidate>> {
    let key = track_key(uri)?;
    let want = spotify_track_info(&key).await?;
    let chosen = overrides(manager).and_then(|o| o.get(&key));
    let (found, miss) = search::search_all(manager, &want).await;
    let list = search::candidates(&want, found, chosen.as_deref());
    if list.is_empty() && (miss.searched.is_empty() || !miss.failures.is_empty()) {
        return Err(AurisError::other(miss.message(&want.title)));
    }
    Ok(list)
}

/// Plays `chosen` for the Spotify track `uri` from now on, on this machine.
pub fn remember_choice(manager: &SourcesManager, uri: &str, chosen: &str) -> Result<()> {
    let key = track_key(uri)?;
    let chosen = chosen.trim();
    if chosen.starts_with("spotify:") {
        return Err(AurisError::InvalidUri(format!(
            "la copie choisie doit être un fichier ou une vidéo, pas un titre Spotify : {chosen}"
        )));
    }
    if let UriRef::Src { source_id, .. } = resolve_uri(chosen)?
        && manager.get(&source_id).is_none()
    {
        return Err(AurisError::SourceNotFound(source_id));
    }
    store(manager)?.set(&key, chosen)?;
    manager.spotify_cache.lock_or_recover().remove(&key);
    let shown = public_link(chosen);
    tracing::info!("spotify: copie choisie pour {key} : {shown}");
    Ok(())
}

/// Forgets the copy chosen for `uri`; `true` when there was one.
pub fn forget_choice(manager: &SourcesManager, uri: &str) -> Result<bool> {
    let key = track_key(uri)?;
    let gone = store(manager)?.remove(&key)?;
    manager.spotify_cache.lock_or_recover().remove(&key);
    Ok(gone)
}
