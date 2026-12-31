//! The music a backup names, found again in this library (#1165). Ids are random:
//! those of another install say nothing here, so their records come with them.
//!
//! A track is found by its id (the same library), then by its address, then by
//! its tags (see `same_music`). An album or an artist is found by its id, then by
//! its key. One that is not found keeps its id and its record in the index: a
//! later scan that meets its address or its key gives it its music back. Until
//! then its id is in `TREE_RESTORED`, for two reasons: `regroup` must not remove
//! an album that has no track yet, and the end of a scan looks for the tracks
//! that are elsewhere now.

use std::collections::{HashMap, HashSet};

use auris_core::{Album, Artist, AudioFormat, MutexExt, Result, Track, UserData, is_audio_file};
use auris_sources::SourcesManager;

use crate::covers::CoverStore;
use crate::disk::{Index, Records};
use crate::index::extension_of;
use crate::user_data::{hold, read, replace_all};
use crate::{
    TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_ARTIST_BY_KEY, TREE_ARTISTS, TREE_BY_URI, TREE_RESTORED,
    TREE_TRACKS, dec, se,
};

/// How much the length of the same file can differ between two versions of Auris.
const SAME_SECONDS: f64 = 2.0;

/// Whether a scan can find this track. An online one keeps its address, and a
/// file with its tags is another copy.
pub(crate) fn is_file(sources: &SourcesManager, t: &Track) -> bool {
    match sources.get(&t.source_id) {
        Some(source) => source.kind.is_scannable(),
        // not declared here, or not yet
        None => t.uri.starts_with("src://") && is_audio_file(&t.uri),
    }
}

/// Ids of the restored records whose music no scan has found yet.
pub(crate) fn waiting_ids(store: &CoverStore) -> Result<HashSet<String>> {
    let tree = store.db.open_tree(TREE_RESTORED).map_err(se)?;
    let id = |key: sled::Result<sled::IVec>| {
        let key = key.map_err(se)?;
        Ok(String::from_utf8_lossy(&key).into_owned())
    };
    tree.iter().keys().map(id).collect()
}

/// A scan has read the file of this track.
pub(crate) fn found(db: &Index, track_id: &str) -> Result<()> {
    let tree = db.open_tree(TREE_RESTORED).map_err(se)?;
    if tree.contains_key(track_id).map_err(se)? {
        tree.remove(track_id).map_err(se)?;
    }
    Ok(())
}

/// Gives the user data of a backup the ids of this library, and leaves in it only
/// the records this library does not have.
pub(crate) fn link(
    store: &CoverStore,
    sources: &SourcesManager,
    mut data: UserData,
) -> Result<UserData> {
    let id_by_key = |tree: &str, key: &str| -> Result<Option<String>> {
        let tree = store.db.open_tree(tree).map_err(se)?;
        let id = tree.get(key).map_err(se)?;
        id.map(|id| dec(&id)).transpose()
    };
    let known = |tree: &str, id: &str| -> Result<bool> {
        let tree = store.db.open_tree(tree).map_err(se)?;
        tree.contains_key(id).map_err(se)
    };
    let mut ids = HashMap::new();
    let mut lost = Vec::new();
    for t in &data.tracks {
        if known(TREE_TRACKS, &t.id)? {
            continue;
        }
        match id_by_key(TREE_BY_URI, &t.uri)? {
            Some(id) => drop(ids.insert(t.id.clone(), id)),
            None if is_file(sources, t) => lost.push(t),
            None => {}
        }
    }
    ids.extend(by_tags(store, sources, &lost)?);
    for (key, a) in &data.albums {
        if !known(TREE_ALBUMS, &a.id)?
            && let Some(id) = id_by_key(TREE_ALBUM_BY_KEY, key)?
        {
            ids.insert(a.id.clone(), id);
        }
    }
    for (key, a) in &data.artists {
        if !known(TREE_ARTISTS, &a.id)?
            && let Some(id) = id_by_key(TREE_ARTIST_BY_KEY, key)?
        {
            ids.insert(a.id.clone(), id);
        }
    }

    let new = |tree: &str, id: &str| Ok(!ids.contains_key(id) && !known(tree, id)?);
    data.tracks = keep(data.tracks, |t| new(TREE_TRACKS, &t.id))?;
    data.albums = keep(data.albums, |(_, a)| new(TREE_ALBUMS, &a.id))?;
    data.artists = keep(data.artists, |(_, a)| new(TREE_ARTISTS, &a.id))?;
    // the Auris of the backup can have had other keys (#559)
    data.tracks.iter_mut().for_each(Track::finalize_keys);
    let covers = data.albums.iter_mut().map(|(_, a)| &mut a.cover_track_id);
    let covers = covers.chain(data.artists.iter_mut().map(|(_, a)| &mut a.cover_track_id));
    for id in covers.flatten() {
        if let Some(new) = ids.get(id) {
            id.clone_from(new);
        }
    }
    data.rename_ids(&ids);
    Ok(data)
}

fn keep<T>(records: Vec<T>, wanted: impl Fn(&T) -> Result<bool>) -> Result<Vec<T>> {
    let checked = records.into_iter().map(|r| Ok((wanted(&r)?, r)));
    let checked = checked.collect::<Result<Vec<_>>>()?;
    Ok(checked
        .into_iter()
        .filter_map(|(wanted, r)| wanted.then_some(r))
        .collect())
}

/// End of a scan: the restored tracks whose file is not at its address any more
/// get the id of the same file elsewhere. What the user has done since the
/// restore follows too.
pub(crate) fn link_waiting(store: &CoverStore, sources: &SourcesManager) -> Result<()> {
    let _grouping = store.grouping.lock_or_recover();
    let waiting = waiting_ids(store)?;
    if waiting.is_empty() {
        return Ok(());
    }
    let tree = store.db.open_tree(TREE_TRACKS).map_err(se)?;
    let mut lost = Vec::new();
    for id in &waiting {
        let record = tree.get(id).map_err(se)?;
        lost.extend(record.and_then(|v| dec::<Track>(&v).ok()));
    }
    let ids = by_tags(store, sources, &lost.iter().collect::<Vec<_>>())?;
    if ids.is_empty() {
        return Ok(());
    }
    let mut gone = Records::new();
    for t in lost.iter().filter(|t| ids.contains_key(&t.id)) {
        for (tree, key) in [
            (TREE_TRACKS, &t.id),
            (TREE_BY_URI, &t.uri),
            (TREE_RESTORED, &t.id),
        ] {
            let records = gone.entry(tree).or_default();
            records.push((key.clone().into_bytes(), None));
        }
    }
    let _user_data = hold(store);
    let mut data = read(store)?;
    data.rename_ids(&ids);
    tracing::info!("library: {} restored tracks found elsewhere", ids.len());
    replace_all(store, &data, gone)
}

/// New id of the `lost` tracks that have the same music as a track of the index.
fn by_tags(
    store: &CoverStore,
    sources: &SourcesManager,
    lost: &[&Track],
) -> Result<HashMap<String, String>> {
    type Tags = ([String; 3], Option<u32>, Option<u32>);
    fn tags(t: &Track) -> Tags {
        let names = [&t.title, &t.artist, &t.album].map(String::clone);
        (names, t.disc_number, t.track_number)
    }
    if lost.is_empty() {
        return Ok(HashMap::new());
    }
    let waiting = waiting_ids(store)?;
    let wanted: HashSet<_> = lost.iter().map(|t| tags(t)).collect();
    let mut index = Vec::new();
    for entry in &store.db.open_tree(TREE_TRACKS).map_err(se)? {
        let (_, v) = entry.map_err(se)?;
        if let Ok(t) = dec::<Track>(&v)
            && wanted.contains(&tags(&t))
            && !waiting.contains(&t.id)
            && is_file(sources, &t)
        {
            index.push(t);
        }
    }
    let mut same: HashMap<_, Vec<&Track>> = HashMap::new();
    for t in &index {
        same.entry(tags(t)).or_default().push(t);
    }
    let new_id = |t: &&Track| {
        let candidates = same.get(&tags(t))?;
        Some((t.id.clone(), same_music(t, candidates)?.id.clone()))
    };
    Ok(lost.iter().filter_map(new_id).collect())
}

/// The track that has the music of `t` among those with its title, artist, album,
/// disc and track number:
///
/// 1. a file of the same length and size in bytes: the file itself, moved. Of
///    several copies, the one whose folders and name end most like the old
///    address, then the first address;
/// 2. else the only one of the same length and audio format: the file with other
///    tags or another picture. Never when there are two, nor for a file without
///    tags, whose title is only its file name.
fn same_music<'a>(t: &Track, candidates: &[&'a Track]) -> Option<&'a Track> {
    let same_length = |c: &&&Track| match (t.duration_secs, c.duration_secs) {
        (Some(a), Some(b)) => (a - b).abs() <= SAME_SECONDS,
        (a, b) => a.is_none() && b.is_none(),
    };
    let candidates: Vec<&Track> = candidates.iter().filter(same_length).copied().collect();
    let moved = candidates
        .iter()
        .filter(|c| c.size_bytes.is_some() && c.size_bytes == t.size_bytes)
        .max_by_key(|c| (common_end(&t.uri, &c.uri), std::cmp::Reverse(&c.uri)));
    if let Some(moved) = moved {
        return Some(moved);
    }
    let untagged = Track::new(String::new(), String::new());
    if t.artist == untagged.artist || t.album == untagged.album {
        return None;
    }
    let mut alike = candidates.into_iter().filter(|c| same_format(t, c));
    alike.next().filter(|_| alike.next().is_none())
}

/// How many of the last parts of two addresses are the same.
fn common_end(a: &str, b: &str) -> usize {
    let parts = a.rsplit('/').zip(b.rsplit('/'));
    parts.take_while(|(a, b)| a == b).count()
}

fn same_format(a: &Track, b: &Track) -> bool {
    use AudioFormat::{Dsd, Pcm};
    let format = match (a.format, b.format) {
        // not the codec: an older Auris did not know it, the extension tells
        (
            Some(Pcm {
                sample_rate: rate_a,
                bits: bits_a,
                channels: channels_a,
                ..
            }),
            Some(Pcm {
                sample_rate: rate_b,
                bits: bits_b,
                channels: channels_b,
                ..
            }),
        ) => (rate_a, bits_a, channels_a) == (rate_b, bits_b, channels_b),
        (Some(a @ Dsd { .. }), Some(b @ Dsd { .. })) => a == b,
        _ => false,
    };
    format && extension_of(&a.uri).eq_ignore_ascii_case(extension_of(&b.uri))
}

/// Restored albums and artists to keep though they have no track: those the user
/// data still names. Then the ones that no longer wait.
pub(crate) fn groups_without_tracks(
    store: &CoverStore,
    has_tracks: impl Fn(Option<&Album>, Option<&Artist>) -> bool,
) -> Result<(HashSet<String>, Vec<String>)> {
    let waiting = waiting_ids(store)?;
    if waiting.is_empty() {
        return Ok(Default::default());
    }
    let [albums, artists] = [TREE_ALBUMS, TREE_ARTISTS].map(|t| store.db.open_tree(t).map_err(se));
    let (albums, artists) = (albums?, artists?);
    let data = read(store)?;
    let named = data.named_ids();
    let (mut kept, mut done) = (HashSet::new(), Vec::new());
    for id in waiting {
        let album = albums.get(&id).map_err(se)?;
        let artist = artists.get(&id).map_err(se)?;
        let album = album.and_then(|v| dec::<Album>(&v).ok());
        let artist = artist.and_then(|v| dec::<Artist>(&v).ok());
        if album.is_none() && artist.is_none() {
            continue;
        }
        if named.contains(&id[..]) && !has_tracks(album.as_ref(), artist.as_ref()) {
            kept.insert(id);
        } else {
            done.push(id);
        }
    }
    Ok((kept, done))
}

#[cfg(test)]
#[path = "relink_tests.rs"]
mod tests;
