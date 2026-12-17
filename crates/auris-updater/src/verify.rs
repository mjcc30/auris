//! Integrity checks of a downloaded release asset.

use crate::Updater;

impl Updater {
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

    #[test]
    fn verify_sha256_ok_et_ko_425() {
        // sha256 connu de b"hello"
        let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(Updater::verify_sha256(b"hello", hello));
        assert!(Updater::verify_sha256(b"hello", &hello.to_uppercase()));
        assert!(!Updater::verify_sha256(b"hello", &"0".repeat(64)));
    }
}
