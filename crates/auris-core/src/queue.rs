//! The play queue, shared between the player state and its readers (#1023).

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Track;

/// Tracks of the queue. A clone shares them; the first edit made while
/// someone else still holds them copies them. Reads and serializes as the
/// plain list.
#[derive(Debug, Clone)]
pub struct Queue {
    tracks: Arc<Vec<Track>>,
    rev: u64,
    /// The version before [`Queue::empty`], until the next edit.
    before: Option<(u64, Arc<Vec<Track>>)>,
}

/// Starts from the clock, so that a client that kept a number across a restart
/// of the server does not find it on another queue. Never 0: "holds nothing".
fn next_rev() -> u64 {
    static NEXT: LazyLock<AtomicU64> =
        LazyLock::new(|| AtomicU64::new(chrono::Utc::now().timestamp_millis().max(1) as u64));
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Queue {
    /// Number of this version: another one after each edit.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The number of this version without its tracks: what an event keeps
    /// while it waits for a slow client.
    pub fn name_only(&self) -> Self {
        Queue {
            tracks: Arc::default(),
            rev: self.rev,
            before: None,
        }
    }

    /// Removes every track. The stop that comes with it is published just
    /// before: its listeners can still ask for the tracks it was about.
    pub fn empty(&mut self) {
        let old = std::mem::take(self);
        self.before = Some((old.rev, old.tracks));
    }

    /// The version numbered `rev`, if it is this one or the one just emptied.
    pub fn at(&self, rev: u64) -> Option<Self> {
        if rev == self.rev {
            return Some(self.clone());
        }
        let (_, tracks) = self.before.as_ref().filter(|(r, _)| *r == rev)?;
        Some(Queue {
            tracks: tracks.clone(),
            rev,
            before: None,
        })
    }
}

impl From<Vec<Track>> for Queue {
    fn from(tracks: Vec<Track>) -> Self {
        Queue {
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

impl DerefMut for Queue {
    fn deref_mut(&mut self) -> &mut Vec<Track> {
        self.rev = next_rev();
        self.before = None;
        Arc::make_mut(&mut self.tracks)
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

    fn queue(n: usize) -> Queue {
        (0..n)
            .map(|i| Track::new(format!("src://a/{i}.flac"), "a".into()))
            .collect()
    }

    #[test]
    fn an_edit_copies_the_tracks_only_while_they_are_shared_1023() {
        let mut q = queue(3);
        q.reserve(10);
        let at = q.as_ptr();
        q.push(Track::new("src://a/3.flac".into(), "a".into()));
        assert_eq!(q.as_ptr(), at, "alone: edited in place");

        let reader = q.clone();
        assert_eq!(reader.as_ptr(), at, "a clone shares the tracks");
        q.remove(0);
        assert_eq!((reader.len(), q.len()), (4, 3), "the reader keeps its own");
    }

    #[test]
    fn every_edit_has_its_own_number_and_a_read_none_1023() {
        let mut q = queue(2);
        let first = q.rev();
        assert_ne!(first, 0);
        assert_eq!((q.len(), q.clone().rev(), q.rev()), (2, first, first));
        q.swap(0, 1);
        assert!(q.rev() > first);
        assert_ne!(queue(2).rev(), Queue::default().rev());
        let name = q.name_only();
        assert_eq!((name.rev(), name.len()), (q.rev(), 0));
    }

    #[test]
    fn an_emptied_queue_gives_its_last_version_until_the_next_edit_1023() {
        let mut q = queue(2);
        let full = q.rev();
        assert_eq!(q.at(full).unwrap().len(), 2);
        q.empty();
        assert!(q.is_empty() && q.rev() != full);
        assert_eq!(q.at(q.rev()).unwrap().len(), 0);
        let old = q.clone().at(full).unwrap();
        assert_eq!((old.len(), old.rev()), (2, full));
        assert!(q.at(full + 1000).is_none());
        q.push(Track::new("src://a/9.flac".into(), "a".into()));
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
}
