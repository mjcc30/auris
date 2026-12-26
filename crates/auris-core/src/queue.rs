//! The play queue, shared between the player state and its readers (#1023).

use std::ops::{Deref, Range};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Track;

/// Tracks of the queue. A clone shares them; the first edit made while
/// someone else still holds them copies them. Reads and serializes as the
/// plain list.
#[derive(Debug, Clone)]
pub struct Queue {
    tracks: Arc<Vec<Track>>,
    /// Number of each entry, in the order of `tracks` (#1096).
    ids: Arc<Vec<u32>>,
    rev: u64,
    /// The version before [`Queue::empty`], until the next edit.
    before: Option<Arc<Queue>>,
}

/// Whether the player goes on after the track it plays (#1096): the `single`
/// mode of the MPD apps. `RepeatMode::One` is another thing: it plays on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StopAfter {
    /// Goes on with the queue.
    #[default]
    No,
    /// Stops after this track, then goes back to `No`.
    Once,
    /// Stops after every track.
    Always,
}

impl StopAfter {
    pub fn is_no(&self) -> bool {
        *self == StopAfter::No
    }
}

/// Starts from the clock, so that a client that kept a number across a restart
/// of the server does not find it on another queue. Never 0: "holds nothing".
fn next_rev() -> u64 {
    static NEXT: LazyLock<AtomicU64> =
        LazyLock::new(|| AtomicU64::new(chrono::Utc::now().timestamp_millis().max(1) as u64));
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Numbers of `n` new entries: never given twice, and at most 31 bits, all that
/// an MPD app reads.
fn new_ids(n: usize) -> impl Iterator<Item = u32> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let first = NEXT.fetch_add(n as u32, Ordering::Relaxed);
    (0..n as u32).map(move |i| first.wrapping_add(i) & 0x7fff_ffff)
}

impl Queue {
    /// Number of this version: another one after each edit.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Number of each entry, in the order of the tracks. An entry keeps its
    /// number while it is in the queue, wherever it moves; a track added twice
    /// has two.
    pub fn ids(&self) -> &[u32] {
        &self.ids
    }

    /// Place of the entry numbered `id`.
    pub fn position_of(&self, id: u32) -> Option<usize> {
        self.ids.iter().position(|&i| i == id)
    }

    /// The number of this version without its tracks: what an event keeps
    /// while it waits for a slow client.
    pub fn name_only(&self) -> Self {
        Queue {
            tracks: Arc::default(),
            ids: Arc::default(),
            rev: self.rev,
            before: None,
        }
    }

    /// Removes every track. The stop that comes with it is published just
    /// before: its listeners can still ask for the tracks it was about.
    pub fn empty(&mut self) {
        let mut old = std::mem::take(self);
        old.before = None;
        self.before = Some(Arc::new(old));
    }

    /// The version numbered `rev`, if it is this one or the one just emptied.
    pub fn at(&self, rev: u64) -> Option<Self> {
        if rev == self.rev {
            return Some(self.clone());
        }
        let before = self.before.as_deref().filter(|b| b.rev == rev)?;
        Some(before.clone())
    }

    /// Inserts tracks at `at`, clamped to the end. Returns the number of the
    /// first one, `None` without tracks.
    pub fn insert(&mut self, at: usize, tracks: Vec<Track>) -> Option<u32> {
        let at = at.min(self.len());
        let ids: Vec<u32> = new_ids(tracks.len()).collect();
        let first = *ids.first()?;
        let (all, all_ids) = self.edit();
        all.splice(at..at, tracks);
        all_ids.splice(at..at, ids);
        Some(first)
    }

    /// Removes the entries of `range`, cut at the end of the queue.
    pub fn remove(&mut self, range: Range<usize>) {
        let range = range.start..range.end.min(self.len());
        if range.is_empty() {
            return;
        }
        let (tracks, ids) = self.edit();
        tracks.drain(range.clone());
        ids.drain(range);
    }

    /// Puts at each place `k` the entry that was at `order[k]`. `order` has every
    /// place of the queue once; anything else changes nothing.
    pub fn reorder(&mut self, order: &[usize]) {
        let mut seen = vec![false; self.len()];
        let once = |&i: &usize| i < seen.len() && !std::mem::replace(&mut seen[i], true);
        if order.len() != self.len() || !order.iter().all(once) {
            return;
        }
        let (tracks, ids) = self.edit();
        let mut old: Vec<Option<Track>> = tracks.drain(..).map(Some).collect();
        tracks.extend(order.iter().filter_map(|&i| old[i].take()));
        *ids = order.iter().map(|&i| ids[i]).collect();
    }

    /// Every edit goes through here: tracks and numbers stay together.
    fn edit(&mut self) -> (&mut Vec<Track>, &mut Vec<u32>) {
        self.rev = next_rev();
        self.before = None;
        (
            Arc::make_mut(&mut self.tracks),
            Arc::make_mut(&mut self.ids),
        )
    }
}

impl From<Vec<Track>> for Queue {
    fn from(tracks: Vec<Track>) -> Self {
        Queue {
            ids: Arc::new(new_ids(tracks.len()).collect()),
            tracks: Arc::new(tracks),
            rev: next_rev(),
            before: None,
        }
    }
}

impl Default for Queue {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl FromIterator<Track> for Queue {
    fn from_iter<I: IntoIterator<Item = Track>>(tracks: I) -> Self {
        Vec::from_iter(tracks).into()
    }
}

impl Deref for Queue {
    type Target = Vec<Track>;
    fn deref(&self) -> &Vec<Track> {
        &self.tracks
    }
}

impl Serialize for Queue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.tracks.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::deserialize(d).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: usize) -> Vec<Track> {
        (0..n)
            .map(|i| Track::new(format!("src://a/{i}.flac"), "a".into()))
            .collect()
    }

    fn queue(n: usize) -> Queue {
        tracks(n).into()
    }

    #[test]
    fn an_edit_copies_the_tracks_only_while_they_are_shared_1023() {
        let mut q = queue(4);
        let at = q.as_ptr();
        q.remove(3..4);
        assert_eq!(q.as_ptr(), at, "alone: edited in place");

        let reader = q.clone();
        assert_eq!(reader.as_ptr(), at, "a clone shares the tracks");
        q.remove(0..1);
        assert_eq!((reader.len(), q.len()), (3, 2), "the reader keeps its own");
    }

    #[test]
    fn every_edit_has_its_own_number_and_a_read_none_1023() {
        let mut q = queue(2);
        let first = q.rev();
        assert_ne!(first, 0);
        assert_eq!((q.len(), q.clone().rev(), q.rev()), (2, first, first));
        q.reorder(&[1, 0]);
        assert!(q.rev() > first);
        assert_ne!(queue(2).rev(), Queue::default().rev());
        let name = q.name_only();
        assert_eq!((name.rev(), name.len()), (q.rev(), 0));
    }

    #[test]
    fn an_emptied_queue_gives_its_last_version_until_the_next_edit_1023() {
        let mut q = queue(2);
        let (full, ids) = (q.rev(), q.ids().to_vec());
        assert_eq!(q.at(full).unwrap().len(), 2);
        q.empty();
        assert!(q.is_empty() && q.rev() != full);
        assert_eq!(q.at(q.rev()).unwrap().len(), 0);
        let old = q.clone().at(full).unwrap();
        assert_eq!((old.len(), old.rev(), old.ids()), (2, full, &ids[..]));
        assert!(q.at(full + 1000).is_none());
        q.insert(0, tracks(1));
        assert!(q.at(full).is_none(), "the old tracks are given back");
    }

    #[test]
    fn it_is_the_plain_list_in_json_1023() {
        let q = queue(2);
        let json = serde_json::to_value(&q).unwrap();
        assert_eq!(json, serde_json::to_value(q.to_vec()).unwrap());
        let back: Queue = serde_json::from_value(json).unwrap();
        assert_eq!(back[1].uri, "src://a/1.flac");
    }

    #[test]
    fn an_entry_keeps_its_number_wherever_it_goes_1096() {
        let mut q = queue(3);
        let [a, b, c] = q.ids().try_into().unwrap();
        assert!(a != b && b != c && a != c);

        // the same track once more: another entry
        let again = vec![q[1].clone()];
        let d = q.insert(1, again).unwrap();
        assert_eq!(q.ids(), [a, d, b, c]);
        assert_eq!(q[1].uri, q[2].uri);

        q.reorder(&[3, 2, 1, 0]);
        assert_eq!(q.ids(), [c, b, d, a]);
        assert_eq!(q[0].uri, "src://a/2.flac");
        q.remove(1..2);
        assert_eq!(q.ids(), [c, d, a]);
        assert_eq!((q.position_of(a), q.position_of(b)), (Some(2), None));

        // past the end: at the end, cut at the end
        let e = q.insert(99, tracks(1)).unwrap();
        q.remove(0..3);
        q.remove(5..9);
        assert_eq!(q.ids(), [e]);
        assert_eq!(q.insert(0, vec![]), None);
    }

    #[test]
    fn an_order_that_is_not_one_changes_nothing_1096() {
        let mut q = queue(3);
        let (rev, ids) = (q.rev(), q.ids().to_vec());
        for bad in [&[0, 1][..], &[0, 1, 1], &[0, 1, 3], &[0, 1, 2, 2]] {
            q.reorder(bad);
            assert_eq!((q.rev(), q.ids(), q.len()), (rev, &ids[..], 3), "{bad:?}");
        }
    }
}
