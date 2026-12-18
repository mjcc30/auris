//! Poison-tolerant lock helpers (`#613`, same pattern as `ffmpeg::SharedReader`).
//!
//! If a thread panics while holding a `RwLock` or `Mutex`, recovering the inner
//! guard via `PoisonError::into_inner` keeps playback and state queries alive
//! instead of cascading panics across every reader/writer.

use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

pub(crate) fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn lock<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}
