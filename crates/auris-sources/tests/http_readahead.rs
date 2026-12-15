//! #663: remote FLACs (archive.org) skipped because `HttpFile` threw its 1 MB
//! read-ahead away after every read: each 64 kB read of the stream cache sent
//! a new 1 MB Range request (~64 kB/s, a FLAC needs ~131 kB/s), and one
//! request cut by the server killed the whole track.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use auris_core::{Source, SourceKind};
use auris_sources::http::HttpSource;

const SIZE: usize = 3 * 1024 * 1024 + 123;

fn body() -> Arc<Vec<u8>> {
    Arc::new((0..SIZE).map(|i| (i % 251) as u8).collect())
}

/// Range server: counts requests; when `cut_once` is set, the first request
/// past offset 0 is cut in the middle of its body (connection dropped).
async fn spawn_range_server(
    data: Arc<Vec<u8>>,
    requests: Arc<AtomicUsize>,
    cut_once: Arc<AtomicBool>,
) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut sock, _)) = listener.accept().await {
            let (data, requests, cut_once) = (data.clone(), requests.clone(), cut_once.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                requests.fetch_add(1, Ordering::SeqCst);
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
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{SIZE}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                if start > 0 && cut_once.swap(false, Ordering::SeqCst) {
                    let _ = sock.write_all(&part[..part.len() / 2]).await;
                    return; // dropped mid-body, as archive.org sometimes does
                }
                let _ = sock.write_all(part).await;
            });
        }
    });
    addr
}

fn source(base: &str) -> Source {
    Source {
        id: "http-readahead".into(),
        name: "Archive".into(),
        kind: SourceKind::Http {
            base_url: Some(base.to_string()),
        },
        enabled: true,
    }
}

/// Reads the whole file the way the stream cache does: 64 kB at a time.
fn read_in_64k(http: &HttpSource, url: &str) -> std::io::Result<Vec<u8>> {
    let mut f = http.open_url(url).map_err(std::io::Error::other)?;
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut chunk)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

#[tokio::test(flavor = "multi_thread")] // open_url and read are blocking (dedicated worker)
async fn sequential_reads_reuse_the_read_ahead() {
    let data = body();
    let requests = Arc::new(AtomicUsize::new(0));
    let addr = spawn_range_server(
        data.clone(),
        requests.clone(),
        Arc::new(AtomicBool::new(false)),
    )
    .await;
    let base = format!("http://{addr}");
    let url = format!("{base}/ride.flac");

    let got = tokio::task::spawn_blocking(move || {
        let http = HttpSource::new(source(&base)).unwrap();
        read_in_64k(&http, &url)
    })
    .await
    .unwrap()
    .unwrap();

    assert_eq!(got.len(), SIZE);
    assert!(got == *data, "bytes must match the served file");
    // 1 probe (Range 0-0) + 4 chunks of 1 MB; it used to be 1 + 49 (one per 64 kB read).
    assert_eq!(requests.load(Ordering::SeqCst), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_range_request_is_retried() {
    let data = body();
    let requests = Arc::new(AtomicUsize::new(0));
    let addr = spawn_range_server(
        data.clone(),
        requests.clone(),
        Arc::new(AtomicBool::new(true)),
    )
    .await;
    let base = format!("http://{addr}");
    let url = format!("{base}/ride.flac");

    let got = tokio::task::spawn_blocking(move || {
        let http = HttpSource::new(source(&base)).unwrap();
        read_in_64k(&http, &url)
    })
    .await
    .unwrap()
    .expect("one cut request must not end the track");

    assert!(got == *data, "the retried chunk must give the right bytes");
    // 5 as above, plus the retry of the cut chunk.
    assert_eq!(requests.load(Ordering::SeqCst), 6);
}
