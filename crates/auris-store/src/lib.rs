//! Storage of the library (#1166, `docs/en/adr/0004-storage-port.md`): the port,
//! and the adapters behind it. No other crate knows which database is used.

mod error;
mod port;
mod sled;
mod sqlite;

#[doc(hidden)] // until the index of auris-library is behind the port too
pub use self::sled::sled_on;
pub use self::sled::{DATA_DIRS, FreeBytes, open_sled};
pub use error::{Result, StoreError};
pub use port::{
    Change, Digest, IndexRead, IndexWrite, KeepPictures, OldPictures, Store, UserRead, UserWrite,
    View,
};
pub use sqlite::open_sqlite;

#[cfg(test)]
mod contract;
