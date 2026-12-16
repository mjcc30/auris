//! Signing key of the public Qobuz web player (#580). It is read from the
//! player's `bundle.js` at runtime: no key is committed, and a rotation needs
//! no release. The `appSecret` printed in the bundle is not the signing key:
//! the player signs with a seed decoded from an env seed + a timezone entry.

use auris_core::{AurisError, Result};

/// Returns the production `(app_id, signing key)` of the web player at `web_base`.
pub(super) fn fetch_signing_pair(
    http: &reqwest::blocking::Client,
    web_base: &str,
) -> Result<(String, String)> {
    let get = |path: &str| {
        http.get(format!("{web_base}{path}"))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.text())
            .map_err(|e| AurisError::other(format!("qobuz web player {path}: {e}")))
    };
    let page = get("/login")?;
    let path = bundle_path(&page)
        .ok_or_else(|| AurisError::other("qobuz web player: bundle.js introuvable"))?;
    parse_signing_pair(&get(path)?).ok_or_else(|| {
        AurisError::other(
            "qobuz web player: clé de signature introuvable — renseignez app_id/app_secret",
        )
    })
}

/// `/resources/<version>/bundle.js` as referenced by the login page.
fn bundle_path(page: &str) -> Option<&str> {
    let end = page.find("/bundle.js")? + "/bundle.js".len();
    let start = page[..end].rfind("/resources/")?;
    Some(&page[start..end])
}

/// Text following `marker`, up to the next double quote.
fn quoted_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let rest = &text[text.find(marker)? + marker.len()..];
    rest.split('"').next()
}

fn parse_signing_pair(js: &str) -> Option<(String, String)> {
    let app_id = quoted_after(js, r#"production:{api:{appId:""#)?;
    // The production player decodes the Europe/Berlin entry.
    let call = &js[..js.find(r#"",window.utimezone.berlin)"#)?];
    let seed = &call[call.rfind('"')? + 1..];
    let zone = &js[js.find(r#"name:"Europe/Berlin""#)?..];
    let info = quoted_after(zone, r#"info:""#)?;
    let extras = quoted_after(zone, r#"extras:""#)?;
    let joined = format!("{seed}{info}{extras}");
    let key = base64_decode(joined.get(..joined.len().checked_sub(44)?)?)?;
    (key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| (app_id.to_string(), key))
}

fn base64_decode(input: &str) -> Option<String> {
    const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut acc, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in input.trim_end_matches('=').chars() {
        acc = ((acc << 6) | ALPHABET.find(c)? as u32) & 0xFFFF;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // Synthetic bundle: same shape as the web player, dummy values only. The
    // Berlin seed + info + extras (minus 44 chars) encode `0123…cdef` twice.
    pub(in super::super) const BUNDLE_JS: &str = concat!(
        r#"production:{api:{appId:"111222333",appSecret:"ffffffffffffffffffffffffffffffff"}}"#,
        r#"c.initialSeed("AAAA",window.utimezone.london):c.initialSeed("MDEyMzQ1Nj",window.utimezone.berlin)"#,
        r#"name:"Europe/London",info:"BBBB",extras:"CCCC"},{name:"Europe/Berlin","#,
        r#"info:"c4OWFiY2RlZjAxMjM0NT",extras:"Y3ODlhYmNkZWY=XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"}"#,
    );

    #[test]
    fn signing_pair_is_decoded_from_the_berlin_seed_not_app_secret() {
        assert_eq!(
            parse_signing_pair(BUNDLE_JS),
            Some((
                "111222333".to_string(),
                "0123456789abcdef0123456789abcdef".to_string()
            ))
        );
    }

    #[test]
    fn unexpected_bundle_gives_no_key() {
        assert_eq!(parse_signing_pair(""), None);
        assert_eq!(
            parse_signing_pair(&BUNDLE_JS.replace("MDEyMzQ1Nj", "!!")),
            None
        );
        assert_eq!(
            parse_signing_pair(&BUNDLE_JS.replace("Europe/Berlin", "Europe/Paris")),
            None
        );
    }

    #[test]
    fn bundle_path_from_login_page() {
        assert_eq!(
            bundle_path(r#"<script src="/resources/8.4.0-b025/bundle.js"></script>"#),
            Some("/resources/8.4.0-b025/bundle.js")
        );
        assert_eq!(bundle_path("<html></html>"), None);
    }
}
