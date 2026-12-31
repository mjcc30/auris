//! Live HTTP(S) streams (webradios): endless playback with ICY metadata
//! (`StreamTitle='...'`) extracted from the stream and published in a global registry.
//!
//! Unlike [`crate::http::HttpFile`] (a seekable file of known size),
//! a live stream has no `Content-Length`: it is read sequentially into a
//! shared buffer (background receive thread), and seeks are only allowed
//! within the window retained at the back of the buffer.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use auris_core::{AurisError, MutexExt, Result, contain};

/// Global registry URL -> current ICY title (`StreamTitle`).
static RADIO_TITLES: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Current ICY title of a radio (None if no metadata received).
pub fn radio_title(url: &str) -> Option<String> {
    RADIO_TITLES.lock_or_recover().get(url).cloned()
}

fn set_radio_title(url: &str, title: Option<String>) {
    let mut m = RADIO_TITLES.lock_or_recover();
    match title {
        Some(t) if !t.is_empty() => {
            m.insert(url.to_string(), t);
        }
        _ => {
            m.remove(url);
        }
    }
}

/// Extracts `StreamTitle` from an ICY metadata block (`StreamTitle='...';`).
pub fn parse_stream_title(meta: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(meta);
    let start = s.find("StreamTitle='")? + "StreamTitle='".len();
    let rest = s[start..].trim_end_matches('\0');
    // ICY does not escape quotes: only `';` ends the title, not an apostrophe in it.
    let title = match rest.split_once("';") {
        Some((title, _)) => title,
        None => rest.strip_suffix('\'').unwrap_or(rest),
    };
    let title = title.trim().to_string();
    if title.is_empty() { None } else { Some(title) }
}

/// Pure ICY state machine (testable without network): splits a raw stream into
/// audio bytes + metadata blocks according to the `icy-metaint` interval.
pub struct IcyParser {
    metaint: Option<usize>,
    /// audio bytes remaining before the next metadata block
    countdown: usize,
    meta: Option<Vec<u8>>,
    meta_need: usize,
}

impl IcyParser {
    pub fn new(metaint: Option<usize>) -> Self {
        let metaint = metaint.filter(|&m| m > 0);
        IcyParser {
            countdown: metaint.unwrap_or(0),
            metaint,
            meta: None,
            meta_need: 0,
        }
    }

    /// Consumes a raw chunk of the stream; appends audio to `out` and returns the
    /// last `StreamTitle` received in this chunk.
    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) -> Option<String> {
        let mut last = None;
        self.push_segments(
            data,
            &mut |a: &[u8]| out.extend_from_slice(a),
            &mut |t: String| last = Some(t),
        );
        last
    }

    /// Event-driven variant of [`IcyParser::push`]: `on_audio` receives the audio
    /// ranges in order and `on_title` each `StreamTitle` as soon as
    /// its block is complete — allows attributing each audio byte to the right
    /// track (radio recording #101).
    pub fn push_segments(
        &mut self,
        data: &[u8],
        mut on_audio: impl FnMut(&[u8]),
        mut on_title: impl FnMut(String),
    ) {
        let mut i = 0;
        while i < data.len() {
            match self.metaint {
                None => {
                    on_audio(&data[i..]);
                    break;
                }
                Some(mi) => {
                    if self.meta.is_some() {
                        // inside a metadata block
                        let need = self.meta_need.min(data.len() - i);
                        let m = self.meta.as_mut().unwrap();
                        m.extend_from_slice(&data[i..i + need]);
                        self.meta_need -= need;
                        i += need;
                        if self.meta_need == 0 {
                            let block = self.meta.take().unwrap();
                            if let Some(t) = parse_stream_title(&block) {
                                on_title(t);
                            }
                            self.countdown = mi;
                        }
                    } else if self.countdown == 0 {
                        // length byte (multiple of 16), 0 = no meta
                        let len = (data[i] as usize) * 16;
                        i += 1;
                        if len == 0 {
                            self.countdown = mi;
                        } else {
                            self.meta = Some(Vec::with_capacity(len));
                            self.meta_need = len;
                        }
                    } else {
                        let n = self.countdown.min(data.len() - i);
                        on_audio(&data[i..i + n]);
                        self.countdown -= n;
                        i += n;
                    }
                }
            }
        }
    }
}

/// Buffer shared between the receive thread and the reader.
struct Shared {
    /// audio bytes available, starting at absolute offset `base`
    data: Vec<u8>,
    base: u64,
    eof: bool,
    err: Option<String>,
}

struct Inner {
    shared: Mutex<Shared>,
    cond: Condvar,
    closed: AtomicBool,
}

/// Max buffer kept in memory; beyond that we advance `base` (sliding window).
const CAP: usize = 48 * 1024 * 1024;
const KEEP: usize = 32 * 1024 * 1024;

/// Ring shared producer → consumer, reused by live HTTP streams
/// (webradios) and by line-in capture (#75). The producer pushes bytes,
/// the reader reads via [`LiveStream`].
#[derive(Clone)]
pub struct LiveRing {
    inner: std::sync::Arc<Inner>,
}

impl LiveRing {
    pub fn new() -> Self {
        LiveRing {
            inner: std::sync::Arc::new(Inner {
                shared: Mutex::new(Shared {
                    data: Vec::new(),
                    base: 0,
                    eof: false,
                    err: None,
                }),
                cond: Condvar::new(),
                closed: AtomicBool::new(false),
            }),
        }
    }

    /// Appends audio bytes at the end of the buffer (trims if needed).
    pub fn push(&self, data: &[u8]) {
        let mut sh = self.inner.shared.lock_or_recover();
        sh.data.extend_from_slice(data);
        if sh.data.len() > CAP {
            let drop_n = sh.data.len() - KEEP;
            sh.data.drain(..drop_n);
            sh.base += drop_n as u64;
        }
        drop(sh);
        self.inner.cond.notify_all();
    }

    /// Signals end of stream (with optional error) and wakes the reader.
    pub fn finish(&self, err: Option<String>) {
        {
            let mut sh = self.inner.shared.lock_or_recover();
            sh.err = err;
            sh.eof = true;
        }
        self.inner.cond.notify_all();
    }

    /// The reader has been dropped: the producer may stop.
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        self.inner.cond.notify_all();
    }

    /// Reader (Read + Seek) on this ring, tagged `tag` for error messages.
    pub fn stream(&self, tag: &str) -> LiveStream {
        LiveStream {
            ring: self.clone(),
            url: tag.to_string(),
            pos: 0,
        }
    }
}

impl Default for LiveRing {
    fn default() -> Self {
        Self::new()
    }
}

/// Live stream seekable within the retained window (Read + Seek + Send + Sync).
pub struct LiveStream {
    ring: LiveRing,
    url: String,
    pos: u64,
}

impl LiveStream {
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Read for LiveStream {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut sh = self.ring.inner.shared.lock_or_recover();
        loop {
            let avail_start = sh.base;
            let avail_end = sh.base + sh.data.len() as u64;
            if self.pos < avail_start {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "seek arrière hors de la fenêtre retenue (flux live)",
                ));
            }
            if self.pos < avail_end {
                let off = (self.pos - sh.base) as usize;
                let n = (avail_end - self.pos).min(out.len() as u64) as usize;
                out[..n].copy_from_slice(&sh.data[off..off + n]);
                self.pos += n as u64;
                return Ok(n);
            }
            if sh.eof {
                if let Some(e) = &sh.err {
                    return Err(std::io::Error::other(format!(
                        "flux live {}: {e}",
                        auris_core::public_link(&self.url)
                    )));
                }
                return Ok(0);
            }
            sh = self
                .ring
                .inner
                .cond
                .wait(sh)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Seek for LiveStream {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let sh = self.ring.inner.shared.lock_or_recover();
        let end = sh.base + sh.data.len() as u64;
        let target = match pos {
            SeekFrom::Start(p) => p as i128,
            // a live stream has no known end: « End » = current
            // buffered position (the decoder then probes a stream of unknown size)
            SeekFrom::End(o) => end as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        drop(sh);
        if target < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek négatif",
            ));
        }
        let target = target as u64;
        let sh = self.ring.inner.shared.lock_or_recover();
        if target < sh.base {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek arrière hors de la fenêtre retenue (flux live)",
            ));
        }
        self.pos = target;
        Ok(target)
    }
}

impl Drop for LiveStream {
    fn drop(&mut self) {
        self.ring.close();
        set_radio_title(&self.url, None);
    }
}

/// Opens a live HTTP(S) stream (webradio) with ICY negotiation.
///
/// Dedicated **blocking** client: callable from any thread, including
/// from inside a tokio runtime (engine worker) without a nested `block_on`
/// . The initial request is made here (immediate errors: DNS,
/// HTTP >= 400); body reading is handed off to a dedicated thread
/// (no global request timeout, a live stream never ends).
pub fn open_live(url: &str) -> Result<LiveStream> {
    let url = auris_core::check_fetch_url(url)?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .redirect(crate::redirect_policy())
        .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| AurisError::Network(format!("client live: {e}")))?;
    let resp = client
        .get(url)
        .header("Icy-MetaData", "1")
        .send()
        .map_err(|e| AurisError::Network(crate::get_error(url, e)))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(AurisError::Network(crate::status_error(url, status)));
    }
    let metaint = resp
        .headers()
        .get("icy-metaint")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    let ring = LiveRing::new();
    let inner2 = ring.clone();
    let url2 = url.to_string();
    std::thread::Builder::new()
        .name("auris-live".into())
        .spawn(move || {
            let mut parser = IcyParser::new(metaint);
            let mut resp = resp;
            let mut raw = [0u8; 16 * 1024];
            let end = contain(|| {
                while !inner2.is_closed() {
                    match resp.read(&mut raw) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut audio = Vec::with_capacity(n);
                            let title = parser.push(&raw[..n], &mut audio);
                            if let Some(t) = &title {
                                set_radio_title(&url2, Some(t.clone()));
                            }
                            inner2.push(&audio);
                        }
                        Err(e) => return Some(e.to_string()),
                    }
                }
                None
            });
            // the player waits for the next bytes: it must learn that none come
            inner2.finish(end.unwrap_or_else(|e| Some(e.to_string())));
            set_radio_title(&url2, None);
        })
        .map_err(|e| AurisError::other(format!("spawn thread live: {e}")))?;
    Ok(ring.stream(url))
}

/// Variant of [`open_live`] that runs in a dedicated thread: the blocking
/// reqwest client embeds a tokio runtime, which must not be created or
/// destroyed in an async context (panic « Cannot drop a runtime... ») — and
/// `SourcesManager::open_uri` does run inside the worker's runtime.
pub fn open_live_offthread(url: &str) -> Result<LiveStream> {
    let url = url.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("auris-live-open".into())
        .spawn(move || {
            let _ = tx.send(contain(|| open_live(&url)).unwrap_or_else(Err));
        })
        .map_err(|e| AurisError::other(format!("spawn open live: {e}")))?;
    rx.recv()
        .map_err(|_| AurisError::Network("thread open live mort".into()))?
}

#[cfg(test)]
mod poison_tests;
#[cfg(test)]
mod tests {
    use super::*;

    fn block(audio: &[u8], meta: &[u8], metaint: usize) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(audio);
        let mut m = meta.to_vec();
        while !m.len().is_multiple_of(16) {
            m.push(0);
        }
        v.push((m.len() / 16) as u8);
        v.extend_from_slice(&m);
        let _ = metaint;
        v
    }

    #[test]
    fn icy_sans_metaint_passe_tout() {
        let mut p = IcyParser::new(None);
        let mut out = Vec::new();
        let t = p.push(b"abcdef", &mut out);
        assert_eq!(out, b"abcdef");
        assert!(t.is_none());
    }

    #[test]
    fn icy_extrait_stream_title() {
        let metaint = 8;
        let mut p = IcyParser::new(Some(metaint));
        let meta = b"StreamTitle='Artiste - Titre';StreamUrl='';";
        let flux = block(b"12345678", meta, metaint);
        let mut out = Vec::new();
        let t = p.push(&flux, &mut out);
        assert_eq!(out, b"12345678");
        assert_eq!(t.as_deref(), Some("Artiste - Titre"));
    }

    #[test]
    fn icy_bloc_meta_nul_passe() {
        let metaint = 4;
        let mut p = IcyParser::new(Some(metaint));
        let mut flux = b"abcd".to_vec();
        flux.push(0); // empty meta block
        flux.extend_from_slice(b"efgh");
        let mut out = Vec::new();
        let t = p.push(&flux, &mut out);
        assert_eq!(out, b"abcdefgh");
        assert!(t.is_none());
    }

    #[test]
    fn icy_deux_blocs_consecutifs() {
        let metaint = 4;
        let mut p = IcyParser::new(Some(metaint));
        let mut flux = block(b"aaaa", b"StreamTitle='Un';", metaint);
        flux.extend_from_slice(&block(b"bbbb", b"StreamTitle='Deux';", metaint));
        let mut out = Vec::new();
        let t1 = p.push(&flux[..flux.len()], &mut out);
        assert_eq!(out, b"aaaabbbb");
        // the parser processed both blocks in the same push: last title
        assert_eq!(t1.as_deref(), Some("Deux"));
    }

    #[test]
    fn parse_stream_title_variantes() {
        assert_eq!(
            parse_stream_title(b"StreamTitle='Hello World';").as_deref(),
            Some("Hello World")
        );
        assert_eq!(parse_stream_title(b"StreamTitle='';"), None);
        assert_eq!(parse_stream_title(b"rien ici"), None);
        assert_eq!(
            parse_stream_title(b"StreamTitle='A';StreamUrl='http://x';").as_deref(),
            Some("A")
        );
    }

    #[test]
    fn registre_titre() {
        set_radio_title("http://x", Some("T".into()));
        assert_eq!(radio_title("http://x").as_deref(), Some("T"));
        set_radio_title("http://x", None);
        assert_eq!(radio_title("http://x"), None);
    }

    #[test]
    fn open_live_refuse_non_http() {
        assert!(open_live("src://nas/x.mp3").is_err());
        assert!(open_live("ftp://x").is_err());
    }
}
