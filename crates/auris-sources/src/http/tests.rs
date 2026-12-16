//! `HttpFile` cannot be dropped during its own read, so closing a handle under
//! a slow read is only reachable through the worker's jobs.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, sync_channel};

use super::*;

/// Fail-safe only: the test never waits this long when it passes.
const GIVE_UP: Duration = Duration::from_secs(10);

fn accept(listener: &TcpListener) -> TcpStream {
    let (mut sock, _) = listener.accept().unwrap();
    let _ = sock.read(&mut [0u8; 8192]).unwrap();
    sock
}

fn answer(mut sock: TcpStream, body: &str) {
    let len = body.len();
    write!(
        sock,
        "HTTP/1.1 206 Partial Content\r\nContent-Length: {len}\r\nContent-Range: bytes 0-{}/10\r\nConnection: close\r\n\r\n{body}",
        len - 1
    )
    .unwrap();
}

#[test]
fn requests_beyond_the_limit_wait_for_a_free_slot() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let (held_tx, held) = channel();
    std::thread::spawn(move || {
        for _ in 0..=MAX_IN_FLIGHT {
            answer(accept(&listener), "0"); // probes
        }
        loop {
            // reads are answered by the test, when it decides to
            if held_tx.send(accept(&listener)).is_err() {
                break;
            }
        }
    });

    let worker = Worker::spawn().unwrap();
    let replies: Vec<_> = (0..=MAX_IN_FLIGHT)
        .map(|_| worker.open(&url).unwrap().0)
        .collect::<Vec<_>>()
        .into_iter()
        .map(|handle| {
            let (tx, rx) = sync_channel(1);
            let job = Job::ReadAt {
                handle,
                offset: 0,
                len: 10,
                tx,
            };
            assert!(worker.tx.send(job).is_ok());
            rx
        })
        .collect();

    let mut socks: Vec<_> = (0..MAX_IN_FLIGHT)
        .map(|_| held.recv_timeout(GIVE_UP).unwrap())
        .collect();
    let deadline = std::time::Instant::now() + GIVE_UP;
    while worker.queued.load(Ordering::SeqCst) == 0 {
        assert!(std::time::Instant::now() < deadline, "no request queued");
        std::thread::yield_now();
    }
    // The extra request is parked on the semaphore, so it cannot have been sent.
    assert_eq!(worker.queued.load(Ordering::SeqCst), 1);
    assert!(held.try_recv().is_err(), "sent without a free slot");

    answer(socks.pop().unwrap(), "0123456789");
    socks.push(
        held.recv_timeout(GIVE_UP)
            .expect("served once a slot is free"),
    );
    for sock in socks {
        answer(sock, "0123456789");
    }
    for rx in replies {
        assert_eq!(rx.recv_timeout(GIVE_UP).unwrap().unwrap(), b"0123456789");
    }
}

#[test]
fn closing_a_handle_during_a_slow_read_forgets_it_for_good() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let (received_tx, received) = channel();
    let (release, released) = channel::<()>();
    std::thread::spawn(move || {
        answer(accept(&listener), "0"); // probe
        let read = accept(&listener);
        received_tx.send(()).unwrap();
        released.recv().unwrap();
        answer(read, "0123456789");
    });

    let worker = Worker::spawn().unwrap();
    let (handle, _) = worker.open(&url).unwrap();
    let (tx, rx) = sync_channel(1);
    let slow = Job::ReadAt {
        handle,
        offset: 0,
        len: 10,
        tx,
    };
    assert!(worker.tx.send(slow).is_ok());
    received.recv_timeout(GIVE_UP).unwrap();
    worker.close(handle);
    release.send(()).unwrap();

    let bytes = rx.recv_timeout(GIVE_UP).unwrap().unwrap();
    assert_eq!(bytes, b"0123456789", "the read in flight completes");
    let after = worker.read_at(handle, 0, 10).unwrap_err().to_string();
    assert!(after.contains("handle http inconnu"), "{after}");
}
