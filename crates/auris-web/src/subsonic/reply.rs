//! Subsonic response envelope: `ok`/`failed` JSON answers (#79).

use axum::{
    Json,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use super::SUBSONIC_VERSION;

pub(super) fn ok(payload: Value) -> Response {
    let mut inner = json!({ "status": "ok", "version": SUBSONIC_VERSION });
    if let (Some(obj), Some(p)) = (inner.as_object_mut(), payload.as_object()) {
        for (k, v) in p {
            obj.insert(k.clone(), v.clone());
        }
    }
    Json(json!({ "subsonic-response": inner })).into_response()
}

pub(super) fn fail(code: u32, message: &str) -> Response {
    Json(json!({
        "subsonic-response": {
            "status": "failed",
            "version": SUBSONIC_VERSION,
            "error": { "code": code, "message": message }
        }
    }))
    .into_response()
}
