//! The server itself: `ping`, `getLicense`, `getMusicFolders`,
//! `getScanStatus`, `getUser`, `getOpenSubsonicExtensions`.

use serde_json::{Value, json};

use super::{
    handlers::{Call, EXTENSIONS},
    reply::{Reply, missing, ok},
    util::param,
};

pub(super) fn answer(call: &Call) -> Option<Reply> {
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
        "getUser" => user(call),
        "getOpenSubsonicExtensions" => {
            let extensions: Vec<Value> = EXTENSIONS
                .iter()
                .copied()
                .flatten()
                .map(|(name, versions)| json!({ "name": name, "versions": versions }))
                .collect();
            ok(json!({ "openSubsonicExtensions": extensions }))
        }
        _ => return None,
    })
}

/// Auris has no accounts: any name is the one user. A role is true when a
/// method of this API does it.
fn user(call: &Call) -> Reply {
    let Some(name) = param(call.params, "username").or(param(call.params, "u")) else {
        return missing("username");
    };
    ok(json!({ "user": {
        "username": name,
        "folder": [0],
        "scrobblingEnabled": true,
        "downloadRole": true,
        "playlistRole": true,
        "coverArtRole": false,
        "streamRole": true,
        "adminRole": false,
        "settingsRole": false,
        "uploadRole": false,
        "commentRole": false,
        "podcastRole": false,
        "jukeboxRole": false,
        "shareRole": false,
        "videoConversionRole": false,
    } }))
}
