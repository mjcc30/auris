//! Search route: library, radios and external sources in one answer.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};

use auris_core::{RadioEntry, SearchGroup, SearchResults, search_semantic};

use crate::{AppState, radios};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/library/search", get(get_search))
}

/// Filters the "external sources" group by source (#186): keeps only
/// entries whose URI is `src://<source_id>/...` (non-`src://` URIs — e.g.
/// `upnp://` — are excluded when a filter is requested).
fn sources_group_filtered(
    items: Vec<auris_core::BrowseEntry>,
    source: Option<&str>,
) -> Vec<auris_core::BrowseEntry> {
    match source.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sid) => items
            .into_iter()
            .filter(|e| {
                auris_sources::parse_src_uri(&e.uri)
                    .map(|(id, _)| id == sid)
                    .unwrap_or(false)
            })
            .collect(),
        None => items,
    }
}

/// `SEARCH_CAP` for each service, and in it for what plays apart from the
/// rest: one long list must not hide the others (#1159). The order is kept.
fn sources_group_capped(items: Vec<auris_core::BrowseEntry>) -> Vec<auris_core::BrowseEntry> {
    let mut seen: HashMap<(String, bool), usize> = HashMap::new();
    items
        .into_iter()
        .filter(|e| {
            let sid = auris_sources::parse_src_uri(&e.uri)
                .map(|(id, _)| id)
                .unwrap_or_default();
            let n = seen.entry((sid, e.is_audio)).or_default();
            *n += 1;
            *n <= auris_library::SEARCH_CAP
        })
        .collect()
}

async fn get_search(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<SearchResults> {
    let query = q.get("q").cloned().unwrap_or_default();
    let source = q.get("source").map(String::as_str);
    let mut res = s.library.search_grouped(&query, source);
    // Radio group (#38): favorites + built-in + radio sources, scored like the rest.
    let terms = search_semantic::query_terms(&query);
    let rl = radios::list_radios(&s);
    let mut scored: Vec<(f64, RadioEntry)> = rl
        .favorites
        .into_iter()
        .chain(rl.builtin)
        .chain(rl.sources)
        .map(|r| {
            let sc = search_semantic::score_fields(&terms, &[(&r.name, 3.0)]);
            (sc, r)
        })
        .filter(|(sc, _)| *sc > 0.0 || terms.is_empty()) // q empty = all
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
    });
    let total = scored.len();
    res.radios = SearchGroup {
        total,
        items: scored
            .into_iter()
            .take(auris_library::SEARCH_CAP)
            .map(|(_, r)| r)
            .collect(),
    };
    // External sources group (Qobuz #25): search delegated to the backends
    // that support it (the others return an empty list). #186: filtered
    // by source if `source=` is present.
    // archive.org filters (#755): validated by the source, ignored by the others.
    let filters: Vec<(String, String)> = [
        "collection",
        "year_from",
        "year_to",
        "creator",
        "format",
        "sort",
    ]
    .iter()
    .filter_map(|k| q.get(*k).map(|v| (k.to_string(), v.clone())))
    .collect();
    let src_items = sources_group_filtered(
        s.sources.search_sources_filtered(&query, &filters).await,
        source,
    );
    let total = src_items.len();
    res.sources = SearchGroup {
        total,
        items: sources_group_capped(src_items),
    };
    Json(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(uri: &str) -> auris_core::BrowseEntry {
        auris_core::BrowseEntry {
            name: "x".into(),
            uri: uri.into(),
            is_dir: true,
            size: None,
            format: None,
            is_audio: false,
            meta: None,
        }
    }

    #[test]
    fn each_service_keeps_its_tracks_and_its_folders_1159() {
        // two services, each giving 40 folders then 40 tracks
        let found = |sid: &'static str| {
            (0..80).map(move |i| {
                let mut e = entry(&format!("src://{sid}/{i}"));
                e.is_audio = i >= 40;
                e
            })
        };
        let kept = sources_group_capped(found("a").chain(found("b")).collect());
        let uris: Vec<&str> = kept.iter().map(|e| e.uri.as_str()).collect();
        let want: Vec<String> = ["a", "b"]
            .iter()
            .flat_map(|sid| {
                (0..30)
                    .chain(40..70)
                    .map(move |i| format!("src://{sid}/{i}"))
            })
            .collect();
        assert_eq!(uris, want);
    }

    #[test]
    fn sources_group_filtre_par_source_186() {
        let items = vec![
            entry("src://archive/Metallica/Ride"),
            entry("src://qobuz/track/123"),
            entry("upnp://192.168.1.5:8200/0/1"),
        ];
        // no filter: everything passes
        assert_eq!(sources_group_filtered(items.clone(), None).len(), 3);
        assert_eq!(sources_group_filtered(items.clone(), Some("")).len(), 3);
        // with filter: only the targeted source (non-src:// URIs excluded)
        let out = sources_group_filtered(items.clone(), Some("archive"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].uri, "src://archive/Metallica/Ride");
        // percent-encoding decoded at parse time: same source
        let out = sources_group_filtered(
            vec![entry("src://archive/Metallica%20Ride")],
            Some("archive"),
        );
        assert_eq!(out.len(), 1);
        // unknown source: nothing
        assert!(sources_group_filtered(items, Some("nas")).is_empty());
    }
}
