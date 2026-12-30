//! HTTP(S) source: direct URLs (webradios, DLNA servers) and playlists
//! m3u/m3u8. Ranged (Range) playback with read-ahead, via an async worker.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, MutexExt, Result, Source, contain_async, public_link};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::{SeekRead, SourceBackend, get_error, status_error};

mod playlist;
#[cfg(test)]
mod tests;
use playlist::fetch_text;
pub use playlist::{is_playlist_url, parse_m3u};

const CHUNK: u64 = 1024 * 1024; // read-ahead 1 MB
/// What `HttpFile::check_end` reads: the tags at the end of a file (ID3v1 and
/// APEv2), which the decoder asks for first.
const TAIL: u64 = 160;
/// Browser-like User-Agent: some CDNs (googlevideo/YouTube #316, cf. the ffmpeg
/// fallback in auris-player) reject the default reqwest UA.
pub(crate) const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Default headers sent on every HTTP request (browser UA, #316).
pub fn default_headers() -> reqwest::header::HeaderMap {
    let mut h = reqwest::header::HeaderMap::new();
    h.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_str(BROWSER_UA)
            .unwrap_or(reqwest::header::HeaderValue::from_static("auris")),
    );
    h
}
/// Caller-side timeout (reader thread): the reqwest client already has a
/// 30 s timeout, but if the worker is stuck/dead the `recv` must not
/// wait forever (otherwise the UI stays stuck on "playing").
const CALL_TIMEOUT: Duration = Duration::from_secs(45);
/// A ranged read is tried this many times: archive.org sometimes drops or
/// stalls one request, which used to end the whole track (#663).
const READ_ATTEMPTS: u32 = 3;
/// Per-attempt limit of a 1 MB ranged read, so the retries fit in `CALL_TIMEOUT`.
const READ_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(12);

/// Requests a worker (one per source) has in flight at once; the next ones wait
/// their turn, first come first served, within the caller's `CALL_TIMEOUT`.
/// A file has at most one request at a time (`read` blocks), so this is about
/// the files read at once. Measured on an archive.org FLAC (#687): the peak was
/// 2 (current track and its tail, or next one preloading), with no wait at 2 or
/// 16. At 1 the 160-byte tail read waited 1076 ms behind a 1 MB block (#682).
/// 16 leaves room for other readers and still caps a burst.
const MAX_IN_FLIGHT: usize = 16;

/// Receives a job's reply with a timeout (see `smb::CALL_TIMEOUT`).
fn recv_res<T>(rx: Receiver<Result<T>>) -> Result<T> {
    match rx.recv_timeout(CALL_TIMEOUT) {
        Ok(r) => r,
        Err(_) => Err(AurisError::Network(format!(
            "pas de réponse du worker HTTP depuis {} s (worker bloqué ou mort — serveur injoignable ?)",
            CALL_TIMEOUT.as_secs()
        ))),
    }
}

enum Job {
    Open {
        url: String,
        tx: SyncSender<Result<(u64, u64)>>,
    },
    ReadAt {
        handle: u64,
        offset: u64,
        len: u64,
        tx: SyncSender<Result<Vec<u8>>>,
    },
    Close {
        handle: u64,
    },
}

pub struct Worker {
    tx: UnboundedSender<Job>,
    _handle: JoinHandle<()>,
}

/// Requests that had to wait for a slot: how the limit test knows that the
/// extra one is parked, without sleeping.
#[cfg(test)]
static QUEUED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Takes a request slot, waiting for one when `MAX_IN_FLIGHT` are busy.
async fn slot(slots: &Semaphore) -> Option<SemaphorePermit<'_>> {
    if let Ok(permit) = slots.try_acquire() {
        return Some(permit);
    }
    tracing::debug!("http: {MAX_IN_FLIGHT} requêtes en vol, mise en attente");
    #[cfg(test)]
    QUEUED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    slots.acquire().await.ok() // never closed
}

impl Worker {
    fn spawn() -> Result<Worker> {
        let (tx, rx) = unbounded_channel::<Job>();
        let handle = std::thread::Builder::new()
            .name("auris-http".into())
            .spawn(move || run_worker(rx))
            .map_err(|e| AurisError::other(format!("spawn worker http: {e}")))?;
        Ok(Worker {
            tx,
            _handle: handle,
        })
    }

    fn open(&self, url: &str) -> Result<(u64, u64)> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::Open {
                url: url.to_string(),
                tx,
            })
            .map_err(|_| AurisError::Network("worker http mort".into()))?;
        recv_res(rx)
    }

    fn read_at(&self, handle: u64, offset: u64, len: u64) -> Result<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::ReadAt {
                handle,
                offset,
                len,
                tx,
            })
            .map_err(|_| AurisError::Network("worker http mort".into()))?;
        recv_res(rx)
    }

    fn close(&self, handle: u64) {
        let _ = self.tx.send(Job::Close { handle });
    }
}

/// A 200 answer to a Range request is only valid at offset 0 (the body is
/// then the whole file); beyond that the bytes would be shifted and the
/// decoder would read garbage ("skipping junk" — #318). 206 is always fine.
#[doc(hidden)]
pub fn range_status_ok(status: reqwest::StatusCode, offset: u64) -> bool {
    status == reqwest::StatusCode::PARTIAL_CONTENT
        || (status == reqwest::StatusCode::OK && offset == 0)
}

fn run_worker(mut rx: UnboundedReceiver<Job>) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("http: runtime: {e}");
            return;
        }
    };
    rt.block_on(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .default_headers(default_headers())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let urls = Urls::default();
        let slots = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
        let mut next_id: u64 = 1;
        // Each job is its own task, so a small read does not wait behind a
        // 1 MB block (#682). The queue must be async: a blocking `recv` on
        // this current_thread runtime would never let the tasks progress.
        while let Some(job) = rx.recv().await {
            let (client, urls, slots) = (client.clone(), urls.clone(), slots.clone());
            match job {
                Job::Open { url, tx } => {
                    let id = next_id;
                    next_id += 1;
                    tokio::spawn(async move {
                        let _slot = slot(&slots).await;
                        let res = contain_async(probe(&client, &url)).await;
                        let res = res.unwrap_or_else(Err).map(|(size, resolved)| {
                            let entry = Target {
                                origin: url,
                                resolved,
                            };
                            urls.lock_or_recover().insert(id, entry);
                            (id, size)
                        });
                        let _ = tx.send(res);
                    });
                }
                Job::ReadAt {
                    handle,
                    offset,
                    len,
                    tx,
                } => {
                    let target = urls.lock_or_recover().get(&handle).cloned();
                    tokio::spawn(async move {
                        let _slot = slot(&slots).await;
                        let read = async {
                            let unknown = || AurisError::Network("handle http inconnu".into());
                            read_range(&client, &target.ok_or_else(unknown)?, offset, len).await
                        };
                        let res = contain_async(read).await;
                        let res = res.unwrap_or_else(Err).map(|(bytes, resolved)| {
                            if let Some(t) = urls.lock_or_recover().get_mut(&handle) {
                                t.resolved = resolved;
                            }
                            bytes
                        });
                        let _ = tx.send(res);
                    });
                }
                Job::Close { handle } => drop(urls.lock_or_recover().remove(&handle)),
            }
        }
    });
}

/// A handle's URL as asked, and where its redirects led: ranged reads go
/// straight there instead of through the redirect each time (#682).
#[derive(Clone)]
struct Target {
    origin: String,
    resolved: String,
}

type Urls = Arc<Mutex<HashMap<u64, Target>>>;

/// One-byte GET of `url`: the file size (0 = live stream) and the URL after
/// redirects.
async fn probe(client: &reqwest::Client, url: &str) -> Result<(u64, String)> {
    let resp = client
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| AurisError::Network(get_error(url, e)))?;
    let status = resp.status();
    if !range_status_ok(status, 0) {
        return Err(AurisError::Network(status_error(url, status)));
    }
    let headers = resp.headers();
    let range_total = headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit('/').next()?.parse::<u64>().ok());
    let content_length = headers
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    // Live stream (webradio): ICY headers, or an unknown-size sentinel
    // in Content-Range (2^30-1, icecast convention), or no known
    // length at all. In that case we report size = 0 so that
    // `open_uri` switches to the live stream reader
    // (`crate::live`).
    let has_icy = headers.keys().any(|k| k.as_str().starts_with("icy-"));
    let live = has_icy
        || range_total == Some(1_073_741_823)
        || (range_total.is_none() && content_length.is_none());
    let size = if live {
        0
    } else {
        range_total.or(content_length).unwrap_or(0)
    };
    Ok((size, resp.url().to_string()))
}

/// Ranged GET of `len` bytes at `offset`, retried on a transport error (a
/// request cut or stalled mid-body, #663). A wrong status is not retried,
/// except on a redirect target (expired CDN URL): any failure there goes back
/// to the origin URL. Returns the bytes and the URL that served them.
async fn read_range(
    client: &reqwest::Client,
    target: &Target,
    offset: u64,
    len: u64,
) -> Result<(Vec<u8>, String)> {
    let mut url = target.resolved.as_str();
    let mut attempt = 1;
    loop {
        let link = public_link(url);
        let res = async {
            let resp = client
                .get(url)
                .header(
                    reqwest::header::RANGE,
                    format!("bytes={}-{}", offset, offset + len - 1),
                )
                .timeout(READ_ATTEMPT_TIMEOUT)
                .send()
                .await
                .map_err(|e| (true, get_error(url, e)))?;
            let status = resp.status();
            if !range_status_ok(status, offset) {
                return Err((
                    false,
                    format!("GET {link}: HTTP {status} pour offset {offset} (Range ignore)"),
                ));
            }
            let served = resp.url().to_string();
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| (true, format!("body {link}: {}", e.without_url())))?;
            Ok((bytes.to_vec(), served))
        }
        .await;
        match res {
            Ok(done) => return Ok(done),
            // Counted as an attempt, so the whole read still fits in `CALL_TIMEOUT`.
            Err((_, e)) if url != target.origin && attempt < READ_ATTEMPTS => {
                tracing::warn!("http: URL redirigée en échec, retour à l'origine: {e}");
                url = &target.origin;
                attempt += 1;
            }
            Err((true, e)) if attempt < READ_ATTEMPTS => {
                tracing::warn!(
                    "http: tentative {attempt}/{READ_ATTEMPTS} échouée, nouvel essai: {e}"
                );
                attempt += 1;
            }
            Err((_, e)) => return Err(AurisError::Network(e)),
        }
    }
}

/// Seekable HTTP file with 1 MB read-ahead.
pub struct HttpFile {
    worker: Arc<Worker>,
    handle: u64,
    url: String,
    size: u64,
    pos: u64,
    buf: Vec<u8>,
    buf_start: u64,
}

impl HttpFile {
    /// Known file size (0 = unknown, e.g. live stream).
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Origin URL of the stream (used by the ffmpeg fallback to probe/decode
    /// the URL directly instead of the pipe, e.g. HLS radio #245).
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Reads the end of the file: a server may serve its start and refuse the
    /// rest (#1035). Kept as the read-ahead, so the decoder, which starts
    /// there, sends no other request. Nothing to check when the size is unknown.
    pub(crate) fn check_end(&mut self) -> Result<()> {
        if self.size == 0 {
            return Ok(());
        }
        let start = self.size.saturating_sub(TAIL);
        self.buf = self.worker.read_at(self.handle, start, self.size - start)?;
        self.buf_start = start;
        Ok(())
    }

    fn fill(&mut self) -> std::io::Result<()> {
        if self.pos >= self.size {
            self.buf.clear();
            self.buf_start = self.pos;
            return Ok(());
        }
        let start = self.pos;
        // Inside the read-ahead: no request (#663 sent one per read).
        if start >= self.buf_start && start - self.buf_start < self.buf.len() as u64 {
            return Ok(());
        }
        let len = std::cmp::min(CHUNK, self.size.saturating_sub(start));
        let data = self
            .worker
            .read_at(self.handle, start, len)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        self.buf = data;
        self.buf_start = start;
        Ok(())
    }
}

impl Read for HttpFile {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        self.fill()?;
        let off = (self.pos - self.buf_start) as usize;
        let avail = self.buf.len().saturating_sub(off);
        if avail == 0 {
            return Ok(0);
        }
        let n = avail.min(out.len());
        out[..n].copy_from_slice(&self.buf[off..off + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpFile {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new = match pos {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(o) => self.size as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        self.pos = new.clamp(0, self.size as i128) as u64;
        Ok(self.pos)
    }
}

impl Drop for HttpFile {
    fn drop(&mut self) {
        self.worker.close(self.handle);
    }
}

pub struct HttpSource {
    source: Source,
    worker: Arc<Worker>,
}

impl HttpSource {
    pub fn new(source: Source) -> Result<Self> {
        Ok(HttpSource {
            source,
            worker: Arc::new(Worker::spawn()?),
        })
    }

    pub fn open_url(&self, url: &str) -> Result<HttpFile> {
        let (handle, size) = self.worker.open(url)?;
        Ok(HttpFile {
            worker: self.worker.clone(),
            handle,
            url: url.to_string(),
            size,
            pos: 0,
            buf: Vec::new(),
            buf_start: u64::MAX,
        })
    }

    /// Lists a URL: m3u/m3u8 playlist -> entries; otherwise a single entry.
    pub async fn list_url(&self, url: &str) -> Result<Vec<BrowseEntry>> {
        if !is_playlist_url(url) {
            return Ok(vec![BrowseEntry {
                name: url
                    .rsplit('/')
                    .next()
                    .unwrap_or(url)
                    .split('?')
                    .next()
                    .unwrap_or(url)
                    .to_string(),
                uri: url.to_string(),
                is_dir: false,
                size: None,
                format: None,
                is_audio: true,
                meta: None,
            }]);
        }
        let body = fetch_text(url).await?;
        let base_dir = url.rsplit_once('/').map(|(d, _)| d).unwrap_or(url);
        Ok(parse_m3u(&body, base_dir))
    }
}

#[async_trait]
impl SourceBackend for HttpSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        self.list_url(rel_path).await
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        Ok(Box::new(self.open_url(rel_path)?))
    }
}
