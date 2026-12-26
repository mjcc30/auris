//! What `idle` waits for. One task turns the events of the player and of the
//! library into a counter per subsystem; each client remembers the counters it
//! was told, so nothing is lost while it does not wait.

use auris_core::{OutputMode, PlayStatus, PlayerState, RepeatMode, RwLockExt, StopAfter, WsEvent};
use auris_library::LibraryChanges;
use tokio::sync::{broadcast, watch};

use crate::AppState;

/// The subsystems of MPD that Auris tells about.
pub(super) const SUBSYSTEMS: [&str; 8] = [
    "database",
    "update",
    "stored_playlist",
    "playlist",
    "player",
    "mixer",
    "output",
    "options",
];

const DATABASE: usize = 0;
const UPDATE: usize = 1;
const STORED_PLAYLIST: usize = 2;
const PLAYLIST: usize = 3;
const PLAYER: usize = 4;
const MIXER: usize = 5;
const OUTPUT: usize = 6;
const OPTIONS: usize = 7;

/// How many times each subsystem changed.
pub(super) type Counters = [u64; SUBSYSTEMS.len()];

/// What a client can be told about the player.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    status: PlayStatus,
    song: Option<String>,
    index: Option<usize>,
    jumps: u64,
    duration: f64,
    title: Option<String>,
    queue: u64,
    volume: (u8, bool),
    output: (OutputMode, Option<String>),
    options: (RepeatMode, StopAfter, bool, f64, bool),
}

impl Seen {
    fn of(state: &AppState, st: &PlayerState) -> Self {
        let (crossfade, loudness) = {
            let settings = state.settings.read_or_recover();
            (settings.playback.crossfade_secs, settings.playback.loudness)
        };
        Seen {
            status: st.status,
            song: st.current.as_ref().map(|t| t.uri.clone()),
            index: st.queue_index,
            jumps: state.engine.jumps(),
            duration: st.duration_secs,
            title: st.stream_title.clone(),
            queue: st.queue.rev(),
            volume: (st.volume, st.muted),
            output: (st.output_mode, st.audio_device.clone()),
            options: (st.repeat, st.stop_after, st.shuffle, crossfade, loudness),
        }
    }

    /// The subsystems that differ in `new`.
    fn changes(&self, new: &Seen) -> impl Iterator<Item = usize> {
        // in an edited queue the current song can move without a change of song
        let moved = self.queue == new.queue && self.index != new.index;
        let player = moved
            || self.status != new.status
            || self.song != new.song
            || self.jumps != new.jumps
            || self.duration != new.duration
            || self.title != new.title;
        [
            (PLAYLIST, self.queue != new.queue),
            (PLAYER, player),
            (MIXER, self.volume != new.volume),
            (OUTPUT, self.output != new.output),
            (OPTIONS, self.options != new.options),
        ]
        .into_iter()
        .filter_map(|(subsystem, changed)| changed.then_some(subsystem))
    }
}

/// Where the following starts, read before the first client is accepted so that
/// no change falls in between.
pub(super) struct Follower {
    events: broadcast::Receiver<WsEvent>,
    library: watch::Receiver<LibraryChanges>,
    seen: Seen,
}

impl Follower {
    pub(super) fn new(state: &AppState) -> Self {
        let events = state.engine.events.subscribe();
        let library = state.library.changes();
        let seen = Seen::of(state, &state.engine.state());
        Follower {
            events,
            library,
            seen,
        }
    }

    /// Counts the changes into `counters` until the player or library is gone.
    pub(super) async fn run(mut self, state: AppState, counters: watch::Sender<Counters>) {
        let mut library = *self.library.borrow_and_update();
        loop {
            let mut changed: Vec<usize> = Vec::new();
            tokio::select! {
                event = self.events.recv() => {
                    let now = match event {
                        Ok(WsEvent::State(st)) => Seen::of(&state, &st),
                        // the queue was edited, or events were missed
                        Ok(WsEvent::Queue) | Err(broadcast::error::RecvError::Lagged(_)) => {
                            Seen::of(&state, &state.engine.state())
                        }
                        Ok(WsEvent::Message { .. }) => continue,
                        Err(broadcast::error::RecvError::Closed) => return,
                    };
                    changed.extend(self.seen.changes(&now));
                    self.seen = now;
                }
                told = self.library.changed() => {
                    if told.is_err() {
                        return;
                    }
                    let now = *self.library.borrow_and_update();
                    let differs = [
                        (DATABASE, now.database != library.database),
                        (UPDATE, now.scans != library.scans),
                        (STORED_PLAYLIST, now.playlists != library.playlists),
                    ];
                    changed.extend(differs.iter().filter(|d| d.1).map(|d| d.0));
                    library = now;
                }
            }
            if !changed.is_empty() {
                counters.send_modify(|c| changed.iter().for_each(|&s| c[s] += 1));
            }
        }
    }
}
