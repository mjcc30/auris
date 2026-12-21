//! Subsonic credential check (#608): the configured access token plays the
//! role of the password, presented in any of the forms standard clients use.

use std::collections::HashMap;

use md5::{Digest, Md5};

use super::util::param;
use crate::auth::constant_time_eq;

/// Lowercase hex of `md5(token + salt)` (the Subsonic `t` parameter).
fn token_hash(token: &str, salt: &str) -> String {
    let mut h = Md5::new();
    h.update(token.as_bytes());
    h.update(salt.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Decode the hex payload of `p=enc:<hex>` into a UTF-8 string.
fn decode_enc(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

/// True when the request proves knowledge of `want`:
/// `p=<token>`, `p=enc:<hex>`, `t=md5(token + s)` with `s`, a raw
/// `t=<token>` / `access_token=<token>` (legacy), or a Bearer header value.
pub(super) fn credentials_ok(
    params: &HashMap<String, String>,
    bearer: Option<&str>,
    want: &str,
) -> bool {
    let mut ok = false;
    if let Some(p) = param(params, "p") {
        ok |= match p.strip_prefix("enc:") {
            Some(hex) => decode_enc(hex).is_some_and(|d| constant_time_eq(&d, want)),
            None => constant_time_eq(p, want),
        };
    }
    if let Some(t) = param(params, "t") {
        ok |= match param(params, "s") {
            Some(s) => constant_time_eq(&t.to_ascii_lowercase(), &token_hash(want, s)),
            None => false,
        };
        ok |= constant_time_eq(t, want);
    }
    if let Some(a) = param(params, "access_token") {
        ok |= constant_time_eq(a, want);
    }
    if let Some(b) = bearer {
        ok |= constant_time_eq(b, want);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "s3cret-token";

    fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn hex(s: &str) -> String {
        s.bytes().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn md5_known_vector() {
        // md5("sesame" + "c19b2d") from the Subsonic API documentation
        assert_eq!(
            token_hash("sesame", "c19b2d"),
            "26719a1196d2a940705a59634eb18eab"
        );
    }

    #[test]
    fn salted_token_accepted() {
        let t = token_hash(TOKEN, "abc123");
        let p = params(&[("t", &t), ("s", "abc123")]);
        assert!(credentials_ok(&p, None, TOKEN));
        let upper = t.to_uppercase();
        let p = params(&[("t", &upper), ("s", "abc123")]);
        assert!(credentials_ok(&p, None, TOKEN));
    }

    #[test]
    fn wrong_salted_token_rejected() {
        let t = token_hash("other", "abc123");
        assert!(!credentials_ok(
            &params(&[("t", &t), ("s", "abc123")]),
            None,
            TOKEN
        ));
        // right hash, wrong salt
        let t = token_hash(TOKEN, "abc123");
        assert!(!credentials_ok(
            &params(&[("t", &t), ("s", "zzz")]),
            None,
            TOKEN
        ));
    }

    #[test]
    fn salted_token_without_salt_rejected() {
        let t = token_hash(TOKEN, "abc123");
        assert!(!credentials_ok(&params(&[("t", &t)]), None, TOKEN));
    }

    #[test]
    fn enc_password_accepted() {
        let p = params(&[("p", &format!("enc:{}", hex(TOKEN)))]);
        assert!(credentials_ok(&p, None, TOKEN));
    }

    #[test]
    fn bad_enc_password_rejected() {
        for bad in [
            format!("enc:{}", hex("nope")),
            "enc:zz".to_string(),
            "enc:abc".to_string(),
            "enc:".to_string(),
        ] {
            assert!(!credentials_ok(&params(&[("p", &bad)]), None, TOKEN));
        }
    }

    #[test]
    fn plain_forms_still_accepted() {
        assert!(credentials_ok(&params(&[("p", TOKEN)]), None, TOKEN));
        assert!(credentials_ok(&params(&[("t", TOKEN)]), None, TOKEN));
        assert!(credentials_ok(
            &params(&[("access_token", TOKEN)]),
            None,
            TOKEN
        ));
        assert!(credentials_ok(&params(&[]), Some(TOKEN), TOKEN));
    }

    #[test]
    fn nothing_or_wrong_rejected() {
        assert!(!credentials_ok(&params(&[]), None, TOKEN));
        assert!(!credentials_ok(
            &params(&[("p", "bad")]),
            Some("bad"),
            TOKEN
        ));
    }
}
