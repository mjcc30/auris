//! A panic in a lock holder must not freeze the live streams (#615).

use super::*;

fn poison<T: Send>(lock: &Mutex<T>) {
    std::thread::scope(|s| {
        let holder = s.spawn(|| {
            let _guard = lock.lock().unwrap();
            panic!("simulated poison");
        });
        assert!(holder.join().is_err());
    });
    assert!(lock.is_poisoned());
}

#[test]
fn ring_poisoned_before_a_read_still_streams() {
    let ring = LiveRing::new();
    poison(&ring.inner.shared);
    ring.push(b"abc");
    let mut out = [0u8; 3];
    ring.stream("t").read_exact(&mut out).unwrap();
    assert_eq!(&out, b"abc");
}

#[test]
fn reader_waiting_while_the_ring_is_poisoned_still_streams() {
    let ring = LiveRing::new();
    let mut stream = ring.stream("t");
    let reader = std::thread::spawn(move || {
        let mut out = [0u8; 3];
        stream.read_exact(&mut out).map(|()| out)
    });
    // let the reader reach its wait; it is woken with the lock still poisoned
    std::thread::sleep(Duration::from_millis(200));
    poison(&ring.inner.shared);
    ring.inner.cond.notify_all();
    std::thread::sleep(Duration::from_millis(200));
    ring.push(b"abc");
    assert_eq!(&reader.join().unwrap().unwrap(), b"abc");
}
