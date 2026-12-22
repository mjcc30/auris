//! Tail of the log file of the data directory.

use std::fs::File;
use std::io::{ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const BLOCK: u64 = 64 * 1024;
const POLL: Duration = Duration::from_millis(500);

/// The log file of the server whose data directory is `dir`.
pub(super) fn path_in(dir: &Path) -> PathBuf {
    dir.join("logs/auris.log")
}

/// Prints the last `lines` lines of `path`, then the new ones when `follow`.
pub(super) fn print(path: &Path, lines: usize, follow: bool, out: &mut impl Write) -> Result<()> {
    match print_all(path, lines, follow, out) {
        // `auris logs | head`: the reader has what it wanted
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(()),
        r => r,
    }
}

fn print_all(path: &Path, lines: usize, follow: bool, out: &mut impl Write) -> Result<()> {
    let (tail, mut position) = last_lines(path, lines)?;
    out.write_all(&tail)?;
    out.flush()?;
    if !follow {
        return Ok(());
    }
    loop {
        std::thread::sleep(POLL);
        position = copy_new(path, position, out)?;
    }
}

/// Last `lines` lines and the length of the file. Reads from the end: the log
/// is never rotated and may be large.
fn last_lines(path: &Path, lines: usize) -> Result<(Vec<u8>, u64)> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut start = length;
    let mut tail = Vec::new();
    loop {
        if let Some(cut) = start_of_last(&tail, lines) {
            return Ok((tail.split_off(cut), length));
        }
        if start == 0 {
            return Ok((tail, length));
        }
        let size = BLOCK.min(start);
        start -= size;
        file.seek(SeekFrom::Start(start))?;
        let mut block = Vec::new();
        Read::by_ref(&mut file).take(size).read_to_end(&mut block)?;
        block.append(&mut tail);
        tail = block;
    }
}

/// Offset of the last `lines` lines of `text`, `None` when it may hold fewer.
fn start_of_last(text: &[u8], lines: usize) -> Option<usize> {
    if lines == 0 {
        return Some(text.len());
    }
    let body = text.strip_suffix(b"\n").unwrap_or(text);
    body.iter()
        .enumerate()
        .rev()
        .filter(|(_, b)| **b == b'\n')
        .nth(lines - 1)
        .map(|(i, _)| i + 1)
}

/// Copies what was written after `position`, returns the new position.
fn copy_new(path: &Path, position: u64, out: &mut impl Write) -> Result<u64> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    // emptied or replaced since: start over
    let from = if length < position { 0 } else { position };
    if length > from {
        file.seek(SeekFrom::Start(from))?;
        std::io::copy(&mut file.take(length - from), out)?;
        out.flush()?;
    }
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempFile(std::path::PathBuf);
    impl TempFile {
        fn new(tag: &str, content: &[u8]) -> Self {
            let name = format!("auris-logs-896-{tag}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, content).unwrap();
            TempFile(path)
        }
    }
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn tail(path: &Path, lines: usize) -> String {
        let mut out = Vec::new();
        print(path, lines, false, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn prints_the_last_lines_896() {
        let f = TempFile::new("tail", b"one\ntwo\n\nfour\n");
        assert_eq!(tail(&f.0, 0), "");
        assert_eq!(tail(&f.0, 1), "four\n");
        assert_eq!(tail(&f.0, 2), "\nfour\n");
        assert_eq!(tail(&f.0, 4), "one\ntwo\n\nfour\n");
        assert_eq!(tail(&f.0, 99), "one\ntwo\n\nfour\n");
        let unfinished = TempFile::new("unfinished", b"one\ntwo");
        assert_eq!(tail(&unfinished.0, 1), "two");
        assert_eq!(tail(&TempFile::new("empty", b"").0, 5), "");
        assert!(print(Path::new("no/such/log"), 5, false, &mut Vec::new()).is_err());
    }

    #[test]
    fn the_tail_may_span_several_blocks_896() {
        let line = format!("{}\n", "x".repeat(99));
        let count = 3 * BLOCK as usize / line.len();
        let f = TempFile::new(
            "blocks",
            ("first\n".to_string() + &line.repeat(count)).as_bytes(),
        );
        let lines = 2 * BLOCK as usize / line.len();
        assert_eq!(tail(&f.0, lines), line.repeat(lines));
        assert!(tail(&f.0, count + 1).starts_with("first\n"));
    }

    #[test]
    fn follows_what_is_added_and_starts_over_when_emptied_896() {
        let f = TempFile::new("follow", b"one\n");
        let mut out = Vec::new();
        let position = copy_new(&f.0, 4, &mut out).unwrap();
        assert_eq!((position, out.len()), (4, 0));
        std::fs::write(&f.0, b"one\ntwo\n").unwrap();
        let position = copy_new(&f.0, position, &mut out).unwrap();
        assert_eq!((position, out.as_slice()), (8, b"two\n".as_slice()));
        std::fs::write(&f.0, b"new\n").unwrap();
        assert_eq!(copy_new(&f.0, position, &mut out).unwrap(), 4);
        assert_eq!(out, b"two\nnew\n");
    }

    #[test]
    fn a_closed_pipe_is_not_an_error_896() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> Result<usize> {
                Err(ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
        }
        let f = TempFile::new("pipe", b"one\n");
        assert!(print(&f.0, 5, true, &mut Closed).is_ok());
    }
}
