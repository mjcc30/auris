//! Unit tests of the plugins web module (#8 + #154 catalog).

use super::*;
use auris_plugins::ManifestPlugin;
use auris_plugins::catalog::{Catalog, CatalogEntry};

fn entry(id: &str) -> CatalogEntry {
    CatalogEntry {
        plugin: ManifestPlugin {
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            category: "ui".into(),
            authors: vec![],
            license: "AGPL-3.0-only".into(),
            homepage: None,
            description: None,
            min_auris: None,
        },
        asset_url: format!("https://plugins.example.com/{id}.zip"),
        sha256: "a".repeat(64),
        bin: id.into(),
        manifest_url: None,
    }
}

#[test]
fn catalog_response_s_aplatit() {
    let resp = CatalogResponse {
        registry_url: "https://reg.example.com/index.json".into(),
        cached: true,
        fetched_at: Some(42),
        catalog: Catalog {
            version: 1,
            updated_at: None,
            plugins: vec![entry("demo")],
        },
    };
    let v = serde_json::to_value(&resp).unwrap();
    assert_eq!(v["registry_url"], "https://reg.example.com/index.json");
    assert_eq!(v["cached"], true);
    assert_eq!(v["fetched_at"], 42);
    // flattened: version + plugins at the root, no "catalog" sub-object
    assert_eq!(v["version"], 1);
    assert_eq!(v["plugins"][0]["id"], "demo");
    assert!(v.get("catalog").is_none());
}

#[test]
fn catalog_query_refresh_default_false() {
    let q: CatalogQuery = serde_urlencoded::from_str("").unwrap();
    assert!(!q.refresh);
    let q: CatalogQuery = serde_urlencoded::from_str("refresh=true").unwrap();
    assert!(q.refresh);
}
