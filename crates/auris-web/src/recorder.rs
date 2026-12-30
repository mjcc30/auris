//! Recording of web radios "old-school style" — #101.
//!
//! A dedicated connection is opened on the radio stream (playback
//! continues on its own connection, recording does not disturb it);
//! the ICY metadata is stripped from the stream and the audio is written to
//! files. On each `StreamTitle` change, the current file is
//! closed — named after the title — and the next one is opened: one track =
//! one file. Recordings land in
//! `<active local source>/Enregistrements radio/<radio name>/` and the
//! library is rescanned when recording stops.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use auris_core::{AurisError, MutexExt, public_link};
use auris_sources::live::IcyParser;
use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};

use crate::downloads::create_below;
use crate::{ApiError, ApiResult, AppState};

mod routes;
pub(crate) use routes::router;

/// Subfolder (in the local source) where recordings land.
pub const RECORD_SUBDIR: &str = "Enregistrements radio";

/// State exposed to the UI (`GET /api/radio/record/status`, start/stop responses).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordStatus {
    pub recording: bool,
    pub url: Option<String>,
    pub started_at: Option<i64>,
    pub elapsed_secs: u64,
    /// ICY `StreamTitle` of the track being recorded.
    pub current_title: Option<String>,
    pub bytes_written: u64,
    /// Names of finalized files (in `output_dir`).
    pub files: Vec<String>,
    pub output_dir: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Shared {
    current_title: Option<String>,
    bytes: u64,
    files: Vec<String>,
    dir: Option<String>,
    error: Option<String>,
}

struct Session {
    url: String,
    started_at: i64,
    output_dir: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    shared: Arc<Mutex<Shared>>,
}

/// Radio recording hub (#101): a single session at a time.
#[derive(Default)]
pub struct RecorderHub {
    inner: Mutex<Option<Session>>,
}

impl RecorderHub {
    pub fn new() -> Arc<Self> {
        Arc::new(RecorderHub {
            inner: Mutex::new(None),
        })
    }

    pub fn status(&self) -> RecordStatus {
        let inner = self.inner.lock_or_recover();
        match &*inner {
            None => RecordStatus {
                recording: false,
                url: None,
                started_at: None,
                elapsed_secs: 0,
                current_title: None,
                bytes_written: 0,
                files: Vec::new(),
                output_dir: None,
                error: None,
            },
            Some(s) => {
                let sh = s.shared.lock_or_recover();
                RecordStatus {
                    recording: true,
                    url: Some(s.url.clone()),
                    started_at: Some(s.started_at),
                    elapsed_secs: (chrono::Utc::now().timestamp() - s.started_at).max(0) as u64,
                    current_title: sh.current_title.clone(),
                    bytes_written: sh.bytes,
                    files: sh.files.clone(),
                    output_dir: sh.dir.clone().or(Some(s.output_dir.clone())),
                    error: sh.error.clone(),
                }
            }
        }
    }

    /// Starts recording the `url` stream below `folder`, a music source (dedicated
    /// thread, immediate return — the initial HTTP request happens in the thread).
    pub fn start(&self, url: &str, folder: &Path) -> Result<RecordStatus, AurisError> {
        if !auris_sources::is_http_uri(url) {
            return Err(AurisError::InvalidUri(public_link(url)));
        }
        let output_dir = &create_below(folder, RECORD_SUBDIR).map_err(AurisError::Storage)?;
        let mut inner = self.inner.lock_or_recover();
        if inner.is_some() {
            return Err(AurisError::Other(
                "un enregistrement est déjà en cours".into(),
            ));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(Shared::default()));
        let url2 = url.to_string();
        let dir2 = output_dir.to_path_buf();
        let stop2 = stop.clone();
        let shared2 = shared.clone();
        let handle = std::thread::Builder::new()
            .name("auris-recorder".into())
            .spawn(move || record_stream(&url2, &dir2, &stop2, &shared2))
            .map_err(|e| AurisError::other(format!("spawn recorder: {e}")))?;
        let started_at = chrono::Utc::now().timestamp();
        let output_dir_str = output_dir.to_string_lossy().to_string();
        inner.replace(Session {
            url: url.to_string(),
            started_at,
            output_dir: output_dir_str.clone(),
            stop,
            handle: Some(handle),
            shared,
        });
        drop(inner);
        Ok(self.status())
    }

    /// Stops the current recording and finalizes the last file.
    /// Blocking (joins the thread, ≤ read_timeout): call via
    /// `tokio::task::spawn_blocking`.
    pub fn stop(&self) -> Result<RecordStatus, AurisError> {
        let mut session = self
            .inner
            .lock_or_recover()
            .take()
            .ok_or_else(|| AurisError::Other("aucun enregistrement en cours".into()))?;
        session.stop.store(true, Ordering::SeqCst);
        if let Some(h) = session.handle.take() {
            // join with timeout: a dead stream without RST can block read()
            // indefinitely; the thread is then detached, it will stop at the
            // next block (stop flag) or at the TCP keepalive
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while !h.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
        let sh = session.shared.lock_or_recover();
        Ok(RecordStatus {
            recording: false,
            url: Some(session.url.clone()),
            started_at: Some(session.started_at),
            elapsed_secs: (chrono::Utc::now().timestamp() - session.started_at).max(0) as u64,
            current_title: sh.current_title.clone(),
            bytes_written: sh.bytes,
            files: sh.files.clone(),
            output_dir: sh.dir.clone().or(Some(session.output_dir.clone())),
            error: sh.error.clone(),
        })
    }
}

/// Segment file being written (temporary name, renamed at the end).
struct SegmentFile {
    path: PathBuf,
    file: Option<File>,
}

impl SegmentFile {
    fn create_temp(dir: &Path, ext: &str) -> Result<Self, AurisError> {
        let stamp = chrono::Utc::now().format("%Y-%m-%d_%H-%M-%S");
        let path = unique_path(dir, &format!("REC {stamp}"), ext);
        let f = File::create(&path)
            .map_err(|e| AurisError::other(format!("création {}: {e}", path.display())))?;
        Ok(SegmentFile {
            path,
            file: Some(f),
        })
    }
}

/// Recording loop: reads the stream, strips ICY, splits by title.
fn record_stream(url: &str, out_dir: &Path, stop: &AtomicBool, shared: &Arc<Mutex<Shared>>) {
    if let Err(e) = try_record_stream(url, out_dir, stop, shared) {
        shared.lock_or_recover().error = Some(e.to_string());
        tracing::warn!("enregistrement radio {}: {e}", public_link(url));
    }
}

fn try_record_stream(
    url: &str,
    out_dir: &Path,
    stop: &AtomicBool,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), AurisError> {
    let url = auris_core::check_fetch_url(url)?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .redirect(auris_sources::redirect_policy())
        // no global read timeout (a live stream never ends);
        // the TCP keepalive drops a dead stream without RST, and the flag
        // `stop` is re-read between two blocks -> effective stop at the next block
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| AurisError::Network(format!("client recorder: {e}")))?;
    let resp = client
        .get(url)
        .header("Icy-MetaData", "1")
        .send()
        .map_err(|e| AurisError::Network(auris_sources::get_error(url, e)))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(AurisError::Network(auris_sources::status_error(
            url, status,
        )));
    }
    let headers = resp.headers().clone();
    let ext = ext_from_content_type(headers.get("content-type").and_then(|v| v.to_str().ok()));
    let metaint = headers
        .get("icy-metaint")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    // subfolder per radio (icy-name header) if present
    let dir = match headers
        .get("icy-name")
        .and_then(|v| v.to_str().ok())
        .map(sanitize_filename)
    {
        Some(name) if !name.is_empty() => {
            create_below(out_dir, &name).map_err(AurisError::Storage)?
        }
        _ => out_dir.to_path_buf(),
    };
    shared.lock_or_recover().dir = Some(dir.to_string_lossy().to_string());

    let mut parser = IcyParser::new(metaint);
    let mut resp = resp;
    let mut segment_title: Option<String> = None;
    let mut segment = SegmentFile::create_temp(&dir, ext)?;
    let mut raw = [0u8; 16 * 1024];
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match resp.read(&mut raw) {
            Ok(0) => break,
            Ok(n) => {
                // events ordered (audio / title): each audio byte is
                // assigned to the right segment, even if a block contains both
                enum Ev {
                    Audio(Vec<u8>),
                    Title(String),
                }
                // RefCell: both callbacks push into the same journal
                let evs = std::cell::RefCell::new(Vec::new());
                parser.push_segments(
                    &raw[..n],
                    |a| evs.borrow_mut().push(Ev::Audio(a.to_vec())),
                    |t| evs.borrow_mut().push(Ev::Title(t)),
                );
                for ev in evs.into_inner() {
                    match ev {
                        Ev::Audio(a) => {
                            if !a.is_empty() {
                                if let Some(f) = segment.file.as_mut() {
                                    f.write_all(&a).map_err(|e| {
                                        AurisError::other(format!("écriture segment: {e}"))
                                    })?;
                                }
                                shared.lock_or_recover().bytes += a.len() as u64;
                            }
                        }
                        Ev::Title(t) => {
                            if segment_title.as_deref() != Some(t.as_str()) {
                                // new track: we close the current segment
                                finalize_segment(
                                    &mut segment,
                                    &dir,
                                    segment_title.take(),
                                    ext,
                                    shared,
                                );
                                segment_title = Some(t.clone());
                                shared.lock_or_recover().current_title = Some(t);
                                segment = SegmentFile::create_temp(&dir, ext)?;
                            }
                        }
                    }
                }
            }
            Err(e) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                return Err(AurisError::Network(format!(
                    "lecture flux {}: {e}",
                    public_link(url)
                )));
            }
        }
    }
    finalize_segment(&mut segment, &dir, segment_title, ext, shared);
    Ok(())
}

/// Closes the current segment: empty file -> deleted; otherwise renamed after
/// the track's `StreamTitle` (or kept as-is) and added to the list.
fn finalize_segment(
    segment: &mut SegmentFile,
    dir: &Path,
    title: Option<String>,
    ext: &str,
    shared: &Arc<Mutex<Shared>>,
) {
    let tmp = segment.path.clone();
    let size = segment
        .file
        .as_ref()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .unwrap_or(0);
    segment.file.take();
    if size == 0 {
        let _ = fs::remove_file(&tmp);
        return;
    }
    let stem = match &title {
        Some(t) => sanitize_filename(t),
        None => tmp
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "REC".into()),
    };
    // unique, but without counting the temporary file itself
    let mut final_path = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while final_path != tmp && final_path.exists() {
        final_path = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    if fs::rename(&tmp, &final_path).is_ok()
        && let Some(name) = final_path.file_name()
    {
        shared
            .lock_or_recover()
            .files
            .push(name.to_string_lossy().to_string());
    }
}

/// Cleans a `StreamTitle` to make a file name.
fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if (c as u32) < 32 => ' ',
            c => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches([' ', '.']).to_string();
    let mut s = if trimmed.is_empty() {
        "Sans titre".to_string()
    } else {
        trimmed
    };
    if s.chars().count() > 100 {
        s = s
            .chars()
            .take(100)
            .collect::<String>()
            .trim_end()
            .to_string();
    }
    s
}

/// Extension deduced from the stream's `Content-Type` (default mp3, the most common).
fn ext_from_content_type(ct: Option<&str>) -> &'static str {
    let ct = ct.unwrap_or("").to_ascii_lowercase();
    if ct.contains("mpeg") || ct.contains("mp3") {
        "mp3"
    } else if ct.contains("aac") {
        "aac"
    } else if ct.contains("ogg") {
        "ogg"
    } else if ct.contains("flac") {
        "flac"
    } else if ct.contains("wav") {
        "wav"
    } else if ct.contains("mp4") || ct.contains("m4a") {
        "m4a"
    } else if ct.contains("webm") {
        "webm"
    } else if ct.contains("aiff") {
        "aiff"
    } else {
        "mp3"
    }
}

/// Unique `dir/<stem>.<ext>` path (adds " (2)", " (3)"… if needed).
fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    candidate
}

/// Recording root = first active local source (+ subfolder).
fn local_record_root(s: &AppState) -> Option<PathBuf> {
    s.sources
        .list()
        .into_iter()
        .find(|src| src.enabled && matches!(src.kind, auris_core::SourceKind::Local { .. }))
        .and_then(|src| match src.kind {
            auris_core::SourceKind::Local { path } => Some(PathBuf::from(path)),
            _ => None,
        })
}

#[derive(Debug, Deserialize)]
pub struct StartBody {
    pub url: String,
}

/// `POST /api/radio/record/start` — starts recording a live stream.
pub async fn post_start(
    State(s): State<AppState>,
    Json(b): Json<StartBody>,
) -> ApiResult<Json<RecordStatus>> {
    let root = local_record_root(&s).ok_or_else(|| {
        AurisError::Other(
            "aucune source locale active : ajoutez un dossier musique dans Sources pour y enregistrer"
                .into(),
        )
    })?;
    auris_sources::folder_answers(&root).await?;
    let st = s.recorder.start(&b.url, &root)?;
    Ok(Json(st))
}

/// `POST /api/radio/record/stop` — stops and finalizes, then library rescan.
pub async fn post_stop(State(s): State<AppState>) -> ApiResult<Json<RecordStatus>> {
    let hub = s.recorder.clone();
    let st = tokio::task::spawn_blocking(move || hub.stop())
        .await
        .map_err(|e| AurisError::other(format!("join stop: {e}")))??;
    // recorded tracks must show up in the library
    let _ = s.library.scan_all();
    Ok(Json(st))
}

/// `GET /api/radio/record/status` — current state (UI polling).
pub async fn get_status(State(s): State<AppState>) -> Json<RecordStatus> {
    Json(s.recorder.status())
}

#[derive(Debug, Deserialize)]
pub struct DeleteFileQuery {
    pub uri: String,
}

/// Path (not yet canonicalized) of the recording file designated by `uri`,
/// from the `root` of the local/USB source. Refuses anything not strictly
/// under `<root>/Enregistrements radio/`: `..`, absolute paths, directories
/// (the path must designate a file).
fn recording_path_for(root: &Path, uri: &str) -> Result<PathBuf, AurisError> {
    let (_sid, rel) =
        auris_sources::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.to_string()))?;
    let rel = rel.trim_start_matches('/');
    let under = rel
        .strip_prefix(RECORD_SUBDIR)
        .and_then(|r| r.strip_prefix('/'))
        .filter(|r| !r.is_empty() && !r.ends_with('/'))
        .ok_or_else(|| {
            AurisError::InvalidUri(format!("hors du dossier « {RECORD_SUBDIR} » : {uri}"))
        })?;
    let mut p = root.join(RECORD_SUBDIR);
    for c in Path::new(under).components() {
        match c {
            std::path::Component::Normal(_) | std::path::Component::CurDir => p.push(c.as_os_str()),
            _ => return Err(AurisError::InvalidUri(uri.to_string())),
        }
    }
    Ok(p)
}

/// Path (not yet canonicalized) of the file designated by `uri` in a
/// local/USB source with root `root` (#208): any file under `<root>/` is
/// deletable. Refuses `..`, absolute paths and directories.
fn local_path_for(root: &Path, uri: &str) -> Result<PathBuf, AurisError> {
    let (_sid, rel) =
        auris_sources::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.to_string()))?;
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() || rel.ends_with('/') {
        return Err(AurisError::InvalidUri(format!(
            "l'URI doit désigner un fichier : {uri}"
        )));
    }
    let mut p = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            std::path::Component::Normal(_) | std::path::Component::CurDir => p.push(c.as_os_str()),
            _ => return Err(AurisError::InvalidUri(uri.to_string())),
        }
    }
    Ok(p)
}

/// `DELETE /api/browse/file?uri=...` — deletes a file from a local/USB source
/// (#208). Strict scoping: the canonical path must stay under the
/// canonicalized source root (blocks `..`, absolute paths and symlinks that
/// exit), and refuse if the current recording still writes into that folder.
/// Library rescan after deletion.
pub async fn delete_local_file(
    State(s): State<AppState>,
    Query(q): Query<DeleteFileQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let (sid, _rel) = auris_sources::parse_src_uri(&q.uri)
        .ok_or_else(|| AurisError::InvalidUri(q.uri.clone()))?;
    let src = s
        .sources
        .get(&sid)
        .ok_or_else(|| AurisError::SourceNotFound(sid.clone()))?;
    if !src.enabled {
        return Err(ApiError::from(AurisError::Other(format!(
            "source « {} » désactivée",
            src.name
        ))));
    }
    let root = match &src.kind {
        auris_core::SourceKind::Local { path } | auris_core::SourceKind::Usb { path } => {
            PathBuf::from(path)
        }
        _ => {
            return Err(ApiError::from(AurisError::Other(
                "seules les sources locales/USB sont supprimables".into(),
            )));
        }
    };
    let path = local_path_for(&root, &q.uri)?;
    auris_sources::folder_answers(&root).await?;
    let root_canon = root
        .canonicalize()
        .map_err(|e| AurisError::Storage(format!("racine de la source introuvable: {e}")))?;
    let canon = path
        .canonicalize()
        .map_err(|e| AurisError::Storage(format!("fichier introuvable: {e}")))?;
    if !canon.starts_with(&root_canon) || !canon.is_file() {
        return Err(ApiError::from(AurisError::InvalidUri(q.uri.clone())));
    }
    // Refusal if the current recording session writes into that folder.
    let st = s.recorder.status();
    if st.recording
        && st
            .output_dir
            .as_deref()
            .map(|d| canon.starts_with(Path::new(d)))
            .unwrap_or(false)
    {
        return Err(ApiError::from(AurisError::Other(
            "enregistrement en cours dans ce dossier : arrêtez-le d'abord".into(),
        )));
    }
    let name = canon
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    tokio::task::spawn_blocking(move || std::fs::remove_file(&canon))
        .await
        .map_err(|e| AurisError::other(format!("join remove_file: {e}")))?
        .map_err(|e| AurisError::Storage(format!("suppression de {name}: {e}")))?;
    let _ = s.library.scan_all();
    Ok(Json(serde_json::json!({ "removed": q.uri })))
}

/// `DELETE /api/radio/record/file?uri=...` — deletes a radio recording
/// (#184). Strict scoping: only a file under `Enregistrements radio/`
/// of an active local/USB source (double check via canonicalization,
/// outbound symlinks are refused), and refuse if the current recording still
/// writes into that folder. Library rescan after deletion.
pub async fn delete_file(
    State(s): State<AppState>,
    Query(q): Query<DeleteFileQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let (sid, _rel) = auris_sources::parse_src_uri(&q.uri)
        .ok_or_else(|| AurisError::InvalidUri(q.uri.clone()))?;
    let src = s
        .sources
        .get(&sid)
        .ok_or_else(|| AurisError::SourceNotFound(sid.clone()))?;
    if !src.enabled {
        return Err(ApiError::from(AurisError::Other(format!(
            "source « {} » désactivée",
            src.name
        ))));
    }
    let root = match &src.kind {
        auris_core::SourceKind::Local { path } | auris_core::SourceKind::Usb { path } => {
            PathBuf::from(path)
        }
        _ => {
            return Err(ApiError::from(AurisError::Other(
                "les enregistrements radio ne vivent que sur une source locale/USB".into(),
            )));
        }
    };
    let path = recording_path_for(&root, &q.uri)?;
    auris_sources::folder_answers(&root).await?;
    // Double check: the canonical path must stay under
    // <root>/<RECORD_SUBDIR> canonicalized (blocks symlinks and any escape).
    let rec_dir = root.join(RECORD_SUBDIR).canonicalize().map_err(|e| {
        AurisError::Storage(format!("dossier « {RECORD_SUBDIR} » introuvable: {e}"))
    })?;
    let canon = path
        .canonicalize()
        .map_err(|e| AurisError::Storage(format!("fichier introuvable: {e}")))?;
    if !canon.starts_with(&rec_dir) || !canon.is_file() {
        return Err(ApiError::from(AurisError::InvalidUri(q.uri.clone())));
    }
    // Refusal if the current recording session writes into that folder.
    let st = s.recorder.status();
    if st.recording
        && st
            .output_dir
            .as_deref()
            .map(|d| canon.starts_with(Path::new(d)))
            .unwrap_or(false)
    {
        return Err(ApiError::from(AurisError::Other(
            "enregistrement en cours dans ce dossier : arrêtez-le d'abord".into(),
        )));
    }
    let name = canon
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    tokio::task::spawn_blocking(move || std::fs::remove_file(&canon))
        .await
        .map_err(|e| AurisError::other(format!("join remove_file: {e}")))?
        .map_err(|e| AurisError::Storage(format!("suppression de {name}: {e}")))?;
    let _ = s.library.scan_all();
    Ok(Json(serde_json::json!({ "removed": q.uri })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;
    use std::net::TcpListener;

    #[test]
    fn local_path_scoping() {
        let root = Path::new("/data/musique");
        // any file under the root is OK (#208)
        let p = local_path_for(root, "src://abc/musique/a.mp3").unwrap();
        assert_eq!(p, root.join("musique").join("a.mp3"));
        let p = local_path_for(root, "src://abc/Enregistrements radio/FIP/a.mp3").unwrap();
        assert_eq!(p, root.join(RECORD_SUBDIR).join("FIP").join("a.mp3"));
        // percent-encoding decoded by parse_src_uri
        let p = local_path_for(root, "src://abc/musique/Morceau%20Un.flac").unwrap();
        assert_eq!(p, root.join("musique").join("Morceau Un.flac"));
        // refusal: root (directory), .., absolute path
        assert!(local_path_for(root, "src://abc/").is_err());
        assert!(local_path_for(root, "src://abc").is_err());
        assert!(local_path_for(root, "src://abc/../secret.txt").is_err());
        assert!(local_path_for(root, "src://abc/musique/").is_err());
    }

    #[test]
    fn recording_path_scoping() {
        let root = Path::new("/data/musique");
        // valid file under Enregistrements radio/
        let p = recording_path_for(
            root,
            "src://abc/Enregistrements radio/FIP/Artiste - Titre.mp3",
        )
        .unwrap();
        assert_eq!(
            p,
            root.join(RECORD_SUBDIR)
                .join("FIP")
                .join("Artiste - Titre.mp3")
        );
        // percent-encoding decoded by parse_src_uri
        let p = recording_path_for(root, "src://abc/Enregistrements%20radio/FIP/a.mp3").unwrap();
        assert_eq!(p, root.join(RECORD_SUBDIR).join("FIP").join("a.mp3"));
        // refusal: outside the recordings subfolder
        assert!(recording_path_for(root, "src://abc/musique/a.mp3").is_err());
        assert!(recording_path_for(root, "src://abc/Enregistrements radioX/a.mp3").is_err());
        // refusal: the subfolder itself (directory, not a file)
        assert!(recording_path_for(root, "src://abc/Enregistrements radio/").is_err());
        assert!(recording_path_for(root, "src://abc/Enregistrements radio").is_err());
        // refusal: escape via ..
        assert!(recording_path_for(root, "src://abc/Enregistrements radio/../secret.txt").is_err());
        assert!(
            recording_path_for(root, "src://abc/Enregistrements radio/../../etc/passwd").is_err()
        );
        // refusal: invalid URI
        assert!(recording_path_for(root, "http://example.com/x.mp3").is_err());
    }

    #[test]
    fn recording_path_canonique_dans_tempdir() {
        let tmp = std::env::temp_dir().join(format!("auris-rec-del-{}", std::process::id()));
        let rec = tmp.join(RECORD_SUBDIR).join("Radio Test");
        fs::create_dir_all(&rec).unwrap();
        let f = rec.join("titre.mp3");
        fs::write(&f, b"RIFF").unwrap();
        // OK: existing file under the canonicalized folder
        let root = tmp.clone();
        let p = recording_path_for(&root, "src://s/Enregistrements radio/Radio Test/titre.mp3")
            .unwrap();
        let rec_dir = root.join(RECORD_SUBDIR).canonicalize().unwrap();
        let canon = p.canonicalize().unwrap();
        assert!(canon.starts_with(&rec_dir));
        assert!(canon.is_file());
        // a non-existent path does not canonicalize -> refused at handler level
        let p2 = recording_path_for(
            &root,
            "src://s/Enregistrements radio/Radio Test/inexistant.mp3",
        )
        .unwrap();
        assert!(p2.canonicalize().is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sanitize_ok() {
        assert_eq!(sanitize_filename("Artiste - Titre"), "Artiste - Titre");
        assert_eq!(sanitize_filename("AC/DC: Live?"), "AC DC Live");
        assert_eq!(sanitize_filename("  ...  "), "Sans titre");
        assert_eq!(sanitize_filename(""), "Sans titre");
        let long = "x".repeat(200);
        assert!(sanitize_filename(&long).chars().count() <= 100);
    }

    #[test]
    fn ext_ok() {
        assert_eq!(ext_from_content_type(Some("audio/mpeg")), "mp3");
        assert_eq!(ext_from_content_type(Some("audio/aac")), "aac");
        assert_eq!(ext_from_content_type(Some("audio/ogg; codecs=opus")), "ogg");
        assert_eq!(ext_from_content_type(None), "mp3");
    }

    #[test]
    fn unique_ok() {
        let dir = std::env::temp_dir().join(format!("auris-rec-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let p1 = unique_path(&dir, "Morceau", "mp3");
        File::create(&p1).unwrap();
        let p2 = unique_path(&dir, "Morceau", "mp3");
        assert_ne!(p1, p2);
        assert!(p2.file_name().unwrap().to_string_lossy().contains("(2)"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_refuse_non_http_et_double() {
        let hub = RecorderHub::new();
        let dir = std::env::temp_dir().join(format!("auris-rec-test-{}", uuid::Uuid::new_v4()));
        assert!(hub.start("src://nas/x.mp3", &dir).is_err());
        // double start: we simulate an ongoing session via a bogus stream
        // (valid start but connection impossible -> thread dies quickly)
        let hub2 = RecorderHub::new();
        fs::create_dir_all(&dir).unwrap();
        let r = hub2.start("http://127.0.0.1:1/x", &dir);
        assert!(r.is_ok()); // the thread fails in the background, the session exists
        assert!(hub2.start("http://127.0.0.1:1/y", &dir).is_err()); // already in progress
        let st = hub2.stop().unwrap();
        assert!(!st.recording);
        assert!(st.error.is_some()); // connection refused
        let _ = fs::remove_dir_all(&dir);
    }

    /// Minimal HTTP server that sends a fake ICY stream (metaint = 16):
    /// 16 audio bytes, meta block "StreamTitle='A - B';", 16 audio bytes,
    /// meta block "StreamTitle='C - D';", 16 audio bytes, then end.
    fn spawn_fake_icy() -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut stream = stream;
            let mut req = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            // reads the headers until the empty line
            loop {
                line.clear();
                use std::io::BufRead;
                if req.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let meta = |t: &str| {
                let mut m = format!("StreamTitle='{t}';").into_bytes();
                while m.len() % 16 != 0 {
                    m.push(0);
                }
                m
            };
            let mut body = Vec::new();
            body.extend_from_slice(&[b'A'; 16]);
            let m1 = meta("A - B");
            body.push((m1.len() / 16) as u8);
            body.extend_from_slice(&m1);
            body.extend_from_slice(&[b'B'; 16]);
            let m2 = meta("C - D");
            body.push((m2.len() / 16) as u8);
            body.extend_from_slice(&m2);
            body.extend_from_slice(&[b'C'; 16]);
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-metaint: 16\r\nicy-name: TestRadio\r\nConnection: close\r\n\r\n";
            stream.write_all(resp.as_bytes()).unwrap();
            // sent in small chunks with pauses, so that each read() of the
            // recorder sees a single block (audio OR meta) at a time
            let mut i = 0;
            while i < body.len() {
                let end = (i + 16).min(body.len());
                stream.write_all(&body[i..end]).unwrap();
                stream.flush().unwrap();
                std::thread::sleep(Duration::from_millis(30));
                i = end;
            }
            // clean close: explicit FIN then we drain what the client
            // would still send, otherwise the kernel may send an RST (unread
            // data) and the client loses the end of the stream
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut sink = [0u8; 256];
            while let Ok(n) = stream.read(&mut sink) {
                if n == 0 {
                    break;
                }
            }
        });
        (format!("http://{addr}/flux"), h)
    }

    #[test]
    fn enregistre_et_decoupe_par_titre() {
        let (url, server) = spawn_fake_icy();
        let dir = std::env::temp_dir().join(format!("auris-rec-e2e-{}", uuid::Uuid::new_v4()));
        let hub = RecorderHub::new();
        fs::create_dir_all(&dir).unwrap();
        let st = hub.start(&url, &dir).unwrap();
        assert!(st.recording);
        // waits for the end of the stream (the thread ends by itself)
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let done = {
                let inner = hub.inner.lock().unwrap();
                inner
                    .as_ref()
                    .map(|s| s.handle.as_ref().unwrap().is_finished())
                    .unwrap_or(true)
            };
            if done || std::time::Instant::now() > deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let st = hub.stop().unwrap();
        server.join().unwrap();
        // 3 segments: the initial partial without title (REC …), then a file
        // by StreamTitle ("A - B", "C - D")
        assert_eq!(
            st.files.len(),
            3,
            "fichiers: {:?} err: {:?}",
            st.files,
            st.error
        );
        assert!(
            st.files.iter().any(|f| f.starts_with("REC ")),
            "{:?}",
            st.files
        );
        assert!(
            st.files.iter().any(|f| f.starts_with("A - B.")),
            "{:?}",
            st.files
        );
        assert!(
            st.files.iter().any(|f| f.starts_with("C - D.")),
            "{:?}",
            st.files
        );
        // icy-name subfolder + non-empty audio content
        let sub = dir.join(RECORD_SUBDIR).join("TestRadio");
        assert!(sub.is_dir());
        for f in &st.files {
            let p = sub.join(f);
            assert!(p.metadata().unwrap().len() >= 16, "{f} trop petit");
        }
        assert!(st.bytes_written >= 48);
        let _ = fs::remove_dir_all(&dir);
    }
}
