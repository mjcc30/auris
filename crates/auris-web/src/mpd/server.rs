//! The MPD listener, opened and closed by its switch while Auris runs (#1087).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use auris_core::{DEFAULT_MPD_PORT, MpdError, MpdStatus, MutexExt, contain_async};
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

use super::conn::serve;
use super::idle::{Counters, Follower};
use crate::AppState;

/// Connections at once, as MPD by default. One more is closed without a word.
const MAX_CLIENTS: usize = 100;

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
                let follower = Follower::new(self);
                let accept = tokio::spawn(accept_loop(listener.clone(), self.clone(), follower));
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
    let socket = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    // as the standard library: on Windows it would share a taken port
    #[cfg(not(windows))]
    socket.set_reuseaddr(true)?;
    // the connections inherit it: a phone that left while it waited is noticed
    socket.set_keepalive(true)?;
    socket.bind(addr)?;
    socket.listen(128)
}

async fn accept_loop(listener: Slot, state: AppState, follower: Follower) {
    let (counters, told) = watch::channel(Counters::default());
    // apart from the clients: it ends with this task too
    let mut following = JoinSet::new();
    following.spawn(follower.run(state.clone(), counters));
    let mut clients = JoinSet::new();
    loop {
        let accepted = std::future::poll_fn(|cx| match &*listener.lock_or_recover() {
            Some(l) => l.poll_accept(cx).map(Some),
            None => Poll::Ready(None),
        })
        .await;
        // forget the connections that ended
        while clients.try_join_next().is_some() {}
        match accepted {
            Some(Ok((_, peer))) if clients.len() >= MAX_CLIENTS => {
                tracing::warn!("MPD server: {peer} refused, {MAX_CLIENTS} clients already");
            }
            Some(Ok((sock, peer))) => {
                let (state, told) = (state.clone(), told.clone());
                clients.spawn(async move {
                    // a panic closes this connection only (#1129)
                    if let Ok(Err(e)) = contain_async(serve(sock, state, told)).await {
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
    }
}
