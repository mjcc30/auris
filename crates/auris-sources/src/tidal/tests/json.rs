//! Base64 and session token readers.

use super::super::json::{b64_decode, user_id_from_jwt};

#[test]
fn b64_roundtrip() {
    // "hello" in standard and url-safe base64
    assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
    assert_eq!(b64_decode("aGVsbG8").unwrap(), b"hello");
    assert_eq!(
        b64_decode("eyJ1c2VySWQiOjQyfQ").unwrap(),
        br#"{"userId":42}"#
    );
    assert!(b64_decode("!!!").is_none());
}

#[test]
fn jwt_user_id() {
    // payload {"userId": 4242} in unpadded base64url
    let tok = format!("aaa.{}.ccc", base64url(br#"{"userId": 4242}"#));
    assert_eq!(user_id_from_jwt(&tok).as_deref(), Some("4242"));
    // real tidal.com tokens carry the claim `uid`
    let tok = format!(
        "aaa.{}.ccc",
        base64url(br#"{"type":"o2_access","uid":209925460,"cc":"FR"}"#)
    );
    assert_eq!(user_id_from_jwt(&tok).as_deref(), Some("209925460"));
    assert!(user_id_from_jwt("pas.un.jwt").is_none());
}

fn base64url(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(A[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(A[n as usize & 63] as char);
        }
    }
    out
}
