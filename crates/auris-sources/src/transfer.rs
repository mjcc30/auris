//! Transfer (import) between sources: copies files/folders from one source
//! to another (e.g. NAS -> USB drive, local folder -> SMB NAS...).

use serde::Serialize;

use auris_core::{AurisError, Result};

use crate::manager::SourcesManager;

/// Summary of a copy.
#[derive(Debug, Clone, Serialize)]
pub struct CopyReport {
    /// Number of files copied.
    pub files: usize,
    /// Bytes copied.
    pub bytes: u64,
    /// Directories created.
    pub dirs: usize,
    /// Errors encountered (the copy continues despite them).
    pub errors: Vec<String>,
}

/// Joins a directory path and a name, using `/` separators.
pub fn join_rel(dir: &str, name: &str) -> String {
    let d = dir.trim_matches('/');
    if d.is_empty() {
        name.to_string()
    } else {
        format!("{d}/{name}")
    }
}

/// Copies `from` (file or directory, URI `src://...`) into the directory
/// `to_dir` (URI `src://dst/...` of an existing or to-be-created directory).
pub async fn copy_uri(sources: &SourcesManager, from: &str, to_dir: &str) -> Result<CopyReport> {
    let (src_id, src_rel) =
        crate::parse_src_uri(from).ok_or_else(|| AurisError::InvalidUri(from.into()))?;
    let (dst_id, dst_rel) =
        crate::parse_src_uri(to_dir).ok_or_else(|| AurisError::InvalidUri(to_dir.into()))?;
    if src_id == dst_id && src_rel == dst_rel {
        return Err(AurisError::InvalidUri(
            "source et destination identiques".into(),
        ));
    }
    let dst_backend = sources
        .backend(&dst_id)
        .ok_or_else(|| AurisError::SourceNotFound(dst_id.clone()))?;
    if !dst_backend.writable() {
        return Err(AurisError::other(format!(
            "la source destination '{dst_id}' est en lecture seule"
        )));
    }
    let entry = sources.stat(from).await?;
    let mut report = CopyReport {
        files: 0,
        bytes: 0,
        dirs: 0,
        errors: Vec::new(),
    };
    if entry.is_dir {
        copy_dir(
            sources,
            &src_id,
            &src_rel,
            &dst_id,
            &join_rel(&dst_rel, &entry.name),
            &mut report,
        )
        .await;
    } else {
        let dst_rel = join_rel(&dst_rel, &entry.name);
        match copy_file(sources, &src_id, &src_rel, &dst_id, &dst_rel).await {
            Ok(n) => {
                report.files += 1;
                report.bytes += n;
            }
            Err(e) => report.errors.push(format!("{from}: {e}")),
        }
    }
    Ok(report)
}

async fn copy_file(
    sources: &SourcesManager,
    src_id: &str,
    src_rel: &str,
    dst_id: &str,
    dst_rel: &str,
) -> Result<u64> {
    let src = sources
        .backend(src_id)
        .ok_or_else(|| AurisError::SourceNotFound(src_id.to_string()))?;
    let size = src.size(src_rel).await.ok().flatten();
    let reader = sources.open_uri(&crate::make_uri(src_id, src_rel)).await?;
    let dst = sources
        .backend(dst_id)
        .ok_or_else(|| AurisError::SourceNotFound(dst_id.to_string()))?;
    dst.put(dst_rel, reader, size).await
}

async fn copy_dir(
    sources: &SourcesManager,
    src_id: &str,
    src_rel: &str,
    dst_id: &str,
    dst_rel: &str,
    report: &mut CopyReport,
) {
    let dst = match sources.backend(dst_id) {
        Some(b) => b,
        None => {
            report.errors.push(format!("source {dst_id} introuvable"));
            return;
        }
    };
    if let Err(e) = dst.mkdir_p(dst_rel).await {
        report.errors.push(format!("mkdir {dst_rel}: {e}"));
        return;
    }
    report.dirs += 1;
    // explicit stack to avoid async recursion
    let mut stack: Vec<(String, String)> = vec![(src_rel.to_string(), dst_rel.to_string())];
    while let Some((s_rel, d_rel)) = stack.pop() {
        let uri = crate::make_uri(src_id, &s_rel);
        let entries = match sources.browse(&uri).await {
            Ok(e) => e,
            Err(e) => {
                report.errors.push(format!("browse {uri}: {e}"));
                continue;
            }
        };
        for e in entries {
            let child_src = join_rel(&s_rel, &e.name);
            let child_dst = join_rel(&d_rel, &e.name);
            if e.is_dir {
                if let Err(err) = dst.mkdir_p(&child_dst).await {
                    report.errors.push(format!("mkdir {child_dst}: {err}"));
                    continue;
                }
                report.dirs += 1;
                stack.push((child_src, child_dst));
            } else {
                match copy_file(sources, src_id, &child_src, dst_id, &child_dst).await {
                    Ok(n) => {
                        report.files += 1;
                        report.bytes += n;
                    }
                    Err(err) => report.errors.push(format!(
                        "{} -> {}: {err}",
                        crate::make_uri(src_id, &child_src),
                        child_dst
                    )),
                }
            }
        }
    }
}
