//! `getLyricsBySongId` and `getLyrics` (#1086): the lyrics of the tags, as
//! indexed. Nothing is asked outside: an app can ask for every song it keeps.

use auris_core::{Track, lyrics};
use serde_json::{Value, json};

use super::{
    handlers::{Call, Extension},
    reply::{Reply, fail, missing, ok},
    util::param,
};

/// Version 1: whole lines. Version 2 adds words and translations, the tags have
/// neither: `enhanced=true` gets the same answer.
pub(super) const EXTENSIONS: &[Extension] = &[("songLyrics", &[1])];

pub(super) fn answer(call: &Call) -> Option<Reply> {
    Some(match call.method {
        "getLyricsBySongId" => by_song(call),
        "getLyrics" => by_name(call),
        _ => return None,
    })
}

fn by_song(call: &Call) -> Reply {
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    let Some(t) = call.state.library.track(id) else {
        return fail(70, "Song not found");
    };
    let structured: Vec<Value> = structured(&t).into_iter().collect();
    ok(json!({ "lyricsList": { "structuredLyrics": structured } }))
}

fn structured(t: &Track) -> Option<Value> {
    let raw = t.lyrics.as_deref().filter(|l| !l.trim().is_empty())?;
    let timed = if lyrics::looks_like_lrc(raw) {
        lyrics::parse_lrc(raw)
    } else {
        Vec::new()
    };
    let synced = !timed.is_empty();
    let lines: Vec<Value> = if synced {
        let line = |(secs, text): (f64, String)| json!({ "start": (secs * 1000.0).round() as u64, "value": text });
        timed.into_iter().map(line).collect()
    } else {
        let line = |text: &str| json!({ "value": text });
        lyrics::plain_text(raw).lines().map(line).collect()
    };
    Some(json!({
        "displayArtist": t.artist,
        "displayTitle": t.title,
        "lang": "und",
        "synced": synced,
        "line": lines,
    }))
}

fn by_name(call: &Call) -> Reply {
    let artist = param(call.params, "artist").unwrap_or_default();
    let found = param(call.params, "title")
        .and_then(|title| call.state.library.track_with_lyrics(artist, title));
    let lyrics = found.map_or(json!({}), |t| {
        let text = lyrics::plain_text(t.lyrics.as_deref().unwrap_or_default());
        json!({ "artist": t.artist, "title": t.title, "value": text })
    });
    ok(json!({ "lyrics": lyrics }))
}
