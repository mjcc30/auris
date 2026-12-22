//! Replies of the server control routes (#896), shared by the server that
//! sends them and the `auris` command line that reads them.

use serde::{Deserialize, Serialize};

/// Reply of `POST /api/server/stop`: the server stops right after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopReply {
    /// Process to wait for before starting another server on the same data.
    pub pid: u32,
    /// Arguments that start the same server again (`auris restart`).
    pub args: Vec<String>,
}

/// Reply of `POST /api/server/reload`: config.toml keys that differed from the
/// running server. Keys only, never their values (some are secrets).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReloadReport {
    /// Applied live.
    pub applied: Vec<String>,
    /// Read at startup only: unchanged until the next restart.
    pub restart_required: Vec<String>,
}
