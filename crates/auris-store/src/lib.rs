//! Storage of the library (#1166, `docs/en/adr/0004-storage-port.md`): the port,
//! and the adapters behind it. No other crate knows which database is used.

mod error;
mod port;
mod sqlite;

pub use error::{Result, StoreError};
pub use port::{Change, Digest, IndexRead, IndexWrite, Store, UserRead, UserWrite, View};
pub use sqlite::open_sqlite;

#[cfg(test)]
mod contract;
