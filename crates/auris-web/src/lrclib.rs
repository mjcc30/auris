//! LRCLib client shared by the lyrics routes: exact match first, then search.

use auris_core::lyrics;

use crate::util::urlencode;
use crate::{AppState, http_get_async};

/// Raw lyrics found: `(synced LRC, plain text)`, at least one is non-empty.
pub(crate) type Hit = (Option<String>, Option<String>);

fn pick(v: &serde_json::Value) -> Option<Hit> {
    let non_empty = |key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .filter(|x| !x.is_empty())
            .map(str::to_string)
    };
    let (synced, plain) = (non_empty("syncedLyrics"), non_empty("plainLyrics"));
    (synced.is_some() || plain.is_some()).then_some((synced, plain))
}

/// Looks lyrics up on lrclib.net: exact match (`/api/get`), then search.
/// `album` and `duration` only sharpen the exact match; unknown ones (empty / 0)
/// are left out, as lrclib answers 400 to `duration=0`.
pub(crate) async fn find(
    s: &AppState,
    artist: &str,
    title: &str,
    album: &str,
    duration: u64,
) -> Option<Hit> {
    let mut url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}",
        urlencode(artist),
        urlencode(title)
    );
    if !album.is_empty() {
        url += &format!("&album_name={}", urlencode(album));
    }
    if duration > 0 {
        url += &format!("&duration={duration}");
    }
    let hit = http_get_async(s, &url)
        .await
        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .and_then(|v| pick(&v));
    if hit.is_some() {
        return hit;
    }
    let url = format!(
        "https://lrclib.net/api/search?track_name={}&artist_name={}",
        urlencode(title),
        urlencode(artist)
    );
    http_get_async(s, &url)
        .await
        .and_then(|body| serde_json::from_str::<Vec<serde_json::Value>>(&body).ok())
        .and_then(|arr| arr.iter().find_map(pick))
}

/// JSON answer of the lyrics routes for an lrclib result (`None` = no lyrics).
pub(crate) fn response(key: &str, id: serde_json::Value, hit: Option<Hit>) -> serde_json::Value {
    let Some((synced_raw, plain_raw)) = hit else {
        return serde_json::json!({
            key: id,
            "source": "none",
            "plain": serde_json::Value::Null,
            "synced": Vec::<serde_json::Value>::new(),
        });
    };
    let plain = plain_raw
        .filter(|p| !p.trim().is_empty())
        .or_else(|| synced_raw.as_deref().map(lyrics::plain_text))
        .unwrap_or_default();
    let synced = synced_raw
        .as_deref()
        .map(lyrics::parse_lrc)
        .unwrap_or_default();
    serde_json::json!({
        key: id,
        "source": "lrclib",
        "plain": plain,
        "synced": synced,
    })
}
