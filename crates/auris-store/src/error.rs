use auris_core::AurisError;
use thiserror::Error;

/// What can go wrong in a store, whatever the database.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StoreError {
    /// The change is not made, the message is meant for the user.
    #[error("{0}")]
    DiskFull(String),
    /// Another program, or this thread, already has the store.
    #[error("the library is in use: {0}")]
    Busy(String),
    #[error("the library file is damaged: {0}")]
    Damaged(String),
    #[error("the library cannot be written: {0}")]
    ReadOnly(String),
    /// Made by a more recent Auris, and left as it is.
    #[error("the library was made by a more recent Auris (format {0})")]
    NewerVersion(u32),
    #[error("{0}")]
    Io(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

impl From<StoreError> for AurisError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::DiskFull(message) => AurisError::DiskFull(message),
            e => AurisError::Storage(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_keeps_its_own_error() {
        let full = StoreError::DiskFull("Free some space".into());
        assert!(matches!(full.into(), AurisError::DiskFull(m) if m == "Free some space"));
        let newer = AurisError::from(StoreError::NewerVersion(7));
        assert!(matches!(newer, AurisError::Storage(m) if m.contains("format 7")));
    }
}
