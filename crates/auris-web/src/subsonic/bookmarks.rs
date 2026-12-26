//! `getBookmarks`, `createBookmark`, `deleteBookmark` (#1086).

use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, fail, missing, not_saved, ok},
    serialize::{Entities, iso_date},
    util::param,
};

/// Characters kept of a comment.
const COMMENT: usize = 1_000;

pub(super) fn answer(call: &Call) -> Option<Reply> {
    Some(match call.method {
        "getBookmarks" => list(call),
        "createBookmark" => create(call),
        "deleteBookmark" => delete(call),
        _ => return None,
    })
}

/// Bookmarks of songs that left the library are not shown.
fn list(call: &Call) -> Reply {
    let lib = &call.state.library;
    let entities = Entities::load(lib);
    let username = param(call.params, "u").unwrap_or_default();
    let bookmarks: Vec<Value> = lib
        .bookmarks()
        .into_iter()
        .filter_map(|b| {
            let mut entry = entities.song(&lib.track(&b.track_id)?);
            entry["bookmarkPosition"] = json!(b.position_ms);
            Some(json!({
                "entry": entry,
                "position": b.position_ms,
                "username": username,
                "comment": b.comment,
                "created": iso_date(b.created_at),
                "changed": iso_date(b.changed_at),
            }))
        })
        .collect();
    ok(json!({ "bookmarks": { "bookmark": bookmarks } }))
}

fn create(call: &Call) -> Reply {
    let lib = &call.state.library;
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    let Some(position) = param(call.params, "position") else {
        return missing("position");
    };
    let Ok(position) = position.parse() else {
        return fail(0, "Invalid position");
    };
    if lib.track(id).is_none() {
        return fail(70, "Song not found");
    }
    let comment = param(call.params, "comment").unwrap_or_default();
    let comment: String = comment.chars().take(COMMENT).collect();
    match lib.set_bookmark(id, position, &comment) {
        Ok(()) => ok(json!({})),
        Err(e) => not_saved(&e),
    }
}

/// An app deletes at the start and the end of each song: no bookmark is fine.
fn delete(call: &Call) -> Reply {
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    match call.state.library.delete_bookmark(id) {
        Ok(()) => ok(json!({})),
        Err(e) => not_saved(&e),
    }
}
