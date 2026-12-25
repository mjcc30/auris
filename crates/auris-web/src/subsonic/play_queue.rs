//! Play queue of the apps (#1086): `savePlayQueue`, `getPlayQueue`. Kept to go
//! on in another app: it never touches what Auris plays.

use auris_core::AppQueue;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, fail, missing, not_saved, ok},
    serialize::Entities,
    util::{param, param_all},
};

pub(super) fn answer(call: &Call) -> Option<Reply> {
    Some(match call.method {
        "savePlayQueue" => save(call),
        "getPlayQueue" => get(call),
        _ => return None,
    })
}

/// Without any `id`, the saved queue is removed.
fn save(call: &Call) -> Reply {
    let track_ids: Vec<String> = param_all(call.pairs, "id").map(str::to_string).collect();
    let mut queue = None;
    if !track_ids.is_empty() {
        let Some(current) = param(call.params, "current") else {
            return missing("current");
        };
        if !track_ids.iter().any(|id| id == current) {
            return fail(0, "current is not one of the songs of the queue");
        }
        queue = Some(AppQueue {
            track_ids,
            current: Some(current.to_string()),
            position_ms: param(call.params, "position")
                .and_then(|ms| ms.parse().ok())
                .unwrap_or(0),
            changed_at: chrono::Utc::now().timestamp(),
            changed_by: param(call.params, "c").unwrap_or_default().to_string(),
        });
    }
    match call.state.library.set_app_queue(queue.as_ref()) {
        Ok(()) => ok(json!({})),
        Err(e) => not_saved(&e),
    }
}

fn get(call: &Call) -> Reply {
    let lib = &call.state.library;
    let Some(queue) = lib.app_queue() else {
        return ok(json!({}));
    };
    let entities = Entities::load(lib);
    let songs: Vec<Value> = queue
        .track_ids
        .iter()
        .filter_map(|id| lib.track(id))
        .map(|t| entities.song(&t))
        .collect();
    let changed = chrono::DateTime::from_timestamp(queue.changed_at, 0).unwrap_or_default();
    let mut answer = json!({
        "position": queue.position_ms,
        // one queue for the server, whatever the name
        "username": param(call.params, "u").unwrap_or_default(),
        "changed": changed.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "changedBy": queue.changed_by,
        "entry": songs,
    });
    if let Some(current) = queue.current {
        answer["current"] = json!(current);
    }
    ok(json!({ "playQueue": answer }))
}
