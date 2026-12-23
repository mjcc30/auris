//! Where a download goes: target folder and safe file names.

use std::path::{Path, PathBuf};

use super::DOWNLOADS_SUBDIR;
use crate::AppState;

/// Music folder downloads go to: the first active local or USB source. A
/// missing one is refused at write time, never skipped for the next source.
pub(super) fn music_folder(s: &AppState) -> Option<PathBuf> {
    s.sources.list().iter().find_map(|src| {
        if !src.enabled {
            return None;
        }
        match &src.kind {
            auris_core::SourceKind::Local { path } | auris_core::SourceKind::Usb { path } => {
                Some(PathBuf::from(path))
            }
            _ => None,
        }
    })
}

/// "Downloads" root: first active local source + subfolder.
pub fn local_downloads_root(s: &AppState) -> Option<PathBuf> {
    music_folder(s).map(|folder| folder.join(DOWNLOADS_SUBDIR))
}

/// Refuses to write when the folder of a music source is missing: the disk is
/// away, and creating it would send the files to the system disk (#1010). An
/// empty mount point cannot be told apart and is accepted.
pub(crate) fn require_folder(folder: &Path) -> Result<(), String> {
    if folder.is_dir() {
        return Ok(());
    }
    Err(format!(
        "Folder not found: {}. Nothing was written: plug in the disk or mount the NAS, \
         then try again.",
        folder.display()
    ))
}

/// Creates the folder `name` inside `folder` if needed, never `folder` itself.
pub(crate) fn create_below(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = folder.join(name);
    // `create_dir` creates no parent, even if the disk goes away right now
    if let Err(e) = std::fs::create_dir(&dir)
        && !dir.is_dir()
    {
        require_folder(folder)?;
        return Err(format!("mkdir {}: {e}", dir.display()));
    }
    Ok(dir)
}

/// Builds a safe file name from metadata + uri extension.
pub fn sanitize_file_name(artist: &str, title: &str, uri: &str) -> String {
    let ext = uri
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(5)
        .collect::<String>()
        .to_lowercase();
    let base = {
        let a = artist.trim();
        let t = title.trim();
        let s = if a.is_empty() && t.is_empty() {
            "morceau".to_string()
        } else if a.is_empty() {
            t.to_string()
        } else if t.is_empty() {
            a.to_string()
        } else {
            format!("{a} - {t}")
        };
        let clean: String = s
            .chars()
            .map(|c| match c {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '!' => '_',
                c => c,
            })
            .collect();
        let clean = clean.trim().trim_matches('.').to_string();
        let mut c: String = clean.chars().take(120).collect();
        if c.is_empty() {
            c = "morceau".into();
        }
        c
    };
    if ext.is_empty() {
        base
    } else {
        format!("{base}.{ext}")
    }
}

/// Joins a file name under `root`, refusing any directory traversal
/// (separators, `..`) — the name may come from the URL or persisted JSON
/// (downloads.json).
pub(super) fn safe_join(root: &Path, name: &str) -> Option<PathBuf> {
    // explicit cross-platform rejection: Windows treats '\\' as a separator
    if name.contains(char::from(92)) {
        return None;
    }
    let p = Path::new(name);
    let mut it = p.components();
    match (it.next(), it.next()) {
        (Some(std::path::Component::Normal(_)), None) => Some(root.join(name)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_forbidden_chars() {
        let n = sanitize_file_name("AC/DC", "Back: in? Black!", "http://x/y.mp3?token=abc");
        assert_eq!(n, "AC_DC - Back_ in_ Black_.mp3");
    }

    #[test]
    fn safe_join_rejects_traversal() {
        let root = Path::new("/data/Téléchargements");
        assert!(safe_join(root, "a.mp3").is_some());
        assert!(safe_join(root, ".abc.part").is_some());
        assert!(safe_join(root, "../evil").is_none());
        assert!(safe_join(root, "..").is_none());
        assert!(safe_join(root, "sub/dir.mp3").is_none());
        assert!(safe_join(root, &format!("sub{}dir.mp3", char::from(92))).is_none());
        assert!(safe_join(root, "").is_none());
    }

    #[test]
    fn sanitize_empty_falls_back() {
        assert_eq!(sanitize_file_name("", "", "http://x/y"), "morceau");
        assert_eq!(
            sanitize_file_name("", "Titre", "http://x/y.flac"),
            "Titre.flac"
        );
    }
}
