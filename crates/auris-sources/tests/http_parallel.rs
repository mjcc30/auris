//! #682: on a remote track the decoder reads the end of the file before playing.
//! That small read waited behind the 1 MB blocks of the download (one serial
//! HTTP worker), and every request went through the archive.org 302 again.

use std::io::{Read, Seek, SeekFrom};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use auris_core::{AurisError, Source, SourceKind};
use auris_sources::http::HttpSource;
use tokio::sync::Semaphore;

const SIZE: usize = 3 * 1024 * 1024;

/// Fail-safe only, so a broken worker fails instead of hanging. Shorter than the
/// 12 s per-attempt timeout, which would otherwise unblock a serial worker.
const GIVE_UP: Duration = Duration::from_secs(10);

struct Server {
    /// When set, 1 MB ranges are not answered before `release` has permits.
    hold_big: bool,
    /// One permit per held 1 MB request received.
    received: Semaphore,
    release: Semaphore,
    redirects: AtomicUsize,
    /// Targets `/cdn/<n>` with `n <= dead` answer 403 (expired CDN URL).
    dead: AtomicUsize,
}

impl Server {
    fn new(hold_big: bool) -> Arc<Server> {
        Arc::new(Server {
            hold_big,
            received: Semaphore::new(0),
            release: Semaphore::new(0),
            redirects: AtomicUsize::new(0),
            dead: AtomicUsize::new(0),
        })
    }
}

/// `/origin` redirects to `/cdn/<n>` (a new `n` each time); any other path
/// serves the file by ranges.
async fn spawn_server(server: Arc<Server>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let data: Arc<Vec<u8>> = Arc::new((0..SIZE).map(|i| (i % 251) as u8).collect());
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut sock, _)) = listener.accept().await {
            let (data, server) = (data.clone(), server.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let empty = |status: String| {
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                };
                if path == "/origin" {
                    let n = server.redirects.fetch_add(1, Ordering::SeqCst) + 1;
                    let head = empty(format!("302 Found\r\nLocation: /cdn/{n}"));
                    let _ = sock.write_all(head.as_bytes()).await;
                    return;
                }
                if let Some(n) = path.strip_prefix("/cdn/")
                    && n.parse::<usize>().unwrap_or(0) <= server.dead.load(Ordering::SeqCst)
                {
                    let _ = sock
                        .write_all(empty("403 Forbidden".into()).as_bytes())
                        .await;
                    return;
                }
                let (start, end) = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .and_then(|r| r.trim().split_once('-'))
                    .map(|(a, b)| {
                        let a: usize = a.parse().unwrap_or(0);
                        let b: usize = b.parse().unwrap_or(SIZE - 1);
                        (a, b.min(SIZE - 1))
                    })
                    .unwrap_or((0, SIZE - 1));
                let part = &data[start..=end];
                if server.hold_big && part.len() >= 1024 * 1024 {
                    server.received.add_permits(1);
                    let _ = server.release.acquire().await;
                }
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{SIZE}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(part).await;
            });
        }
    });
    addr
}

fn http() -> HttpSource {
    HttpSource::new(Source {
        id: "http-parallel".into(),
        name: "Archive".into(),
        kind: SourceKind::Http { base_url: None },
        enabled: true,
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")] // open_url and read are blocking (dedicated worker)
async fn a_held_block_does_not_delay_a_concurrent_small_read() {
    let server = Server::new(true);
    let url = format!("http://{}/file", spawn_server(server.clone()).await);
    let http = Arc::new(http());

    let (opener, big_url) = (http.clone(), url.clone());
    let big = tokio::task::spawn_blocking(move || {
        let mut f = opener.open_url(&big_url).unwrap();
        f.read(&mut [0u8; 16])
    });
    tokio::time::timeout(GIVE_UP, server.received.acquire())
        .await
        .expect("the 1 MB request reaches the server")
        .unwrap()
        .forget();

    let small = tokio::task::spawn_blocking(move || {
        let mut tail = http.open_url(&url)?;
        tail.seek(SeekFrom::End(-160))?;
        tail.read_exact(&mut [0u8; 160])
            .map_err(|e| AurisError::other(e.to_string()))
    });
    let small = tokio::time::timeout(GIVE_UP, small).await;
    let big_still_held = !big.is_finished();
    server.release.add_permits(1);

    small
        .expect("the small read waits behind the held block")
        .unwrap()
        .unwrap();
    assert!(big_still_held);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_redirect_is_followed_once_and_again_when_the_target_dies() {
    let server = Server::new(false);
    let url = format!("http://{}/origin", spawn_server(server.clone()).await);

    tokio::task::spawn_blocking(move || {
        let http = http();
        let mut f = http.open_url(&url).unwrap();
        let mut block = vec![0u8; 1024 * 1024];
        f.read_exact(&mut block).unwrap();
        f.read_exact(&mut block).unwrap();
        assert_eq!(server.redirects.load(Ordering::SeqCst), 1);
        assert_eq!(f.url(), url, "callers keep the origin URL");

        server.dead.store(1, Ordering::SeqCst);
        f.read_exact(&mut block)
            .expect("fallback to the origin URL");
        assert_eq!(block[0], ((2 * 1024 * 1024) % 251) as u8);
        assert_eq!(server.redirects.load(Ordering::SeqCst), 2);

        // the new target is remembered in turn
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_exact(&mut block).unwrap();
        assert_eq!(server.redirects.load(Ordering::SeqCst), 2);
    })
    .await
    .unwrap();
}
