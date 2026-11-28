//! Source SMB/CIFS: acces direct a un partage NAS (Synology, QNAP, TrueNAS...).
//!
//! Toute l'I/O passe par un thread worker dedie qui possede le client SMB
//! et un runtime tokio current_thread. Le `SmbFile` expose un Read+Seek
//! synchrone au moteur de lecture via des requetes `read_at` par plages.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::mpsc::{channel, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use async_trait::async_trait;
use auris_core::{is_audio_file, AurisError, BrowseEntry, Result, Source, SourceKind};

use crate::{make_uri, SeekRead, SourceBackend};

const MAX_READ: u32 = 512 * 1024;
/// Timeout de connexion TCP/SMB (le NAS ne répond pas : éteint, veille...).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Timeout de chaque opération I/O SMB (list, open, read_at, write...).
const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// Timeout côté appelant (thread lecteur) : un peu plus long que le timeout
/// I/O interne. Sans ça, un serveur mort bloque le thread de lecture — et
/// l'UI — indéfiniment.
const CALL_TIMEOUT: Duration = Duration::from_secs(45);

/// Exécute une opération SMB avec timeout : un NAS en veille ou planté ne
/// doit pas bloquer le worker (et donc toutes les lectures) indéfiniment.
async fn io<T, F>(timeout: Duration, what: String, fut: F) -> Result<T>
where
    F: std::future::Future<Output = std::result::Result<T, smb2::Error>>,
{
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(AurisError::Network(format!("{what}: {e}"))),
        Err(_) => Err(AurisError::Network(format!(
            "{what}: délai dépassé (timeout {} s) — le serveur SMB ne répond plus (NAS éteint ou en veille ?)",
            timeout.as_secs()
        ))),
    }
}

enum Job {
    List {
        path: String,
        tx: SyncSender<Result<Vec<(String, u64, bool)>>>,
    },
    Open {
        path: String,
        tx: SyncSender<Result<(u64, u64)>>,
    },
    ReadAt {
        handle: u64,
        offset: u64,
        len: u32,
        tx: SyncSender<Result<Vec<u8>>>,
    },
    Close {
        handle: u64,
    },
    OpenWrite {
        path: String,
        tx: SyncSender<Result<u64>>,
    },
    WriteChunk {
        handle: u64,
        data: Vec<u8>,
        tx: SyncSender<Result<()>>,
    },
    FinishWrite {
        handle: u64,
        tx: SyncSender<Result<u64>>,
    },
    CloseWrite {
        handle: u64,
    },
    Mkdir {
        path: String,
        tx: SyncSender<Result<()>>,
    },
}

struct Worker {
    tx: Sender<Job>,
    _handle: JoinHandle<()>,
}

/// Reçoit la réponse d'un job avec timeout : si le worker est bloqué ou mort,
/// le thread appelant (lecture audio) ne doit pas attendre indéfiniment.
fn recv_res<T>(rx: Receiver<Result<T>>) -> Result<T> {
    match rx.recv_timeout(CALL_TIMEOUT) {
        Ok(r) => r,
        Err(_) => Err(AurisError::Network(format!(
            "pas de réponse du worker SMB depuis {} s (worker bloqué ou mort — NAS éteint/veille ?)",
            CALL_TIMEOUT.as_secs()
        ))),
    }
}

impl Worker {
    fn spawn(
        host: &str,
        share: &str,
        user: &str,
        password: &str,
        base_path: &str,
    ) -> Result<Worker> {
        let addr = if host.contains(':') {
            host.to_string()
        } else {
            format!("{}:445", host)
        };
        let (tx, rx) = channel::<Job>();
        let addr2 = addr.clone();
        let share2 = share.to_string();
        let user2 = user.to_string();
        let pass2 = password.to_string();
        let base2 = base_path.trim_matches('/').to_string();
        let handle = std::thread::Builder::new()
            .name("auris-smb".into())
            .spawn(move || run_worker(&addr2, &share2, &user2, &pass2, &base2, rx))
            .map_err(|e| AurisError::other(format!("spawn worker smb: {e}")))?;
        Ok(Worker {
            tx,
            _handle: handle,
        })
    }

    fn call_list(&self, path: String) -> Result<Vec<(String, u64, bool)>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::List { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    fn call_open(&self, path: String) -> Result<(u64, u64)> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::Open { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    fn call_read(&self, handle: u64, offset: u64, len: u32) -> Result<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::ReadAt {
                handle,
                offset,
                len,
                tx,
            })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    fn call_close(&self, handle: u64) {
        let _ = self.tx.send(Job::Close { handle });
    }

    fn call_open_write(&self, path: String) -> Result<u64> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::OpenWrite { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    fn call_write_chunk(&self, handle: u64, data: Vec<u8>) -> Result<()> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::WriteChunk { handle, data, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    fn call_finish_write(&self, handle: u64) -> Result<u64> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::FinishWrite { handle, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    fn call_close_write(&self, handle: u64) {
        let _ = self.tx.send(Job::CloseWrite { handle });
    }

    fn call_mkdir(&self, path: String) -> Result<()> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::Mkdir { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }
}

fn run_worker(
    addr: &str,
    share: &str,
    user: &str,
    password: &str,
    base_path: &str,
    rx: Receiver<Job>,
) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("smb: runtime: {e}");
            return;
        }
    };
    rt.block_on(async move {
        let mut client = match io(
            CONNECT_TIMEOUT,
            format!("connexion {addr}"),
            smb2::connect(addr, user, password),
        )
        .await
        {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("smb: {e}");
                let msg = friendly_connect_error(&e.to_string());
                // Repond l'erreur a tous les jobs restants.
                while let Ok(job) = rx.recv() {
                    respond_err(job, format!("connexion SMB echouee: {msg}"));
                }
                return;
            }
        };
        let mut tree = match io(
            CONNECT_TIMEOUT,
            format!("partage {share}"),
            client.connect_share(share),
        )
        .await
        {
            Ok(t) => t,
            Err(e) => {
                tracing::error!("smb: {e}");
                while let Ok(job) = rx.recv() {
                    respond_err(job, e.to_string());
                }
                return;
            }
        };
        let mut readers: HashMap<u64, smb2::client::stream::FileReader> = HashMap::new();
        let mut writers: HashMap<u64, smb2::client::stream::FileWriter> = HashMap::new();
        let mut next_id: u64 = 1;
        while let Ok(job) = rx.recv() {
            match job {
                Job::List { path, tx } => {
                    let full = join_path(base_path, &path);
                    let res = io(
                        IO_TIMEOUT,
                        format!("list {full}"),
                        client.list_directory(&mut tree, &full),
                    )
                    .await
                    .map(|entries| {
                        entries
                            .into_iter()
                            .map(|e| (e.name, e.size, e.is_directory))
                            .collect::<Vec<_>>()
                    });
                    let _ = tx.send(res);
                }
                Job::Open { path, tx } => {
                    let full = join_path(base_path, &path);
                    let res = io(IO_TIMEOUT, format!("open {full}"), async {
                        let conn = client.connection_for(&tree)?;
                        let fr = smb2::client::stream::open_file_reader(
                            Arc::new(tree.clone()),
                            conn,
                            &full,
                        )
                        .await?;
                        let size = fr.size();
                        let id = next_id;
                        next_id += 1;
                        readers.insert(id, fr);
                        Ok::<(u64, u64), smb2::Error>((id, size))
                    })
                    .await;
                    let _ = tx.send(res);
                }
                Job::ReadAt {
                    handle,
                    offset,
                    len,
                    tx,
                } => {
                    let res = match readers.get(&handle) {
                        Some(fr) => {
                            io(
                                IO_TIMEOUT,
                                "read_at".to_string(),
                                fr.read_at(offset, len as u64),
                            )
                            .await
                        }
                        None => Err(AurisError::Network("handle smb inconnu".into())),
                    };
                    let _ = tx.send(res);
                }
                Job::Close { handle } => {
                    readers.remove(&handle);
                }
                Job::OpenWrite { path, tx } => {
                    let full = join_path(base_path, &path);
                    let res = io(IO_TIMEOUT, format!("open_write {full}"), async {
                        let conn = client.connection_for(&tree)?;
                        let w = smb2::client::stream::open_file_writer(
                            Arc::new(tree.clone()),
                            conn,
                            &full,
                        )
                        .await?;
                        let id = next_id;
                        next_id += 1;
                        writers.insert(id, w);
                        Ok::<u64, smb2::Error>(id)
                    })
                    .await;
                    let _ = tx.send(res);
                }
                Job::WriteChunk { handle, data, tx } => {
                    let res = match writers.get_mut(&handle) {
                        Some(w) => {
                            io(IO_TIMEOUT, "write_chunk".to_string(), w.write_chunk(&data)).await
                        }
                        None => Err(AurisError::Network("handle smb write inconnu".into())),
                    };
                    let _ = tx.send(res);
                }
                Job::FinishWrite { handle, tx } => {
                    let res = match writers.remove(&handle) {
                        Some(w) => io(IO_TIMEOUT, "finish_write".to_string(), w.finish()).await,
                        None => Err(AurisError::Network("handle smb write inconnu".into())),
                    };
                    let _ = tx.send(res);
                }
                Job::CloseWrite { handle } => {
                    writers.remove(&handle);
                }
                Job::Mkdir { path, tx } => {
                    let full = join_path(base_path, &path);
                    let res = io(
                        IO_TIMEOUT,
                        format!("mkdir {full}"),
                        client.create_directory(&tree, &full),
                    )
                    .await;
                    let _ = tx.send(res);
                }
            }
        }
    });
}

fn respond_err(job: Job, msg: String) {
    match job {
        Job::List { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
        Job::Open { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
        Job::ReadAt { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
        Job::Close { .. } => {}
        Job::OpenWrite { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
        Job::WriteChunk { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
        Job::FinishWrite { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
        Job::CloseWrite { .. } => {}
        Job::Mkdir { tx, .. } => {
            let _ = tx.send(Err(AurisError::Network(msg)));
        }
    }
}

/// Traduit les erreurs de connexion SMB les plus courantes en message clair.
fn friendly_connect_error(raw: &str) -> String {
    let m = raw.to_lowercase();
    if m.contains("guest session") {
        return "identifiants refusés par le NAS (il propose une session « invité ») : \
                vérifiez le nom d'utilisateur et le mot de passe, ou laissez le champ \
                utilisateur vide pour un accès invité (souvent en lecture seule)"
            .into();
    }
    if m.contains("refused") || m.contains("10061") {
        return "connexion refusée : vérifiez l'adresse IP, le port 445 et que le \
                service SMB est bien actif sur le NAS"
            .into();
    }
    if m.contains("timed out") || m.contains("timeout") {
        return "délai de connexion dépassé : le NAS ne répond pas (IP, pare-feu, port 445)".into();
    }
    if m.contains("no such host") || m.contains("name or service not known") {
        return "hôte inconnu : vérifiez l'adresse IP du NAS".into();
    }
    raw.to_string()
}

/// Refuse les chemins relatifs qui sortiraient de la racine du partage
/// (anti path-traversal `../`). Pub pour être fuzzée (voir `fuzz/`).
pub fn safe_rel(rel: &str) -> Result<String> {
    let rel = rel.trim_matches('/');
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains('\\') || seg.contains(':') {
            return Err(AurisError::InvalidUri(format!(
                "chemin relatif invalide: {rel}"
            )));
        }
    }
    Ok(rel.to_string())
}

/// True si l'erreur SMB signifie "le dossier existe deja".
fn is_already_exists(e: &AurisError) -> bool {
    let m = e.to_string().to_uppercase();
    m.contains("ALREADY_EXISTS") || m.contains("COLLISION") || m.contains("EXISTS")
}

fn join_path(base: &str, rel: &str) -> String {
    let rel = rel.trim_matches('/');
    if base.is_empty() {
        rel.to_string()
    } else if rel.is_empty() {
        base.to_string()
    } else {
        format!("{}/{}", base, rel)
    }
}

/// Fichier SMB seekable (Read + Seek synchrone, bridge vers le worker async).
pub struct SmbFile {
    worker: Arc<Worker>,
    handle: u64,
    size: u64,
    pos: u64,
}

impl Read for SmbFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let len = std::cmp::min(buf.len() as u64, self.size - self.pos).min(MAX_READ as u64) as u32;
        let data = self
            .worker
            .call_read(self.handle, self.pos, len)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let n = data.len();
        buf[..n].copy_from_slice(&data);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SmbFile {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new = match pos {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(o) => self.size as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        self.pos = new.clamp(0, self.size as i128) as u64;
        Ok(self.pos)
    }
}

impl Drop for SmbFile {
    fn drop(&mut self) {
        self.worker.call_close(self.handle);
    }
}

pub struct SmbSource {
    source: Source,
    base_path: String,
    worker: Arc<Worker>,
}

impl SmbSource {
    pub fn new(source: Source) -> Result<Self> {
        let (host, share, user, password, base_path) = match &source.kind {
            SourceKind::Smb {
                host,
                share,
                user,
                password,
                base_path,
            } => (
                host.clone(),
                share.clone(),
                user.clone(),
                password.clone(),
                base_path.clone(),
            ),
            _ => return Err(AurisError::other("source non smb")),
        };
        let worker = Arc::new(Worker::spawn(&host, &share, &user, &password, &base_path)?);
        Ok(SmbSource {
            source,
            base_path,
            worker,
        })
    }
}

#[async_trait]
impl SourceBackend for SmbSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let entries = self.worker.call_list(rel_path.to_string())?;
        let base = join_path(&self.base_path, rel_path);
        let mut out = Vec::new();
        for (name, size, is_dir) in entries {
            if name.starts_with('.') {
                continue;
            }
            let rel = if base.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", base, name)
            };
            out.push(BrowseEntry {
                name,
                uri: make_uri(&self.source.id, &rel),
                is_dir,
                size: if is_dir { None } else { Some(size) },
                format: None,
                is_audio: !is_dir && is_audio_file(&rel),
            });
        }
        out.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
        Ok(out)
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let (handle, size) = self.worker.call_open(rel_path.to_string())?;
        Ok(Box::new(SmbFile {
            worker: self.worker.clone(),
            handle,
            size,
            pos: 0,
        }))
    }

    async fn size(&self, rel_path: &str) -> Result<Option<u64>> {
        // via une ouverture legere: on liste le parent et on cherche le nom
        let (dir, name) = match rel_path.rsplit_once('/') {
            Some((d, n)) => (d.to_string(), n.to_string()),
            None => (String::new(), rel_path.to_string()),
        };
        let entries = self.worker.call_list(dir)?;
        Ok(entries
            .into_iter()
            .find(|(n, _, is_dir)| *n == name && !is_dir)
            .map(|(_, s, _)| s))
    }

    fn writable(&self) -> bool {
        true
    }

    async fn mkdir_p(&self, rel_path: &str) -> Result<()> {
        let rel = safe_rel(rel_path)?;
        let mut prefix = String::new();
        for seg in rel.split('/') {
            if seg.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            match self.worker.call_mkdir(prefix.clone()) {
                Ok(()) => {}
                Err(e) if is_already_exists(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    async fn put(
        &self,
        rel_path: &str,
        mut reader: Box<dyn Read + Send>,
        _size: Option<u64>,
    ) -> Result<u64> {
        let rel = safe_rel(rel_path)?;
        // cree les parents si besoin
        if let Some((dir, _)) = rel.rsplit_once('/') {
            let mut prefix = String::new();
            for seg in dir.split('/') {
                if seg.is_empty() {
                    continue;
                }
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(seg);
                if let Err(e) = self.worker.call_mkdir(prefix.clone()) {
                    if !is_already_exists(&e) {
                        return Err(e);
                    }
                }
            }
        }
        let handle = self.worker.call_open_write(rel)?;
        let mut buf = vec![0u8; MAX_READ as usize];
        loop {
            let n = reader.read(&mut buf).map_err(|e| {
                self.worker.call_close_write(handle);
                AurisError::other(format!("lecture source: {e}"))
            })?;
            if n == 0 {
                break;
            }
            if let Err(e) = self.worker.call_write_chunk(handle, buf[..n].to_vec()) {
                self.worker.call_close_write(handle);
                return Err(e);
            }
        }
        self.worker.call_finish_write(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::friendly_connect_error;

    #[test]
    fn guest_session_expliquee() {
        let raw = "the server offered a guest session instead of signing in as mjcc. Check the username and password: a Samba server set to `map to guest = bad user` answers a wrong password this way. To sign in as guest, leave the username empty or use `Guest`";
        let msg = friendly_connect_error(raw);
        assert!(msg.contains("identifiants refusés"));
        assert!(msg.contains("vide"));
    }

    #[test]
    fn connexion_refusee_expliquee() {
        let msg = friendly_connect_error("Connection refused (os error 10061)");
        assert!(msg.contains("connexion refusée"));
        assert!(msg.contains("445"));
    }

    #[test]
    fn timeout_explique() {
        let msg = friendly_connect_error("operation timed out");
        assert!(msg.contains("délai"));
    }

    #[test]
    fn hote_inconnu_explique() {
        let msg = friendly_connect_error(
            "failed to lookup address information: Name or service not known",
        );
        assert!(msg.contains("hôte inconnu"));
    }

    #[test]
    fn autre_erreur_laissee_telle_quelle() {
        assert_eq!(friendly_connect_error("weird error"), "weird error");
    }
}
