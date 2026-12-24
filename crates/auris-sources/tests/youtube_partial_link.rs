//! #1035: yt-dlp sometimes returns a link that YouTube serves only at its
//! start (206, then 403 beyond about 70 s of sound). A fake yt-dlp gives the
//! links of a local server, so the whole opening runs: extraction, link cache,
//! HTTP reader.

use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use auris_core::Source;
use auris_sources::{SeekRead, SourcesManager};

const SIZE: usize = 2_500_000;
/// First byte refused by the `/limited` link.
const LIMIT: usize = 1_135_622;
/// What the decoder reads first: the tags at the end of the file.
const TAIL: usize = 160;
const URI: &str = "src://yt/video/abc";

/// `AURIS_YTDLP` belongs to the whole process: one test at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// Answers one request. `/good` serves every range, `/limited` refuses what
/// goes past `LIMIT`, `/live` has no known size, `/whole` ignores `Range`.
fn answer(mut sock: TcpStream, starts: &Mutex<Vec<usize>>) {
    let mut buf = [0u8; 8192];
    let n = sock.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
    let (start, end) = req
        .lines()
        .find_map(|l| l.strip_prefix("range: bytes="))
        .and_then(|r| r.trim().split_once('-'))
        .map(|(a, b)| (a.parse().unwrap(), b.parse::<usize>().unwrap()))
        .unwrap_or((0, SIZE - 1));
    starts.lock().unwrap().push(start);
    let (head, data) = match path.as_str() {
        "/limited" if end >= LIMIT => {
            ("403 Forbidden\r\nContent-Length: 0".to_string(), Vec::new())
        }
        "/live" => ("200 OK\r\nicy-name: live".to_string(), vec![0; 4096]),
        "/whole" => (format!("200 OK\r\nContent-Length: {SIZE}"), body()),
        _ => (
            format!(
                "206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{SIZE}",
                end - start + 1
            ),
            body()[start..=end].to_vec(),
        ),
    };
    let head = format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n");
    let _ = sock.write_all(head.as_bytes());
    let _ = sock.write_all(&data);
}

/// A YouTube source whose yt-dlp gives the link `first`, then always `then`.
struct Setup {
    manager: SourcesManager,
    dir: PathBuf,
    /// First byte of each request the server received.
    starts: Arc<Mutex<Vec<usize>>>,
    _one_at_a_time: tokio::sync::MutexGuard<'static, ()>,
}

impl Setup {
    async fn new(first: &str, then: &str) -> Setup {
        let guard = ONE_AT_A_TIME.lock().await;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let starts = Arc::new(Mutex::new(Vec::new()));
        let seen = starts.clone();
        std::thread::spawn(move || {
            for sock in listener.incoming().flatten() {
                let seen = seen.clone();
                std::thread::spawn(move || answer(sock, &seen));
            }
        });

        let dir = std::env::temp_dir().join(format!("auris-partial-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (file, path) in [("first", first), ("then", then)] {
            let line = format!("140|m4a|http://{addr}{path}\n");
            std::fs::write(dir.join(file), line).unwrap();
        }
        // Edition 2024: `set_var` is unsafe; ONE_AT_A_TIME is held.
        unsafe { std::env::set_var("AURIS_YTDLP", write_fake_ytdlp(&dir)) };

        let source = r#"{"id":"yt","name":"YouTube","enabled":true,"kind":"youtube"}"#;
        let source: Source = serde_json::from_str(source).unwrap();
        Setup {
            manager: SourcesManager::new(vec![source]).unwrap(),
            dir,
            starts,
            _one_at_a_time: guard,
        }
    }

    async fn open(&self) -> auris_core::Result<Box<dyn SeekRead>> {
        self.manager.open_uri(URI).await
    }

    fn extractions(&self) -> usize {
        std::fs::read_to_string(self.dir.join("calls")).map_or(0, |s| s.lines().count())
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Counts its calls in `calls` and prints `first` once, then `then`.
#[cfg(windows)]
fn write_fake_ytdlp(dir: &std::path::Path) -> PathBuf {
    let script = dir.join("yt-dlp.bat");
    let text = "@echo off\r\necho x>>\"%~dp0calls\"\r\n\
                if exist \"%~dp0first\" (type \"%~dp0first\" & del \"%~dp0first\") \
                else (type \"%~dp0then\")\r\n";
    std::fs::write(&script, text).unwrap();
    script
}

#[cfg(unix)]
fn write_fake_ytdlp(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("yt-dlp.sh");
    let text = "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\necho x >> calls\n\
                if [ -f first ]; then cat first; rm first; else cat then; fi\n";
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[tokio::test]
async fn a_link_served_only_in_part_is_replaced_1035() {
    let yt = Setup::new("/limited", "/good").await;
    let mut file = yt.open().await.unwrap();
    let mut read = Vec::new();
    file.read_to_end(&mut read).unwrap();
    assert!(read == body(), "the whole file is read, past the limit");
    assert_eq!(yt.extractions(), 2);
}

#[tokio::test]
async fn a_second_partial_link_is_an_error_without_a_third_extraction_1035() {
    let yt = Setup::new("/limited", "/limited").await;
    let error = yt.open().await.err().expect("refused").to_string();
    assert!(error.contains("YouTube"), "{error}");
    assert!(error.contains("HTTP 403"), "{error}");
    // the link holds the public IP address: never shown
    assert!(!error.contains("http://"), "{error}");
    assert_eq!(yt.extractions(), 2);
}

#[tokio::test]
async fn a_good_link_is_resolved_once_and_its_end_read_once_1035() {
    let yt = Setup::new("/good", "/good").await;
    for _ in 0..2 {
        yt.starts.lock().unwrap().clear();
        let mut file = yt.open().await.unwrap();
        // as the decoder does
        let mut tail = [0; TAIL];
        file.seek(SeekFrom::End(-(TAIL as i64))).unwrap();
        file.read_exact(&mut tail).unwrap();
        assert_eq!(tail, body()[SIZE - TAIL..]);
        assert_eq!(*yt.starts.lock().unwrap(), [0, SIZE - TAIL]);
        let mut start = [0; 16];
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_exact(&mut start).unwrap();
        assert_eq!(start, body()[..16]);
    }
    assert_eq!(yt.extractions(), 1);
}

#[tokio::test]
async fn a_link_without_a_readable_end_opens_as_before_1035() {
    // unknown size (live), or a server that ignores `Range` (HLS manifest)
    for link in ["/live", "/whole"] {
        let yt = Setup::new(link, "/good").await;
        assert!(yt.open().await.is_ok(), "{link}");
        assert_eq!(yt.extractions(), 1, "{link}");
    }
}

#[tokio::test]
async fn a_cancelled_preparation_never_extracts_1035() {
    let yt = Setup::new("/limited", "/good").await;
    let cancelled = Arc::new(AtomicBool::new(true));
    assert!(yt.manager.prepare_uri(URI, cancelled).await.is_err());
    assert_eq!(yt.extractions(), 0);
}
