//! The server itself: `ping`, `getLicense`, `getMusicFolders`,
//! `getScanStatus`.

use axum::response::Response;
use serde_json::json;

use super::{handlers::Call, reply::ok};

pub(super) fn answer(call: &Call) -> Option<Response> {
    let lib = &call.state.library;
    Some(match call.method {
        "ping" => ok(json!({})),
        "getLicense" => ok(json!({ "license": { "valid": true, "email": "auris@localhost" } })),
        "getMusicFolders" => ok(json!({
            "musicFolders": { "musicFolder": [ { "id": 0, "name": "Bibliothèque" } ] }
        })),
        "getScanStatus" => {
            let st = lib.scan_status();
            ok(json!({
                "scanStatus": { "scanning": st.running, "count": lib.track_count() }
            }))
        }
        _ => return None,
    })
}
