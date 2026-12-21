//! LRCLib client (lrclib.net lyrics): exact match first, then search.
//! The HTTP GET is injected: the caller owns the User-Agent and the timeouts.

use serde_json::Value;

use crate::youtube::encode_query;

/// Raw lyrics found: `(synced LRC, plain text)`, at least one is non-empty.
pub type Hit = (Option<String>, Option<String>);

fn pick(v: &Value) -> Option<Hit> {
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
/// `fetch` returns the body of a 2xx answer, `None` otherwise; it may block.
pub fn find(
    fetch: impl Fn(&str) -> Option<String>,
    artist: &str,
    title: &str,
    album: &str,
    duration: u64,
) -> Option<Hit> {
    let (artist, title) = (encode_query(artist), encode_query(title));
    let mut url = format!("https://lrclib.net/api/get?artist_name={artist}&track_name={title}");
    if !album.is_empty() {
        url += &format!("&album_name={}", encode_query(album));
    }
    if duration > 0 {
        url += &format!("&duration={duration}");
    }
    let exact = fetch(&url)
        .and_then(|body| serde_json::from_str::<Value>(&body).ok())
        .and_then(|v| pick(&v));
    if exact.is_some() {
        return exact;
    }
    fetch(&format!(
        "https://lrclib.net/api/search?track_name={title}&artist_name={artist}"
    ))
    .and_then(|body| serde_json::from_str::<Vec<Value>>(&body).ok())
    .and_then(|arr| arr.iter().find_map(pick))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const GET: &str = "https://lrclib.net/api/get?artist_name=AC%2FDC&track_name=T.N.T%20%26%20co";
    const SEARCH: &str =
        "https://lrclib.net/api/search?track_name=T.N.T%20%26%20co&artist_name=AC%2FDC";

    /// Runs `find` on a fake lrclib; returns the result and the URLs requested.
    fn run(
        album: &str,
        duration: u64,
        get: Option<&str>,
        search: Option<&str>,
    ) -> (Option<Hit>, Vec<String>) {
        let urls = RefCell::new(Vec::new());
        let hit = find(
            |url| {
                urls.borrow_mut().push(url.to_string());
                let body = if url.contains("/api/get?") {
                    get
                } else {
                    search
                };
                body.map(str::to_string)
            },
            "AC/DC",
            "T.N.T & co",
            album,
            duration,
        );
        (hit, urls.into_inner())
    }

    #[test]
    fn exact_match_skips_the_search_and_leaves_unknown_fields_out() {
        let (hit, urls) = run(
            "",
            0,
            Some(r#"{"syncedLyrics":"[00:01.00]Oi","plainLyrics":"Oi"}"#),
            None,
        );
        assert_eq!(hit, Some((Some("[00:01.00]Oi".into()), Some("Oi".into()))));
        assert_eq!(urls, [GET]);
    }

    #[test]
    fn known_album_and_duration_sharpen_the_exact_match() {
        let (_, urls) = run("High Voltage", 1, Some(r#"{"plainLyrics":"Oi"}"#), None);
        assert_eq!(
            urls,
            [format!("{GET}&album_name=High%20Voltage&duration=1")]
        );
    }

    #[test]
    fn search_takes_the_first_result_with_lyrics() {
        let search = r#"[{"syncedLyrics":null,"plainLyrics":""},
            {"syncedLyrics":"","plainLyrics":"second"},{"plainLyrics":"third"}]"#;
        // no exact match, an unreadable one, or one without lyrics (instrumental)
        for get in [None, Some("<html>"), Some(r#"{"instrumental":true}"#)] {
            let (hit, urls) = run("", 0, get, Some(search));
            assert_eq!(hit, Some((None, Some("second".into()))));
            assert_eq!(urls, [GET, SEARCH]);
        }
    }

    #[test]
    fn nothing_found_is_none() {
        assert_eq!(run("", 0, None, None).0, None);
        assert_eq!(run("", 0, None, Some("[]")).0, None);
    }
}
