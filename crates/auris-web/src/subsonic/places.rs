//! Places of the conversions (#1086): how many ffmpeg work at once, and how many
//! wait for a client that does not read, an app on pause.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use auris_core::MutexExt;
use axum::body::Bytes;
use futures_util::stream::{self, Stream};
use tokio::sync::{
    OwnedSemaphorePermit, Semaphore,
    mpsc::{Permit, Receiver, Sender},
    oneshot,
};
use tokio::time::{sleep, timeout};

/// How long a new client waits for a place.
const ENTRY_WAIT: Duration = Duration::from_secs(5);

/// Conversions at once. Each one keeps a core busy, in bursts: one core is left
/// for the playback, so 3 on a Raspberry Pi.
pub(super) static PLACES: LazyLock<Places> = LazyLock::new(|| {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    Places {
        working: Arc::new(Semaphore::new((cores - 1).clamp(2, 8))),
        paused: Mutex::default(),
        // an ffmpeg nobody reads is blocked after 64 KB: it uses no core
        still: Duration::from_secs(10),
        // each one is a process that keeps its memory
        max_paused: 8,
        // a meal or a phone call. Not a few minutes: the sockets hold several MB,
        // so an app that plays at 32 kb/s can stay still for more than 5
        max_pause: Duration::from_secs(3600),
    }
});

/// The right of an ffmpeg to work.
pub(super) type Place = OwnedSemaphorePermit;

/// A part of the converted stream, `None` after the last one: a channel that
/// closes without it was cut.
pub(super) type Piece = Option<Bytes>;

pub(super) struct Places {
    working: Arc<Semaphore>,
    /// One per client on pause, the longest pause first: dropping it ends the
    /// conversion. Closed once the client reads again or leaves.
    paused: Mutex<VecDeque<oneshot::Sender<()>>>,
    /// A client that reads nothing for this long is on pause.
    still: Duration,
    max_paused: usize,
    max_pause: Duration,
}

impl Places {
    /// For a new conversion; `None` if they stay all taken.
    pub(super) async fn enter(&self) -> Option<Place> {
        let place = self.working.clone().acquire_owned();
        timeout(ENTRY_WAIT, place).await.ok()?.ok()
    }

    /// Hands `piece` to the client. Its place goes to others while it is on
    /// pause; once it reads again, it waits for one as long as needed: `piece`
    /// is already on its way, and what follows is not lost. `false` when the
    /// conversion must end: the client left, or its pause was too long.
    pub(super) async fn deliver(
        &self,
        client: &Sender<Piece>,
        place: &mut Option<Place>,
        piece: Bytes,
    ) -> bool {
        let room = match timeout(self.still, client.reserve()).await {
            Ok(room) => room.ok(),
            Err(_) => {
                *place = None;
                self.pause(client).await
            }
        };
        let Some(room) = room else {
            return false;
        };
        room.send(Some(piece));
        if place.is_none() {
            *place = tokio::select! {
                () = client.closed() => None,
                place = self.working.clone().acquire_owned() => place.ok(),
            };
        }
        place.is_some()
    }

    /// Waits until the client reads again. Above the limit, the longest pause
    /// ends: that client is the least likely to come back.
    async fn pause<'a>(&self, client: &'a Sender<Piece>) -> Option<Permit<'a, Piece>> {
        let (ticket, ended) = oneshot::channel();
        {
            let mut paused = self.paused.lock_or_recover();
            paused.retain(|other| !other.is_closed());
            if paused.len() >= self.max_paused {
                paused.pop_front();
            }
            paused.push_back(ticket);
        }
        let why = tokio::select! {
            biased;
            room = client.reserve() => return room.ok(),
            _ = ended => "too many clients on pause",
            () = sleep(self.max_pause) => "its client was on pause for too long",
        };
        tracing::info!("subsonic: conversion ended: {why}");
        None
    }
}

/// The body of the answer. A cut stream ends with an error: the client must not
/// take it for the whole song.
pub(super) fn body(
    first: Bytes,
    rest: Receiver<Piece>,
) -> impl Stream<Item = io::Result<Bytes>> + Send {
    stream::unfold((Some(first), rest), |(first, mut rest)| async move {
        let piece = match first {
            Some(first) => Ok(first),
            None => match rest.recv().await {
                Some(piece) => Ok(piece?),
                None => Err(io::Error::other("conversion cut")),
            },
        };
        Some((piece, (None, rest)))
    })
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt;
    use tokio::sync::mpsc;

    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn places(working: usize, max_paused: usize, max_pause: Duration) -> Arc<Places> {
        Arc::new(Places {
            working: Arc::new(Semaphore::new(working)),
            paused: Mutex::default(),
            still: Duration::from_millis(20),
            max_paused,
            max_pause,
        })
    }

    struct Client {
        rx: Receiver<Piece>,
        delivery: tokio::task::JoinHandle<(bool, bool)>,
    }

    /// A client that has one piece to read, and another one on its way. The
    /// delivery tells whether it goes on, and whether it has a place.
    async fn client(places: &Arc<Places>) -> Client {
        let (tx, rx) = mpsc::channel(1);
        let mut place = Some(places.enter().await.unwrap());
        assert!(places.deliver(&tx, &mut place, "1".into()).await);
        let places = places.clone();
        let delivery = tokio::spawn(async move {
            let goes_on = places.deliver(&tx, &mut place, "2".into()).await;
            (goes_on, place.is_some())
        });
        Client { rx, delivery }
    }

    impl Client {
        async fn delivered(self) -> (bool, bool) {
            let end = timeout(Duration::from_secs(10), self.delivery).await;
            end.expect("still waiting").unwrap()
        }
    }

    async fn text(rx: &mut Receiver<Piece>) -> Option<Bytes> {
        rx.recv().await.flatten()
    }

    #[tokio::test]
    async fn a_client_that_reads_again_waits_for_a_place() {
        let places = places(1, 8, LONG);
        let mut paused = client(&places).await;
        // the only place: free once the client is on pause
        let other = places.enter().await.unwrap();
        assert_eq!(text(&mut paused.rx).await.unwrap(), "1");
        assert_eq!(text(&mut paused.rx).await.unwrap(), "2");
        sleep(Duration::from_millis(100)).await;
        assert!(!paused.delivery.is_finished(), "works without a place");
        drop(other);
        assert_eq!(paused.delivered().await, (true, true));
    }

    #[tokio::test]
    async fn a_client_that_leaves_is_not_waited_for() {
        let places = places(1, 8, LONG);
        let mut paused = client(&places).await;
        let other = places.enter().await.unwrap();
        paused.rx.close();
        assert_eq!(paused.delivered().await, (false, false));

        // also while it waits for a place
        drop(other);
        let mut paused = client(&places).await;
        let _other = places.enter().await.unwrap();
        text(&mut paused.rx).await.unwrap();
        text(&mut paused.rx).await.unwrap();
        paused.rx.close();
        assert_eq!(paused.delivered().await, (false, false));
    }

    #[tokio::test]
    async fn a_pause_too_long_ends_with_an_error() {
        let places = places(1, 8, Duration::from_millis(50));
        let Client { rx, delivery } = client(&places).await;
        let end = timeout(Duration::from_secs(10), delivery).await;
        assert_eq!(end.expect("still waiting").unwrap(), (false, false));
        let mut pieces = Box::pin(body("0".into(), rx));
        assert_eq!(pieces.next().await.unwrap().unwrap(), "0");
        assert_eq!(pieces.next().await.unwrap().unwrap(), "1");
        assert!(pieces.next().await.is_some_and(|end| end.is_err()));
    }

    #[tokio::test]
    async fn a_whole_stream_ends_without_an_error() {
        let (tx, rx) = mpsc::channel(2);
        tx.send(Some("1".into())).await.unwrap();
        tx.send(None).await.unwrap();
        drop(tx);
        let pieces: Vec<_> = body("0".into(), rx).map(Result::unwrap).collect().await;
        assert_eq!(pieces, ["0", "1"]);
    }

    #[tokio::test]
    async fn the_longest_pause_ends_when_there_are_too_many() {
        let places = places(1, 2, LONG);
        // each one enters once the one before is on pause
        let first = client(&places).await;
        let mut second = client(&places).await;
        let third = client(&places).await;
        assert_eq!(first.delivered().await, (false, false));

        // one that reads again no longer counts
        text(&mut second.rx).await.unwrap();
        assert_eq!(second.delivered().await, (true, true));
        let fourth = client(&places).await;
        let _place = places.enter().await.unwrap();
        assert!(!third.delivery.is_finished() && !fourth.delivery.is_finished());
    }
}
