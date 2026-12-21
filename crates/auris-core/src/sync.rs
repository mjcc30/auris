//! Poison-tolerant access to the std locks (#615).
//!
//! A panic while a `Mutex` or `RwLock` is held poisons it, and every later
//! `.lock().unwrap()` panics too: one small bug freezes a whole feature until
//! the restart. These helpers hand out the data anyway and clear the poison,
//! so each incident is logged once.
//!
//! Never call them from the real-time audio callback (they block, and the log
//! allocates: use `try_lock`/`try_read` there), nor from a `tracing` writer
//! (the log is emitted with the guard held, so it would deadlock on itself).

use std::panic::Location;
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Poison-tolerant [`Mutex::lock`].
pub trait MutexExt<T: ?Sized> {
    #[track_caller]
    fn lock_or_recover(&self) -> MutexGuard<'_, T>;
}

/// Poison-tolerant [`RwLock::read`] and [`RwLock::write`].
pub trait RwLockExt<T: ?Sized> {
    #[track_caller]
    fn read_or_recover(&self) -> RwLockReadGuard<'_, T>;
    #[track_caller]
    fn write_or_recover(&self) -> RwLockWriteGuard<'_, T>;
}

impl<T: ?Sized> MutexExt<T> for Mutex<T> {
    fn lock_or_recover(&self) -> MutexGuard<'_, T> {
        match self.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                self.clear_poison();
                warn_recovered(Location::caller());
                poisoned.into_inner()
            }
        }
    }
}

impl<T: ?Sized> RwLockExt<T> for RwLock<T> {
    fn read_or_recover(&self) -> RwLockReadGuard<'_, T> {
        match self.read() {
            Ok(guard) => guard,
            Err(poisoned) => {
                self.clear_poison();
                warn_recovered(Location::caller());
                poisoned.into_inner()
            }
        }
    }

    fn write_or_recover(&self) -> RwLockWriteGuard<'_, T> {
        match self.write() {
            Ok(guard) => guard,
            Err(poisoned) => {
                self.clear_poison();
                warn_recovered(Location::caller());
                poisoned.into_inner()
            }
        }
    }
}

fn warn_recovered(at: &Location<'_>) {
    tracing::warn!("lock taken at {at} was poisoned by an earlier panic: recovered");
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing::{Event, Metadata, Subscriber, span};

    use super::*;

    /// Runs `hold` in a thread that panics, as a buggy lock holder would.
    fn panic_while(hold: impl FnOnce() + Send + 'static) {
        assert!(std::thread::spawn(hold).join().is_err());
    }

    fn poisoned_mutex() -> Arc<Mutex<i32>> {
        let lock = Arc::new(Mutex::new(1));
        let held = lock.clone();
        panic_while(move || {
            let mut guard = held.lock().unwrap();
            *guard = 2;
            panic!("simulated poison");
        });
        assert!(lock.is_poisoned());
        lock
    }

    fn poisoned_rwlock() -> Arc<RwLock<i32>> {
        let lock = Arc::new(RwLock::new(1));
        let held = lock.clone();
        panic_while(move || {
            let mut guard = held.write().unwrap();
            *guard = 2;
            panic!("simulated poison");
        });
        assert!(lock.is_poisoned());
        lock
    }

    /// Counts the events emitted on the current thread.
    struct CountEvents(Arc<AtomicUsize>);

    impl Subscriber for CountEvents {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn event(&self, _: &Event<'_>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }

    fn events_during(f: impl FnOnce()) -> usize {
        let count = Arc::new(AtomicUsize::new(0));
        tracing::subscriber::with_default(CountEvents(count.clone()), f);
        count.load(Ordering::SeqCst)
    }

    #[test]
    fn healthy_locks_are_plain_locks() {
        let events = events_during(|| {
            let m = Mutex::new(1);
            *m.lock_or_recover() += 1;
            assert_eq!(*m.lock_or_recover(), 2);
            let rw = RwLock::new(1);
            *rw.write_or_recover() += 1;
            assert_eq!(*rw.read_or_recover(), 2);
        });
        assert_eq!(events, 0);
    }

    #[test]
    fn poisoned_mutex_returns_its_data_and_logs_once() {
        let lock = poisoned_mutex();
        let events = events_during(|| {
            assert_eq!(*lock.lock_or_recover(), 2);
            *lock.lock_or_recover() = 3;
            assert_eq!(*lock.lock_or_recover(), 3);
        });
        assert_eq!(events, 1);
        assert!(!lock.is_poisoned());
    }

    #[test]
    fn poisoned_rwlock_is_readable_and_logs_once() {
        let lock = poisoned_rwlock();
        let events = events_during(|| {
            assert_eq!(*lock.read_or_recover(), 2);
            assert_eq!(*lock.read_or_recover(), 2);
        });
        assert_eq!(events, 1);
        assert!(!lock.is_poisoned());
    }

    #[test]
    fn poisoned_rwlock_is_writable_and_logs_once() {
        let lock = poisoned_rwlock();
        let events = events_during(|| {
            *lock.write_or_recover() = 3;
            assert_eq!(*lock.write_or_recover(), 3);
        });
        assert_eq!(events, 1);
        assert!(!lock.is_poisoned());
    }
}
