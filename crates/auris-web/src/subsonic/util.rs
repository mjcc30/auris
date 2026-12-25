//! Small pure helpers: query parameters, URI suffix, Range header, urldecode.

use std::collections::HashMap;

pub(super) fn param<'a>(params: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
}

/// Every non-empty value of a repeated parameter, in request order.
pub(super) fn param_all<'a>(
    pairs: &'a [(String, String)],
    key: &'a str,
) -> impl Iterator<Item = &'a str> {
    pairs
        .iter()
        .filter(move |(k, v)| k == key && !v.is_empty())
        .map(|(_, v)| v.as_str())
}

pub(super) fn get_usize(params: &HashMap<String, String>, key: &str, default: usize) -> usize {
    param(params, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
        .min(10_000)
}

/// Without the limit of `get_usize`: past it, every page would be the same one
/// and the app would never see the end of the library.
pub(super) fn get_offset(params: &HashMap<String, String>, key: &str) -> usize {
    param(params, key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

pub(super) fn year(params: &HashMap<String, String>, key: &str) -> Option<u32> {
    param(params, key)?.parse().ok()
}

/// File extension of a `src://…` or http(s) URI, lowercase.
pub(super) fn suffix(uri: &str) -> String {
    uri.rsplit(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// What a `Range` header selects in a file.
#[derive(Debug, PartialEq)]
pub(super) enum ByteRange {
    /// The header is ignored: other unit, several ranges, invalid range.
    Whole,
    /// First and last byte: `first <= last < len`.
    Part(u64, u64),
    /// No byte of the file is in the range: 416.
    Unsatisfiable,
}

/// Reads a `Range` header for a file of `len` bytes (RFC 9110, 14.1.2).
pub(super) fn parse_range(range: &str, len: u64) -> ByteRange {
    let Some((first, last)) = range.strip_prefix("bytes=").and_then(|r| r.split_once('-')) else {
        return ByteRange::Whole;
    };
    if first.is_empty() {
        return match last.parse::<u64>() {
            Ok(0) => ByteRange::Unsatisfiable,
            // satisfiable on an empty file, but no `Content-Range` can say so
            Ok(suffix) if len > 0 => ByteRange::Part(len.saturating_sub(suffix), len - 1),
            _ => ByteRange::Whole,
        };
    }
    let last = if last.is_empty() {
        Ok(u64::MAX)
    } else {
        last.parse()
    };
    match (first.parse::<u64>(), last) {
        (Ok(first), Ok(last)) if first > last => ByteRange::Whole,
        (Ok(first), Ok(_)) if first >= len => ByteRange::Unsatisfiable,
        (Ok(first), Ok(last)) => ByteRange::Part(first, last.min(len - 1)),
        _ => ByteRange::Whole,
    }
}

pub(super) fn urldecode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(h) => out.push(h),
                    Err(_) => out.push(b'%'),
                }
                i += 3;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library of 16,000 songs is read past the limit of the counts.
    #[test]
    fn an_offset_has_no_limit() {
        let params = HashMap::from([("n".to_string(), "15000".to_string())]);
        assert_eq!(get_usize(&params, "n", 0), 10_000);
        assert_eq!(get_offset(&params, "n"), 15_000);
        assert_eq!(get_offset(&params, "other"), 0);
    }

    #[test]
    fn range_bytes() {
        use ByteRange::{Part, Unsatisfiable, Whole};
        for (range, len, want) in [
            ("bytes=0-99", 1000, Part(0, 99)),
            ("bytes=500-", 1000, Part(500, 999)),
            ("bytes=999-999", 1000, Part(999, 999)),
            ("bytes=5-1000", 1000, Part(5, 999)),
            ("bytes=1000-", 1000, Unsatisfiable),
            ("bytes=1000-1001", 1000, Unsatisfiable),
            ("bytes=-500", 1000, Part(500, 999)),
            ("bytes=-2000", 1000, Part(0, 999)),
            ("bytes=-0", 1000, Unsatisfiable),
            // empty file (#854)
            ("bytes=0-", 0, Unsatisfiable),
            ("bytes=0-0", 0, Unsatisfiable),
            ("bytes=-500", 0, Whole),
            // ignored
            ("bytes=5-2", 1000, Whole),
            ("bytes=-", 1000, Whole),
            ("bytes=a-5", 1000, Whole),
            ("bytes=0-1,4-5", 1000, Whole),
            ("octets=0-1", 1000, Whole),
        ] {
            assert_eq!(parse_range(range, len), want, "{range} of {len}");
        }
    }

    #[test]
    fn urldecode_utile() {
        assert_eq!(urldecode("a+b%20c"), "a b c");
        assert_eq!(urldecode("100%25"), "100%");
        assert_eq!(urldecode("%C3%89t%C3%A9"), "Été");
    }
}
