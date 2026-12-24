use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("auris-ytdlp-{tag}-{}", uuid::Uuid::new_v4()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    auris_core::to_hex(&sha2::Sha256::digest(bytes))
}

fn release_json(asset: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "tag_name": "2026.01.01",
        "assets": [
            { "name": asset, "browser_download_url": "https://example.test/asset" },
            { "name": "SHA2-256SUMS", "browser_download_url": "https://example.test/sums" }
        ]
    }))
    .unwrap()
}

/// Fetch double answering the release API, the asset and the sums.
fn fetch_ok(asset: &str, binary: &[u8], sums: String) -> impl Fn(&str) -> Result<Vec<u8>> {
    let binary = binary.to_vec();
    move |url: &str| match url {
        RELEASE_API => Ok(release_json(asset)),
        "https://example.test/asset" => Ok(binary.clone()),
        "https://example.test/sums" => Ok(sums.clone().into_bytes()),
        other => Err(AurisError::other(format!("URL inattendue: {other}"))),
    }
}

fn platform_asset() -> &'static str {
    asset_for_platform(std::env::consts::OS, std::env::consts::ARCH).unwrap()
}

#[test]
fn expected_sha256_trouve_l_empreinte_de_l_asset_832() {
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    let sums = format!("{a}  yt-dlp.exe\n{a} *yt-dlp\n{b}  ./yt-dlp_macos\n");
    assert_eq!(expected_sha256(&sums, "yt-dlp.exe"), Some(a.clone()));
    assert_eq!(expected_sha256(&sums, "yt-dlp"), Some(a));
    assert_eq!(expected_sha256(&sums, "yt-dlp_macos"), Some(b));
    assert_eq!(expected_sha256(&sums, "yt-dlp_linux_armv7l"), None);
    assert_eq!(expected_sha256("", "yt-dlp"), None);
    assert_eq!(expected_sha256("xyz  yt-dlp\n", "yt-dlp"), None);
}

#[test]
fn install_with_verifie_le_sha256_puis_ecrit_le_binaire_832() {
    let dir = temp_dir("ok");
    let asset = platform_asset();
    let binary: &[u8] = b"fake yt-dlp binary";
    let sums = format!("{}  {asset}\n", sha256_hex(binary));
    let report = install_with(&dir, &fetch_ok(asset, binary, sums)).unwrap();
    assert_eq!(report.release, "2026.01.01");
    assert_eq!(report.asset, asset);
    assert_eq!(std::fs::read(managed_path(&dir)).unwrap(), binary);
    let tmp = dir
        .join("bin")
        .join(format!(".{}.tmp", bin_name(std::env::consts::OS)));
    assert!(!tmp.exists(), "pas de fichier temporaire résiduel");
}

#[test]
fn install_with_rejette_un_telechargement_corrompu_832() {
    let dir = temp_dir("corrupt");
    let asset = platform_asset();
    // the sums announce another content than the downloaded bytes
    let sums = format!("{}  {asset}\n", sha256_hex(b"autre contenu"));
    let err = install_with(&dir, &fetch_ok(asset, b"fake yt-dlp binary", sums))
        .unwrap_err()
        .to_string();
    assert!(err.contains("sha256"), "{err}");
    assert!(!managed_path(&dir).exists(), "rien n'est écrit");
}

#[test]
fn install_with_exige_l_empreinte_dans_les_sums_832() {
    let dir = temp_dir("nosums");
    let asset = platform_asset();
    let sums = format!("{}  autre-asset\n", sha256_hex(b"x"));
    let err = install_with(&dir, &fetch_ok(asset, b"fake", sums))
        .unwrap_err()
        .to_string();
    assert!(err.contains("SHA2-256SUMS"), "{err}");
    assert!(!managed_path(&dir).exists());
}

#[test]
fn install_with_propage_un_echec_de_telechargement_832() {
    let dir = temp_dir("fail");
    let asset = platform_asset();
    let fetch = |url: &str| -> Result<Vec<u8>> {
        match url {
            RELEASE_API => Ok(release_json(asset)),
            _ => Err(AurisError::Network("réseau coupé".into())),
        }
    };
    let err = install_with(&dir, &fetch).unwrap_err().to_string();
    assert!(err.contains("réseau coupé"), "{err}");
    assert!(!managed_path(&dir).exists());
}

#[test]
fn asset_windows() {
    assert_eq!(asset_for_platform("windows", "x86_64"), Some("yt-dlp.exe"));
    assert_eq!(asset_for_platform("windows", "aarch64"), Some("yt-dlp.exe"));
}

#[test]
fn asset_macos() {
    assert_eq!(asset_for_platform("macos", "x86_64"), Some("yt-dlp_macos"));
    assert_eq!(asset_for_platform("macos", "aarch64"), Some("yt-dlp_macos"));
}

#[test]
fn asset_linux() {
    assert_eq!(asset_for_platform("linux", "x86_64"), Some("yt-dlp"));
    assert_eq!(
        asset_for_platform("linux", "aarch64"),
        Some("yt-dlp_linux_aarch64")
    );
    // #889: no bare armv7l binary any more (only a .zip bundle): the zipapp
    assert_eq!(asset_for_platform("linux", "arm"), Some("yt-dlp"));
}

#[test]
fn asset_inconnu() {
    assert_eq!(asset_for_platform("freebsd", "x86_64"), None);
    assert_eq!(asset_for_platform("linux", "riscv64"), None);
}

#[test]
fn bin_name_par_os() {
    assert_eq!(bin_name("windows"), "yt-dlp.exe");
    assert_eq!(bin_name("linux"), "yt-dlp");
    assert_eq!(bin_name("macos"), "yt-dlp");
}

#[test]
fn managed_path_se_termine_par_bin() {
    let p = managed_path(Path::new("/tmp/auris-data"));
    assert!(p.ends_with("bin/yt-dlp") || p.ends_with("bin\\yt-dlp.exe"));
}

#[test]
fn status_sans_binaire() {
    // Without AURIS_YTDLP and without a managed binary, "yt-dlp" from the PATH may exist
    // on the CI machine: we just check the contract coherence.
    let _env = crate::test_env::TestEnv::lock();
    let st = status(Path::new("/tmp/auris-inexistant-zzz"));
    assert_eq!(
        st.source == "data",
        st.path.contains("auris-inexistant-zzz")
    );
    assert_eq!(st.installed, st.version.is_some());
}

fn report() -> InstallReport {
    InstallReport {
        installed: true,
        version: None,
        path: String::new(),
        asset: "yt-dlp".into(),
        release: "test".into(),
    }
}

/// An install double that writes the managed binary, like a real install.
fn fake_install(calls: &std::cell::Cell<usize>) -> impl Fn(&Path) -> Result<InstallReport> + '_ {
    |d: &Path| {
        calls.set(calls.get() + 1);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(managed_path(d), b"x").unwrap();
        Ok(report())
    }
}

/// An install double that always fails.
fn failing_install(calls: &std::cell::Cell<usize>) -> impl Fn(&Path) -> Result<InstallReport> + '_ {
    |_| {
        calls.set(calls.get() + 1);
        Err(AurisError::Network("réseau coupé".into()))
    }
}

#[test]
fn ensure_sans_installation_si_le_binaire_gere_existe_832() {
    let dir = temp_dir("present");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(managed_path(&dir), b"x").unwrap();
    let installer = Installer::new(Duration::from_secs(600));
    let calls = std::cell::Cell::new(0);
    installer.ensure(&dir, fake_install(&calls)).unwrap();
    assert_eq!(calls.get(), 0, "rien à installer");
}

#[test]
fn ensure_installe_une_seule_fois_puis_retrouve_le_binaire_832() {
    let dir = temp_dir("once");
    let installer = Installer::new(Duration::from_secs(600));
    let calls = std::cell::Cell::new(0);
    installer.ensure(&dir, fake_install(&calls)).unwrap();
    installer.ensure(&dir, fake_install(&calls)).unwrap();
    assert_eq!(
        calls.get(),
        1,
        "le second appel retrouve le binaire installé"
    );
}

#[test]
fn ensure_signale_un_echec_puis_temporise_avant_de_reessayer_832() {
    let dir = temp_dir("cooldown");
    let installer = Installer::new(Duration::from_secs(600));
    let calls = std::cell::Cell::new(0);
    let err = installer
        .ensure(&dir, failing_install(&calls))
        .unwrap_err()
        .to_string();
    assert!(err.contains("réseau coupé"), "{err}");
    // immediate retry: cooled down, the install is not run again
    let err = installer
        .ensure(&dir, failing_install(&calls))
        .unwrap_err()
        .to_string();
    assert_eq!(calls.get(), 1, "pas de nouvelle tentative pendant le délai");
    assert!(err.contains("déjà tentée"), "{err}");
    // a fresh installer (process restart) tries again
    let fresh = Installer::new(Duration::from_secs(600));
    fresh.ensure(&dir, failing_install(&calls)).unwrap_err();
    assert_eq!(calls.get(), 2);
}

#[test]
fn ensure_ne_lance_qu_une_installation_a_la_fois_832() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};

    let dir = temp_dir("serial");
    let installer = Arc::new(Installer::new(Duration::from_secs(600)));
    let calls = Arc::new(AtomicUsize::new(0));
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (inside_tx, inside_rx) = mpsc::channel::<()>();

    // Thread A: the install blocks until the main thread releases it.
    let (ia, da, ca) = (installer.clone(), dir.clone(), calls.clone());
    let thread_a = std::thread::spawn(move || {
        ia.ensure(&da, |d| {
            ca.fetch_add(1, Ordering::SeqCst);
            inside_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            std::fs::create_dir_all(d.join("bin")).unwrap();
            std::fs::write(managed_path(d), b"x").unwrap();
            Ok(report())
        })
    });
    inside_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    // Thread B: waits for A, then finds the binary and does not install.
    let (ib, db, cb) = (installer.clone(), dir.clone(), calls.clone());
    let thread_b = std::thread::spawn(move || {
        ib.ensure(&db, |d| {
            cb.fetch_add(1, Ordering::SeqCst);
            std::fs::create_dir_all(d.join("bin")).unwrap();
            std::fs::write(managed_path(d), b"x").unwrap();
            Ok(report())
        })
    });

    release_tx.send(()).unwrap();
    assert!(thread_a.join().unwrap().is_ok());
    assert!(thread_b.join().unwrap().is_ok());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "une seule installation, même avec deux appelants concurrenents"
    );
}
