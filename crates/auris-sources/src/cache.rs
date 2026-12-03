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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_garde_alphanumeriques() {
        assert_eq!(sanitize("abc-123_XY"), "abc-123_XY");
        assert_eq!(sanitize("a/b?c=d"), "a%2Fb%3Fc%3Dd");
    }
}
