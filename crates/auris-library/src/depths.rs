//! Depth of the ALAC tracks indexed before #1089, stored as 16 bits (0 in a
//! CAF). It is only in their files: each is read again, once, in the
//! background. The index keeps the list of those left, so a file out of reach is
//! read at a later start.

use std::sync::{Arc, Mutex, Weak};

use auris_core::{AudioFormat, Codec, MutexExt, Result, Track, contain_async};
use auris_player::probe_meta_with_path;
use auris_sources::SourcesManager;
use sled::{Batch, IVec};

use crate::covers::CoverStore;
use crate::index::extension_of;
use crate::{Memos, TREE_TRACKS, dec, enc, se};

/// Ids of the tracks left to read.
const TREE_UNREAD: &str = "alac_depth_unread";
/// Its key once the list is made; no track has an empty id.
const LISTED: &[u8] = b"";

/// Makes the list if it is not done yet, then reads its files in the background.
pub(crate) fn spawn(
    covers: &Arc<CoverStore>,
    sources: &Arc<SourcesManager>,
    memo: &Arc<Mutex<Memos>>,
) {
    match list(covers) {
        Ok(0) => return,
        Ok(n) => tracing::info!("library: reading the depth of {n} tracks again (once, #1089)"),
        Err(e) => {
            tracing::warn!("library: ALAC depths not listed, next try at the next start: {e}");
            return;
        }
    }
    let (covers, sources) = (Arc::downgrade(covers), sources.clone());
    let memo = memo.clone();
    std::thread::spawn(move || {
        let done = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(Into::into)
            .and_then(|rt| rt.block_on(read(&covers, &sources)));
        match done {
            Ok(0) => {}
            Ok(n) => {
                *memo.lock_or_recover() = Memos::default();
                tracing::info!("library: depth of {n} tracks corrected");
            }
            Err(e) => {
                tracing::warn!("library: ALAC depths not read, next try at the next start: {e}")
            }
        }
    });
}

/// Whether the stored depth can be the one of an older Auris. The codec of a
/// track indexed before #727 is not stored.
fn may_be_wrong(t: &Track) -> bool {
    let Some(AudioFormat::Pcm {
        bits: 0 | 16,
        codec,
        ..
    }) = t.format
    else {
        return false;
    };
    match codec {
        Some(codec) => codec == Codec::Alac,
        None => ["m4a", "mp4", "caf", "alac"]
            .iter()
            .any(|ext| extension_of(&t.uri).eq_ignore_ascii_case(ext)),
    }
}

/// Lists the tracks to read at the first start, and returns how many are left.
fn list(covers: &CoverStore) -> Result<usize> {
    let unread = covers.db.open_tree(TREE_UNREAD).map_err(se)?;
    if !unread.contains_key(LISTED).map_err(se)? {
        let mut batch = Batch::default();
        for entry in &covers.db.open_tree(TREE_TRACKS).map_err(se)? {
            let (id, v) = entry.map_err(se)?;
            if dec::<Track>(&v).is_ok_and(|t| may_be_wrong(&t)) {
                batch.insert(id, &[]);
            }
        }
        batch.insert(LISTED, &[]);
        unread.apply_batch(batch).map_err(se)?;
    }
    Ok(unread.len() - 1)
}

fn stored(covers: &CoverStore, id: &[u8]) -> Result<Option<Track>> {
    let tracks = covers.db.open_tree(TREE_TRACKS).map_err(se)?;
    let value = tracks.get(id).map_err(se)?;
    Ok(value.and_then(|v| dec(&v).ok()))
}

/// Format of the file, `None` if it cannot be read now.
async fn probe(sources: &SourcesManager, uri: &str) -> Option<AudioFormat> {
    let reader = sources
        .open_uri(uri)
        .await
        .inspect_err(|e| tracing::debug!("depth of {uri}: {e}"))
        .ok()?;
    let local_path = sources.local_path_for_uri(uri);
    let (meta, ..) = probe_meta_with_path(reader, extension_of(uri), local_path)
        .inspect_err(|e| tracing::debug!("depth of {uri}: {e}"))
        .ok()?;
    meta.format
}

/// Stores the format of a track (if there is one) and takes it off the list.
/// True if the track changed.
fn settle(covers: &CoverStore, id: &IVec, format: Option<AudioFormat>) -> Result<bool> {
    // a scan writes the track under this lock
    let _grouping = covers.grouping.lock_or_recover();
    let mut changed = false;
    if let Some(format) = format
        && let Some(mut t) = stored(covers, id)?
        && t.format != Some(format)
    {
        t.format = Some(format);
        let tracks = covers.db.open_tree(TREE_TRACKS).map_err(se)?;
        tracks.insert(id, enc(&t)?).map_err(se)?;
        changed = true;
    }
    let unread = covers.db.open_tree(TREE_UNREAD).map_err(se)?;
    unread.remove(id).map_err(se)?;
    Ok(changed)
}

/// Reads the files of the list and returns how many tracks changed. A file that
/// cannot be read stays on it. Stops when the library is dropped.
async fn read(covers: &Weak<CoverStore>, sources: &SourcesManager) -> Result<usize> {
    let ids: Vec<IVec> = match covers.upgrade() {
        Some(covers) => {
            let unread = covers.db.open_tree(TREE_UNREAD).map_err(se)?;
            let ids = unread.iter().keys().flatten();
            ids.filter(|id| id.as_ref() != LISTED).collect()
        }
        None => return Ok(0),
    };
    let mut changed = 0;
    for id in ids {
        // not held while the file is read: a NAS can take long to answer
        let Some(track) = covers.upgrade().map(|c| stored(&c, &id)).transpose()? else {
            break;
        };
        // gone, or not a file of a music folder: a stream is never opened
        let file = track.filter(|t| {
            let source = sources.get(&t.source_id);
            source.is_some_and(|s| s.kind.is_scannable())
        });
        let format = match file {
            // runs at each start: a file whose tags make the decoder panic
            // must not stop Auris each time (#1129)
            Some(t) => match contain_async(probe(sources, &t.uri)).await {
                Ok(Some(format)) => Some(format),
                _ => continue,
            },
            None => None,
        };
        let Some(covers) = covers.upgrade() else {
            break;
        };
        changed += usize::from(settle(&covers, &id, format)?);
    }
    Ok(changed)
}

#[cfg(test)]
#[path = "depths_tests.rs"]
mod tests;
