//! Small readers of the Tidal JSON and of the session token.

use serde_json::Value;

/// Minimal base64 decoder (standard + URL-safe alphabet, optional padding).
pub(super) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut table = [255u8; 256];
    for (i, b) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
        .iter()
        .enumerate()
    {
        table[*b as usize] = i as u8;
    }
    table[b'-' as usize] = 62;
    table[b'_' as usize] = 63;
    let bytes: Vec<u8> = s.bytes().filter(|b| !b" \r\n\t=\r".contains(b)).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut nbits = 0;
    for b in bytes {
        let v = table[b as usize];
        if v == 255 {
            return None;
        }
        acc = (acc << 6) | v as u32;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    Some(out)
}

/// Extracts the user id from a Tidal session JWT (payload, claim `uid` of
/// tidal.com tokens, `userId` or `user.id`) — fallback if `/sessions` does not answer.
pub(super) fn user_id_from_jwt(token: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let bytes = b64_decode(payload)?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("uid")
        .or_else(|| v.get("userId"))
        .and_then(|x| x.as_u64().map(|n| n.to_string()))
        .or_else(|| {
            v.get("user")
                .and_then(|u| u.get("id"))
                .and_then(|x| x.as_u64().map(|n| n.to_string()))
        })
}

pub(super) fn get_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| {
        x.as_str()
            .map(|s| s.to_string())
            .or_else(|| x.as_u64().map(|n| n.to_string()))
    })
}

pub(super) fn get_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| x.as_u64())
}

pub(super) fn get_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

/// Tidal track (possibly wrapped in `item`, e.g. playlists/albums).
pub(super) fn unwrap_item(t: &Value) -> &Value {
    t.get("item").filter(|i| i.is_object()).unwrap_or(t)
}
