//! Real-time events pushed over the WebSocket.

use serde::{Deserialize, Serialize};

use crate::{PlayerState, Track};

/// Real-time events pushed over the WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: serde_json::Value,
}

impl WsEvent {
    pub fn state(state: &PlayerState) -> Self {
        WsEvent {
            kind: "state".into(),
            payload: serde_json::to_value(state).unwrap_or_default(),
        }
    }
    pub fn queue(queue: &[Track]) -> Self {
        WsEvent {
            kind: "queue".into(),
            payload: serde_json::to_value(queue).unwrap_or_default(),
        }
    }
    pub fn message(kind: &str, msg: &str) -> Self {
        WsEvent {
            kind: kind.into(),
            payload: serde_json::json!({ "message": msg }),
        }
    }
}
