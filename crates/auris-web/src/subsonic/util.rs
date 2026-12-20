//! Small pure helpers: query parameters, URI suffix, Range header, urldecode.

use std::collections::HashMap;

pub(super) fn param<'a>(params: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
}

pub(super) fn get_usize(params: &HashMap<String, String>, key: &str, default: usize) -> usize {
    param(params, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
        .min(10_000)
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

pub(super) fn parse_range(range: &str, len: u64) -> Option<(u64, u64)> {
    let range = range.strip_prefix("bytes=")?;
    let (a, b) = range.split_once('-')?;
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        len.saturating_sub(1)
    } else {
        b.parse::<u64>().ok()?
    };
    Some((start, end))
}

pub(super) fn urldecode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(h) => out.push(h as char),
                    Err(_) => out.push('%'),
                }
                i += 3;
            }
            c => {
                out.push(c as char);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_bytes() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=0-", 0), Some((0, 0)));
        assert_eq!(parse_range("octets=0-1", 10), None);
    }

    #[test]
    fn urldecode_utile() {
        assert_eq!(urldecode("a+b%20c"), "a b c");
        assert_eq!(urldecode("100%25"), "100%");
    }
}
