//! Playback: `stream`, `download`, `getCoverArt`, `scrobble`,
//! `getNowPlaying`.

use std::collections::HashMap;

use auris_core::Track;
use auris_library::Library;
use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

use super::{
    handlers::{Call, Extension},
    reply::{Reply, fail, missing, not_saved, ok},
    transcode::{self, Conversion},
    util::{ByteRange, param, parse_range},
};
use crate::{ApiResult, file_stream, file_stream::TrackFile, util::content_type_for_image};

/// `timeOffset` of `stream`: only offered when there is an ffmpeg.
pub(super) const TRANSCODE_OFFSET: &str = "transcodeOffset";
/// OpenSubsonic extensions of these methods.
pub(super) const EXTENSIONS: &[Extension] = &[(TRANSCODE_OFFSET, &[1])];

pub(super) async fn answer(call: &Call<'_>) -> Option<Reply> {
    let (lib, params) = (&call.state.library, call.params);
    Some(match call.method {
        "getNowPlaying" => ok(json!({ "nowPlaying": { "entry": [] } })),
        "scrobble" => scrobble(lib, params, call.pairs),
        "getCoverArt" => cover_art(lib, params),
        "stream" | "download" => stream(call).await,
        _ => return None,
    })
}

/// 2000-01-01, in seconds: a time in seconds instead of milliseconds is before.
const FIRST_PLAY: i64 = 946_684_800;
/// What the clock of a device may be ahead: a day, for one that sends its local
/// time.
const CLOCK_AHEAD: i64 = 86_400;

/// Unix timestamp of a `time` in milliseconds; `None` if it is not a whole
/// number. One that makes no sense as a date is `now`: some apps send the
/// position in the song (#1086).
fn play_time(time: &str, now: i64) -> Option<i64> {
    let at = time.parse::<i128>().ok()?.div_euclid(1000);
    let dates = i128::from(FIRST_PLAY)..=i128::from(now + CLOCK_AHEAD);
    Some(if dates.contains(&at) {
        now.min(at as i64)
    } else {
        now
    })
}

/// Several `id`, each with the `time` of the same rank; without one: now.
fn scrobble(lib: &Library, params: &HashMap<String, String>, pairs: &[(String, String)]) -> Reply {
    // an empty value keeps its rank
    let values = |key: &'static str| {
        pairs
            .iter()
            .filter(move |p| p.0 == key)
            .map(|p| p.1.as_str())
    };
    let now = chrono::Utc::now().timestamp();
    let mut times = values("time");
    let mut plays = Vec::new();
    for id in values("id") {
        let at = match times.next().filter(|time| !time.is_empty()) {
            None => None,
            Some(time) => match play_time(time, now) {
                Some(at) => Some(at),
                None => return fail(0, &format!("Invalid time: {time}")),
            },
        };
        plays.push((id, at));
    }
    plays.retain(|(id, _)| !id.is_empty());
    if plays.is_empty() {
        return missing("id");
    }
    // a song deleted since then must not lose the other plays of the request
    plays.retain(|(id, _)| lib.track(id).is_some());
    if plays.is_empty() {
        return fail(70, "Song not found");
    }
    // submission=false = "now playing": acknowledged, nothing to do
    let submission = param(params, "submission").unwrap_or("true") != "false";
    if submission && let Err(e) = lib.record_plays(&plays) {
        return not_saved(&e);
    }
    ok(json!({}))
}

/// `id`: a song, an album or an artist. `size` is accepted and ignored: with
/// ffmpeg, the only tool there is, a smaller image takes about 80 ms of a fast
/// PC core and the original 2 ms, for hundreds of covers in a sync (#1086).
fn cover_art(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    let cover = lib
        .cover(id)
        .or_else(|| lib.cover(&lib.cover_track_id(id)?));
    match cover {
        Some(bytes) => {
            let content_type = [(header::CONTENT_TYPE, content_type_for_image("", &bytes))];
            Reply::Binary((content_type, bytes).into_response())
        }
        None => Reply::Failed {
            status: StatusCode::NOT_FOUND,
            code: 70,
            message: "Cover art not found".into(),
        },
    }
}

async fn stream(call: &Call<'_>) -> Reply {
    let (s, params) = (call.state, call.params);
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    let Some(t) = s.library.track(id) else {
        return fail(70, "Song not found");
    };
    let answer = async {
        let mut file = file_stream::open(s, &t).await?;
        if call.method == "stream"
            && let Some(ffmpeg) = transcode::ffmpeg()
        {
            // only a bit rate limit needs it, and it reads the whole cover
            let cover = || s.library.cover(&t.id).map_or(0, |c| c.len());
            let kbps = param(params, "maxBitRate")
                .and(file.len)
                .and_then(|len| transcode::sound_kbps(&t, len, cover()));
            if let Some(conversion) = Conversion::asked(params, &t, kbps) {
                let offset = conversion.offset;
                if t.duration_secs
                    .is_some_and(|secs| f64::from(offset) >= secs)
                    && offset > 0
                {
                    return Ok(fail(0, "timeOffset is after the end of the song"));
                }
                if let Some(converted) = conversion.start(&ffmpeg, s, &t, file).await {
                    return Ok(Reply::Binary(converted));
                }
                if offset > 0 {
                    // the original starts at the beginning: the wrong music
                    return Ok(Reply::Failed {
                        status: StatusCode::SERVICE_UNAVAILABLE,
                        code: 0,
                        message: "Cannot convert the song from this position".into(),
                    });
                }
                file = file_stream::open(s, &t).await?;
            }
        }
        ApiResult::Ok(Reply::Binary(file_response(&t, file, call.headers).await?))
    };
    answer.await.unwrap_or_else(|e| {
        tracing::warn!("subsonic: cannot open {}: {e}", t.uri);
        fail(70, "Cannot open the song")
    })
}

/// The file of a track, or the part `headers` ask. The share links answer it too.
pub(crate) async fn file_response(
    t: &Track,
    file: TrackFile,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let content_type = [(header::CONTENT_TYPE, crate::audio_content_type(&t.uri))];
    let Some(len) = file.len else {
        return Ok((content_type, file.body(0, None).await?).into_response());
    };
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let range = range.map_or(ByteRange::Whole, |r| parse_range(r, len));
    let (status, first, count, content_range) = match range {
        ByteRange::Whole => (StatusCode::OK, 0, len, None),
        ByteRange::Part(first, last) => (
            StatusCode::PARTIAL_CONTENT,
            first,
            last - first + 1,
            Some(format!("bytes {first}-{last}/{len}")),
        ),
        ByteRange::Unsatisfiable => (
            StatusCode::RANGE_NOT_SATISFIABLE,
            0,
            0,
            Some(format!("bytes */{len}")),
        ),
    };
    Ok((
        status,
        content_type,
        [
            (header::CONTENT_LENGTH, count.to_string()),
            (header::ACCEPT_RANGES, "bytes".to_string()),
        ],
        content_range.map(|v| [(header::CONTENT_RANGE, v)]),
        file.body(first, Some(count)).await?,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_that_is_not_a_date_is_now() {
        let now = 1_700_000_000;
        for (time, want) in [
            ("946684800000", Some(FIRST_PLAY)),
            ("946684799999", Some(now)),
            ("1699999999999", Some(1_699_999_999)),
            ("1700000000000", Some(now)),
            // ahead of the server: now at most
            ("1700086400999", Some(now)),
            ("1700086401000", Some(now)),
            ("1700000000", Some(now)),
            ("-1", Some(now)),
            ("", None),
            ("1e12", None),
        ] {
            assert_eq!(play_time(time, now), want, "{time}");
        }
    }
}
