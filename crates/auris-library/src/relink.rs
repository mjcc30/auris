//! The music a backup names, found again in this library (#1165). Ids are random:
//! those of another install say nothing here, so their records come with them.
//!
//! A track is found by its id (the same library), then by its address, then by
//! its tags (see `same_music`). An album or an artist is found by its id, then by
//! its key. One that is not found keeps its id and its record in the index: a
//! later scan that meets its address or its key gives it its music back. Until
//! then it is marked as restored, for two reasons: `regroup` must not remove
//! an album that has no track yet, and the end of a scan looks for the tracks
//! that are elsewhere now.

use std::collections::{BTreeMap, HashMap, HashSet};

use auris_core::{
    Album, Artist, AudioFormat, AurisError, MutexExt, Result, Track, UserData, is_audio_file,
};
use auris_sources::{SourcesManager, parse_src_uri};
use auris_store::View;

use crate::covers::CoverStore;
use crate::probe::extension_of;
use crate::store::known;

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
    /// `CoverStore::resets` when the scan began.
    pub(crate) resets: u32,
}

impl Answers {
    pub(crate) fn of(store: &CoverStore) -> Self {
        Answers {
            resets: store.resets(),
            ..Default::default()
        }
    }

    /// An error once the library is reset: the scan has nothing to do any more.
    pub(crate) fn check(&self, store: &CoverStore) -> Result<()> {
        match store.resets() == self.resets {
            true => Ok(()),
            false => Err(AurisError::other("the library was reset")),
        }
    }

    /// The files of `source` were read to the last one.
    pub(crate) fn add(&mut self, store: &CoverStore, source: &str) -> Result<()> {
        self.sources.insert(source.into());
        let mut unread = self.unread.iter().filter_map(|uri| parse_src_uri(uri));
        if unread.any(|(id, _)| id == source) {
            return Ok(());
        }
        store.change(|c| Ok(c.set_unread_source(source, false)?))
    }
}

/// A scan of `source` begins. The mark stays if it does not end, or not well: a
/// restore that comes during it, or later, must not take its files for gone.
pub(crate) fn begins(store: &CoverStore, source: &str) {
    let marked: Result<()> = store.change(|c| Ok(c.set_unread_source(source, true)?));
    if let Err(e) = marked {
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

/// Gives the user data of a backup the ids of this library, and leaves in it only
/// the records this library does not have. `next` are the sources declared from the
/// next start on.
pub(crate) fn link(
    view: &dyn View,
    sources: &SourcesManager,
    next: &HashSet<String>,
    mut data: UserData,
) -> Result<UserData> {
    let has_track = |id: &str| known(view.track(id)).map(|t| t.is_some());
    let mut ids = HashMap::new();
    let mut lost = Vec::new();
    for t in &data.tracks {
        if has_track(&t.id)? {
            continue;
        }
        match known(view.track_id(&t.uri))? {
            // its own record, damaged: that of the backup replaces it
            Some(here) if here == t.id => {}
            Some(here) => drop(ids.insert(t.id.clone(), here)),
            None if is_file(sources, t) => lost.push(t),
            None => {}
        }
    }
    ids.extend(by_tags(view, sources, next, &lost, None)?);
    // a radio gets a new record each time it is played: one address, one record
    let mut one_id: HashMap<&str, String> = HashMap::new();
    let mut new = Vec::new();
    for t in &data.tracks {
        match ids.get(&t.id) {
            None if !has_track(&t.id)? => new.push(t),
            id => drop(one_id.insert(&t.uri, id.unwrap_or(&t.id).clone())),
        }
    }
    for t in new {
        let id = one_id.entry(&t.uri).or_insert_with(|| t.id.clone());
        if *id != t.id {
            ids.insert(t.id.clone(), id.clone());
        }
    }
    follow_choices(view, &mut data.match_choices, &data.tracks, &ids)?;
    let has_album = |id: &str| known(view.album(id)).map(|a| a.is_some());
    let has_artist = |id: &str| known(view.artist(id)).map(|a| a.is_some());
    let mut one_id = HashMap::new();
    for (key, a) in &data.albums {
        if has_album(&a.id)? {
            continue;
        }
        let here = known(view.album_by_key(key))?.map(|a| a.id);
        let here = here.unwrap_or_else(|| one_id.entry(key).or_insert(&a.id).to_string());
        if here != a.id {
            ids.insert(a.id.clone(), here);
        }
    }
    let mut one_id = HashMap::new();
    for (key, a) in &data.artists {
        if has_artist(&a.id)? {
            continue;
        }
        let here = known(view.artist_by_key(key))?.map(|a| a.id);
        let here = here.unwrap_or_else(|| one_id.entry(key).or_insert(&a.id).to_string());
        if here != a.id {
            ids.insert(a.id.clone(), here);
        }
    }

    data.tracks = keep(data.tracks, |t| {
        Ok(!ids.contains_key(&t.id) && !has_track(&t.id)?)
    })?;
    data.albums = keep(data.albums, |(_, a)| {
        Ok(!ids.contains_key(&a.id) && !has_album(&a.id)?)
    })?;
    data.artists = keep(data.artists, |(_, a)| {
        Ok(!ids.contains_key(&a.id) && !has_artist(&a.id)?)
    })?;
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
    view: &dyn View,
    choices: &mut BTreeMap<String, String>,
    tracks: &[Track],
    ids: &HashMap<String, String>,
) -> Result<()> {
    let new_id = |t: &'_ Track| Some((t.uri.clone(), ids.get(&t.id)?));
    let new_ids: HashMap<String, &String> = tracks.iter().filter_map(new_id).collect();
    for uri in choices.values_mut() {
        if let Some(id) = new_ids.get(uri)
            && let Some(t) = known(view.track(id))?
        {
            *uri = t.uri;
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
    if store.store.long_view()?.restored()?.is_empty() {
        return Ok(());
    }
    let next = store.next_sources.lock_or_recover();
    store.change(|c| {
        let mut lost = Vec::new();
        for id in c.restored()? {
            lost.extend(known(c.track(&id))?);
        }
        let all: Vec<_> = lost.iter().collect();
        let ids = by_tags(c, sources, &next, &all, Some(scan))?;
        if ids.is_empty() {
            return Ok(());
        }
        let damaged = c.damaged();
        let mut data = c.user_data()?;
        if c.damaged() > damaged {
            // `replace_all` would remove what could not be read
            tracing::warn!("library: restored tracks not linked, some user data is damaged");
            return Ok(());
        }
        // their records are in the index, or leave it just below
        (data.tracks, data.albums, data.artists) = Default::default();
        follow_choices(c, &mut data.match_choices, &lost, &ids)?;
        data.rename_ids(&ids);
        for id in ids.keys() {
            c.remove_track(id)?;
            c.set_restored(id, false)?;
        }
        c.replace_all(&data)?;
        tracing::info!("library: {} restored tracks found elsewhere", ids.len());
        Ok(())
    })
}

/// New id of the `lost` tracks that have the same music as a track of the index.
///
/// Not those of a declared source that has not answered: a NAS that is off still
/// has their files. Nor those of a source of `next`, which no scan can read yet.
/// Without a `scan` to tell, a source with a file in the index has answered,
/// unless its last scan has not read everything.
fn by_tags(
    view: &dyn View,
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
    let waiting = view.restored()?;
    let wanted: HashSet<_> = lost.iter().map(|t| tags(t)).collect();
    let mut index = Vec::new();
    let mut indexed = Answers::default();
    view.each_track(&mut |t| {
        if waiting.contains(&t.id) || !is_file(sources, &t) {
            return;
        }
        if !indexed.sources.contains(&t.source_id) {
            indexed.sources.insert(t.source_id.clone());
        }
        if wanted.contains(&tags(&t)) {
            index.push(t);
        }
    })?;
    for source in view.unread_sources()? {
        indexed.sources.remove(&source);
    }
    let Answers {
        sources: answered,
        unread,
        ..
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
    view: &dyn View,
    has_tracks: impl Fn(Option<&Album>, Option<&Artist>) -> bool,
) -> Result<(HashSet<String>, Vec<String>)> {
    let waiting = view.restored()?;
    if waiting.is_empty() {
        return Ok(Default::default());
    }
    let data = view.user_data()?;
    let named = data.named_ids();
    let (mut kept, mut done) = (HashSet::new(), Vec::new());
    for id in waiting {
        let album = known(view.album(&id))?;
        let artist = known(view.artist(&id))?;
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
