use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

// #655: while the worker waits for a job, the runtime must keep driving
// smb2's background tasks (send/receive/keepalive), or the session stalls.
#[test]
fn waiting_for_a_job_lets_runtime_tasks_run() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (tx, mut rx) = unbounded_channel::<Job>();
    let ticked = Arc::new(AtomicBool::new(false));
    let ticked2 = ticked.clone();
    let sender = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let _ = tx.send(Job::Close { handle: 1 });
    });
    let (got_job, ticked_before) = rt.block_on(async move {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            ticked2.store(true, Ordering::SeqCst);
        });
        let job = next_job(&mut rx).await;
        (job.is_some(), ticked.load(Ordering::SeqCst))
    });
    sender.join().unwrap();
    assert!(got_job);
    assert!(
        ticked_before,
        "a runtime task starved while waiting for a job"
    );
}

#[test]
fn guest_session_expliquee() {
    let raw = "the server offered a guest session instead of signing in as mjcc. Check the username and password: a Samba server set to `map to guest = bad user` answers a wrong password this way. To sign in as guest, leave the username empty or use `Guest`";
    let msg = friendly_connect_error(raw);
    assert!(msg.contains("identifiants refusés"));
    assert!(msg.contains("vide"));
}

#[test]
fn connexion_refusee_expliquee() {
    let msg = friendly_connect_error("Connection refused (os error 10061)");
    assert!(msg.contains("connexion refusée"));
    assert!(msg.contains("445"));
}

#[test]
fn timeout_explique() {
    let msg = friendly_connect_error("operation timed out");
    assert!(msg.contains("délai"));
}

#[test]
fn hote_inconnu_explique() {
    let msg =
        friendly_connect_error("failed to lookup address information: Name or service not known");
    assert!(msg.contains("hôte inconnu"));
}

#[test]
fn autre_erreur_laissee_telle_quelle() {
    assert_eq!(friendly_connect_error("weird error"), "weird error");
}
