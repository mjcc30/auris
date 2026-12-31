//! What a panic stops (#1129): the request or the job it happened in when the
//! code says so with [`contain`], and the whole process everywhere else.
//!
//! Safe by default: a thread or a task nobody waits for (player engine, audio
//! output, alarms…) must not die in silence, so [`abort_on_panic`] ends the
//! process and the service starts it again. [`contain`] is only for work whose
//! error somebody receives. The state it shares must be usable afterwards: a
//! "running" flag has to be released on the error path too.

use std::cell::Cell;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;

use crate::{AurisError, Result};

thread_local! {
    /// Whether somebody on this thread receives the panic as an error.
    static CONTAINED: Cell<bool> = const { Cell::new(false) };
}

/// Gives the flag its previous value back, also while a panic unwinds.
struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        CONTAINED.set(self.0);
    }
}

/// Runs `f`; a panic in it becomes [`AurisError::Internal`], its details go to
/// the log. Not carried to the threads and tasks that `f` starts.
pub fn contain<T>(f: impl FnOnce() -> T) -> Result<T> {
    let _restore = Restore(CONTAINED.replace(true));
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| AurisError::Internal)
}

/// [`contain`] for a future. The thread is only marked while the future runs,
/// never across an `await`: another task may run there meanwhile, and this one
/// may go on elsewhere.
pub async fn contain_async<F: Future>(future: F) -> Result<F::Output> {
    let mut future = pin!(future);
    poll_fn(|cx| match contain(|| future.as_mut().poll(cx)) {
        Ok(poll) => poll.map(Ok),
        Err(e) => Poll::Ready(Err(e)),
    })
    .await
}

/// From now on every panic is logged, and ends the process unless it is
/// contained. The hook runs before the stack unwinds: a panic in an audio
/// callback never crosses the code of the system.
pub fn abort_on_panic() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // on stderr first, whatever the log filter lets through
        print(info);
        let contained = CONTAINED.get();
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let what = info.to_string().replace('\n', " ");
        if contained {
            tracing::error!("thread {name} {what} (contained: only this request or job fails)");
        } else {
            tracing::error!("thread {name} {what} (Auris stops)");
            std::process::abort();
        }
    }));
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Output};
    use std::task::{Context, Waker};

    use super::*;

    const CASE: &str = "AURIS_TEST_PANIC_CASE";

    /// Runs `case` of [`child`] in another process, where a panic may abort.
    fn run(case: &str) -> Output {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "contain::tests::child", "--nocapture"])
            .env(CASE, case)
            .output()
            .unwrap()
    }

    fn pending_once() -> impl Future<Output = ()> {
        let mut waited = false;
        poll_fn(move |_| {
            if std::mem::replace(&mut waited, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
    }

    /// Not a test by itself: what [`run`] starts.
    #[test]
    fn child() {
        let Ok(case) = std::env::var(CASE) else {
            return;
        };
        abort_on_panic();
        let poll = |f: &mut std::pin::Pin<Box<dyn Future<Output = Result<()>>>>| {
            f.as_mut().poll(&mut Context::from_waker(Waker::noop()))
        };
        let mut future: std::pin::Pin<Box<dyn Future<Output = Result<()>>>> =
            Box::pin(contain_async(async {
                pending_once().await;
                panic!("after an await");
            }));
        match case.as_str() {
            "contained" => assert!(contain(|| panic!("boom")).is_err()),
            "future" => {
                assert!(poll(&mut future).is_pending());
                assert!(matches!(poll(&mut future), Poll::Ready(Err(_))));
            }
            "between two polls" => {
                assert!(poll(&mut future).is_pending());
                panic!("another task of the same thread");
            }
            "after a contained one" => {
                assert!(contain(|| panic!("boom")).is_err());
                panic!("not contained");
            }
            "thread" => {
                let _ = contain(|| std::thread::spawn(|| panic!("not carried")).join());
            }
            "nested" => {
                let inner = contain(|| {
                    assert!(contain(|| panic!("inner")).is_err());
                    panic!("outer")
                });
                assert!(inner.is_err());
            }
            other => unreachable!("{other}"),
        }
        println!("still running");
    }

    fn survives(case: &str) -> bool {
        let out = run(case);
        let running = String::from_utf8_lossy(&out.stdout).contains("still running");
        assert_eq!(out.status.success(), running, "{case}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("panicked at"));
        running
    }

    #[test]
    fn a_contained_panic_is_an_error_and_the_process_goes_on() {
        assert!(survives("contained"));
        assert!(survives("nested"));
    }

    #[test]
    fn a_future_stays_contained_after_an_await() {
        assert!(survives("future"));
    }

    #[test]
    fn any_other_panic_ends_the_process() {
        assert!(!survives("between two polls"));
        assert!(!survives("after a contained one"));
        assert!(!survives("thread"));
    }

    #[test]
    fn the_error_does_not_show_the_panic() {
        let e = contain(|| panic!("secret detail")).unwrap_err();
        assert!(matches!(e, AurisError::Internal));
        assert!(!e.to_string().contains("secret"));
    }

    #[test]
    fn work_without_a_panic_is_untouched() {
        assert_eq!(contain(|| 3).unwrap(), 3);
        let mut f = pin!(contain_async(async { 4 }));
        let polled = f.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(matches!(polled, Poll::Ready(Ok(4))));
    }
}
