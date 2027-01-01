//! Queue kept across restarts and updates (#837): `<data-dir>/queue.json`.
//!
//! Written only when the state changes (queue, index, shuffle, repeat,
//! pause, seek) and at shutdown: no periodic write (a Pi's SD card). The
//! writes happen on a dedicated thread, never on the audio thread. Only the
//! queued `Track.uri` are kept, resolved again at playback.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use auris_core::{
    MutexExt, PlayStatus, PlayerState, Queue, RepeatMode, Track, WsEvent, json_store,
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use crate::PlayerEngine;
use crate::shuffle::ShuffleOrder;

/// Content of `queue.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedQueue {
    pub tracks: Queue,
    pub index: Option<usize>,
    pub position_secs: f64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// Shuffle cycle order (#838): (permutation, cursor). Absent from files
    /// written before #838 — the cycle then restarts on the current track.
    #[serde(default)]
    pub shuffle_order: Option<(Vec<usize>, usize)>,
}

impl Default for SavedQueue {
    fn default() -> Self {
        SavedQueue {
            tracks: Queue::default(),
            index: None,
            position_secs: 0.0,
            shuffle: false,
            repeat: RepeatMode::Off,
            shuffle_order: None,
        }
    }
}

impl SavedQueue {
    fn from_state(st: &PlayerState, shuffle_order: Option<(Vec<usize>, usize)>) -> Self {
        SavedQueue {
            tracks: st.queue.clone(),
            index: st.queue_index,
            position_secs: st.position_secs,
            shuffle: st.shuffle,
            repeat: st.repeat,
            shuffle_order,
        }
    }

    /// Gives the tracks the ids the library has now.
    fn rename(&mut self, new_id: impl Fn(&Track) -> Option<String>) {
        let ids: Vec<_> = self.tracks.iter().map(new_id).collect();
        if ids.iter().any(Option::is_some) {
            let tracks = self.tracks.iter().cloned().zip(ids);
            self.tracks = tracks
                .map(|(t, id)| Track {
                    id: id.unwrap_or_else(|| t.id.clone()),
                    ..t
                })
                .collect();
        }
    }

    /// Puts the queue back into `st`, paused on the saved track and
    /// position, without opening it: no sound until resume. Returns the
    /// restored shuffle cycle order (#838), validated against the queue.
    pub(crate) fn apply_to(self, st: &mut PlayerState) -> Option<ShuffleOrder> {
        let index = self.index.filter(|&i| i < self.tracks.len());
        // the cycle is rebuilt before the tracks move into the state
        let order = if self.shuffle {
            self.shuffle_order.and_then(|(order, cursor)| {
                ShuffleOrder::from_saved(order, cursor, index, self.tracks.len())
            })
        } else {
            None
        };
        st.current = index.and_then(|i| self.tracks.get(i).cloned());
        st.duration_secs = st
            .current
            .as_ref()
            .and_then(|t| t.duration_secs)
            .unwrap_or(0.0);
        st.position_secs = index.map_or(0.0, |_| self.position_secs.max(0.0));
        st.status = index.map_or(PlayStatus::Stopped, |_| PlayStatus::Paused);
        st.queue = self.tracks;
        st.queue_index = index;
        st.shuffle = self.shuffle;
        st.repeat = self.repeat;
        order
    }
}

/// What a state event is compared on to decide a write.
#[derive(Debug, Clone, PartialEq)]
struct Mark {
    /// Number of the queue: comparing thousands of URIs twice a second is not
    /// needed (#1023).
    queue: u64,
    index: Option<usize>,
    shuffle: bool,
    repeat: RepeatMode,
    status: PlayStatus,
    position_secs: f64,
    shuffle_order: Option<(Vec<usize>, usize)>,
}

impl Mark {
    fn of(st: &PlayerState, shuffle_order: Option<(Vec<usize>, usize)>) -> Self {
        Mark {
            queue: st.queue.rev(),
            index: st.queue_index,
            shuffle: st.shuffle,
            repeat: st.repeat,
            status: st.status,
            position_secs: st.position_secs,
            shuffle_order,
        }
    }
}

/// A jump of the position beyond this is a seek, not the clock ticking.
const SEEK_JUMP_SECS: f64 = 2.0;

/// True when `cur` differs from `prev` (seen `elapsed_secs` earlier) by
/// something worth writing: queue, index, shuffle, repeat, status, or a seek.
/// The position moving with the clock while playing is not.
fn needs_write(prev: &Mark, cur: &Mark, elapsed_secs: f64) -> bool {
    if (
        prev.queue,
        prev.index,
        prev.shuffle,
        prev.repeat,
        prev.status,
        &prev.shuffle_order,
    ) != (
        cur.queue,
        cur.index,
        cur.shuffle,
        cur.repeat,
        cur.status,
        &cur.shuffle_order,
    ) {
        return true;
    }
    if cur.status != PlayStatus::Playing {
        // paused or stopped: only a seek moves the position
        return cur.position_secs != prev.position_secs;
    }
    (cur.position_secs - (prev.position_secs + elapsed_secs)).abs() > SEEK_JUMP_SECS
}

/// Writes the queue on every state change, and on demand at shutdown.
#[derive(Clone)]
pub struct QueueSaver {
    engine: PlayerEngine,
    path: PathBuf,
    /// One writer at a time: the shutdown save must not be overtaken.
    writing: Arc<Mutex<()>>,
}

impl QueueSaver {
    /// Writes the current queue now (shutdown, restart after an update).
    pub fn save_now(&self) {
        let st = self.engine.state();
        let saved = SavedQueue::from_state(&st, self.engine.shuffle_order_parts());
        let _guard = self.writing.lock_or_recover();
        if let Err(e) = json_store::save(&self.path, &saved) {
            tracing::warn!("sauvegarde de la file d'attente: {e}");
        }
    }

    fn spawn(engine: PlayerEngine, path: PathBuf) -> Self {
        let saver = QueueSaver {
            engine,
            path,
            writing: Arc::new(Mutex::new(())),
        };
        let mut rx = saver.engine.events.subscribe();
        let worker = saver.clone();
        std::thread::Builder::new()
            .name("auris-queue-save".into())
            .spawn(move || {
                let mut prev: Option<(Mark, Instant)> = None;
                loop {
                    match rx.blocking_recv() {
                        Ok(WsEvent::Message { .. }) => continue,
                        Ok(_) | Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => return,
                    }
                    let cur = Mark::of(&worker.engine.state(), worker.engine.shuffle_order_parts());
                    let now = Instant::now();
                    let write = prev.as_ref().is_none_or(|(p, at)| {
                        needs_write(p, &cur, now.duration_since(*at).as_secs_f64())
                    });
                    if write {
                        worker.save_now();
                    }
                    prev = Some((cur, now));
                }
            })
            .ok();
        saver
    }
}

/// Reads `queue.json`: a missing or corrupt file gives an empty queue (the
/// corrupt one is kept aside). `None` when the file cannot be read: it is
/// left untouched and never written over.
fn load(path: &Path) -> Option<SavedQueue> {
    json_store::load(path).ok()
}

/// Restores the saved queue, paused, and keeps it saved from now on.
/// `None` when `queue.json` could not be read (nothing is saved then).
pub fn restore(
    engine: &PlayerEngine,
    path: PathBuf,
    new_id: impl Fn(&Track) -> Option<String>,
) -> Option<QueueSaver> {
    let mut saved = load(&path)?;
    saved.rename(new_id);
    if !saved.tracks.is_empty() {
        engine.restore_queue(saved);
    }
    Some(QueueSaver::spawn(engine.clone(), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("auris-queue-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ten_tracks() -> Queue {
        (0..10)
            .map(|i| Track {
                title: format!("t{i}"),
                ..Track::new(format!("src://nas/album/{i:02}.flac"), "nas".into())
            })
            .collect()
    }

    /// Two records of one file can have become one (#1166).
    #[test]
    fn a_saved_track_takes_the_id_the_library_has_for_it() {
        let mut saved = SavedQueue {
            tracks: ten_tracks(),
            ..SavedQueue::default()
        };
        let before: Vec<_> = saved.tracks.iter().map(|t| t.id.clone()).collect();
        saved.rename(|t| t.uri.ends_with("/03.flac").then(|| "kept".into()));
        for (i, (t, old)) in saved.tracks.iter().zip(&before).enumerate() {
            assert_eq!(t.id, if i == 3 { "kept" } else { old });
            assert_eq!(t.title, format!("t{i}"));
        }
    }

    fn paused_state() -> PlayerState {
        PlayerState {
            status: PlayStatus::Paused,
            queue: ten_tracks(),
            queue_index: Some(4),
            position_secs: 90.0,
            shuffle: true,
            repeat: RepeatMode::All,
            ..PlayerState::default()
        }
    }

    #[test]
    fn saved_queue_round_trips_through_queue_json_837() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("queue.json");
        let order = (vec![4, 0, 1, 2, 3, 5, 6, 7, 8, 9], 0);
        json_store::save(
            &path,
            &SavedQueue::from_state(&paused_state(), Some(order.clone())),
        )
        .unwrap();
        let back = load(&path).unwrap();
        let uris: Vec<_> = back.tracks.iter().map(|t| t.uri.as_str()).collect();
        assert_eq!(uris.len(), 10);
        assert_eq!(uris[4], "src://nas/album/04.flac");
        assert_eq!(back.tracks[4].title, "t4");
        assert_eq!(back.index, Some(4));
        assert_eq!(back.position_secs, 90.0);
        assert!(back.shuffle);
        assert_eq!(back.repeat, RepeatMode::All);
        assert_eq!(back.shuffle_order, Some(order));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_ancien_queue_json_sans_shuffle_order_reste_relisible_838() {
        let dir = temp_dir("legacy");
        let path = dir.join("queue.json");
        // a file written before #838: every key but shuffle_order
        let mut value =
            serde_json::to_value(SavedQueue::from_state(&paused_state(), None)).unwrap();
        value.as_object_mut().unwrap().remove("shuffle_order");
        std::fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();
        let back = load(&path).unwrap();
        assert_eq!(back.tracks.len(), 10);
        assert_eq!(back.index, Some(4));
        assert!(back.shuffle);
        assert_eq!(back.shuffle_order, None);
        // applying it restores no cycle: a fresh one starts on the current track
        let mut st = PlayerState::default();
        assert!(back.apply_to(&mut st).is_none());
        assert_eq!(st.queue_index, Some(4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_shuffle_order_invalide_est_ignore_a_la_restauration_838() {
        let mut st = PlayerState::default();
        let saved = SavedQueue {
            tracks: ten_tracks(),
            index: Some(1),
            shuffle: true,
            shuffle_order: Some((vec![0, 0, 1], 0)), // not a permutation
            ..SavedQueue::default()
        };
        assert!(saved.apply_to(&mut st).is_none());
        assert_eq!(st.queue_index, Some(1));
    }

    #[test]
    fn missing_or_corrupt_queue_json_gives_an_empty_queue_837() {
        let dir = temp_dir("corrupt");
        let path = dir.join("queue.json");
        assert!(load(&path).unwrap().tracks.is_empty());
        std::fs::write(&path, b"{ not json").unwrap();
        let q = load(&path).unwrap();
        assert!(q.tracks.is_empty());
        assert_eq!(q.index, None);
        // the broken file is kept aside, not lost
        assert!(dir.join("queue.json.corrupt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mark(status: PlayStatus, pos: f64) -> Mark {
        let st = PlayerState {
            status,
            position_secs: pos,
            ..paused_state()
        };
        // the same queue in every mark: each fixture builds a new one
        Mark {
            queue: 1,
            ..Mark::of(&st, None)
        }
    }

    #[test]
    fn the_clock_ticking_while_playing_writes_nothing_837() {
        let prev = mark(PlayStatus::Playing, 10.0);
        assert!(!needs_write(&prev, &mark(PlayStatus::Playing, 10.5), 0.5));
        assert!(!needs_write(&prev, &mark(PlayStatus::Playing, 11.1), 0.5));
        // the clock moves forward by the time elapsed
        assert!(!needs_write(&prev, &mark(PlayStatus::Playing, 15.0), 5.0));
        // a drift of exactly SEEK_JUMP_SECS is still the clock
        assert!(!needs_write(&prev, &mark(PlayStatus::Playing, 12.5), 0.5));
    }

    #[test]
    fn pause_resume_and_seeks_are_written_837() {
        let playing = mark(PlayStatus::Playing, 10.0);
        let paused = mark(PlayStatus::Paused, 10.2);
        assert!(needs_write(&playing, &paused, 0.2));
        assert!(needs_write(&paused, &mark(PlayStatus::Playing, 10.2), 5.0));
        // seek while playing: the position jumps away from the clock
        assert!(needs_write(&playing, &mark(PlayStatus::Playing, 95.0), 0.5));
        assert!(needs_write(&playing, &mark(PlayStatus::Playing, 0.0), 0.5));
        // seek while paused
        assert!(needs_write(&paused, &mark(PlayStatus::Paused, 42.0), 3.0));
        assert!(!needs_write(&paused, &paused.clone(), 3.0));
    }

    #[test]
    fn queue_index_shuffle_and_repeat_changes_are_written_837() {
        let prev = mark(PlayStatus::Playing, 10.0);
        let with = |f: &dyn Fn(&mut Mark)| {
            let mut m = prev.clone();
            f(&mut m);
            m
        };
        assert!(needs_write(&prev, &with(&|m| m.queue += 1), 0.5));
        assert!(needs_write(&prev, &with(&|m| m.index = Some(5)), 0.5));
        assert!(needs_write(&prev, &with(&|m| m.shuffle = false), 0.5));
        assert!(needs_write(
            &prev,
            &with(&|m| m.repeat = RepeatMode::One),
            0.5
        ));
    }
}
