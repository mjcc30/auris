//! Unit tests of the packs web module (themes/locales + #155 catalog).

use super::*;

#[test]
fn safe_stem_accepte_les_ids_de_packs() {
    assert_eq!(
        safe_stem("classipod.css", ".css", false),
        Some("classipod".into())
    );
    assert_eq!(
        safe_stem("mon-theme2.css", ".css", false),
        Some("mon-theme2".into())
    );
    assert_eq!(
        safe_stem("aurora.css", ".css", false),
        Some("aurora".into())
    );
    assert_eq!(safe_stem("pt-BR.json", ".json", true), Some("pt-BR".into()));
}

#[test]
fn safe_stem_rejette_les_chemins_et_extensions_invalides() {
    assert_eq!(safe_stem("../evil.css", ".css", false), None);
    assert_eq!(safe_stem("a/b.css", ".css", false), None);
    assert_eq!(safe_stem("Classipod.css", ".css", false), None);
    assert_eq!(safe_stem(".css", ".css", false), None);
    assert_eq!(safe_stem("x.txt", ".css", false), None);
}

#[test]
fn valid_custom_id_rejette_reserves_et_builtin() {
    let reserved: Vec<&str> = RESERVED_THEMES.iter().map(|(id, _)| *id).collect();
    let builtin = vec!["aurora".to_string(), "classipod".to_string()];
    // a community pack cannot impersonate an embedded theme (#118)
    assert!(!valid_custom_id("classipod", false, &reserved, &builtin));
    assert!(!valid_custom_id("dark", false, &reserved, &builtin));
    assert!(!valid_custom_id("../x", false, &reserved, &builtin));
    assert!(valid_custom_id("mon-theme", false, &reserved, &builtin));
}

// ---------- community theme catalog (#155) ----------

use super::catalog::{
    ThemeCatalog, ThemeCatalogEntry, ThemeCatalogManager, install_theme_entry, valid_theme_id,
    validate_entry,
};
use auris_plugins::catalog::HttpFetch;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;

fn theme_entry(id: &str, asset_url: &str, sha256: &str) -> ThemeCatalogEntry {
    ThemeCatalogEntry {
        id: id.into(),
        name: format!("Theme {id}"),
        version: "1.0.0".into(),
        authors: vec!["Alice".into()],
        license: "MIT".into(),
        description: Some("Un theme".into()),
        homepage: None,
        preview_url: Some("https://plugins.example.com/preview.png".into()),
        asset_url: asset_url.into(),
        sha256: sha256.into(),
    }
}

fn sha_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn mem_fetch(files: HashMap<String, Vec<u8>>) -> HttpFetch {
    Arc::new(move |url: &str| -> auris_core::Result<Vec<u8>> {
        files
            .get(url)
            .cloned()
            .ok_or_else(|| auris_core::AurisError::other(format!("404: {url}")))
    })
}

fn make_zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in members {
        let opts: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default();
        w.start_file(*name, opts).unwrap();
        std::io::Write::write_all(&mut w, content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn tmp_themes_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "auris-themes-test-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn theme_id_et_validation_entries() {
    assert!(valid_theme_id("classipod-dark"));
    assert!(valid_theme_id("a1"));
    assert!(!valid_theme_id(""));
    assert!(!valid_theme_id("../evil"));
    assert!(!valid_theme_id("A/b"));
    assert!(!valid_theme_id(&"a".repeat(65)));

    let e = theme_entry("demo", "https://x.example.com/demo.zip", &"a".repeat(64));
    assert!(validate_entry(&e).is_ok());
    // sha256 invalide
    let mut bad = e.clone();
    bad.sha256 = "xyz".into();
    assert!(validate_entry(&bad).is_err());
    // asset non HTTPS
    let mut bad = e.clone();
    bad.asset_url = "http://evil.example.com/x.zip".into();
    assert!(validate_entry(&bad).is_err());
    // preview non HTTPS
    let mut bad = e.clone();
    bad.preview_url = Some("http://evil.example.com/p.png".into());
    assert!(validate_entry(&bad).is_err());
    // id invalide
    let mut bad = e;
    bad.id = "Bad Id".into();
    assert!(validate_entry(&bad).is_err());
}

#[test]
fn theme_catalog_cache_frais_puis_refresh() {
    let dir = tmp_themes_dir("cache");
    let url = "https://reg.example.com/themes.json";
    let catalog = ThemeCatalog {
        version: 1,
        updated_at: None,
        themes: vec![theme_entry(
            "demo",
            "https://x.example.com/demo.zip",
            &"a".repeat(64),
        )],
    };
    let body = serde_json::to_string(&catalog).unwrap().into_bytes();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls_in = calls.clone();
    let fetch: HttpFetch = Arc::new(move |u: &str| {
        calls_in.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(u, url);
        Ok(body.clone())
    });
    let mgr = ThemeCatalogManager::with_fetch(dir.join("theme-catalog.json"), url.into(), fetch);
    let (c1, cached1, _at1) = mgr.catalog(false).unwrap();
    assert!(!cached1);
    assert_eq!(c1.themes.len(), 1);
    // second call: served from cache, no re-fetch
    let (c2, cached2, _at2) = mgr.catalog(false).unwrap();
    assert!(cached2);
    assert_eq!(c2.themes[0].id, "demo");
    // forced refresh: re-downloaded
    let (_c3, cached3, _at3) = mgr.catalog(true).unwrap();
    assert!(!cached3);
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
    // unsupported version
    let bad = r#"{"version": 2, "themes": []}"#;
    let fetch: HttpFetch = Arc::new(move |_| Ok(bad.as_bytes().to_vec()));
    let mgr = ThemeCatalogManager::with_fetch(dir.join("c2.json"), url.into(), fetch);
    assert!(mgr.catalog(true).is_err());
}

#[test]
fn install_theme_zip_complet_avec_schema_et_preview() {
    let dir = tmp_themes_dir("install");
    let css = b":root { --accent: #FF4081; }";
    let schema = br##"{"id": "demo", "name": "Demo", "settings": [{"key": "accent", "label": "Accent", "type": "color", "default": "#FF4081"}]}"##;
    let png = b"\x89PNG fake";
    let zip = make_zip(&[
        ("demo.css", &css[..]),
        ("demo.json", &schema[..]),
        ("demo.png", &png[..]),
    ]);
    let sha = sha_hex(&zip);
    let entry = theme_entry("demo", "https://x.example.com/demo.zip", &sha);
    let mut files = HashMap::new();
    files.insert("https://x.example.com/demo.zip".to_string(), zip);
    let fetch = mem_fetch(files);
    let inst = install_theme_entry(&dir, &entry, &fetch).unwrap();
    assert_eq!(inst.id, "demo");
    assert!(inst.preview);
    assert!(inst.has_settings);
    assert_eq!(std::fs::read(dir.join("demo.css")).unwrap(), css);
    assert_eq!(std::fs::read(dir.join("demo.png")).unwrap(), png);
    // double install rejected
    assert!(install_theme_entry(&dir, &entry, &fetch).is_err());
}

#[test]
fn install_theme_sha256_invalide_rejete() {
    let dir = tmp_themes_dir("sha");
    let zip = make_zip(&[("demo.css", b"body{}")]);
    let entry = theme_entry("demo", "https://x.example.com/demo.zip", &"0".repeat(64));
    let mut files = HashMap::new();
    files.insert("https://x.example.com/demo.zip".to_string(), zip);
    let fetch = mem_fetch(files);
    assert!(install_theme_entry(&dir, &entry, &fetch).is_err());
    assert!(!dir.join("demo.css").exists());
}

#[test]
fn install_theme_zip_hors_whitelist_ou_traversal_rejete() {
    // non-whitelisted file
    let dir = tmp_themes_dir("wl");
    let zip = make_zip(&[("demo.css", b"body{}"), ("evil.sh", b"rm -rf /")]);
    let sha = sha_hex(&zip);
    let entry = theme_entry("demo", "https://x.example.com/demo.zip", &sha);
    let mut files = HashMap::new();
    files.insert("https://x.example.com/demo.zip".to_string(), zip);
    let fetch = mem_fetch(files);
    assert!(install_theme_entry(&dir, &entry, &fetch).is_err());
    assert!(!dir.join("demo.css").exists());

    // dangerous path
    let dir = tmp_themes_dir("trav");
    let zip = make_zip(&[("../evil.css", b"body{}")]);
    let sha = sha_hex(&zip);
    let entry = theme_entry("demo", "https://x.example.com/demo.zip", &sha);
    let mut files = HashMap::new();
    files.insert("https://x.example.com/demo.zip".to_string(), zip);
    let fetch = mem_fetch(files);
    assert!(install_theme_entry(&dir, &entry, &fetch).is_err());
}

#[test]
fn install_theme_schema_id_mismatch_rejete() {
    let dir = tmp_themes_dir("schema");
    let zip = make_zip(&[
        ("demo.css", b"body{}"),
        ("demo.json", br#"{"id": "other", "settings": []}"#),
    ]);
    let sha = sha_hex(&zip);
    let entry = theme_entry("demo", "https://x.example.com/demo.zip", &sha);
    let mut files = HashMap::new();
    files.insert("https://x.example.com/demo.zip".to_string(), zip);
    let fetch = mem_fetch(files);
    assert!(install_theme_entry(&dir, &entry, &fetch).is_err());
    assert!(!dir.join("demo.css").exists());
}

#[test]
fn install_theme_asset_css_brut() {
    let dir = tmp_themes_dir("raw");
    let css = b":root { --bg: #000; }";
    let sha = sha_hex(css);
    let entry = theme_entry("demo", "https://x.example.com/demo.css", &sha);
    let mut files = HashMap::new();
    files.insert("https://x.example.com/demo.css".to_string(), css.to_vec());
    let fetch = mem_fetch(files);
    let inst = install_theme_entry(&dir, &entry, &fetch).unwrap();
    assert!(!inst.preview);
    assert!(!inst.has_settings);
    assert_eq!(std::fs::read(dir.join("demo.css")).unwrap(), css);
}

#[test]
fn validate_locale_pack_accepte_un_pack_raisonnable() {
    let mut pack = std::collections::BTreeMap::new();
    pack.insert("Play".to_string(), "Lire".to_string());
    pack.insert("multi".to_string(), "ligne1\nligne2\ttab".to_string());
    assert!(validate_locale_pack(&pack).is_ok());
}

#[test]
fn validate_locale_pack_rejette_les_packs_indesirables() {
    // empty
    let empty = std::collections::BTreeMap::new();
    assert!(validate_locale_pack(&empty).is_err());
    // control char in key
    let mut bad_key = std::collections::BTreeMap::new();
    bad_key.insert("a\u{0}b".to_string(), "x".to_string());
    assert!(validate_locale_pack(&bad_key).is_err());
    // control char in value (\n and \t are allowed)
    let mut bad_val = std::collections::BTreeMap::new();
    bad_val.insert("k".to_string(), "a\u{7}b".to_string());
    assert!(validate_locale_pack(&bad_val).is_err());
    // oversized key / value
    let mut big_key = std::collections::BTreeMap::new();
    big_key.insert("k".repeat(MAX_LOCALE_KEY + 1), "x".to_string());
    assert!(validate_locale_pack(&big_key).is_err());
    let mut big_val = std::collections::BTreeMap::new();
    big_val.insert("k".to_string(), "v".repeat(MAX_LOCALE_VALUE + 1));
    assert!(validate_locale_pack(&big_val).is_err());
    // too many entries
    let many: std::collections::BTreeMap<String, String> = (0..MAX_LOCALE_ENTRIES + 1)
        .map(|i| (format!("k{i}"), "v".to_string()))
        .collect();
    assert!(validate_locale_pack(&many).is_err());
}
