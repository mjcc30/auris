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
use tokio::task::JoinHandle;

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

/// Opens `count` files, then starts one 1 MB read on each.
async fn start_big_reads(
    http: &Arc<HttpSource>,
    url: &str,
    count: usize,
) -> Vec<JoinHandle<std::io::Result<usize>>> {
    let (http, url) = (http.clone(), url.to_string());
    let files = tokio::task::spawn_blocking(move || {
        (0..count)
            .map(|_| http.open_url(&url).unwrap())
            .collect::<Vec<_>>()
    })
    .await
    .unwrap();
    files
        .into_iter()
        .map(|mut f| tokio::task::spawn_blocking(move || f.read(&mut [0u8; 16])))
        .collect()
}

/// Waits until the server holds `count` more 1 MB requests.
async fn held(server: &Server, count: u32) {
    tokio::time::timeout(GIVE_UP, server.received.acquire_many(count))
        .await
        .expect("the 1 MB requests reach the server")
        .unwrap()
        .forget();
}

#[tokio::test(flavor = "multi_thread")] // open_url and read are blocking (dedicated worker)
async fn a_held_block_does_not_delay_a_concurrent_small_read() {
    let server = Server::new(true);
    let url = format!("http://{}/file", spawn_server(server.clone()).await);
    let http = Arc::new(http());

    let big = start_big_reads(&http, &url, 1).await;
    held(&server, 1).await;

    let small = tokio::task::spawn_blocking(move || {
        let mut tail = http.open_url(&url)?;
        tail.seek(SeekFrom::End(-160))?;
        tail.read_exact(&mut [0u8; 160])
            .map_err(|e| AurisError::other(e.to_string()))
    });
    let small = tokio::time::timeout(GIVE_UP, small).await;
    let big_still_held = !big[0].is_finished();
    server.release.add_permits(1);

    small
        .expect("the small read waits behind the held block")
        .unwrap()
        .unwrap();
    assert!(big_still_held);
}

/// The worker's limit (`MAX_IN_FLIGHT` in `http.rs`): one more read waits.
#[tokio::test(flavor = "multi_thread")]
async fn requests_beyond_the_limit_wait_for_a_free_slot() {
    const LIMIT: usize = 16;
    let server = Server::new(true);
    let url = format!("http://{}/file", spawn_server(server.clone()).await);
    let http = Arc::new(http());

    let reads = start_big_reads(&http, &url, LIMIT + 1).await;
    held(&server, LIMIT as u32).await;
    // Proving an absence takes a wait: an unbounded worker sends it at once.
    let extra = tokio::time::timeout(Duration::from_millis(500), server.received.acquire()).await;
    let one_too_many = extra.is_ok();
    drop(extra);
    server.release.add_permits(1);

    assert!(!one_too_many, "more than {LIMIT} requests in flight");
    for read in reads {
        assert_eq!(read.await.unwrap().unwrap(), 16, "waits, then succeeds");
    }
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
