//! Local source: directory mounted by the OS (NAS over NFS/SMB, USB drive...).

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, create_below, is_audio_file};

use crate::folder::{Call, Folder, FolderFile};
use crate::new_file::NewFile;
use crate::ziparch;
use crate::{SeekRead, SourceBackend, entry_is_dir, make_uri, on_folder};

pub struct LocalSource {
    source: Source,
    files: Files,
    folder: Arc<Folder>,
}

impl LocalSource {
    pub fn new(source: Source) -> Result<Self> {
        let path = match &source.kind {
            auris_core::SourceKind::Local { path } => PathBuf::from(path),
            _ => return Err(AurisError::other("source non locale")),
        };
        Self::with_root(source, path)
    }

    /// Builds a local source rooted at `root` whatever the original kind
    /// (used for USB sources: same access, root = mount point).
    pub fn with_root(source: Source, root: PathBuf) -> Result<Self> {
        require_dir(&root)?;
        Ok(Self::unchecked(source, root))
    }

    /// Without a look at the folder, which may be missing or hang (#1011):
    /// each use of the source says so.
    pub(crate) fn unchecked(source: Source, root: PathBuf) -> Self {
        LocalSource {
            folder: Folder::of(&root),
            files: Files {
                source_id: source.id.clone(),
                root,
            },
            source,
        }
    }

    /// Runs `work` on a thread of the folder, so that a hung one stops nobody.
    async fn run<T: Send + 'static>(
        &self,
        rel_path: &str,
        work: impl FnOnce(&Files, &str, &Call) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (files, rel) = (self.files.clone(), rel_path.to_string());
        self.folder
            .call(move |call| work(&files, &rel, call))
            .await?
    }
}

/// Refuses a folder that is missing or does not answer.
pub(crate) fn require_dir(root: &Path) -> Result<()> {
    let dir = root.to_path_buf();
    if on_folder(root, move || dir.is_dir())? {
        return Ok(());
    }
    Err(missing(root))
}

fn missing(root: &Path) -> AurisError {
    AurisError::other(format!("dossier introuvable: {}", root.display()))
}

/// The files of a source. All of it asks the disk: see [`LocalSource::run`].
#[derive(Clone)]
struct Files {
    source_id: String,
    root: PathBuf,
}

impl Files {
    /// Names the missing root rather than the file looked for below it.
    fn or_missing<T>(&self, done: Result<T>) -> Result<T> {
        done.map_err(|e| {
            if self.root.is_dir() {
                e
            } else {
                missing(&self.root)
            }
        })
    }

    /// Absolute path of a relative path, rejecting any escape from the root
    /// (`..`, absolute paths, Windows prefixes).
    fn abs(&self, rel: &str) -> Result<PathBuf> {
        let rel = rel.trim_start_matches('/');
        let p = Path::new(rel);
        for c in p.components() {
            match c {
                Component::Normal(_) | Component::CurDir => {}
                _ => {
                    return Err(AurisError::InvalidUri(format!(
                        "chemin relatif invalide: {rel}"
                    )));
                }
            }
        }
        Ok(self.root.join(rel))
    }

    /// Creates the missing folders of `dir` below the root, never the root or
    /// its parents: that would write to the system disk (#1020).
    fn create_below_root(&self, dir: &Path) -> Result<()> {
        let below = dir.strip_prefix(&self.root).unwrap_or(Path::new(""));
        create_below(&self.root, below)
            .map(drop)
            .map_err(AurisError::other)
    }

    /// Splits `rel` into (archive file, inner member path) when `rel` points
    /// inside a supported archive (#152): the longest prefix that is an
    /// existing .zip file. Empty `inner` = the archive root itself.
    fn split_archive(&self, rel: &str) -> Option<(PathBuf, String)> {
        let rel = rel.trim_start_matches('/');
        if rel.is_empty() {
            return None;
        }
        let parts: Vec<&str> = rel.split('/').filter(|c| !c.is_empty()).collect();
        if parts.iter().any(|c| *c == ".." || *c == ".") {
            return None;
        }
        let mut prefix = PathBuf::new();
        for (i, c) in parts.iter().enumerate() {
            prefix.push(c);
            let abs = self.root.join(&prefix);
            if ziparch::is_supported_archive(c) && abs.is_file() {
                return Some((abs, parts[i + 1..].join("/")));
            }
        }
        None
    }

    /// Virtual listing of an archive (#152): members under `inner`, with
    /// sub-paths collapsed into directory entries.
    fn list_archive_entries(&self, arc: &Path, inner: &str) -> Result<Vec<BrowseEntry>> {
        let members = ziparch::list_archive(arc).map_err(AurisError::other)?;
        let arc_rel = arc
            .strip_prefix(&self.root)
            .unwrap_or(arc)
            .to_string_lossy()
            .replace('\\', "/");
        let prefix = if inner.is_empty() {
            String::new()
        } else {
            format!("{inner}/")
        };
        let mut out = Vec::new();
        let mut seen_dirs: std::collections::HashSet<String> = std::collections::HashSet::new();
        for m in &members {
            if m.is_dir {
                continue;
            }
            let rest = match m.name.strip_prefix(&prefix) {
                Some(r) if !r.is_empty() => r,
                _ => continue,
            };
            match rest.split_once('/') {
                Some((dir, _)) => {
                    if seen_dirs.insert(dir.to_string()) {
                        out.push(BrowseEntry {
                            name: dir.to_string(),
                            uri: make_uri(&self.source_id, &format!("{arc_rel}/{prefix}{dir}")),
                            is_dir: true,
                            size: None,
                            format: None,
                            is_audio: false,
                            meta: None,
                        });
                    }
                }
                None => out.push(BrowseEntry {
                    name: rest.to_string(),
                    uri: make_uri(&self.source_id, &format!("{arc_rel}/{}", m.name)),
                    is_dir: false,
                    size: Some(m.size),
                    format: None,
                    is_audio: is_audio_file(&m.name),
                    meta: None,
                }),
            }
        }
        out.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
        Ok(out)
    }

    fn create(&self, rel_path: &str) -> Result<NewFile> {
        let path = self.abs(rel_path)?;
        if let Some(parent) = path.parent() {
            self.create_below_root(parent)?;
        }
        NewFile::create(&path)
            .map_err(|e| AurisError::other(format!("creation {}: {e}", path.display())))
    }

    fn list(&self, rel_path: &str, call: &Call) -> Result<Vec<BrowseEntry>> {
        let dir = self.abs(rel_path)?;
        if !dir.is_dir() {
            // #152: inside (or at the root of) an archive -> virtual listing
            if let Some((arc, inner)) = self.split_archive(rel_path) {
                return self.list_archive_entries(&arc, &inner);
            }
        }
        // keeps its kind: a scan tells a refused folder from one that is lost
        let rd = fs::read_dir(&dir)
            .map_err(|e| io::Error::new(e.kind(), format!("lecture {}: {e}", dir.display())))?;
        let mut out = Vec::new();
        for entry in rd.flatten() {
            call.step();
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            // #152: an archive containing audio is browsable like a folder
            let mut is_dir = entry_is_dir(&entry);
            if !is_dir && ziparch::is_supported_archive(&name) && ziparch::archive_has_audio(&path)
            {
                is_dir = true;
            }
            let rel = path
                .strip_prefix(&self.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let size = if is_dir {
                None
            } else {
                fs::metadata(&path).ok().map(|m| m.len())
            };
            out.push(BrowseEntry {
                name,
                uri: make_uri(&self.source_id, &rel),
                is_dir,
                size,
                format: None,
                is_audio: !is_dir && is_audio_file(&rel),
                meta: None,
            });
        }
        out.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
        Ok(out)
    }

    fn open(&self, rel_path: &str, folder: Arc<Folder>) -> Result<Box<dyn SeekRead>> {
        // #152: member of an archive -> streamed decompression, no disk copy
        if let Some((arc, inner)) = self.split_archive(rel_path) {
            if inner.is_empty() {
                return Err(AurisError::InvalidUri(format!(
                    "archive, pas un fichier: {rel_path}"
                )));
            }
            let reader = ziparch::open_member(&arc, &inner).map_err(AurisError::other)?;
            return Ok(Box::new(reader));
        }
        let path = self.abs(rel_path)?;
        let file = File::open(&path)
            .map_err(|e| AurisError::other(format!("ouverture {}: {e}", path.display())))?;
        let file = FolderFile { file, folder };
        Ok(Box::new(BufReader::with_capacity(256 * 1024, file)))
    }

    fn local_path(&self, rel_path: &str) -> Option<PathBuf> {
        match self.split_archive(rel_path) {
            Some((arc, inner)) if inner.is_empty() => Some(arc),
            Some(_) => None, // inside an archive: no real file on disk
            None => self.abs(rel_path).ok(),
        }
    }

    fn size(&self, rel_path: &str) -> Result<Option<u64>> {
        if let Some((arc, inner)) = self.split_archive(rel_path) {
            if inner.is_empty() {
                return Ok(fs::metadata(&arc).ok().map(|m| m.len()));
            }
            let members = ziparch::list_archive(&arc).map_err(AurisError::other)?;
            return Ok(members.iter().find(|m| m.name == inner).map(|m| m.size));
        }
        Ok(fs::metadata(self.abs(rel_path)?).ok().map(|m| m.len()))
    }
}

#[async_trait]
impl SourceBackend for LocalSource {
    fn source(&self) -> &Source {
        &self.source
    }

    fn writable(&self) -> bool {
        true
    }

    async fn mkdir_p(&self, rel_path: &str) -> Result<()> {
        self.run(rel_path, |files, rel, _| {
            files.create_below_root(&files.abs(rel)?)
        })
        .await
    }

    async fn put(
        &self,
        rel_path: &str,
        mut reader: Box<dyn Read + Send>,
        _size: Option<u64>,
    ) -> Result<u64> {
        let mut new = self
            .run(rel_path, |files, rel, _| files.create(rel))
            .await?;
        // here, not in a call: writing or flushing a big file takes its time
        let copied =
            std::io::copy(&mut reader, &mut new.file).and_then(|n| new.file.sync_all().map(|()| n));
        // a copy that failed is removed by the same call
        let done = move |_: &Call| copied.and_then(|n| new.finish().map(|()| n));
        let done = self.folder.call(done).await?;
        done.map_err(|e| AurisError::other(format!("ecriture {rel_path}: {e}")))
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        self.run(rel_path, |files, rel, call| {
            files.or_missing(files.list(rel, call))
        })
        .await
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let folder = self.folder.clone();
        self.run(rel_path, |files, rel, _| {
            files.or_missing(files.open(rel, folder))
        })
        .await
    }

    fn local_path(&self, rel_path: &str) -> Option<PathBuf> {
        // only a path through an archive asks the disk
        if !rel_path.split('/').any(ziparch::is_supported_archive) {
            return self.files.abs(rel_path).ok();
        }
        let (files, rel) = (self.files.clone(), rel_path.to_string());
        self.folder
            .call_blocking(move |_| files.local_path(&rel))
            .ok()?
    }

    async fn size(&self, rel_path: &str) -> Result<Option<u64>> {
        self.run(rel_path, |files, rel, _| files.size(rel)).await
    }
}

/// USB source: a removable drive mounted by the OS, with the same capabilities as a
/// local source (listing + reading + writing for import).
pub struct UsbSource {
    source: Source,
    inner: LocalSource,
}

impl UsbSource {
    pub fn new(source: Source) -> Result<Self> {
        let path = match &source.kind {
            auris_core::SourceKind::Usb { path } => PathBuf::from(path),
            _ => return Err(AurisError::other("source non usb")),
        };
        let inner = LocalSource::with_root(
            Source {
                id: source.id.clone(),
                name: source.name.clone(),
                kind: auris_core::SourceKind::Local {
                    path: path.to_string_lossy().to_string(),
                },
                enabled: source.enabled,
            },
            path,
        )?;
        Ok(UsbSource { source, inner })
    }
}

#[async_trait]
impl SourceBackend for UsbSource {
    fn source(&self) -> &Source {
        &self.source
    }
    fn writable(&self) -> bool {
        true
    }
    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        self.inner.list(rel_path).await
    }
    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        self.inner.open(rel_path).await
    }
    fn local_path(&self, rel_path: &str) -> Option<std::path::PathBuf> {
        self.inner.local_path(rel_path)
    }
    async fn size(&self, rel_path: &str) -> Result<Option<u64>> {
        self.inner.size(rel_path).await
    }
    async fn mkdir_p(&self, rel_path: &str) -> Result<()> {
        self.inner.mkdir_p(rel_path).await
    }
    async fn put(
        &self,
        rel_path: &str,
        reader: Box<dyn Read + Send>,
        size: Option<u64>,
    ) -> Result<u64> {
        self.inner.put(rel_path, reader, size).await
    }
}

pub fn walk_audio_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if p.is_dir() {
                    stack.push(p);
                } else if is_audio_file(&name) {
                    out.push(p);
                }
            }
        }
    }
    out
}
