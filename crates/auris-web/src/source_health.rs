//! Sonde de santé des sources (#117) : résultats persistés dans
//! `<data_dir>/source_health.json`, exposés via `/api/sources/health`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use auris_core::SourceHealth;

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Persisted {
    #[serde(default)]
    results: Vec<SourceHealth>,
}

/// Registre des dernières sondes de santé par source (persisté en JSON).
pub struct HealthHub {
    state: Arc<Mutex<HashMap<String, SourceHealth>>>,
    persist_path: Option<PathBuf>,
}

impl HealthHub {
    /// Charge les résultats persistés depuis `data_dir`.
    pub fn new(data_dir: &Path) -> Self {
        let persist_path = data_dir.join("source_health.json");
        let state = std::fs::read_to_string(&persist_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Persisted>(&s).ok())
            .unwrap_or_default()
            .results
            .into_iter()
            .map(|h| (h.source_id.clone(), h))
            .collect();
        HealthHub {
            state: Arc::new(Mutex::new(state)),
            persist_path: Some(persist_path),
        }
    }

    /// Hub sans persistance (tests).
    pub fn ephemeral() -> Self {
        HealthHub {
            state: Arc::new(Mutex::new(HashMap::new())),
            persist_path: None,
        }
    }

    fn save(&self) {
        let Some(path) = &self.persist_path else {
            return;
        };
        let s = self.state.lock().unwrap();
        let mut results: Vec<SourceHealth> = s.values().cloned().collect();
        results.sort_by(|a, b| a.source_id.cmp(&b.source_id));
        let p = Persisted { results };
        if let Ok(txt) = serde_json::to_string_pretty(&p) {
            let _ = std::fs::write(path, txt);
        }
    }

    /// Toutes les sondes connues (une par source), triées par id de source.
    pub fn list(&self) -> Vec<SourceHealth> {
        let s = self.state.lock().unwrap();
        let mut out: Vec<SourceHealth> = s.values().cloned().collect();
        out.sort_by(|a, b| a.source_id.cmp(&b.source_id));
        out
    }

    /// La dernière sonde d'une source, si elle existe.
    pub fn get(&self, source_id: &str) -> Option<SourceHealth> {
        self.state.lock().unwrap().get(source_id).cloned()
    }

    /// Enregistre (ou remplace) le résultat d'une sonde et persiste.
    pub fn record(&self, h: SourceHealth) {
        self.state.lock().unwrap().insert(h.source_id.clone(), h);
        self.save();
    }

    /// Oublie la sonde d'une source supprimée.
    pub fn forget(&self, source_id: &str) {
        self.state.lock().unwrap().remove(source_id);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, ok: bool) -> SourceHealth {
        SourceHealth {
            source_id: id.into(),
            ok,
            latency_ms: Some(42),
            bytes_read: Some(1024),
            detail: "OK".into(),
            checked_at: 1_700_000_000,
        }
    }

    #[test]
    fn record_get_forget() {
        let hub = HealthHub::ephemeral();
        assert!(hub.get("a").is_none());
        hub.record(sample("b", true));
        hub.record(sample("a", false));
        let all = hub.list();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].source_id, "a"); // trié par id
        assert!(!hub.get("a").unwrap().ok);
        hub.record(sample("a", true)); // remplace
        assert!(hub.get("a").unwrap().ok);
        hub.forget("a");
        assert!(hub.get("a").is_none());
        assert_eq!(hub.list().len(), 1);
    }
}
