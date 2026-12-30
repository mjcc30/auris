use std::sync::Arc;

use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("auris-ytdlp-{tag}-{}", uuid::Uuid::new_v4()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    auris_core::to_hex(&sha2::Sha256::digest(bytes))
}

fn platform_asset() -> &'static str {
    asset_for_platform(std::env::consts::OS, std::env::consts::ARCH).unwrap()
}

/// A release of the fake GitHub: its tag and its downloadable files.
type Release = (&'static str, Vec<(&'static str, Vec<u8>)>);

/// A release holding `binary` and a `SHA2-256SUMS` announcing `summed`.
fn release(tag: &'static str, binary: &[u8], summed: &[u8]) -> Release {
    let asset = platform_asset();
    let sums = format!("{}  {asset}\n", sha256_hex(summed)).into_bytes();
    (tag, vec![(asset, binary.to_vec()), ("SHA2-256SUMS", sums)])
}

/// A GitHub on 127.0.0.1 whose API refuses (#1077). The next release of
/// `releases` becomes the latest one after each file served. Returns the
/// release pages' URL and the paths requested.
fn fake_github(releases: Vec<Release>) -> (String, Arc<Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Write};
    const PAGES: &str = "/yt-dlp/yt-dlp/releases";

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let url = format!("{base}{PAGES}");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    std::thread::spawn(move || {
        let mut served = 0;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(&stream).lines().map(|l| l.unwrap());
            let request = lines.next().unwrap_or_default();
            lines.take_while(|l| !l.is_empty()).for_each(drop);
            let (method, rest) = request.split_once(' ').unwrap_or_default();
            let path = rest.split(' ').next().unwrap_or_default();
            seen.lock().unwrap().push(path.to_string());

            let latest = releases.get(served.min(releases.len().saturating_sub(1)));
            let page = path.strip_prefix(PAGES).unwrap_or_default();
            let (mut status, mut location, mut body) = ("404 Not Found", None, &[][..]);
            if path.starts_with("/repos/") {
                status = "403 Forbidden";
            } else if page == "/latest" {
                status = "302 Found";
                location = Some(latest.map_or(url.clone(), |r| format!("{url}/tag/{}", r.0)));
            } else if let Some(file) = page.strip_prefix("/latest/download/") {
                status = "302 Found";
                location = latest.map(|r| format!("{url}/download/{}/{file}", r.0));
            } else if page.starts_with("/tag/") || page.is_empty() {
                status = "200 OK";
            } else if let Some((_, bytes)) = releases
                .iter()
                .flat_map(|r| {
                    r.1.iter()
                        .map(move |f| (format!("/download/{}/{}", r.0, f.0), &f.1))
                })
                .find(|(p, _)| p == page)
            {
                (status, body) = ("200 OK", bytes);
                served += 1;
            }
            let location = location.map_or(String::new(), |l| format!("Location: {l}\r\n"));
            let head = format!(
                "HTTP/1.1 {status}\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let body = if method == "HEAD" { &[][..] } else { body };
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    (format!("{base}{PAGES}"), requests)
}

/// The install is refused with `reason` in the message and writes nothing.
fn assert_refused(tag: &str, releases: Vec<Release>, reason: &str) {
    let dir = temp_dir(tag);
    let (url, _) = fake_github(releases);
    let err = install_from(&dir, &url).unwrap_err().to_string();
    assert!(err.contains(reason), "{err}");
    assert!(!managed_path(&dir).exists(), "nothing is written");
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
fn installs_when_the_api_refuses_1077() {
    let dir = temp_dir("ok");
    let binary: &[u8] = b"fake yt-dlp binary";
    let (url, requests) = fake_github(vec![release("2026.01.01", binary, binary)]);
    let report = install_from(&dir, &url).unwrap();
    assert_eq!(report.release, "2026.01.01");
    assert_eq!(report.asset, platform_asset());
    assert_eq!(std::fs::read(managed_path(&dir)).unwrap(), binary);
    let tmp = dir
        .join("bin")
        .join(format!(".{}.tmp", bin_name(std::env::consts::OS)));
    assert!(!tmp.exists(), "no temporary file left");
    let requests = requests.lock().unwrap();
    assert!(!requests.iter().any(|p| p.starts_with("/repos/")));
}

#[test]
fn takes_both_files_from_one_release_1077() {
    // a new release appears right after the first file is served
    let dir = temp_dir("moving");
    let (url, _) = fake_github(vec![
        release("2026.01.01", b"old yt-dlp", b"old yt-dlp"),
        release("2026.02.02", b"new yt-dlp", b"new yt-dlp"),
    ]);
    let report = install_from(&dir, &url).unwrap();
    assert_eq!(report.release, "2026.01.01");
    assert_eq!(std::fs::read(managed_path(&dir)).unwrap(), b"old yt-dlp");
}

#[test]
fn refuses_a_wrong_checksum_1077() {
    let releases = vec![release("2026.01.01", b"fake yt-dlp", b"something else")];
    assert_refused("corrupt", releases, "sha256");
}

#[test]
fn refuses_a_release_without_the_checksum_1077() {
    let asset = platform_asset();
    let sums = format!("{}  other-asset\n", sha256_hex(b"x")).into_bytes();
    let unlisted = vec![(asset, b"x".to_vec()), ("SHA2-256SUMS", sums)];
    assert_refused("unlisted", vec![("2026.01.01", unlisted)], "SHA2-256SUMS");
    let no_sums = vec![(asset, b"x".to_vec())];
    assert_refused("nosums", vec![("2026.01.01", no_sums)], "404");
}

#[test]
fn refuses_when_no_release_is_announced_1077() {
    assert_refused("noversion", Vec::new(), "version");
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
    use std::sync::mpsc;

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
