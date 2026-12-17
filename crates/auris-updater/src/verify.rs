//! Integrity checks of a downloaded release asset.

use anyhow::{Context, Result};

use crate::Updater;

/// Minisign public key that signs the nightly artifacts (#530): the second
/// line of `auris-minisign.pub` (base64, starts with `RW`). The one place to
/// paste it; see docs/en/PACKAGING.md. Empty = every nightly update is
/// refused (fail closed), never installed unsigned.
/// One line: nightly.yml extracts it with a single-line `sed`.
#[rustfmt::skip]
pub(crate) const NIGHTLY_MINISIGN_PUBLIC_KEY: &str = "RWQbBSmAgk1uqhH697FZqTOM5ripvbfH2H1howZ81z0MJiWRi2ZlUgze";

impl Updater {
    /// Verifies `minisig` (contents of the `.minisig` asset, None when the
    /// release has none) over `bytes` with the base64 minisign `public_key`,
    /// and that its trusted `file:` field names `file_name` (so the signed
    /// archive of another target is refused). Every failure refuses the
    /// update: no sha256 fallback (#530). Pure.
    pub(crate) fn verify_minisign(
        bytes: &[u8],
        minisig: Option<&str>,
        public_key: &str,
        file_name: &str,
    ) -> Result<()> {
        let public_key = public_key.trim();
        anyhow::ensure!(
            !public_key.is_empty(),
            "clé publique minisign non configurée : mise à jour refusée"
        );
        let pk = minisign_verify::PublicKey::from_base64(public_key)
            .context("clé publique minisign invalide")?;
        let minisig = minisig.context("signature minisign absente : mise à jour refusée")?;
        let sig =
            minisign_verify::Signature::decode(minisig).context("signature minisign illisible")?;
        // allow_legacy = false: minisign >= 0.10 signs prehashed by default.
        pk.verify(bytes, &sig, false)
            .context("signature minisign invalide : mise à jour refusée")?;
        // Read only after verify: the global signature covers the trusted comment.
        let signed_file = sig
            .trusted_comment()
            .split('\t')
            .find_map(|f| f.strip_prefix("file:"));
        anyhow::ensure!(
            signed_file == Some(file_name),
            "signature minisign d'un autre fichier ({}) : mise à jour refusée",
            signed_file.unwrap_or("?")
        );
        Ok(())
    }

    /// sha256 attendu pour `asset_name` dans un fichier `checksums-<target>.txt`
    /// (format sha256sum : `<hex>  <fichier>` par ligne). Pure, unit-testee (#425).
    pub fn checksum_for(checksums_text: &str, asset_name: &str) -> Option<String> {
        checksums_text.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            let hex = it.next()?;
            let name = it.next()?;
            if name == asset_name && hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                Some(hex.to_ascii_lowercase())
            } else {
                None
            }
        })
    }

    /// Verifie le sha256 de `bytes` contre la somme hex attendue. Pure (#425).
    pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> bool {
        use sha2::Digest;
        format!("{:x}", sha2::Sha256::digest(bytes)).eq_ignore_ascii_case(expected_hex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_for_parse_sha256sum_format_425() {
        let hex = "ab".repeat(32);
        let txt = format!(
            "{hex}  auris-x86_64-unknown-linux-gnu.tar.gz\n{hex}  checksums-x86_64-unknown-linux-gnu.txt\n"
        );
        assert_eq!(
            Updater::checksum_for(&txt, "auris-x86_64-unknown-linux-gnu.tar.gz"),
            Some(hex.clone()),
        );
        assert_eq!(Updater::checksum_for(&txt, "absent.tar.gz"), None);
        // ligne mal formee (hex invalide) -> None
        assert_eq!(
            Updater::checksum_for("zz  auris.tar.gz", "auris.tar.gz"),
            None
        );
    }

    // Public test vectors of the minisign-verify 0.3.2 test suite (no key is
    // generated here): an Ed25519 key, its prehashed signature of b"test",
    // a legacy signature of the same message, and an unrelated published key.
    const DOC_PK: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const DOC_SIG: &str = "untrusted comment: signature from minisign secret key
RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=
trusted comment: timestamp:1556193335\tfile:test
y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";
    const DOC_LEGACY_SIG: &str = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==";
    const OTHER_PK: &str = "U0wBI0VniavN7yAhIiMkJSYnKCkqKywtLi+ZDOYph5KxKIRqjko6aJVM";

    fn minisign_err(bytes: &[u8], sig: Option<&str>, pk: &str) -> String {
        format!(
            "{:#}",
            Updater::verify_minisign(bytes, sig, pk, "test").expect_err("must be refused")
        )
    }

    #[test]
    fn minisign_valid_signature_is_accepted_530() {
        Updater::verify_minisign(b"test", Some(DOC_SIG), DOC_PK, "test").expect("valid signature");
    }

    #[test]
    fn minisign_signature_of_another_file_is_refused_530() {
        // A valid signature binds its trusted `file:` name: the archive of
        // another target, signed by the same key, must not be installed.
        let e = Updater::verify_minisign(
            b"test",
            Some(DOC_SIG),
            DOC_PK,
            "auris-x86_64-unknown-linux-gnu.tar.gz",
        )
        .expect_err("must be refused");
        assert!(format!("{e:#}").contains("autre fichier"), "{e:#}");
    }

    #[test]
    fn minisign_missing_signature_is_refused_530() {
        assert!(minisign_err(b"test", None, DOC_PK).contains("absente"));
    }

    #[test]
    fn minisign_tampered_artifact_or_signature_is_refused_530() {
        assert!(
            minisign_err(b"Test", Some(DOC_SIG), DOC_PK).contains("signature minisign invalide")
        );
        // Trusted comment altered: the global signature no longer matches.
        let sig = DOC_SIG.replace("file:test", "file:evil");
        assert!(minisign_err(b"test", Some(&sig), DOC_PK).contains("signature minisign invalide"));
        assert!(minisign_err(b"test", Some("garbage"), DOC_PK).contains("illisible"));
    }

    #[test]
    fn minisign_wrong_key_is_refused_530() {
        assert!(
            minisign_err(b"test", Some(DOC_SIG), OTHER_PK).contains("signature minisign invalide")
        );
    }

    #[test]
    fn minisign_legacy_signature_is_refused_530() {
        // minisign >= 0.10 signs prehashed by default; legacy mode is not accepted.
        assert!(
            minisign_err(b"test", Some(DOC_LEGACY_SIG), DOC_PK)
                .contains("signature minisign invalide")
        );
    }

    #[test]
    fn minisign_empty_public_key_fails_closed_530() {
        let e = minisign_err(b"test", Some(DOC_SIG), "");
        assert!(e.contains("non configurée"), "{e}");
        assert!(minisign_err(b"test", Some(DOC_SIG), "not-base64!").contains("clé publique"));
    }

    #[test]
    fn embedded_nightly_key_is_valid_530() {
        // The key is published: emptying it or a typo would refuse every nightly update.
        minisign_verify::PublicKey::from_base64(NIGHTLY_MINISIGN_PUBLIC_KEY).unwrap();
    }

    #[test]
    fn verify_sha256_ok_et_ko_425() {
        // sha256 connu de b"hello"
        let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(Updater::verify_sha256(b"hello", hello));
        assert!(Updater::verify_sha256(b"hello", &hello.to_uppercase()));
        assert!(!Updater::verify_sha256(b"hello", &"0".repeat(64)));
    }
}
