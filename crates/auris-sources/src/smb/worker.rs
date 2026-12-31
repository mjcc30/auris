//! SMB worker thread: owns the SMB client and a current_thread tokio runtime,
//! and serves the synchronous `SmbFile`/`SmbSource` calls as jobs.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender};
use std::thread::JoinHandle;
use std::time::Duration;

use auris_core::{AurisError, Result, contain_async};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::join_path;
use crate::new_file::hidden_name;

/// TCP/SMB connection timeout (the NAS does not answer: off, asleep...).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Timeout of each SMB I/O operation (list, open, read_at, write...).
const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// Caller-side timeout (reader thread): a bit longer than the internal
/// I/O timeout. Without it, a dead server blocks the reader thread — and
/// the UI — forever.
const CALL_TIMEOUT: Duration = Duration::from_secs(45);

/// Runs an SMB operation with a timeout: a NAS asleep or crashed must not
/// block the worker (and therefore all reads) forever. A panic on what the NAS
/// answered is an error of this operation, the next one is served (#1129).
async fn io<T, F>(timeout: Duration, what: String, fut: F) -> Result<T>
where
    F: std::future::Future<Output = std::result::Result<T, smb2::Error>>,
{
    match contain_async(tokio::time::timeout(timeout, fut)).await? {
        Ok(Ok(v)) => Ok(v),
        // as for a local folder: a scan tells it from a share that is lost
        Ok(Err(e)) if e.kind() == smb2::ErrorKind::AccessDenied => {
            let refused = std::io::ErrorKind::PermissionDenied;
            Err(std::io::Error::new(refused, format!("{what}: {e}")).into())
        }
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

pub(super) struct Worker {
    tx: UnboundedSender<Job>,
    _handle: JoinHandle<()>,
}

/// Receives a job's reply with a timeout: if the worker is stuck or dead,
/// the calling thread (audio playback) must not wait forever.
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
    pub(super) fn spawn(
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
        let (tx, rx) = unbounded_channel::<Job>();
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

    pub(super) fn call_list(&self, path: String) -> Result<Vec<(String, u64, bool)>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::List { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    pub(super) fn call_open(&self, path: String) -> Result<(u64, u64)> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::Open { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    pub(super) fn call_read(&self, handle: u64, offset: u64, len: u32) -> Result<Vec<u8>> {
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

    pub(super) fn call_close(&self, handle: u64) {
        let _ = self.tx.send(Job::Close { handle });
    }

    pub(super) fn call_open_write(&self, path: String) -> Result<u64> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::OpenWrite { path, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    pub(super) fn call_write_chunk(&self, handle: u64, data: Vec<u8>) -> Result<()> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::WriteChunk { handle, data, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    pub(super) fn call_finish_write(&self, handle: u64) -> Result<u64> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx
            .send(Job::FinishWrite { handle, tx })
            .map_err(|_| AurisError::Network("worker smb mort".into()))?;
        recv_res(rx)
    }

    pub(super) fn call_close_write(&self, handle: u64) {
        let _ = self.tx.send(Job::CloseWrite { handle });
    }

    pub(super) fn call_mkdir(&self, path: String) -> Result<()> {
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
    mut rx: UnboundedReceiver<Job>,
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
                // Send the error to all remaining jobs.
                while let Some(job) = next_job(&mut rx).await {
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
                while let Some(job) = next_job(&mut rx).await {
                    respond_err(job, e.to_string());
                }
                return;
            }
        };
        let mut readers: HashMap<u64, smb2::client::stream::FileReader> = HashMap::new();
        // with the hidden name the file has while it is written, then its own
        let mut writers: HashMap<u64, (smb2::client::stream::FileWriter, String, String)> =
            HashMap::new();
        let mut next_id: u64 = 1;
        while let Some(job) = next_job(&mut rx).await {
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
                    let dir = full.rsplit_once('/').map_or("", |(dir, _)| dir);
                    let hidden = join_path(dir, &hidden_name());
                    let res = io(IO_TIMEOUT, format!("open_write {full}"), async {
                        let conn = client.connection_for(&tree)?;
                        let w = smb2::client::stream::open_file_writer(
                            Arc::new(tree.clone()),
                            conn,
                            &hidden,
                        )
                        .await?;
                        let id = next_id;
                        next_id += 1;
                        writers.insert(id, (w, hidden, full.clone()));
                        Ok::<u64, smb2::Error>(id)
                    })
                    .await;
                    let _ = tx.send(res);
                }
                Job::WriteChunk { handle, data, tx } => {
                    let res = match writers.get_mut(&handle) {
                        Some((w, ..)) => {
                            io(IO_TIMEOUT, "write_chunk".to_string(), w.write_chunk(&data)).await
                        }
                        None => Err(AurisError::Network("handle smb write inconnu".into())),
                    };
                    let _ = tx.send(res);
                }
                Job::FinishWrite { handle, tx } => {
                    let Some((w, hidden, full)) = writers.remove(&handle) else {
                        let unknown = "handle smb write inconnu".into();
                        let _ = tx.send(Err(AurisError::Network(unknown)));
                        continue;
                    };
                    let res = io(IO_TIMEOUT, "finish_write".to_string(), async {
                        let size = w.finish().await?;
                        // in one step: the old file is never missing (#1011)
                        let over = smb2::RenameOptions::new().replace_if_exists(true);
                        client.rename_with(&tree, &hidden, &full, over).await?;
                        Ok(size)
                    })
                    .await;
                    let failed = res.is_err();
                    let _ = tx.send(res);
                    if failed {
                        let gone = client.delete_file(&tree, &hidden);
                        let _ = io(IO_TIMEOUT, format!("delete {hidden}"), gone).await;
                    }
                }
                Job::CloseWrite { handle } => {
                    if let Some((w, hidden, _)) = writers.remove(&handle) {
                        let _ = io(IO_TIMEOUT, format!("delete {hidden}"), async {
                            // closed first: an open file may not be deleted
                            w.abort().await?;
                            client.delete_file(&tree, &hidden).await
                        })
                        .await;
                    }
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

/// Waits for the next job; `None` once every sender is gone. Async (#655): a
/// blocking `recv` would freeze the runtime and starve smb2's own tasks.
async fn next_job(rx: &mut UnboundedReceiver<Job>) -> Option<Job> {
    rx.recv().await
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

/// Translates the most common SMB connection errors into a clear message.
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

#[cfg(test)]
mod tests;
