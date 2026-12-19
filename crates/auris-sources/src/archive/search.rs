//! Search on archive.org: `advancedsearch.php` strategies (#150) and the
//! file matching used by the Spotify matcher (#582). Extracted from
//! `mod.rs` to respect the 500-line rule (AGENTS.md).

use auris_core::{BrowseEntry, Result};

use super::filters::ArchiveFilters;
use super::{api_base, get_json, item_dir, item_files, pct};
use crate::make_uri;

/// `advancedsearch.php` : q + tri + rows -> docs.
pub(super) fn search_api(src_id: &str, q: &str, sort: &str, rows: u32) -> Result<Vec<BrowseEntry>> {
    let api = api_base();
    let url = format!(
        "{api}/advancedsearch.php?q={}&fl[]=identifier&fl[]=title&fl[]=creator&fl[]=year&fl[]=collection&rows={rows}&output=json{}",
        pct(q),
        if sort.is_empty() {
            String::new()
        } else {
            format!("&sort[]={}", pct(sort))
        }
    );
    let body = get_json(&url)?;
    let docs = body
        .get("response")
        .and_then(|r| r.get("docs"))
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(docs.iter().filter_map(|d| item_dir(src_id, d)).collect())
}

/// Extract an archive.org identifier from a pasted URL
/// (`archive.org/details/<id>…` or `archive.org/download/<id>…`) or from
/// an explicit `identifier:<id>` query (#150).
pub(super) fn archive_id_from_query(q: &str) -> Option<String> {
    let q = q.trim();
    if let Some(rest) = q.strip_prefix("identifier:") {
        let id = rest.trim();
        if !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Some(id.to_string());
        }
        return None;
    }
    for marker in ["archive.org/details/", "archive.org/download/"] {
        if let Some(pos) = q.find(marker) {
            let rest = &q[pos + marker.len()..];
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}

/// Search strategies for a text query (#150): advanced syntax (a `field:`
/// token) is passed through as-is; otherwise phrase -> all terms -> any
/// term, first non-empty result wins. `mediatype:audio` is appended unless
/// the query already pins a mediatype.
pub(super) fn build_queries(q: &str, filters: &str) -> Vec<String> {
    let q = q.trim();
    let media = if q.contains("mediatype:") {
        filters.to_string()
    } else {
        format!(" AND mediatype:audio{filters}")
    };
    if q.contains(':') {
        return vec![format!("{q}{media}")];
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut out = vec![format!("\"{q}\"{media}")];
    if terms.len() > 1 {
        out.push(format!("{}{media}", terms.join(" AND ")));
        out.push(format!("({}){media}", terms.join(" OR ")));
    }
    out
}

pub(super) fn search_sync(
    src_id: &str,
    query: &str,
    filters: &[(String, String)],
) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    // Pasted archive.org URL / identifier:<id> -> straight to the item (#150).
    if let Some(id) = archive_id_from_query(q) {
        return Ok(item_dir(src_id, &serde_json::json!({"identifier": id}))
            .into_iter()
            .collect());
    }
    let f = ArchiveFilters::parse(filters);
    for qq in build_queries(q, &f.clauses()) {
        let hits = search_api(src_id, &qq, f.sort(), 30)?;
        if !hits.is_empty() {
            return Ok(hits);
        }
    }
    Ok(vec![])
}

/// Items whose files are tried for one Spotify track (#582).
const MATCH_ITEMS: usize = 3;

/// Audio files of the first items found for `query`, with their tags, for
/// [`crate::spotify_match`] (#582).
pub(crate) fn match_files_sync(src_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let prefix = make_uri(src_id, "item/");
    let items = search_sync(src_id, query, &[])?;
    Ok(items
        .iter()
        .take(MATCH_ITEMS)
        .filter_map(|e| e.uri.strip_prefix(&prefix))
        .filter_map(|id| item_files(src_id, id, None).ok())
        .flatten()
        .collect())
}
