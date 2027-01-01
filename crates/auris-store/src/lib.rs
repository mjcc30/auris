//! Storage of the library (#1166, `docs/en/adr/0004-storage-port.md`): the port,
//! and the adapters behind it. No other crate knows which database is used.

mod convert;
mod error;
mod files;
mod port;
mod sled;
mod sqlite;

pub use self::sled::{DATA_DIRS, FreeBytes, open_sled};
pub use convert::{KeepPicture, open_library};
pub use error::{Result, StoreError};
pub use port::{
    Change, Digest, IndexRead, IndexWrite, KeepPictures, Kept, Lost, OldPictures, RecordKind,
    Store, UserRead, UserWrite, View,
};

#[cfg(test)]
mod contract;
