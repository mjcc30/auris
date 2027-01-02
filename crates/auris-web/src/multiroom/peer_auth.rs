//! Proof, between two Auris, that they have the same access token (#991).
//!
//! The token itself is never sent: a peer is found by a network announcement
//! that anyone can make. A device with a token answers `401` with a challenge
//! that works once; the caller comes back with a signature of that challenge
//! and of the whole request, made with the token.
//!
//! The device that made a challenge is the one that dates it, so the clocks of
//! the two devices may differ by any amount.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use auris_core::MutexExt;
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::header::{AUTHORIZATION, WWW_AUTHENTICATE},
    middleware::Next,
    response::{IntoResponse, Response},
};
use pbkdf2::hmac::{Hmac, KeyInit, Mac};
use pbkdf2::sha2::Sha256;
use uuid::Uuid;

use crate::{AppState, auth};

const SCHEME: &str = "Auris-Peer ";
const CHALLENGE_TTL: Duration = Duration::from_secs(10);
/// A command is a few hundred bytes.
const MAX_BODY: usize = 16 * 1024;
/// A fake peer can collect signatures and try passwords on them at home: this
/// makes each try slow. Two devices only understand each other with the same value.
const KEY_ROUNDS: u32 = 100_000;

pub(crate) struct PeerAuth {
    /// Signs the challenges of this device, new at each start.
    secret: Uuid,
    started: Instant,
    /// Challenges already used, with their date: only a valid signature adds one.
    used: Mutex<HashMap<String, Duration>>,
    /// The key made from the access token, kept because it is slow to make.
    key: Mutex<Option<(String, [u8; 32])>>,
}

impl PeerAuth {
    pub(crate) fn new() -> Self {
        PeerAuth {
            secret: Uuid::new_v4(),
            started: Instant::now(),
            used: Mutex::default(),
            key: Mutex::default(),
        }
    }

    fn challenge(&self) -> String {
        let date = self.started.elapsed().as_millis();
        let body = format!("{date}-{}", Uuid::new_v4().simple());
        let seal = mac(self.secret.as_bytes(), &[body.as_bytes()]);
        format!("{body}-{seal}")
    }

    /// Uses up a challenge: false when it is not ours, too old or already used.
    fn spend(&self, challenge: &str) -> bool {
        let Some((body, seal)) = challenge.rsplit_once('-') else {
            return false;
        };
        if !auth::constant_time_eq(seal, &mac(self.secret.as_bytes(), &[body.as_bytes()])) {
            return false;
        }
        let Some(date) = body.split_once('-').and_then(|(d, _)| d.parse().ok()) else {
            return false;
        };
        let date = Duration::from_millis(date);
        // after a panic the list may miss one: nothing is accepted any more
        let Ok(mut used) = self.used.lock() else {
            return false;
        };
        // read under the lock: an older time could accept again what another
        // request has just forgotten
        let now = self.started.elapsed();
        let fresh = |date: Duration| now.saturating_sub(date) <= CHALLENGE_TTL;
        used.retain(|_, date| fresh(*date));
        fresh(date) && used.insert(challenge.to_string(), date).is_none()
    }

    /// `peer` is the device the request is for: another one that gets hold of
    /// the signature cannot have it accepted elsewhere.
    fn sign(&self, token: &str, peer: &str, request: [&[u8]; 3], challenge: &str) -> String {
        let key = {
            let mut kept = self.key.lock_or_recover();
            match &*kept {
                Some((of, key)) if of == token => *key,
                _ => {
                    let salt = b"auris multiroom 1";
                    let key =
                        pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(token.as_bytes(), salt, KEY_ROUNDS);
                    *kept = Some((token.to_string(), key));
                    key
                }
            }
        };
        let [method, path, body] = request;
        let parts = [peer.as_bytes(), method, path, challenge.as_bytes(), body];
        mac(&key, &parts)
    }

    /// `Authorization` header that answers the `WWW-Authenticate` of a peer,
    /// `None` when that peer does not ask for this proof.
    pub(crate) fn answer(
        &self,
        token: &str,
        peer: &str,
        request: [&[u8]; 3],
        asked: &str,
    ) -> Option<String> {
        let challenge = asked.strip_prefix(SCHEME)?;
        let signature = self.sign(token, peer, request, challenge);
        Some(format!("{SCHEME}{challenge} {signature}"))
    }
}

/// HMAC-SHA256 in hexadecimal. Each part goes with its length, so that two
/// different lists of parts never give the same bytes.
fn mac(key: &[u8], parts: &[&[u8]]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    for part in parts {
        mac.update(&(part.len() as u64).to_be_bytes());
        mac.update(part);
    }
    auris_core::to_hex(&mac.finalize().into_bytes())
}

/// Lets a request of another Auris through when it proves that it has the
/// access token of this one, and otherwise asks for that proof.
pub(crate) async fn require_peer(s: &AppState, req: Request, next: Next) -> Response {
    if auth::configured_token(s).is_none() {
        return next.run(req).await;
    }
    let hub = s.multiroom.clone();
    let (head, body) = req.into_parts();
    let proof = head
        .headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix(SCHEME))
        .and_then(|v| v.split_once(' '));
    if let Some((challenge, signature)) = proof
        && let Ok(body) = to_bytes(body, MAX_BODY).await
        // read after the body, which can take long to come
        && let Some(token) = auth::configured_token(s)
    {
        let path = head.uri.path_and_query().map_or("", |p| p.as_str());
        let request = [head.method.as_str().as_bytes(), path.as_bytes(), &body];
        let expected = hub.auth.sign(&token, &hub.self_id, request, challenge);
        if auth::constant_time_eq(signature, &expected) && hub.auth.spend(challenge) {
            return next.run(Request::from_parts(head, Body::from(body))).await;
        }
    }
    let ask = format!("{SCHEME}{}", hub.auth.challenge());
    ([(WWW_AUTHENTICATE, ask)], auth::unauthorized()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_works_once_for_a_short_time_991() {
        let mut a = PeerAuth::new();
        let (first, second) = (a.challenge(), a.challenge());
        assert_ne!(first, second);
        assert!(a.spend(&first));
        assert!(!a.spend(&first), "used twice");
        assert!(!PeerAuth::new().spend(&second), "made by another device");
        // a later date, to make it last longer
        let (date, rest) = second.split_once('-').unwrap();
        let later = date.parse::<u64>().unwrap() + 5000;
        assert!(!a.spend(&format!("{later}-{rest}")), "changed");
        for junk in ["", "-", "--", "1-2", "é-é-é"] {
            assert!(!a.spend(junk), "{junk}");
        }
        a.started -= CHALLENGE_TTL + Duration::from_secs(1);
        assert!(!a.spend(&second), "too old");
        assert!(a.spend(&a.challenge()));
        assert_eq!(a.used.lock().unwrap().len(), 1, "old ones are forgotten");

        let next = a.challenge();
        let held = std::thread::scope(|s| {
            let hold = || {
                let _held = a.used.lock().unwrap();
                panic!("simulated poison");
            };
            s.spawn(hold).join()
        });
        assert!(held.is_err() && !a.spend(&next), "refused when in doubt");
    }

    /// Two versions of Auris must understand each other: this value never changes.
    #[test]
    fn a_signature_stays_the_same_between_versions_991() {
        let signature = PeerAuth::new().sign("t", "id", [b"POST", b"/p", b"body"], "c");
        let expected = "46f3eabc496aacea816b243c9451a4f015e1c03a546ad83ef141574c9b0e7e6a";
        assert_eq!(signature, expected);
    }

    #[test]
    fn a_signature_depends_on_every_part_991() {
        let a = PeerAuth::new();
        let sign = |token, peer, request, challenge| a.sign(token, peer, request, challenge);
        let request: [&[u8]; 3] = [b"POST", b"/p", b"body"];
        let one = sign("t", "id", request, "c");
        assert_eq!(one, PeerAuth::new().sign("t", "id", request, "c"));
        for other in [
            sign("u", "id", request, "c"),
            sign("t", "id2", request, "c"),
            sign("t", "id", [b"GET", b"/p", b"body"], "c"),
            sign("t", "id", [b"POST", b"/q", b"body"], "c"),
            sign("t", "id", [b"POST", b"/p", b"bod"], "c"),
            sign("t", "id", request, "d"),
            // the same bytes, cut elsewhere
            sign("t", "idPOST", [b"", b"/p", b"body"], "c"),
        ] {
            assert_ne!(one, other);
        }
    }
}
