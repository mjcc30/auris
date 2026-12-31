//! A writer in a process of its own, killed at random moments on the same files.

use std::hash::{BuildHasher, RandomState};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use auris_core::HistoryEntry;

use super::{Folder, Open, Rng, album, setting, track};
use crate::{Change, Store};

/// Folder of the writer; set in the child only.
const CHILD: &str = "AURIS_STORE_WRITER";
/// Each change writes the records of one of them.
const KEYS: u64 = 40;
const PLAYS: usize = 25;

/// Text that follows from `n`, of 0 to 20 KB: some records take several pages.
fn text(n: u64) -> String {
    let mut r = Rng(n);
    let words = r.below(if n.is_multiple_of(10) { 1200 } else { 60 });
    (0..words).map(|_| format!("{:016x} ", r.next())).collect()
}

/// Four records in three tables of the index and of the user data.
fn write(c: &mut dyn Change, n: u64) {
    let id = (n % KEYS).to_string();
    let mut t = track(&id, &format!("src://music/{n}"), "a", "b");
    (t.title, t.lyrics) = (n.to_string(), Some(text(n)));
    c.put_track(&t).unwrap();
    c.put_album(&format!("key {n}"), &album(&id, "a", &n.to_string()))
        .unwrap();
    let play = HistoryEntry {
        track_id: id.clone(),
        played_at: n.cast_signed(),
    };
    c.add_play(&play, PLAYS).unwrap();
    c.set_match_choice(&id, Some(&text(n))).unwrap();
}

fn write_for_ever(store: &dyn Store) {
    let mut out = std::io::stdout();
    let mut say = |line: String| {
        // libtest leaves its own line open
        write!(out, "\n{line}\n").unwrap();
        out.flush().unwrap();
    };
    let last = store.view().unwrap().history().unwrap();
    let mut n = last.last().map_or(0, |e| e.played_at.cast_unsigned());
    say("open".into());
    std::thread::scope(|s| {
        // so that a checkpoint meets a reader
        s.spawn(|| {
            loop {
                store.long_view().unwrap().each_track(&mut drop).unwrap();
            }
        });
        loop {
            n += 1;
            let mut c = store.change().unwrap();
            write(&mut *c, n);
            c.commit().unwrap();
            say(n.to_string());
        }
    });
}

/// The store holds the changes 1 to n, whole, for one n: returns it.
fn check(store: &dyn Store) -> u64 {
    let v = store.view().unwrap();
    let plays = v.history().unwrap();
    let top = plays.last().map_or(0, |e| e.played_at.cast_unsigned());
    let first = (top + 1).saturating_sub(PLAYS as u64).max(1);
    let numbers: Vec<u64> = plays.iter().map(|e| e.played_at.cast_unsigned()).collect();
    assert_eq!(numbers, (first..=top).collect::<Vec<_>>(), "plays");
    for key in 0..KEYS {
        // the last change of this key
        let n = (top + 1).saturating_sub(KEYS).max(1)..=top;
        let n = n.into_iter().find(|n| n % KEYS == key);
        let id = key.to_string();
        let t = v.track(&id).unwrap();
        let title = n.map(|n| n.to_string());
        assert_eq!(t.as_ref().map(|t| &t.title), title.as_ref(), "track {key}");
        assert_eq!(v.album(&id).unwrap().map(|a| a.title), title, "album {key}");
        let words = n.map(text);
        assert_eq!(t.and_then(|t| t.lyrics), words, "lyrics {key}");
        assert_eq!(v.match_choice(&id).unwrap(), words, "choice {key}");
        if let Some(n) = n {
            let by_uri = v.track_by_uri(&format!("src://music/{n}")).unwrap();
            assert_eq!(by_uri.map(|t| t.id).as_ref(), Some(&id));
            let by_key = v.album_by_key(&format!("key {n}")).unwrap();
            assert_eq!(by_key.map(|a| a.id), Some(id));
        }
    }
    let known = top.min(KEYS);
    assert_eq!(v.track_count().unwrap() as u64, known);
    assert_eq!(v.albums().unwrap().len() as u64, known);
    assert_eq!(v.damaged(), 0);
    top
}

/// Killed with the test, if the test fails.
struct Writer(Child);

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        // its files are free once it has ended
        let _ = self.0.wait();
    }
}

fn writer(test: &str, folder: &Path) -> Writer {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--include-ignored"])
        .env(CHILD, folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    Writer(child.unwrap())
}

/// A moment inside a change, too short for a sleep.
fn spin(r: &mut Rng, most: Duration) {
    let end = Instant::now() + Duration::from_nanos(r.below(most.as_nanos() as u64));
    while Instant::now() < end {
        std::hint::spin_loop();
    }
}

/// `test` is the full name of the test that calls this: the writer is the same
/// test in another process. `AURIS_STORE_KILLS` changes how many.
pub(crate) fn kills(open: Open, test: &str, times: u64) {
    if let Some(folder) = std::env::var_os(CHILD) {
        // else the thread that reads would keep a failed writer alive
        std::panic::set_hook(Box::new(|failure| {
            eprintln!("{failure}");
            std::process::exit(1);
        }));
        write_for_ever(&*open(&PathBuf::from(folder)).unwrap());
        return;
    }
    let folder = Folder::new();
    let seed = setting("AURIS_STORE_SEED", RandomState::new().hash_one(0) >> 1);
    println!("AURIS_STORE_SEED={seed}");
    let mut r = Rng(seed);
    let (mut last, mut confirmed, mut half_way) = (0, 0, 0);
    let times = setting("AURIS_STORE_KILLS", times);
    for kill in 0..times {
        let mut child = writer(test, &folder.0);
        let out = child.0.stdout.take().unwrap();
        let mut lines = BufReader::new(out).lines().map_while(Result::ok);
        // one in ten comes while the store opens
        let said = if kill % 10 == 9 {
            spin(&mut r, Duration::from_millis(60));
            None
        } else {
            assert!(lines.any(|l| l == "open"), "kill {kill}: no writer");
            let wanted = r.below(40) as usize;
            let said = lines.by_ref().filter_map(|l| l.parse::<u64>().ok());
            let said = said.take(wanted).last();
            spin(&mut r, Duration::from_millis(5));
            said
        };
        drop(child);
        // what it said before the end is confirmed too
        let said = lines.filter_map(|l| l.parse().ok()).last().or(said);
        let said = said.unwrap_or(last);
        let top = check(&*open(&folder.0).unwrap());
        assert!(
            top >= said,
            "kill {kill}: {said} was confirmed, {top} found"
        );
        assert!(top <= said + 1, "kill {kill}: {top} found after {said}");
        confirmed += said.saturating_sub(last);
        half_way += u64::from(top > said);
        last = top;
    }
    assert!(confirmed > 0 || times == 0, "nothing was written");
    println!(
        "{times} kills, {confirmed} confirmed changes: none lost, no half change, no wrong value \
         ({half_way} on the disk but not confirmed yet)"
    );
}
