//! Resolved googlevideo links, kept until they expire (#832).
//!
//! Every resolution is a yt-dlp extraction, and a burst of extractions trips
//! YouTube's rate limit. A link stays valid for hours (its `expire`
//! parameter), so the same track opened again (preparation of the next
//! track, then playback, repeat, seek back) reuses it.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use auris_core::{AurisError, MutexExt, Result};

use super::one_call::one_call;
use crate::http::{HttpFile, HttpSource};

/// Life of a link that carries no `expire` parameter.
pub(super) const DEFAULT_TTL: Duration = Duration::from_secs(5 * 3600);

/// A link is dropped this long before its `expire` time: it must outlive
/// the opening and the range requests of the track that plays it.
pub(super) const EXPIRY_MARGIN: Duration = Duration::from_secs(30 * 60);

/// `expire` parameter of a googlevideo URL (UNIX time, seconds), from the
/// query (`?expire=N`) or the path (`/expire/N/`, manifest URLs).
pub(super) fn expire_param(url: &str) -> Option<u64> {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    let in_query = query.split('&').find_map(|kv| kv.strip_prefix("expire="));
    let in_path = || {
        let path = url.split('?').next().unwrap_or("");
        let mut parts = path.split('/');
        parts.find(|p| *p == "expire")?;
        parts.next()
    };
    in_query.or_else(in_path)?.parse().ok()
}

/// Until when a link resolved at `now` may be reused.
pub(super) fn valid_until(url: &str, now: SystemTime) -> SystemTime {
    match expire_param(url) {
        Some(expire) => (UNIX_EPOCH + Duration::from_secs(expire))
            .checked_sub(EXPIRY_MARGIN)
            .unwrap_or(UNIX_EPOCH),
        None => now + DEFAULT_TTL,
    }
}

/// The opening of a link was refused with HTTP 403: expired or revoked.
pub(super) fn is_forbidden(err: &AurisError) -> bool {
    matches!(err, AurisError::Network(msg) if msg.contains("HTTP 403"))
}

/// Opens a link that is served to its end. YouTube sometimes serves only the
/// start of the file, and answers 403 beyond, for as long as the link lives
/// (#1035): the 403 is returned here, as for a link refused at once. Any other
/// failure at the end is left to the decoder.
pub(super) fn open_whole(http: &HttpSource, url: &str) -> Result<HttpFile> {
    let mut file = http.open_url(url)?;
    match file.check_end() {
        Err(e) if is_forbidden(&e) => Err(e),
        _ => Ok(file),
    }
}

/// Final refusal, for the user: no link in it, it holds the public IP address.
fn refused() -> AurisError {
    AurisError::Network(
        "YouTube refuse ce titre (HTTP 403), même avec un nouveau lien : réessayez plus tard"
            .into(),
    )
}

/// Links by video id, with their end of validity.
#[derive(Default)]
pub(super) struct LinkCache {
    links: Mutex<HashMap<String, (String, SystemTime)>>,
    /// Held during a resolution: two openings of the same track (the
    /// preparation of the next track, then its playback) never run two
    /// extractions at once, and the second one finds the link.
    resolving: Mutex<()>,
}

impl LinkCache {
    /// The link of `key` still valid at `now`, else the one `resolve`
    /// returns (kept for later; a failure is not kept).
    pub(super) fn get_or_resolve(
        &self,
        key: &str,
        now: SystemTime,
        resolve: impl FnOnce() -> Result<String>,
    ) -> Result<String> {
        let _resolving = self.resolving.lock_or_recover();
        {
            let mut links = self.links.lock_or_recover();
            match links.get(key) {
                Some((url, until)) if now < *until => return Ok(url.clone()),
                Some(_) => {
                    links.remove(key);
                }
                None => {}
            }
        }
        let _one_call = one_call();
        let url = resolve()?;
        let until = valid_until(&url, now);
        if now < until {
            let mut links = self.links.lock_or_recover();
            links.retain(|_, (_, u)| now < *u);
            links.insert(key.to_string(), (url.clone(), until));
        }
        Ok(url)
    }

    /// Drops the link `url` of `key` (refused with a 403), but not the one
    /// another opening of the same track has already put in its place.
    pub(super) fn forget(&self, key: &str, url: &str) {
        let mut links = self.links.lock_or_recover();
        if links.get(key).is_some_and(|(kept, _)| kept == url) {
            links.remove(key);
        }
    }

    /// Opens the link of `key` (cached or resolved). Refused with a 403
    /// (expired, revoked, or served only in part): one new resolution, never
    /// more. A second refusal is an error: a track cut after a minute would
    /// look like a track that ended.
    pub(super) fn open_link<T>(
        &self,
        key: &str,
        resolve: impl Fn() -> Result<String>,
        open: impl Fn(&str) -> Result<T>,
    ) -> Result<T> {
        let url = self.get_or_resolve(key, SystemTime::now(), &resolve)?;
        match open(&url) {
            Err(e) if is_forbidden(&e) => {
                tracing::warn!("youtube: lien refusé (403) pour {key}, nouvelle résolution");
                self.forget(key, &url);
                let url = self.get_or_resolve(key, SystemTime::now(), &resolve)?;
                open(&url).map_err(|e| if is_forbidden(&e) { refused() } else { e })
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use auris_core::AurisError;

    use super::*;
    use crate::SourceBackend;
    use crate::manager::prepare::CANCELLED;
    use crate::test_env::TestEnv;
    use crate::test_script::write_script;
    use crate::youtube::YoutubeSource;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[tokio::test]
    async fn cancelled_behind_another_extraction_never_extracts_869() {
        let source = r#"{"id":"y","name":"YouTube","enabled":true,"kind":"youtube"}"#;
        let youtube = YoutubeSource::new(serde_json::from_str(source).unwrap()).unwrap();
        let links = youtube.links.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (end_tx, end_rx) = mpsc::channel::<()>();
        let running = std::thread::spawn(move || {
            links.get_or_resolve("running", SystemTime::now(), || {
                started_tx.send(()).unwrap();
                end_rx.recv().unwrap();
                Ok(LINK.to_string())
            })
        });
        started_rx.recv().unwrap();

        let flag = Arc::new(AtomicBool::new(false));
        // a mix is refused where the extraction would start: no yt-dlp runs
        let queued = CANCELLED.scope(flag.clone(), youtube.prepare("video/RDmix"));
        let (result, ()) = tokio::join!(queued, async {
            flag.store(true, Ordering::SeqCst);
            end_tx.send(()).unwrap();
        });
        let error = result.unwrap_err().to_string();
        assert!(error.contains("annulée"), "{error}");
        running.join().unwrap().unwrap();
    }

    /// The player went on to another track, or the client of a stream left.
    #[test]
    fn an_opening_given_up_behind_another_extraction_never_extracts_1014() {
        let dir = std::env::temp_dir().join(format!("auris-given-up-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tool, called) = (dir.join("yt-dlp.cmd"), dir.join("called"));
        let shell = if cfg!(windows) {
            "@echo off"
        } else {
            "#!/bin/sh"
        };
        write_script(
            &tool,
            &format!("{shell}\necho yes > \"{}\"\n", called.display()),
        );
        let mut env = TestEnv::lock();
        env.set("AURIS_YTDLP", &tool);

        let source = r#"{"id":"y","name":"YouTube","enabled":true,"kind":"youtube"}"#;
        let youtube = YoutubeSource::new(serde_json::from_str(source).unwrap()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let running = youtube.links.resolving.lock_or_recover();
        runtime.block_on(async {
            let opening = youtube.open("video/dQw4w9WgXcQ");
            let wait = Duration::from_millis(100);
            assert!(tokio::time::timeout(wait, opening).await.is_err());
        });
        drop(running);
        drop(runtime); // once the work it moved to another thread is over
        let extracted = called.exists();
        let _ = std::fs::remove_dir_all(dir);
        assert!(!extracted, "yt-dlp was started for a track nobody wants");
    }

    const LINK: &str =
        "https://rr3---sn-a.googlevideo.com/videoplayback?expire=1800018000&ei=x&itag=140";

    #[test]
    fn expire_param_is_read_from_the_query_or_the_path_832() {
        assert_eq!(expire_param(LINK), Some(1_800_018_000));
        assert_eq!(
            expire_param("https://x.googlevideo.com/videoplayback?ei=a&expire=42"),
            Some(42)
        );
        assert_eq!(
            expire_param("https://manifest.googlevideo.com/api/manifest/hls/expire/77/ei/a"),
            Some(77)
        );
        assert_eq!(
            expire_param("https://x.googlevideo.com/videoplayback?ei=a"),
            None
        );
        assert_eq!(expire_param("https://x/videoplayback?expire=soon"), None);
        assert_eq!(expire_param("https://x/videoplayback?noexpire=5"), None);
    }

    #[test]
    fn a_link_is_kept_until_shortly_before_expire_832() {
        let now = at(1_800_000_000);
        assert_eq!(valid_until(LINK, now), at(1_800_018_000) - EXPIRY_MARGIN);
        // no expire parameter: 5 h
        assert_eq!(valid_until("https://x/a.m4a", now), now + DEFAULT_TTL);
        assert_eq!(DEFAULT_TTL, Duration::from_secs(5 * 3600));
        // already about to expire: not kept
        assert!(valid_until("https://x/v?expire=1800000060", now) <= now);
        assert!(valid_until("https://x/v?expire=1", now) <= now);
    }

    #[test]
    fn a_cached_link_is_not_resolved_again_832() {
        let cache = LinkCache::default();
        let calls = Cell::new(0);
        let resolve = || {
            calls.set(calls.get() + 1);
            Ok::<_, AurisError>(LINK.to_string())
        };
        let now = at(1_800_000_000);
        assert_eq!(cache.get_or_resolve("v1", now, resolve).unwrap(), LINK);
        assert_eq!(cache.get_or_resolve("v1", now, resolve).unwrap(), LINK);
        assert_eq!(calls.get(), 1, "the second open reuses the link");
        // another track resolves on its own
        cache.get_or_resolve("v2", now, resolve).unwrap();
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn an_expired_or_forgotten_link_is_resolved_again_832() {
        let cache = LinkCache::default();
        let calls = Cell::new(0);
        let resolve = || {
            calls.set(calls.get() + 1);
            Ok::<_, AurisError>(LINK.to_string())
        };
        cache
            .get_or_resolve("v", at(1_800_000_000), resolve)
            .unwrap();
        cache
            .get_or_resolve("v", at(1_800_018_000), resolve)
            .unwrap();
        assert_eq!(calls.get(), 2, "expired link");
        cache.forget("v", LINK);
        cache
            .get_or_resolve("v", at(1_800_000_000), resolve)
            .unwrap();
        assert_eq!(calls.get(), 3, "forgotten link");
    }

    #[test]
    fn a_late_refusal_keeps_the_link_that_replaced_it_1035() {
        // two openings of the same refused link: the first has replaced it
        let cache = LinkCache::default();
        let now = at(1_800_000_000);
        let resolve = || Ok(LINK.to_string());
        cache.get_or_resolve("v", now, resolve).unwrap();
        cache.forget("v", "https://x/the-refused-link");
        let again = || panic!("a third extraction");
        assert_eq!(cache.get_or_resolve("v", now, again).unwrap(), LINK);
    }

    #[test]
    fn a_failed_resolution_is_not_cached_832() {
        let cache = LinkCache::default();
        let now = at(1_800_000_000);
        let err = cache.get_or_resolve("v", now, || Err(AurisError::other("bot-check")));
        assert!(err.is_err());
        let ok = cache.get_or_resolve("v", now, || Ok(LINK.to_string()));
        assert_eq!(ok.unwrap(), LINK);
    }

    fn forbidden() -> AurisError {
        AurisError::Network("GET https://x.googlevideo.com/v: HTTP 403 Forbidden".into())
    }

    #[test]
    fn a_403_resolves_the_link_once_more_832() {
        let cache = LinkCache::default();
        let resolutions = Cell::new(0);
        let resolve = || {
            resolutions.set(resolutions.get() + 1);
            Ok::<_, AurisError>(format!(
                "https://x/v?expire=1900000000&n={}",
                resolutions.get()
            ))
        };
        cache
            .get_or_resolve("v", SystemTime::now(), resolve)
            .unwrap();
        // the cached link has been revoked: one new resolution, then it plays
        let opened = cache.open_link("v", resolve, |url| {
            if url.ends_with("n=1") {
                Err(forbidden())
            } else {
                Ok(url.to_string())
            }
        });
        assert_eq!(opened.unwrap(), "https://x/v?expire=1900000000&n=2");
        assert_eq!(resolutions.get(), 2);
    }

    #[test]
    fn a_second_403_is_reported_without_a_third_resolution_832() {
        let cache = LinkCache::default();
        let resolutions = Cell::new(0);
        let resolve = || {
            resolutions.set(resolutions.get() + 1);
            Ok::<_, AurisError>(LINK.to_string())
        };
        let opened: Result<()> = cache.open_link("v", resolve, |_| Err(forbidden()));
        assert!(is_forbidden(&opened.unwrap_err()));
        assert_eq!(resolutions.get(), 2, "one new resolution only");
    }

    #[test]
    fn other_errors_keep_the_link_832() {
        let cache = LinkCache::default();
        let resolutions = Cell::new(0);
        let resolve = || {
            resolutions.set(resolutions.get() + 1);
            Ok::<_, AurisError>(LINK.to_string())
        };
        let opened: Result<()> =
            cache.open_link("v", resolve, |_| Err(AurisError::Network("timeout".into())));
        assert!(opened.is_err());
        assert_eq!(resolutions.get(), 1);
    }

    #[test]
    fn only_a_403_asks_for_a_new_link_832() {
        let forbidden = AurisError::Network(format!("GET {LINK}: HTTP 403 Forbidden"));
        assert!(is_forbidden(&forbidden));
        let gone = AurisError::Network(format!("GET {LINK}: HTTP 404 Not Found"));
        assert!(!is_forbidden(&gone));
        assert!(!is_forbidden(&AurisError::other("délai dépassé")));
    }
}
