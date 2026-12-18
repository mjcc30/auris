//! Tests of the community plugin catalog (#154): registry parsing, cache,
//! install from a catalog entry (zip asset, raw binary, sha256, traversal).

use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

use auris_core::{AurisError, to_hex};
use sha2::{Digest, Sha256};

use super::*;

fn sample_entry(id: &str) -> CatalogEntry {
    CatalogEntry {
        plugin: ManifestPlugin {
            id: id.to_string(),
            name: format!("Plugin {id}"),
            version: "1.0.0".into(),
            category: "metadata".into(),
            authors: vec!["Alice".into()],
            license: "AGPL-3.0-only".into(),
            homepage: None,
            description: Some("desc".into()),
            min_auris: None,
        },
        asset_url: format!("https://plugins.example.com/{id}.zip"),
        sha256: String::new(), // filled by the caller
        bin: format!("bin/{id}"),
        manifest_url: None,
    }
}

fn sample_catalog(entries: Vec<CatalogEntry>) -> String {
    let c = Catalog {
        version: 1,
        updated_at: Some("2026-12-08T00:00:00Z".into()),
        plugins: entries,
    };
    serde_json::to_string(&c).unwrap()
}

fn mem_fetch(files: HashMap<String, Vec<u8>>) -> HttpFetch {
    Arc::new(move |url: &str| -> Result<Vec<u8>> {
        files
            .get(url)
            .cloned()
            .ok_or_else(|| AurisError::other(format!("404: {url}")))
    })
}

fn make_zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in members {
        let opts: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default();
        w.start_file(*name, opts).unwrap();
        w.write_all(content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn manifest_toml(id: &str, bin: &str) -> Vec<u8> {
    format!(
        "[plugin]\nid = \"{id}\"\nname = \"Plugin {id}\"\nversion = \"1.0.0\"\ncategory = \"metadata\"\nlicense = \"AGPL-3.0-only\"\n\n[install]\nbin = \"{bin}\"\n"
    )
    .into_bytes()
}

fn tmp_data_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "auris-catalog-test-{tag}-{}-{}",
        std::process::id(),
        now_secs()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn parse_catalog_et_validation_entries() {
    let mut e = sample_entry("demo");
    e.sha256 = "a".repeat(64);
    let json = sample_catalog(vec![e.clone()]);
    let cat: Catalog = serde_json::from_str(&json).unwrap();
    assert_eq!(cat.version, 1);
    assert_eq!(cat.plugins.len(), 1);
    assert!(validate_entry(&cat.plugins[0]).is_ok());

    // sha256 invalide
    let mut bad = e.clone();
    bad.sha256 = "xyz".into();
    assert!(validate_entry(&bad).is_err());
    // asset non HTTPS
    let mut bad = e.clone();
    bad.sha256 = "a".repeat(64);
    bad.asset_url = "http://evil.example.com/x.zip".into();
    assert!(validate_entry(&bad).is_err());
    // id avec traversal
    let mut bad = e.clone();
    bad.plugin.id = "../evil".into();
    assert!(validate_entry(&bad).is_err());
    // bin absolu
    let mut bad = e;
    bad.bin = "/abs/bin".into();
    assert!(validate_entry(&bad).is_err());
}

#[test]
fn cache_serttant_quand_frais_puis_refresh() {
    let dir = tmp_data_dir("cache");
    let url = "https://reg.example.com/index.json".to_string();
    let mut e = sample_entry("demo");
    e.sha256 = "a".repeat(64);
    let json = sample_catalog(vec![e]);
    let mut files = HashMap::new();
    files.insert(url.clone(), json.into_bytes());
    let mgr = CatalogManager::with_fetch(dir.join("plugin-catalog.json"), url, mem_fetch(files));

    let (cat, cached, fetched_at) = mgr.catalog(false).unwrap();
    assert!(!cached);
    assert!(fetched_at.is_some());
    assert_eq!(cat.plugins.len(), 1);

    // second appel : servi par le cache
    let (_cat, cached, _) = mgr.catalog(false).unwrap();
    assert!(cached);

    // forced refresh: re-downloaded
    let mut files = HashMap::new();
    files.insert(
        "https://reg.example.com/index.json".to_string(),
        sample_catalog(vec![]).into_bytes(),
    );
    let mgr = CatalogManager::with_fetch(
        dir.join("plugin-catalog.json"),
        "https://reg.example.com/index.json".to_string(),
        mem_fetch(files),
    );
    let (cat, cached, _) = mgr.catalog(true).unwrap();
    assert!(!cached);
    assert!(cat.plugins.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn version_registre_non_supportee() {
    let dir = tmp_data_dir("ver");
    let url = "https://reg.example.com/index.json".to_string();
    let mut files = HashMap::new();
    files.insert(url.clone(), br#"{"version": 99, "plugins": []}"#.to_vec());
    let mgr = CatalogManager::with_fetch(dir.join("c.json"), url, mem_fetch(files));
    assert!(mgr.catalog(false).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn install_zip_end_to_end() {
    let data = tmp_data_dir("zip");
    let host = PluginHost::new(&data);

    let bin_rel = "bin/demo";
    let zip = make_zip(&[
        ("auris-plugin.toml", &manifest_toml("demo", bin_rel)),
        (bin_rel, b"#!/bin/sh\necho ok\n"),
    ]);
    let sha = to_hex(&Sha256::digest(&zip));
    let mut entry = sample_entry("demo");
    entry.sha256 = sha;
    entry.asset_url = "https://plugins.example.com/demo.zip".into();

    let mut files = HashMap::new();
    files.insert(entry.asset_url.clone(), zip);
    let fetch = mem_fetch(files);

    let info = host.install_catalog_entry(&entry, &fetch).unwrap();
    assert_eq!(info.plugin.id, "demo");
    assert_eq!(info.bin.as_deref(), Some(bin_rel));
    assert!(data.join("plugins/demo/auris-plugin.toml").exists());
    assert!(data.join("plugins/demo").join(bin_rel).exists());
    assert!(host.list().iter().any(|p| p.plugin.id == "demo"));

    // double install -> erreur
    assert!(host.install_catalog_entry(&entry, &fetch).is_err());

    let _ = fs::remove_dir_all(&data);
}

#[test]
fn install_sha_mismatch_ne_touche_pas_le_disque() {
    let data = tmp_data_dir("sha");
    let host = PluginHost::new(&data);
    let zip = make_zip(&[("auris-plugin.toml", &manifest_toml("demo", "bin/demo"))]);
    let mut entry = sample_entry("demo");
    entry.sha256 = "0".repeat(64); // faux
    let mut files = HashMap::new();
    files.insert("https://plugins.example.com/demo.zip".into(), zip);
    entry.asset_url = "https://plugins.example.com/demo.zip".into();
    let fetch = mem_fetch(files);

    let err = host.install_catalog_entry(&entry, &fetch).unwrap_err();
    assert!(err.to_string().contains("sha256"));
    assert!(!data.join("plugins/demo").exists());
    assert!(host.list().is_empty());
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn install_raw_binaire_genere_le_manifest() {
    let data = tmp_data_dir("raw");
    let host = PluginHost::new(&data);
    let bin_bytes = b"ELF-fake".to_vec();
    let sha = to_hex(&Sha256::digest(&bin_bytes));
    let mut entry = sample_entry("rawplug");
    entry.sha256 = sha;
    entry.bin = "rawplug".into();
    entry.asset_url = "https://plugins.example.com/rawplug.bin".into();
    let mut files = HashMap::new();
    files.insert(entry.asset_url.clone(), bin_bytes);
    let fetch = mem_fetch(files);

    let info = host.install_catalog_entry(&entry, &fetch).unwrap();
    assert_eq!(info.plugin.id, "rawplug");
    assert!(data.join("plugins/rawplug/rawplug").exists());
    assert!(data.join("plugins/rawplug/auris-plugin.toml").exists());
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn zip_avec_traversee_rejetee() {
    let data = tmp_data_dir("trav");
    let host = PluginHost::new(&data);
    let zip = make_zip(&[
        ("auris-plugin.toml", &manifest_toml("evil", "bin/evil")),
        ("../evil.sh", b"bad"),
    ]);
    let sha = to_hex(&Sha256::digest(&zip));
    let mut entry = sample_entry("evil");
    entry.sha256 = sha;
    let mut files = HashMap::new();
    files.insert("https://plugins.example.com/evil.zip".into(), zip);
    entry.asset_url = "https://plugins.example.com/evil.zip".into();
    let fetch = mem_fetch(files);

    assert!(host.install_catalog_entry(&entry, &fetch).is_err());
    assert!(!data.join("plugins/evil").exists());
    assert!(!data.join("evil.sh").exists());
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn manifest_id_mismatch_rejette() {
    let data = tmp_data_dir("mm");
    let host = PluginHost::new(&data);
    let zip = make_zip(&[
        ("auris-plugin.toml", &manifest_toml("autre", "bin/demo")),
        ("bin/demo", b"x"),
    ]);
    let sha = to_hex(&Sha256::digest(&zip));
    let mut entry = sample_entry("demo"); // id "demo", manifest dit "autre"
    entry.sha256 = sha;
    let mut files = HashMap::new();
    files.insert("https://plugins.example.com/demo.zip".into(), zip);
    entry.asset_url = "https://plugins.example.com/demo.zip".into();
    let fetch = mem_fetch(files);

    assert!(host.install_catalog_entry(&entry, &fetch).is_err());
    assert!(host.list().is_empty());
    let _ = fs::remove_dir_all(&data);
}
