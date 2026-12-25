//! The MPD listener, opened and closed by its switch while Auris runs (#1087).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use auris_core::{DEFAULT_MPD_PORT, MpdError, MpdStatus, MutexExt};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};

use super::handle_conn;
use crate::AppState;

/// The MPD server. It opens nothing until it was given an address.
#[derive(Default)]
pub struct MpdServer(Mutex<Server>);

#[derive(Default)]
struct Server {
    addr: Option<SocketAddr>,
    running: Option<Running>,
    error: Option<MpdError>,
}

/// Emptied to close the port at once, whatever the accept task is doing.
type Slot = Arc<Mutex<Option<TcpListener>>>;

struct Running {
    listener: Slot,
    /// Owns the connections: they end when it does.
    accept: JoinHandle<()>,
}

impl MpdServer {
    /// Address the server opens when it is switched on.
    pub fn listen_on(&self, addr: SocketAddr) {
        self.0.lock_or_recover().addr = Some(addr);
    }

    pub(crate) fn status(&self) -> MpdStatus {
        let server = self.0.lock_or_recover();
        MpdStatus {
            port: server.addr.map_or(DEFAULT_MPD_PORT, |a| a.port()),
            listening: server.running.is_some(),
            error: server.error,
        }
    }
}

impl AppState {
    /// Opens or closes the MPD port, at once. Already as asked: nothing changes,
    /// the connections stay. Needs a Tokio runtime to open it.
    pub fn apply_mpd(&self, on: bool) {
        let mut server = self.mpd.0.lock_or_recover();
        if !on {
            if let Some(running) = server.running.take() {
                running.listener.lock_or_recover().take();
                running.accept.abort();
                tracing::info!("MPD server switched off");
            }
            server.error = None;
            return;
        }
        let (Some(addr), None) = (server.addr, &server.running) else {
            return;
        };
        match bind(addr) {
            Ok(listener) => {
                tracing::info!("MPD server: {addr}");
                let listener = Arc::new(Mutex::new(Some(listener)));
                let accept = tokio::spawn(accept_loop(listener.clone(), self.clone()));
                server.running = Some(Running { listener, accept });
                server.error = None;
            }
            Err(e) => {
                tracing::warn!("MPD server: {addr} not opened: {e}");
                server.error = Some(e.kind().into());
            }
        }
    }
}

/// Bound before returning, so that a taken port is known to the caller.
fn bind(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let listener = std::net::TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    TcpListener::from_std(listener)
}

async fn accept_loop(listener: Slot, state: AppState) {
    let mut clients = JoinSet::new();
    loop {
        let accepted = std::future::poll_fn(|cx| match &*listener.lock_or_recover() {
            Some(l) => l.poll_accept(cx).map(Some),
            None => Poll::Ready(None),
        })
        .await;
        match accepted {
            Some(Ok((sock, peer))) => {
                let state = state.clone();
                clients.spawn(async move {
                    if let Err(e) = handle_conn(sock, state).await {
                        tracing::debug!("mpd {peer}: {e}");
                    }
                });
            }
            Some(Err(e)) => {
                tracing::warn!("MPD server: accept: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            None => return,
        }
        // forget the connections that ended
        while clients.try_join_next().is_some() {}
    }
}
