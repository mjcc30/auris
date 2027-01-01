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

use std::collections::{BTreeMap, HashMap, HashSet};

use auris_core::{Album, Artist, AudioFormat, MutexExt, Result, Track, UserData, is_audio_file};
use auris_sources::{SourcesManager, parse_src_uri};

use crate::covers::CoverStore;
use crate::disk::{Index, Records};
use crate::index::extension_of;
use crate::user_data::{hold, read, replace_all};
use crate::{
    TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_ARTIST_BY_KEY, TREE_ARTISTS, TREE_BY_URI, TREE_RESTORED,
    TREE_TRACKS, TREE_UNREAD, dec, se,
};

/// How much the length of the same file can differ between two versions of Auris.
const SAME_SECONDS: f64 = 2.0;

/// What a scan could see: a file it could not is not gone.
#[derive(Default)]
pub(crate) struct Answers {
    /// Those whose folders were all read, and had files: the mount point of a disk
    /// that is off is an empty folder.
    pub(crate) sources: HashSet<String>,
    /// Files that are there and could not be read.
    pub(crate) unread: HashSet<String>,
}

impl Answers {
    /// The files of `source` were read to the last one.
    pub(crate) fn add(&mut self, db: &Index, source: &str) -> Result<()> {
        self.sources.insert(source.into());
        let mut unread = self.unread.iter().filter_map(|uri| parse_src_uri(uri));
        if !unread.any(|(id, _)| id == source) {
            let tree = db.open_tree(TREE_UNREAD).map_err(se)?;
            tree.remove(source).map_err(se)?;
        }
        Ok(())
    }
}

/// A scan of `source` begins. The mark stays if it does not end, or not well: a
/// restore that comes during it, or later, must not take its files for gone.
pub(crate) fn begins(db: &Index, source: &str) {
    let tree = db.open_tree(TREE_UNREAD);
    if let Err(e) = tree.and_then(|tree| tree.insert(source, Vec::new())) {
        tracing::warn!("scan {source}: {e}");
    }
}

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
    keys(store, TREE_RESTORED)
}

fn keys(store: &CoverStore, tree: &str) -> Result<HashSet<String>> {
    let tree = store.db.open_tree(tree).map_err(se)?;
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
/// the records this library does not have. `next` are the sources declared from the
/// next start on.
pub(crate) fn link(
    store: &CoverStore,
    sources: &SourcesManager,
    next: &HashSet<String>,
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
    ids.extend(by_tags(store, sources, next, &lost, None)?);
    // a radio gets a new record each time it is played: one address, one record
    let mut one_id: HashMap<&str, String> = HashMap::new();
    let mut new = Vec::new();
    for t in &data.tracks {
        match ids.get(&t.id) {
            None if !known(TREE_TRACKS, &t.id)? => new.push(t),
            id => drop(one_id.insert(&t.uri, id.unwrap_or(&t.id).clone())),
        }
    }
    for t in new {
        let id = one_id.entry(&t.uri).or_insert_with(|| t.id.clone());
        if *id != t.id {
            ids.insert(t.id.clone(), id.clone());
        }
    }
    follow_choices(store, &mut data.match_choices, &data.tracks, &ids)?;
    let albums: Vec<_> = data.albums.iter().map(|(key, a)| (key, &a.id)).collect();
    let artists: Vec<_> = data.artists.iter().map(|(key, a)| (key, &a.id)).collect();
    for (records, by_id, by_key) in [
        (albums, TREE_ALBUMS, TREE_ALBUM_BY_KEY),
        (artists, TREE_ARTISTS, TREE_ARTIST_BY_KEY),
    ] {
        let mut one_id = HashMap::new();
        for (key, id) in records {
            if known(by_id, id)? {
                continue;
            }
            let here = id_by_key(by_key, key)?;
            let here = here.unwrap_or_else(|| one_id.entry(key).or_insert(id).to_string());
            if here != *id {
                ids.insert(id.clone(), here);
            }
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

/// The copies chosen for Spotify tracks are named by address: that of a file which
/// has a new id is the address of this id.
fn follow_choices(
    store: &CoverStore,
    choices: &mut BTreeMap<String, String>,
    tracks: &[Track],
    ids: &HashMap<String, String>,
) -> Result<()> {
    let new_id = |t: &'_ Track| Some((t.uri.clone(), ids.get(&t.id)?));
    let new_ids: HashMap<String, &String> = tracks.iter().filter_map(new_id).collect();
    let tree = store.db.open_tree(TREE_TRACKS).map_err(se)?;
    for uri in choices.values_mut() {
        if let Some(id) = new_ids.get(uri)
            && let Some(record) = tree.get(id).map_err(se)?
        {
            *uri = dec::<Track>(&record)?.uri;
        }
    }
    Ok(())
}

/// End of a scan: the restored tracks whose file is not at its address any more
/// get the id of the same file elsewhere. What the user has done since the
/// restore follows too.
pub(crate) fn link_waiting(
    store: &CoverStore,
    sources: &SourcesManager,
    scan: &Answers,
) -> Result<()> {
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
    let all: Vec<_> = lost.iter().collect();
    let next = store.next_sources.lock_or_recover();
    let ids = by_tags(store, sources, &next, &all, Some(scan))?;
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
    follow_choices(store, &mut data.match_choices, &lost, &ids)?;
    data.rename_ids(&ids);
    tracing::info!("library: {} restored tracks found elsewhere", ids.len());
    replace_all(store, &data, gone)
}

/// New id of the `lost` tracks that have the same music as a track of the index.
///
/// Not those of a declared source that has not answered: a NAS that is off still
/// has their files. Nor those of a source of `next`, which no scan can read yet.
/// Without a `scan` to tell, a source with a file in the index has answered,
/// unless its last scan has not read everything.
fn by_tags(
    store: &CoverStore,
    sources: &SourcesManager,
    next: &HashSet<String>,
    lost: &[&Track],
    scan: Option<&Answers>,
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
    let mut indexed = Answers::default();
    for entry in &store.db.open_tree(TREE_TRACKS).map_err(se)? {
        let (_, v) = entry.map_err(se)?;
        let Ok(t) = dec::<Track>(&v) else {
            continue;
        };
        if waiting.contains(&t.id) || !is_file(sources, &t) {
            continue;
        }
        if !indexed.sources.contains(&t.source_id) {
            indexed.sources.insert(t.source_id.clone());
        }
        if wanted.contains(&tags(&t)) {
            index.push(t);
        }
    }
    for source in keys(store, TREE_UNREAD)? {
        indexed.sources.remove(&source);
    }
    let Answers {
        sources: answered,
        unread,
    } = scan.unwrap_or(&indexed);
    let gone = |t: &&&Track| {
        let answered = answered.contains(&t.source_id) && !unread.contains(&t.uri);
        let declared = sources.get(&t.source_id).is_some() || next.contains(&t.source_id);
        answered || !declared
    };
    let mut same: HashMap<_, Vec<&Track>> = HashMap::new();
    for t in &index {
        same.entry(tags(t)).or_default().push(t);
    }
    let new_id = |t: &&Track| {
        let candidates = same.get(&tags(t))?;
        Some((t.id.clone(), same_music(t, candidates)?.id.clone()))
    };
    Ok(lost.iter().filter(gone).filter_map(new_id).collect())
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
