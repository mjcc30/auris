//! Internet Archive source (archive.org) — #84: free audio catalog, no account.
//!
//! - Search: `GET archive.org/advancedsearch.php?q=<q> AND mediatype:audio`,
//!   multi-strategy (phrase -> all terms -> any term, first non-empty wins,
//!   `downloads desc`); a pasted `archive.org/details/<id>` URL or
//!   `identifier:<id>` goes straight to the item (#150)
//! - Item metadata: `GET archive.org/metadata/<identifier>`
//! - Playback: `GET archive.org/download/<identifier>/<file>` (seekable HTTP).
//!
//! Tree: root = Popular / Recent / Search; each item
//! is a folder listing its playable audio files one by one (DSD included,
//! via `auris_core::is_audio_file` — #150).

use async_trait::async_trait;
use auris_core::{
    AudioFormat, AurisError, BrowseEntry, Codec, Result, Source, SourceKind, is_audio_file,
};
use serde_json::Value;

use crate::{SeekRead, SourceBackend, http::HttpSource, make_uri};

mod filters;
mod meta;
mod search;
use meta::{ItemInfo, file_meta};
pub(crate) use search::match_files_sync;
use search::{search_api, search_sync};

const API: &str = "https://archive.org";

/// Archive API base — `AURIS_ARCHIVE_API` overrides it, so tests can serve
/// archive.org from a local mock instead of the real site (#769). Read on
/// each call, like `AURIS_YTDLP` in the YouTube source.
fn api_base() -> String {
    std::env::var("AURIS_ARCHIVE_API")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| API.to_string())
}

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!(
            "auris/",
            env!("CARGO_PKG_VERSION"),
            " (archive.org)"
        ))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

/// Minimal percent-encoding for query strings and file names.
fn pct(s: &str) -> String {
    pct_impl(s, false)
}

/// Percent-encoding that keeps '/' (file path `download/<id>/<sub-folder>/<file>`).
fn pct_path(s: &str) -> String {
    pct_impl(s, true)
}

fn pct_impl(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'.' | b'_' | b'~')
            || (keep_slash && b == b'/')
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

fn dir(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, rel),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// `year` is a string or a number in `advancedsearch.php` docs.
fn year_of(doc: &Value) -> Option<String> {
    let y = doc.get("year")?;
    y.as_str()
        .map(str::to_string)
        .or_else(|| y.as_u64().map(|n| n.to_string()))
        .filter(|s| !s.is_empty())
}

/// First specific collection (`collection` is a string or a list; the
/// catch-all ones say nothing about the item).
fn collection_of(doc: &Value) -> Option<String> {
    const GENERIC: [&str; 2] = ["audio", "opensource_audio"];
    let c = doc.get("collection")?;
    let list: Vec<&str> = match c {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    list.into_iter()
        .find(|s| !GENERIC.contains(s))
        .map(str::to_string)
}

/// An archive.org item = a folder (`item/<identifier>`).
fn item_dir(src_id: &str, doc: &Value) -> Option<BrowseEntry> {
    let id = get_str(doc, "identifier")?;
    let title = get_str(doc, "title").unwrap_or("Item sans titre");
    let creator = get_str(doc, "creator").unwrap_or("");
    let mut name = if creator.is_empty() {
        title.to_string()
    } else {
        format!("{title} — {creator}")
    };
    // #755: year and collection, when the search returned them.
    let tags: Vec<String> = [year_of(doc), collection_of(doc)]
        .into_iter()
        .flatten()
        .collect();
    if !tags.is_empty() {
        name = format!("{name} ({})", tags.join(" · "));
    }
    Some(dir(src_id, &format!("item/{id}"), &name))
}

/// Disk cache of archive.org metadata responses: `<AURIS_DATA_DIR>/cache/
/// archive/<key>.json`, valid [`META_TTL`] (#246 — browsing a list used to
/// fire one metadata call per item, through the cover endpoint).
const META_TTL: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

fn cache_path(key: &str) -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("AURIS_DATA_DIR")?;
    Some(
        std::path::PathBuf::from(dir)
            .join("cache")
            .join("archive")
            .join(format!("{}.json", pct(key))),
    )
}

/// GET JSON with a disk cache (best-effort: any cache error falls back to a
/// plain HTTP call).
fn get_json_cached(url: &str, key: &str) -> Result<Value> {
    if let Some(p) = cache_path(key)
        && let Ok(meta) = std::fs::metadata(&p)
        && let Ok(modified) = meta.modified()
        && modified.elapsed().unwrap_or(std::time::Duration::MAX) < META_TTL
        && let Ok(txt) = std::fs::read_to_string(&p)
        && let Ok(v) = serde_json::from_str(&txt)
    {
        return Ok(v);
    }
    let v = get_json(url)?;
    if let Some(p) = cache_path(key) {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(txt) = serde_json::to_string(&v) {
            let _ = std::fs::write(&p, txt);
        }
    }
    Ok(v)
}

/// Drops the cached `metadata/<id>` listing of an item (#551): when the
/// download answers 404/410/503 the item was removed upstream, and the
/// 6 h disk cache must not keep showing its files.
fn invalidate_item_cache(id: &str) {
    if let Some(p) = cache_path(id) {
        let _ = std::fs::remove_file(p);
    }
}

/// True when an open error means "the item is gone upstream" (HTTP
/// 404/410/503) and the metadata cache must be dropped (#551).
fn should_invalidate_cache(err_msg: &str) -> bool {
    ["HTTP 404", "HTTP 410", "HTTP 503"]
        .iter()
        .any(|s| err_msg.contains(s))
}

fn get_json(url: &str) -> Result<Value> {
    let resp = http()
        .get(url)
        .send()
        .map_err(|e| AurisError::other(format!("archive.org {}", crate::get_error(url, e))))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "archive.org {}",
            crate::status_error(url, status)
        )));
    }
    resp.json()
        .map_err(|e| AurisError::other(format!("archive.org (json) {}", crate::get_error(url, e))))
}

/// Does `name` match a `?format=` filter (`flac`, `mp3`, `dsf-dff`, …)?
/// Pure helper, unit-tested below (#551).
fn format_matches(fmt: &str, name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    match fmt {
        "dsf-dff" | "(dsf or dff)" => ext == "dsf" || ext == "dff",
        other => ext == other,
    }
}

/// Parses a `?format=flac`-style query string into a format filter (#551).
fn parse_format_filter(query: &str) -> Option<String> {
    for part in query.split('&') {
        if let Some(v) = part.strip_prefix("format=") {
            let v = v.trim().to_ascii_lowercase();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Splits an `item/<id>` rel path with an optional `?format=…` query into
/// (id, format filter) (#551).
fn split_item_rel(rest: &str) -> (String, Option<String>) {
    match rest.split_once('?') {
        Some((id, q)) => (id.to_string(), parse_format_filter(q)),
        None => (rest.to_string(), None),
    }
}

/// Playable entries of an item from its `files` array — every audio file
/// known to `auris_core::is_audio_file`, DSD (.dsf/.dff) included (#150).
/// With `fmt` (Some), only files whose extension matches are kept (#551).
/// Each entry carries its tags, from the file or from `item` (#664).
fn files_to_entries(
    src_id: &str,
    item: &ItemInfo,
    files: &[Value],
    fmt: Option<&str>,
) -> Vec<BrowseEntry> {
    let id = &item.id;
    let mut out = Vec::new();
    for f in files {
        let name = match get_str(f, "name") {
            Some(n) if is_audio_file(n) => n,
            _ => continue,
        };
        if let Some(fmt) = fmt
            && !format_matches(fmt, name)
        {
            continue;
        }
        let size = f
            .get("size")
            .and_then(|s| s.as_str())
            .and_then(|s| s.parse::<u64>().ok());
        // codec from the file extension only (#833): the stream parameters
        // are not known without opening, so nothing else is invented
        let format = name
            .rsplit('.')
            .next()
            .and_then(Codec::from_extension)
            .map(|codec| AudioFormat::CodecOnly { codec });
        out.push(BrowseEntry {
            name: name.to_string(),
            uri: make_uri(src_id, &format!("file/{id}/{name}")),
            is_dir: false,
            size,
            format,
            is_audio: true,
            meta: Some(file_meta(item, f, name)),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Audio files of an item (metadata `metadata/<id>`), optionally restricted
/// to one format via `fmt` (`?format=flac`, #551).
fn item_files(src_id: &str, id: &str, fmt: Option<&str>) -> Result<Vec<BrowseEntry>> {
    let api = api_base();
    let body = get_json_cached(&format!("{api}/metadata/{}", pct(id)), id)?;
    Ok(item_files_in_body(src_id, id, &body, fmt))
}

/// Playable entries of an item from a `metadata/<id>` body — shared by
/// `list` (`item/<id>`) and `stat` (`file/<id>/<name>`, #769).
fn item_files_in_body(src_id: &str, id: &str, body: &Value, fmt: Option<&str>) -> Vec<BrowseEntry> {
    let files = body
        .get("files")
        .and_then(|f| f.as_array())
        .cloned()
        .unwrap_or_default();
    let item = ItemInfo::from_metadata(id, body.get("metadata").unwrap_or(&Value::Null));
    files_to_entries(src_id, &item, &files, fmt)
}

/// `stat` of `file/<id>/<name>` (#769): one file's entry, resolved from the
/// item's metadata (6 h disk cache) with its tags and `external_url`, like
/// the listing. `name` is percent-decoded upstream (`parse_src_uri`) and
/// may contain sub-folders.
fn stat_file_sync(src_id: &str, id: &str, name: &str) -> Result<Option<BrowseEntry>> {
    let api = api_base();
    let body = get_json_cached(&format!("{api}/metadata/{}", pct(id)), id)?;
    Ok(item_files_in_body(src_id, id, &body, None)
        .into_iter()
        .find(|e| e.name == name))
}

fn list_sync(src_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
            dir(src_id, "popular", "Populaires"),
            dir(src_id, "new", "Ajouts récents"),
        ]),
        "popular" => search_api(src_id, "mediatype:audio", "downloads desc", 50),
        "new" => search_api(src_id, "mediatype:audio", "addeddate desc", 50),
        other => {
            if let Some(rest) = other.strip_prefix("item/") {
                // `item/<id>?format=flac` -> filtered file list (#551)
                let (id, fmt) = split_item_rel(rest);
                return item_files(src_id, &id, fmt.as_deref());
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(src_id, &crate::percent_decode(q), &[]);
            }
            Err(AurisError::other(format!(
                "chemin archive inconnu: {rel_path}"
            )))
        }
    }
}

/// Internet Archive source: navigation + seekable HTTP playback of files.
pub struct ArchiveSource {
    source: Source,
    http: HttpSource,
}

impl ArchiveSource {
    pub fn new(source: Source) -> Result<Self> {
        if !matches!(source.kind, SourceKind::Archive) {
            return Err(AurisError::other("source non archive"));
        }
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(ArchiveSource { source, http })
    }
}

#[async_trait]
impl SourceBackend for ArchiveSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        tokio::task::spawn_blocking(move || list_sync(&src_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("archive list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let rel = rel_path.trim_matches('/').to_string();
        let file = rel
            .strip_prefix("file/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?;
        let (id, name) = file
            .split_once('/')
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?;
        let api = api_base();
        let url = format!("{api}/download/{}/{}", pct(id), pct_path(name));
        match self.http.open_url(&url) {
            Ok(f) => Ok(Box::new(f)),
            Err(e) => {
                // item removed upstream (404/410/503): drop the cached
                // listing so the next browse re-fetches metadata (#551)
                if should_invalidate_cache(&e.to_string()) {
                    invalidate_item_cache(id);
                }
                Err(e)
            }
        }
    }

    /// `item/<id>` (with an optional `?format=…` query) is a folder — the
    /// default stat falls back to listing the parent `item`, which this
    /// source cannot list, so "play all" on an item failed with InvalidUri
    /// (#551).
    ///
    /// `file/<id>/<name>` is one track of an item (#769): stat resolves it
    /// from the item's metadata so playing a single file keeps the tags of
    /// #664 (title, artist, album, track, year) and the `external_url` link
    /// — `None` here made `resolve_uri_tracks` fall back to a bare track.
    async fn stat(&self, rel_path: &str) -> Result<Option<BrowseEntry>> {
        let rel = rel_path.trim_matches('/');
        if let Some(rest) = rel.strip_prefix("item/") {
            let (id, _fmt) = split_item_rel(rest);
            if !id.is_empty() {
                let name = crate::percent_decode(&id);
                return Ok(Some(dir(&self.source.id, rel, &name)));
            }
        }
        // file/<id>/<name…> — blocking HTTP fetch, like list (#769)
        if let Some(file) = rel.strip_prefix("file/")
            && let Some((id, name)) = file.split_once('/')
            && !id.is_empty()
            && !name.is_empty()
        {
            let src_id = self.source.id.clone();
            let (id, name) = (id.to_string(), name.to_string());
            return tokio::task::spawn_blocking(move || stat_file_sync(&src_id, &id, &name))
                .await
                .map_err(|e| AurisError::other(format!("archive stat (join): {e}")))?;
        }
        Ok(None)
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        self.search_filtered(query, &[]).await
    }

    async fn search_filtered(
        &self,
        query: &str,
        filters: &[(String, String)],
    ) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let q = query.to_string();
        let filters = filters.to_vec();
        tokio::task::spawn_blocking(move || search_sync(&src_id, &q, &filters))
            .await
            .map_err(|e| AurisError::other(format!("archive search (join): {e}")))?
    }

    /// Item thumbnail via archive.org's image service — one cheap CDN GET,
    /// no `metadata/<id>` call per rendered entry (#246). A file shows its
    /// item's cover (#664).
    fn cover_url(&self, rel_path: &str) -> Option<String> {
        let rel = rel_path.trim_matches('/');
        let id = match rel.strip_prefix("file/") {
            Some(f) => f.split('/').next().filter(|id| !id.is_empty())?,
            None => rel.strip_prefix("item/")?,
        };
        let api = api_base();
        Some(format!("{api}/services/img/{}", pct(id)))
    }
}

#[cfg(test)]
mod tests;
