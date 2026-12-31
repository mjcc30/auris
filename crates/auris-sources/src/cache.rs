//! Best-effort disk cache for read-only API responses (#246, #249):
//! `<AURIS_DATA_DIR>/cache/<scope>/<sanitized key>.json`, with a per-call TTL.
//! Any cache error silently falls back to a plain HTTP call.

use std::path::PathBuf;
use std::time::Duration;

/// Filesystem-safe key (percent-encoding of anything non-alphanumeric).
fn sanitize(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn cache_path(scope: &str, key: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("AURIS_DATA_DIR")?;
    Some(
        PathBuf::from(dir)
            .join("cache")
            .join(scope)
            .join(format!("{}.json", sanitize(key))),
    )
}

/// Cached content for `key` if present and younger than `ttl`.
pub(crate) fn get(scope: &str, key: &str, ttl: Duration) -> Option<String> {
    let p = cache_path(scope, key)?;
    let meta = std::fs::metadata(&p).ok()?;
    let modified = meta.modified().ok()?;
    if modified.elapsed().unwrap_or(Duration::MAX) >= ttl {
        return None;
    }
    std::fs::read_to_string(&p).ok()
}

/// Stores `content` for `key` (best-effort).
pub(crate) fn put(scope: &str, key: &str, content: &str) {
    if let Some(p) = cache_path(scope, key) {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&p, content);
    }
}

/// The id of a `track/<id>` path, digits only: it goes into an address.
pub(crate) fn track_id(rel_path: &str) -> Option<&str> {
    let id = rel_path.trim_matches('/').strip_prefix("track/")?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

const COVER_TTL: Duration = Duration::from_secs(24 * 3600);

fn cover_key(track_id: &str) -> String {
    format!("cover-track-{track_id}")
}

/// Keeps the picture a list gave for one of its tracks (#1138).
pub(crate) fn put_cover(scope: &str, track_id: &str, url: Option<&str>) {
    if let Some(url) = url.filter(|u| !u.is_empty()) {
        put(scope, &cover_key(track_id), url);
    }
}

/// The picture of a track: the one already known, else the one `ask` gets from
/// the service. A track without a picture is asked once too.
pub(crate) fn track_cover(
    scope: &str,
    track_id: &str,
    ask: impl FnOnce() -> auris_core::Result<Option<String>>,
) -> Option<String> {
    let key = cover_key(track_id);
    if let Some(known) = get(scope, &key, COVER_TTL) {
        return Some(known).filter(|u| !u.is_empty());
    }
    let url = ask().ok()?;
    put(scope, &key, url.as_deref().unwrap_or(""));
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_garde_alphanumeriques() {
        assert_eq!(sanitize("abc-123_XY"), "abc-123_XY");
        assert_eq!(sanitize("a/b?c=d"), "a%2Fb%3Fc%3Dd");
    }
}
