//! Anonymous access token of the Spotify web player (#832): the same request
//! open.spotify.com makes before any login, gated by two TOTP codes computed
//! from a secret the web player ships XOR-obfuscated. No account is used.

use std::collections::BTreeMap;
use std::sync::Mutex;

use auris_core::{AurisError, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha1::Sha1;

use super::{BROWSER_HEADERS, get_json};

const TOKEN_URL: &str = "https://open.spotify.com/api/token";
const SERVER_TIME_URL: &str = "https://open.spotify.com/api/server-time";
/// Secrets scraped hourly from the web player bundle (MIT), read so that a
/// secret rotation does not need an Auris release.
const REMOTE_SECRETS_URL: &str = "https://raw.githubusercontent.com/xyloflake/spot-secrets-go/refs/heads/main/secrets/secretDict.json";

/// Secrets known when this was written (version -> obfuscated bytes), used
/// when the remote list cannot be read.
const BUILTIN_SECRETS: &[(u32, &[u8])] = &[(
    61,
    &[
        44, 55, 47, 42, 70, 40, 34, 114, 76, 74, 50, 111, 120, 97, 75, 76, 94, 102, 43, 69, 49,
        120, 118, 80, 64, 78,
    ],
)];

/// Period of the `totp` code (local clock) and of `totpServer` (server clock).
const LOCAL_PERIOD: u64 = 30;
const SERVER_PERIOD: u64 = 900;
/// A token this close to its expiry is renewed before use.
const EXPIRY_MARGIN_MS: u64 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) access: String,
    pub(crate) expires_at_ms: u64,
}

static CACHE: Mutex<Option<Token>> = Mutex::new(None);

/// The secret behind an obfuscated one: each byte XOR its position-derived
/// mask, written in decimal, the digits being the HMAC key.
pub(crate) fn decode_secret(obfuscated: &[u8]) -> Vec<u8> {
    obfuscated
        .iter()
        .enumerate()
        .map(|(i, &b)| (u32::from(b) ^ ((i % 33) as u32 + 9)).to_string())
        .collect::<String>()
        .into_bytes()
}

/// RFC 6238 TOTP, HMAC-SHA1, 6 digits.
pub(crate) fn totp(secret: &[u8], time_secs: u64, period: u64) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(&(time_secs / period).to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[digest.len() - 1] & 0x0f);
    let code = u32::from_be_bytes([
        digest[offset] & 0x7f,
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ]);
    format!("{:06}", code % 1_000_000)
}

/// Token request for one secret version.
pub(crate) fn token_url(version: u32, secret: &[u8], local_secs: u64, server_secs: u64) -> String {
    format!(
        "{TOKEN_URL}?reason=init&productType=web-player&totp={}&totpVer={version}\
         &totpServer={}&cTime={local_secs}&sTime={server_secs}",
        totp(secret, local_secs, LOCAL_PERIOD),
        totp(secret, server_secs, SERVER_PERIOD),
    )
}

/// `{"serverTime": …}`, in seconds or milliseconds.
pub(crate) fn parse_server_time(v: &Value) -> Result<u64> {
    let t = v
        .get("serverTime")
        .and_then(Value::as_u64)
        .ok_or_else(|| AurisError::other("spotify server-time : réponse inattendue"))?;
    Ok(if t > 1_000_000_000_000 { t / 1000 } else { t })
}

pub(crate) fn parse_token(v: &Value) -> Result<Token> {
    let access = v.get("accessToken").and_then(Value::as_str).unwrap_or("");
    let expires_at_ms = v
        .get("accessTokenExpirationTimestampMs")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if access.is_empty() || expires_at_ms == 0 {
        return Err(AurisError::other("spotify token : réponse inattendue"));
    }
    Ok(Token {
        access: access.to_string(),
        expires_at_ms,
    })
}

/// Secret versions to try, newest first: the remote list (a JSON object
/// `{"<version>": [bytes…]}`) merged over the built-in one.
pub(crate) fn secret_versions(remote: Option<&Value>) -> Vec<(u32, Vec<u8>)> {
    let mut all: BTreeMap<u32, Vec<u8>> = BUILTIN_SECRETS
        .iter()
        .map(|(v, s)| (*v, s.to_vec()))
        .collect();
    for (version, bytes) in remote.and_then(Value::as_object).into_iter().flatten() {
        let bytes: Option<Vec<u8>> = bytes.as_array().and_then(|a| {
            a.iter()
                .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                .collect()
        });
        if let (Ok(version), Some(bytes)) = (version.parse(), bytes) {
            all.insert(version, bytes);
        }
    }
    all.into_iter().rev().collect()
}

/// The cached token, unless it expires within the margin.
pub(crate) fn fresh(cached: Option<&Token>, now_ms: u64) -> Option<String> {
    cached
        .filter(|t| t.expires_at_ms > now_ms + EXPIRY_MARGIN_MS)
        .map(|t| t.access.clone())
}

fn now() -> std::time::Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

fn request_token(http: &reqwest::blocking::Client) -> Result<Token> {
    let remote = get_json(http, REMOTE_SECRETS_URL, &[]).ok();
    let server_secs = parse_server_time(&get_json(http, SERVER_TIME_URL, BROWSER_HEADERS)?)?;
    let local_secs = now().as_secs();
    let mut last = AurisError::other("spotify token : aucun secret");
    for (version, obfuscated) in secret_versions(remote.as_ref()) {
        let url = token_url(
            version,
            &decode_secret(&obfuscated),
            local_secs,
            server_secs,
        );
        match get_json(http, &url, BROWSER_HEADERS).and_then(|v| parse_token(&v)) {
            Ok(token) => return Ok(token),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// A valid anonymous token, from the cache or a new request.
pub(crate) fn access_token(http: &reqwest::blocking::Client) -> Result<String> {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(access) = fresh(cache.as_ref(), now().as_millis() as u64) {
        return Ok(access);
    }
    let token = request_token(http)?;
    let access = token.access.clone();
    *cache = Some(token);
    Ok(access)
}

/// Drops the cached token (refused by Spotify before its expiry).
pub(crate) fn invalidate() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn totp_matches_rfc_6238() {
        // RFC 6238 appendix B, SHA1 seed, last 6 of the 8 digits
        let seed = b"12345678901234567890";
        assert_eq!(totp(seed, 59, 30), "287082");
        assert_eq!(totp(seed, 1_111_111_109, 30), "081804");
        assert_eq!(totp(seed, 2_000_000_000, 30), "279037");
    }

    #[test]
    fn decodes_the_obfuscated_secret() {
        // reference value computed from the web player's own decoding
        assert_eq!(
            decode_secret(BUILTIN_SECRETS[0].1),
            b"376136387538459893883312310911992847112448894410210511297108"
        );
        assert_eq!(decode_secret(&[9, 10]), b"00");
    }

    #[test]
    fn token_url_carries_both_codes() {
        let url = token_url(61, b"12345678901234567890", 59, 59);
        assert_eq!(
            url,
            "https://open.spotify.com/api/token?reason=init&productType=web-player\
             &totp=287082&totpVer=61&totpServer=755224&cTime=59&sTime=59"
        );
    }

    #[test]
    fn reads_server_time_in_seconds_or_millis() {
        assert_eq!(
            parse_server_time(&json!({"serverTime": 1_797_725_541})).unwrap(),
            1_797_725_541
        );
        assert_eq!(
            parse_server_time(&json!({"serverTime": 1_797_725_541_123_u64})).unwrap(),
            1_797_725_541
        );
        assert!(parse_server_time(&json!({})).is_err());
    }

    #[test]
    fn reads_a_token_response() {
        let v = json!({"clientId": "c", "accessToken": "BQ-abc", "isAnonymous": true,
                       "accessTokenExpirationTimestampMs": 1_797_728_621_000_u64});
        assert_eq!(
            parse_token(&v).unwrap(),
            Token {
                access: "BQ-abc".into(),
                expires_at_ms: 1_797_728_621_000
            }
        );
        assert!(parse_token(&json!({"accessToken": ""})).is_err());
        assert!(parse_token(&json!({"error": {"code": 400}})).is_err());
    }

    #[test]
    fn remote_secrets_override_and_extend_the_builtin_ones() {
        let remote = json!({"61": [1, 2], "62": [3], "bad": [4], "63": [300], "64": "x"});
        assert_eq!(
            secret_versions(Some(&remote)),
            vec![(62, vec![3]), (61, vec![1, 2])]
        );
        let builtin = secret_versions(None);
        assert_eq!(builtin.len(), 1);
        assert_eq!(builtin[0].0, 61);
    }

    #[test]
    fn a_token_near_its_expiry_is_not_reused() {
        let t = Token {
            access: "a".into(),
            expires_at_ms: 1_000_000,
        };
        assert_eq!(fresh(Some(&t), 900_000).as_deref(), Some("a"));
        assert_eq!(fresh(Some(&t), 950_000), None);
        assert_eq!(fresh(None, 0), None);
    }
}
