//! Folder walks, copies between sources and ZIP extraction.

use std::sync::Arc;

use auris_core::{AurisError, BrowseEntry, Result, Source};

use super::SourcesManager;
use crate::transfer::{CopyReport, copy_uri, join_rel};
use crate::ziparch;

impl SourcesManager {
    /// Recursive walk of a source folder: all audio files
    /// (useful for "play all" of a folder from the browser).
    pub async fn walk_audio(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        let all = self.walk_all(uri).await?;
        Ok(all.into_iter().filter(|e| e.is_audio).collect())
    }

    /// Recursive walk of a source folder: all files (audio or not,
    /// useful for ZIP export of a full folder with covers).
    pub async fn walk_all(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        let mut out = Vec::new();
        let mut stack = vec![(uri.to_string(), 0usize)];
        while let Some((u, depth)) = stack.pop() {
            if depth > 12 {
                continue;
            }
            match self.browse(&u).await {
                Ok(entries) => {
                    for e in entries {
                        if e.is_dir {
                            stack.push((e.uri.clone(), depth + 1));
                        } else {
                            out.push(e);
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!("walk_all {}: {err}", auris_core::public_link(&u));
                }
            }
        }
        out.sort_by(|a, b| a.uri.cmp(&b.uri));
        Ok(out)
    }

    /// Copies a file or folder from one source to a folder of another
    /// source (import). `to` = destination folder `src://dst/...`.
    pub async fn copy(&self, from: &str, to: &str) -> Result<CopyReport> {
        copy_uri(self, from, to).await
    }

    /// Extracts a ZIP archive of a local/USB source into a folder named
    /// after the archive, next to it (#152). `on_progress(bytes_done,
    /// bytes_total)` is called after each chunk. Blocking IO: runs in
    /// `spawn_blocking`.
    pub async fn extract_archive(
        &self,
        uri: &str,
        on_progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<ziparch::ExtractReport> {
        let (source_id, path) = crate::parse_src_uri(uri)
            .ok_or_else(|| AurisError::InvalidUri(auris_core::public_link(uri)))?;
        let backend = self
            .backend(&source_id)
            .ok_or_else(|| AurisError::SourceNotFound(source_id.clone()))?;
        let rel = path.trim_matches('/');
        let arc = backend
            .local_path(rel)
            .filter(|p| {
                p.to_str()
                    .map(ziparch::is_supported_archive)
                    .unwrap_or(false)
            })
            .ok_or_else(|| {
                let uri = auris_core::public_link(uri);
                AurisError::other(format!("archive .zip introuvable pour {uri}"))
            })?;
        let stem = arc
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".to_string());
        let dest = arc
            .parent()
            .map(|p| p.join(stem))
            .ok_or_else(|| AurisError::other("archive sans dossier parent"))?;
        let arc2 = arc.clone();
        let dest2 = dest.clone();
        tokio::task::spawn_blocking(move || {
            ziparch::extract_archive(&arc2, &dest2, |done, total| on_progress(done, total))
                .map_err(AurisError::other)
        })
        .await
        .map_err(|e| AurisError::other(format!("extract join: {e}")))?
    }

    /// Lists the sources we can copy to (writable).
    pub fn writable_sources(&self) -> Vec<Source> {
        self.list()
            .into_iter()
            .filter(|s| s.kind.is_writable() && s.enabled)
            .collect()
    }

    /// Relative path of a src:// URI with respect to a folder root.
    pub fn rel_join(dir: &str, name: &str) -> String {
        join_rel(dir, name)
    }
}
