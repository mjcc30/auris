//! #1039: a link can be private (address of the listener, signature,
//! password). When a read fails, neither the error nor the log may hold it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, LazyLock, Mutex};

use auris_core::{Source, SourceKind};
use auris_sources::SourcesManager;

const SIZE: usize = 100_000;
/// The query of the links asked for, and the one the server redirects to.
const ASKED: &str = "?ip=198.51.100.7&sig=SECRETMARK";
const REDIRECTED: &str = "?ip=198.51.100.7&sig=OTHERMARK";
const PRIVATE: [&str; 4] = ["SECRETMARK", "OTHERMARK", "198.51.100.7", "PASSMARK"];

/// Everything logged by this process: the workers log from their own thread.
static LOG: LazyLock<Arc<Mutex<Vec<u8>>>> = LazyLock::new(|| {
    let log = Arc::new(Mutex::new(Vec::new()));
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_env_filter("debug")
        .with_writer(move || Writer(writer.clone()))
        .init();
    log
});

struct Writer(Arc<Mutex<Vec<u8>>>);

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn answer(mut sock: TcpStream) {
    let mut buf = [0u8; 8192];
    let n = sock.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
    let target = req.split_whitespace().nth(1).unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let (start, end) = req
        .lines()
        .find_map(|l| l.strip_prefix("range: bytes="))
        .and_then(|r| r.trim().split_once('-'))
        .map(|(a, b)| (a.parse().unwrap(), b.parse::<usize>().unwrap()))
        .unwrap_or((0, SIZE - 1));
    let (head, sent) = if let Some(to) = path.strip_prefix("/to") {
        (
            format!("302 Found\r\nLocation: {to}{REDIRECTED}\r\nContent-Length: 0"),
            0,
        )
    } else if path.starts_with("/403") || (path.starts_with("/late") && end > 0) {
        ("403 Forbidden\r\nContent-Length: 0".to_string(), 0)
    } else if path.starts_with("/500") {
        ("500 Oops\r\nContent-Length: 0".to_string(), 0)
    } else if path.starts_with("/xml") {
        ("200 OK\r\nContent-Length: 0".to_string(), 0)
    } else {
        let len = end - start + 1;
        (
            format!(
                "206 Partial Content\r\nContent-Length: {len}\r\nContent-Range: bytes {start}-{end}/{SIZE}"
            ),
            // `/cut` closes in the middle of the body
            if len > 1 { len / 2 } else { len },
        )
    };
    let _ = sock.write_all(format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes());
    let _ = sock.write_all(&vec![0; sent]);
}

/// Address of a server that fails in the way its path says.
fn failing_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            std::thread::spawn(move || answer(sock));
        }
    });
    addr.to_string()
}

/// Address where nobody listens.
fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

fn assert_public(what: &str, text: &str) {
    for mark in PRIVATE {
        assert!(!text.contains(mark), "{what} holds {mark}: {text}");
    }
}

/// What the log says of `path`, once checked.
fn public_log(path: &str) -> String {
    let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
    let lines: Vec<&str> = log.lines().filter(|l| l.contains(path)).collect();
    assert_public("the log", &log);
    lines.join("\n")
}

/// Opens and reads `uri`, which must fail.
async fn error_of(uri: &str) -> String {
    LazyLock::force(&LOG);
    let manager = SourcesManager::new(vec![]).unwrap();
    match manager.open_uri(uri).await {
        Err(e) => e.to_string(),
        Ok(mut file) => {
            let read = tokio::task::spawn_blocking(move || file.read_to_end(&mut Vec::new()));
            read.await.unwrap().unwrap_err().to_string()
        }
    }
}

#[tokio::test]
async fn a_failed_open_keeps_the_link_private() {
    let (server, closed) = (failing_server(), closed_port());
    for (host, path, why) in [
        (&server, "/403-open", "HTTP 403"),
        (&server, "/500-open", "HTTP 500"),
        (&server, "/to/403-moved", "HTTP 403"),
        (&closed, "/refused", "error sending request"),
    ] {
        let e = error_of(&format!("http://bob:PASSMARK@{host}{path}{ASKED}")).await;
        assert_public(path, &e);
        // what helps to diagnose stays
        assert!(e.contains(&format!("http://{host}{path}")), "{e}");
        assert!(e.contains(why), "{e}");
    }
}

#[tokio::test]
async fn a_failed_read_keeps_the_link_private() {
    let server = failing_server();
    for (path, logged, why) in [
        ("/cut-read", "/cut-read", "body http"),
        ("/to/cut-moved", "/cut-moved", "body http"),
        ("/late-read", "", "HTTP 403 Forbidden pour offset 0"),
        ("/to/late-moved", "/late-moved", "HTTP 403"),
    ] {
        let e = error_of(&format!("http://{server}{path}{ASKED}")).await;
        assert_public(path, &e);
        assert!(e.contains(&format!("http://{server}/")), "{e}");
        assert!(e.contains(why), "{e}");
        if !logged.is_empty() {
            let log = public_log(logged);
            assert!(log.contains(&format!("http://{server}{logged}")), "{log}");
        }
    }
}

#[tokio::test]
async fn a_failed_radio_or_playlist_keeps_the_link_private() {
    let (server, closed) = (failing_server(), closed_port());
    let manager = SourcesManager::new(vec![]).unwrap();
    for (host, path) in [
        (&server, "/403-live.m3u"),
        (&server, "/to/500-live.m3u"),
        (&closed, "/refused-live.m3u"),
    ] {
        let url = format!("http://bob:PASSMARK@{host}{path}{ASKED}");
        let live = url.clone();
        let live = tokio::task::spawn_blocking(move || auris_sources::open_live(&live).err());
        let live = live.await.unwrap().unwrap().to_string();
        let playlist = manager.browse(&url).await.unwrap_err().to_string();
        for e in [live, playlist] {
            assert_public(path, &e);
            assert!(e.contains(&format!("http://{host}{path}")), "{e}");
        }
    }
}

#[tokio::test]
async fn a_radio_cut_while_it_plays_keeps_its_link_private() {
    let host = failing_server();
    let url = format!("http://bob:PASSMARK@{host}/cut-live{ASKED}");
    let read = tokio::task::spawn_blocking(move || {
        let mut live = auris_sources::open_live(&url).unwrap();
        live.read_to_end(&mut Vec::new()).unwrap_err().to_string()
    });
    let e = read.await.unwrap();
    assert_public("the error", &e);
    assert!(e.contains(&format!("http://{host}/cut-live")), "{e}");
}

/// Sources of the user: a plain web one and a UPnP server.
#[tokio::test]
async fn a_link_not_found_in_a_source_is_kept_private() {
    LazyLock::force(&LOG);
    let host = failing_server();
    let source = |id: &str, kind| Source {
        id: id.into(),
        name: id.into(),
        kind,
        enabled: true,
    };
    let manager = SourcesManager::new(vec![
        source("web", SourceKind::Http { base_url: None }),
        source(
            "nas",
            SourceKind::Upnp {
                url: format!("http://{host}/xml{ASKED}"),
            },
        ),
    ])
    .unwrap();
    let link = format!("src://web/http://bob:PASSMARK@{host}/gone.zip{ASKED}");
    let shown = format!("src://web/http://{host}/gone.zip");
    let stat = manager.stat(&link).await.unwrap_err();
    let extract = manager.extract_archive(&link, Arc::new(|_, _| ())).await;
    let upnp = manager.browse("src://nas/").await.unwrap_err();
    for (e, shown) in [
        (stat, shown.clone()),
        (extract.err().unwrap(), shown),
        (upnp, format!("http://{host}/xml: pas de ContentDirectory")),
    ] {
        let e = e.to_string();
        assert_public("the error", &e);
        assert!(e.contains(&shown), "no {shown} in: {e}");
    }
    let refused = auris_sources::spotify_match::remember_choice(&manager, &link, "x");
    assert_public("the error", &refused.unwrap_err().to_string());
}

/// The address of a source that cannot be loaded is logged at start.
#[test]
fn a_refused_radio_address_is_logged_without_its_query() {
    LazyLock::force(&LOG);
    let radio = |url: &str| Source::new_radio("Radio", url);
    let url = format!("ftp://bob:PASSMARK@h/refused-source{ASKED}");
    let e = SourcesManager::new(vec![radio(&url)]).err();
    assert_public("the error", &format!("{:?}", e.map(|e| e.to_string())));
    assert!(public_log("refused-source").contains("ftp://h/"));
    let e = auris_sources::resolve_uri(&url).unwrap_err().to_string();
    assert_public("the error", &e);
}
