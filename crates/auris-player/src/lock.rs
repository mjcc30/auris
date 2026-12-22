//! Short names for the shared poison-tolerant locks (#613, #615).
//!
//! Not for the audio callback: it only uses `try_read`/`try_write`.

use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use auris_core::{MutexExt, RwLockExt};

#[track_caller]
pub(crate) fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read_or_recover()
}

#[track_caller]
pub(crate) fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write_or_recover()
}

#[track_caller]
pub(crate) fn lock<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock_or_recover()
}
