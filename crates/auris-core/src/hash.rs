//! Shared integrity helpers: hex encoding and sha256 verification (#617).
//!
//! Single home for the helpers formerly copied in `auris-plugins`,
//! `auris-web` and `auris-updater`.

use sha2::{Digest, Sha256};

use crate::{AurisError, Result};

/// Lowercase hex encoding of `bytes`, two characters per byte.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Verifies the sha256 of `bytes` against the expected hex digest:
/// case-insensitive comparison, surrounding whitespace ignored.
/// Keeps the error message of the former per-crate copies (#617).
pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<()> {
    let got = to_hex(&Sha256::digest(bytes));
    if got.eq_ignore_ascii_case(expected_hex.trim()) {
        Ok(())
    } else {
        Err(AurisError::other(format!(
            "sha256 invalide: attendu {}, obtenu {got}",
            expected_hex.trim()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// sha256 of b"hello" (public test vector).
    const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn to_hex_lowercase_two_chars_per_byte_617() {
        assert_eq!(to_hex(&[0x00, 0xab, 0xff]), "00abff");
        assert_eq!(to_hex(b"hello"), "68656c6c6f");
        assert_eq!(to_hex(&[]), "");
    }

    #[test]
    fn verify_sha256_known_hash_617() {
        assert!(verify_sha256(b"hello", HELLO_SHA256).is_ok());
    }

    #[test]
    fn verify_sha256_hex_case_and_whitespace_617() {
        assert!(verify_sha256(b"hello", &HELLO_SHA256.to_uppercase()).is_ok());
        assert!(verify_sha256(b"hello", &format!(" {HELLO_SHA256} ")).is_ok());
    }

    #[test]
    fn verify_sha256_corrupted_bytes_rejected_617() {
        let err = verify_sha256(b"hellO", HELLO_SHA256).unwrap_err();
        assert!(
            err.to_string().contains("sha256 invalide"),
            "unexpected error: {err}"
        );
        assert!(verify_sha256(b"hello", &"0".repeat(64)).is_err());
    }
}
