//! Test helper: the environment belongs to the whole process, and the tests of
//! this crate run in parallel threads of one process (#1053).

use std::ffi::{OsStr, OsString};
use std::sync::{Mutex, MutexGuard};

use auris_core::MutexExt;

static ENV: Mutex<()> = Mutex::new(());

/// Held by every test that sets a variable of the crate, or whose result
/// depends on one. Dropped, it puts the variables back, even when the test
/// failed: the next one starts from the same environment.
pub(crate) struct TestEnv {
    old: Vec<(&'static str, Option<OsString>)>,
    _lock: MutexGuard<'static, ()>,
}

impl TestEnv {
    /// Once per test: a second call in the same thread never returns.
    pub(crate) fn lock() -> Self {
        TestEnv {
            old: Vec::new(),
            _lock: ENV.lock_or_recover(),
        }
    }

    pub(crate) fn set(&mut self, name: &'static str, value: impl AsRef<OsStr>) {
        self.old.push((name, std::env::var_os(name)));
        // Edition 2024: unsafe, like `remove_var`
        unsafe { std::env::set_var(name, value) }
    }

    pub(crate) fn remove(&mut self, name: &'static str) {
        self.old.push((name, std::env::var_os(name)));
        unsafe { std::env::remove_var(name) }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        for (name, old) in self.old.drain(..).rev() {
            match old {
                Some(value) => unsafe { std::env::set_var(name, value) },
                None => unsafe { std::env::remove_var(name) },
            }
        }
    }
}

#[test]
fn a_failed_test_leaves_the_environment_as_it_was_1053() {
    const NAME: &str = "AURIS_TEST_ENV_1053";
    let failed = std::thread::spawn(|| {
        let mut env = TestEnv::lock();
        env.set(NAME, "a");
        env.set(NAME, "b");
        panic!("expected by the test");
    });
    assert!(failed.join().is_err());
    let _env = TestEnv::lock();
    assert_eq!(std::env::var_os(NAME), None);
}
