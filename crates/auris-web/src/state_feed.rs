//! The player state as `/ws` and `GET /api/state` send it (#1023): whole to
//! every client, as always, or in the light form to a client that says which
//! queue it holds (`/ws?queue_rev=N`, header `x-queue-rev: N`, 0 for none).
//! The light form adds `queue_rev` and leaves `queue` out when the client has
//! it already. The text is made when it is sent: a client that does not read
//! costs one message, not one per event.

use std::sync::Arc;

use auris_core::{PlayerState, Queue, WsEvent};
use auris_player::PlayerEngine;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::AppState;

const HELD_QUEUE: &str = "x-queue-rev";

/// A state in the light form.
#[derive(Serialize)]
struct Light {
    #[serde(flatten)]
    rest: serde_json::Value,
    queue_rev: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    queue: Option<Queue>,
}

impl Light {
    /// `held`: number of the queue the client has.
    fn new(mut st: PlayerState, held: u64) -> Self {
        let queue_rev = st.queue.rev();
        let queue = std::mem::take(&mut st.queue);
        let mut rest = serde_json::to_value(st).unwrap_or_default();
        if let Some(o) = rest.as_object_mut() {
            o.remove("queue");
        }
        Light {
            rest,
            queue_rev,
            queue: (queue_rev != held).then_some(queue),
        }
    }
}

/// `GET /api/state`
pub(crate) async fn get_state(State(s): State<AppState>, headers: HeaderMap) -> Response {
    let st = s.engine.state();
    let held = headers.get(HELD_QUEUE).and_then(|v| v.to_str().ok());
    let Some(held) = held.and_then(|v| v.parse().ok()) else {
        return Json(st).into_response();
    };
    let light = Light::new(st, held);
    if light.queue.is_some() {
        return Json(light).into_response();
    }
    // of no use to anyone else, such as the offline copy of the service worker
    ([(header::CACHE_CONTROL, "no-store")], Json(light)).into_response()
}

#[derive(Serialize)]
struct Frame<'a, T> {
    #[serde(rename = "type")]
    kind: &'a str,
    payload: T,
}

fn text<T: Serialize>(kind: &str, payload: T) -> String {
    serde_json::to_string(&Frame { kind, payload }).unwrap_or_default()
}

/// Turns the events of the player into the messages of one `/ws` client.
pub(crate) struct Feed {
    engine: Arc<PlayerEngine>,
    /// Light form: number of the queue the client has. `None`: whole states.
    held: Option<u64>,
}

impl Feed {
    pub(crate) fn new(engine: Arc<PlayerEngine>, held: Option<u64>) -> Self {
        Feed { engine, held }
    }

    /// Message of the present state, sent on connection.
    pub(crate) fn hello(&mut self) -> String {
        self.state(self.engine.state())
    }

    /// Message of an event, `None` when it has nothing new for this client.
    pub(crate) fn message(&mut self, ev: &WsEvent) -> Option<String> {
        Some(match ev {
            WsEvent::State(st) => self.state(self.with_tracks(st)),
            WsEvent::Queue => {
                let now = self.engine.state();
                match self.held {
                    None => text("queue", now.queue),
                    Some(held) if held == now.queue.rev() => return None,
                    Some(_) => self.state(now),
                }
            }
            WsEvent::Message { kind, message } => {
                text(kind, serde_json::json!({ "message": message }))
            }
        })
    }

    /// The state of an event with its tracks. When the queue was edited since,
    /// the present state: never the index of one queue with the tracks of another.
    fn with_tracks(&self, st: &PlayerState) -> PlayerState {
        let now = self.engine.state();
        match now.queue.at(st.queue.rev()) {
            Some(queue) => PlayerState {
                queue,
                ..st.clone()
            },
            None => now,
        }
    }

    fn state(&mut self, st: PlayerState) -> String {
        match &mut self.held {
            Some(held) => {
                let had = std::mem::replace(held, st.queue.rev());
                text("state", Light::new(st, had))
            }
            None => text("state", st),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::Track;
    use auris_sources::SourcesManager;
    use serde_json::Value;

    fn track(i: usize) -> Track {
        Track::new(format!("src://a/{i}.flac"), "a".into())
    }

    fn json(m: Option<String>) -> Value {
        serde_json::from_str(&m.unwrap()).unwrap()
    }

    #[test]
    fn a_state_that_waited_never_mixes_two_queues_1023() {
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let engine = PlayerEngine::start(sources, None, 80, false);
        engine.enqueue_next((0..3).map(track).collect());
        let mut st = engine.state();
        st.queue_index = Some(2);
        st.volume = 12;
        let ev = WsEvent::state(st);

        // the same queue: the state of the event, with its tracks
        let mut whole = Feed::new(engine.clone(), None);
        let m = json(whole.message(&ev));
        assert_eq!(
            (&m["payload"]["volume"], &m["payload"]["queue_index"]),
            (&12.into(), &2.into())
        );
        assert_eq!(m["payload"]["queue"].as_array().unwrap().len(), 3);

        // edited while the event waited: the present state, not index 2 of a new queue
        engine.enqueue(track(3));
        for held in [None, Some(0)] {
            let m = json(Feed::new(engine.clone(), held).message(&ev));
            assert_eq!(m["payload"]["queue"].as_array().unwrap().len(), 4);
            assert_eq!(m["payload"]["queue_index"], Value::Null);
        }
    }

    #[test]
    fn a_light_client_skips_the_queue_event_it_has_nothing_to_learn_from_1023() {
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let engine = PlayerEngine::start(sources, None, 80, false);
        engine.enqueue(track(0));
        let mut feed = Feed::new(engine.clone(), Some(0));
        feed.hello();
        assert!(feed.message(&WsEvent::Queue).is_none());
        engine.enqueue(track(1));
        let m = json(feed.message(&WsEvent::Queue));
        assert_eq!(m["type"], "state");
        assert_eq!(m["payload"]["queue"].as_array().unwrap().len(), 2);
        let m = json(feed.message(&WsEvent::message("alarm", "Réveil")));
        assert_eq!(
            m,
            serde_json::json!({ "type": "alarm", "payload": { "message": "Réveil" } })
        );
    }
}
