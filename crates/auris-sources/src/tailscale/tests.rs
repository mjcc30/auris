use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("auris-tailscale-{tag}-{}", uuid::Uuid::new_v4()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    auris_core::to_hex(&sha2::Sha256::digest(bytes))
}

/// A real .tgz built in memory with the given members.
fn make_tgz(members: &[(&str, &[u8])]) -> Vec<u8> {
    let enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut builder = tar::Builder::new(enc);
    for (path, bytes) in members {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, path, *bytes).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn listing_html(version: &str, arch: &str) -> Vec<u8> {
    format!(
        r#"<html><body><a href="tailscale_{version}_{arch}.tgz">tailscale_{version}_{arch}.tgz</a></body></html>"#
    )
    .into_bytes()
}

/// Fetch double answering the stable listing, the tarball and its `.sha256`.
fn fetch_ok(
    tgz: Vec<u8>,
    sums: String,
    version: &str,
    arch: &str,
) -> impl Fn(&str) -> Result<Vec<u8>> {
    let listing = listing_html(version, arch);
    let tgz_url = format!("{PKGS_STABLE}{}", tarball_name(version, arch));
    move |url: &str| {
        if url == PKGS_STABLE {
            Ok(listing.clone())
        } else if url == tgz_url {
            Ok(tgz.clone())
        } else if url == format!("{tgz_url}.sha256") {
            Ok(sums.clone().into_bytes())
        } else {
            Err(AurisError::other(format!("unexpected URL: {url}")))
        }
    }
}

#[test]
fn managed_paths_point_into_the_data_bin_dir_874() {
    let dir = temp_dir("paths");
    assert_eq!(
        managed_path_for(&dir, "linux"),
        dir.join("bin").join("tailscale")
    );
    assert_eq!(
        managed_path_for(&dir, "windows"),
        dir.join("bin").join("tailscale.exe")
    );
    assert_eq!(
        managed_daemon_path_for(&dir, "linux"),
        dir.join("bin").join("tailscaled")
    );
    assert_eq!(
        managed_path(&dir),
        managed_path_for(&dir, std::env::consts::OS)
    );
}

#[test]
fn resolve_prefers_the_managed_binary_874() {
    let dir = temp_dir("resolve");
    let (p, src) = resolve(&dir);
    assert_eq!(src, "path");
    assert_eq!(p, PathBuf::from(bin_name(std::env::consts::OS, false)));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(managed_path(&dir), b"fake").unwrap();
    let (p, src) = resolve(&dir);
    assert_eq!(src, "data");
    assert_eq!(p, managed_path(&dir));
}

#[test]
fn candidates_keep_the_managed_binary_first_886() {
    let dir = temp_dir("candidates");
    let cli = cli_candidates(&dir);
    assert_eq!(cli[0], managed_path(&dir).display().to_string());
    assert!(cli.iter().any(|c| c == "tailscale"), "{cli:?}");
    let daemon = daemon_candidates(&dir);
    assert_eq!(daemon[0], managed_daemon_path(&dir).display().to_string());
    assert!(daemon.iter().any(|c| c == "tailscaled"), "{daemon:?}");
}

#[test]
fn status_reports_the_managed_binary_874() {
    let dir = temp_dir("status");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(managed_path(&dir), b"not a real binary").unwrap();
    let s = status(&dir);
    assert_eq!(s.source, "data");
    assert_eq!(s.path, managed_path(&dir).display().to_string());
    assert_eq!(s.managed_path, managed_path(&dir).display().to_string());
    // A fake binary cannot answer `--version` on any platform.
    assert!(!s.installed);
    assert_eq!(s.version, None);
}

#[test]
fn install_with_downloads_verifies_and_extracts_874() {
    let dir = temp_dir("ok");
    let cli = b"fake tailscale cli".to_vec();
    let daemon = b"fake tailscaled daemon".to_vec();
    let tgz = make_tgz(&[
        ("tailscale_1.106.7_amd64/tailscale", cli.as_slice()),
        ("tailscale_1.106.7_amd64/tailscaled", daemon.as_slice()),
        (
            "tailscale_1.106.7_amd64/systemd/tailscaled.service",
            b"unit".as_slice(),
        ),
    ]);
    let sums = format!("{}  tailscale_1.106.7_amd64.tgz\n", sha256_hex(&tgz));
    let report = install_with(
        &dir,
        "linux",
        "x86_64",
        &fetch_ok(tgz, sums, "1.106.7", "amd64"),
    )
    .unwrap();
    assert_eq!(report.release, "1.106.7");
    assert_eq!(
        report.path,
        managed_path_for(&dir, "linux").display().to_string()
    );
    assert_eq!(std::fs::read(managed_path_for(&dir, "linux")).unwrap(), cli);
    assert_eq!(
        std::fs::read(managed_daemon_path_for(&dir, "linux")).unwrap(),
        daemon
    );
    // Atomic write: no leftover temporary file.
    assert!(!dir.join("bin").join(".tailscale.tmp").exists());
    assert!(!dir.join("bin").join(".tailscaled.tmp").exists());
}

#[test]
fn install_with_without_daemon_member_still_installs_the_cli_874() {
    let dir = temp_dir("cli-only");
    let cli = b"fake tailscale cli".to_vec();
    let tgz = make_tgz(&[("tailscale_1.106.7_amd64/tailscale", cli.as_slice())]);
    let sums = format!("{}  tailscale_1.106.7_amd64.tgz\n", sha256_hex(&tgz));
    let report = install_with(
        &dir,
        "linux",
        "x86_64",
        &fetch_ok(tgz, sums, "1.106.7", "amd64"),
    )
    .unwrap();
    assert_eq!(report.release, "1.106.7");
    assert_eq!(std::fs::read(managed_path_for(&dir, "linux")).unwrap(), cli);
    assert!(!managed_daemon_path_for(&dir, "linux").exists());
}

#[test]
fn install_with_rejects_a_corrupted_download_874() {
    let dir = temp_dir("corrupt");
    let tgz = make_tgz(&[("tailscale_1.106.7_amd64/tailscale", b"cli".as_slice())]);
    // The announced digest matches another content.
    let sums = format!("{}  tailscale_1.106.7_amd64.tgz\n", sha256_hex(b"other"));
    let err = install_with(
        &dir,
        "linux",
        "x86_64",
        &fetch_ok(tgz, sums, "1.106.7", "amd64"),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("sha256"), "{err}");
    assert!(
        !managed_path_for(&dir, "linux").exists(),
        "nothing is written"
    );
}

#[test]
fn install_with_refuses_unsupported_platforms_874() {
    let dir = temp_dir("platform");
    let no_fetch = |_u: &str| -> Result<Vec<u8>> { panic!("fetch must not be called") };
    for (os, arch) in [
        ("windows", "x86_64"),
        ("macos", "aarch64"),
        ("linux", "mips"),
    ] {
        let err = install_with(&dir, os, arch, &no_fetch)
            .unwrap_err()
            .to_string();
        assert!(err.contains("manually"), "{os}/{arch}: {err}");
        assert!(!managed_path_for(&dir, os).exists());
    }
}

#[test]
fn install_with_requires_the_tailscale_member_874() {
    let dir = temp_dir("member");
    let tgz = make_tgz(&[("tailscale_1.106.7_amd64/tailscaled", b"daemon".as_slice())]);
    let sums = format!("{}  tailscale_1.106.7_amd64.tgz\n", sha256_hex(&tgz));
    let err = install_with(
        &dir,
        "linux",
        "x86_64",
        &fetch_ok(tgz, sums, "1.106.7", "amd64"),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("tailscale binary"), "{err}");
    assert!(!managed_path_for(&dir, "linux").exists());
}

#[test]
fn install_with_fails_when_the_listing_has_no_version_874() {
    let dir = temp_dir("listing");
    let fetch = |url: &str| -> Result<Vec<u8>> {
        if url == PKGS_STABLE {
            Ok(b"<html>no tarballs</html>".to_vec())
        } else {
            Err(AurisError::other(format!("unexpected URL: {url}")))
        }
    };
    let err = install_with(&dir, "linux", "x86_64", &fetch)
        .unwrap_err()
        .to_string();
    assert!(err.contains("version"), "{err}");
    assert!(!managed_path_for(&dir, "linux").exists());
}
