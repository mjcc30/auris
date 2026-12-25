//! The server itself: `ping`, `getLicense`, `getMusicFolders`,
//! `getScanStatus`, `startScan`, `getUser`, `getOpenSubsonicExtensions`, and
//! `getInternetRadioStations`.

use std::collections::HashSet;

use auris_library::Library;
use serde_json::{Value, json};

use super::{
    handlers::{Call, EXTENSIONS},
    media::TRANSCODE_OFFSET,
    reply::{Reply, missing, not_saved, ok},
    transcode,
    util::param,
};
use crate::radios;

pub(super) fn answer(call: &Call) -> Option<Reply> {
    let lib = &call.state.library;
    Some(match call.method {
        "ping" => ok(json!({})),
        "getLicense" => ok(json!({ "license": { "valid": true, "email": "auris@localhost" } })),
        "getMusicFolders" => ok(json!({
            "musicFolders": { "musicFolder": [ { "id": 0, "name": "Bibliothèque" } ] }
        })),
        "getScanStatus" => scan_status(lib),
        "startScan" => start_scan(lib),
        "getUser" => user(call),
        "getOpenSubsonicExtensions" => extensions(),
        "getInternetRadioStations" => radios(call),
        _ => return None,
    })
}

fn start_scan(lib: &Library) -> Reply {
    match lib.scan_all() {
        // refused because one is running: that is what the client wants
        Err(e) if !lib.scan_status().running => not_saved(&e),
        _ => scan_status(lib),
    }
}

/// Only what works here: `transcodeOffset` needs ffmpeg.
fn extensions() -> Reply {
    let works = |name| name != TRANSCODE_OFFSET || transcode::ffmpeg().is_some();
    let extensions: Vec<Value> = EXTENSIONS
        .iter()
        .copied()
        .flatten()
        .filter(|(name, _)| works(*name))
        .map(|(name, versions)| json!({ "name": name, "versions": versions }))
        .collect();
    ok(json!({ "openSubsonicExtensions": extensions }))
}

fn scan_status(lib: &Library) -> Reply {
    ok(json!({ "scanStatus": {
        "scanning": lib.scan_status().running,
        "count": lib.track_count(),
    } }))
}

/// The radios of Auris, read only: favorites first, then those built in and
/// those of the sources. An address listed twice is shown once.
fn radios(call: &Call) -> Reply {
    let list = radios::list_radios(call.state);
    let mut seen = HashSet::new();
    let stations: Vec<Value> = list
        .favorites
        .into_iter()
        .chain(list.builtin)
        .chain(list.sources)
        .filter(|r| seen.insert(r.url.clone()))
        .map(|r| json!({ "id": r.id, "name": r.name, "streamUrl": r.url }))
        .collect();
    ok(json!({ "internetRadioStations": { "internetRadioStation": stations } }))
}

/// Auris has no accounts: any name is the one user. A role is true when a
/// method of this API does it: `adminRole` for `startScan`, that the other
/// servers keep for the administrator.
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
        "adminRole": true,
        "settingsRole": false,
        "uploadRole": false,
        // "comments and ratings"
        "commentRole": true,
        "podcastRole": false,
        "jukeboxRole": false,
        "shareRole": false,
        "videoConversionRole": false,
    } }))
}
