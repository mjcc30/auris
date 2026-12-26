//! The words of the protocol: lines, arguments, ranges and errors.
//! <https://mpd.readthedocs.io/en/stable/protocol.html>

use std::ops::Range;
use std::str::FromStr;

/// Error codes of MPD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Code {
    Arg = 2,
    Password = 3,
    Permission = 4,
    Unknown = 5,
    NoExist = 50,
    System = 52,
    PlayerSync = 55,
    Exist = 56,
}

/// A refused command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ack {
    pub code: Code,
    pub message: String,
}

pub(super) type CmdResult<T = ()> = Result<T, Ack>;

pub(super) fn ack(code: Code, message: impl Into<String>) -> Ack {
    Ack {
        code,
        message: message.into(),
    }
}

/// An argument that cannot be read.
pub(super) fn bad(message: impl Into<String>) -> Ack {
    ack(Code::Arg, message)
}

impl Ack {
    /// The line that reports it. `rank`: place of the command in its list.
    pub(super) fn line(&self, rank: usize, command: &str) -> String {
        let code = self.code as u32;
        let command = if self.code == Code::Unknown {
            ""
        } else {
            command
        };
        let message = self.message.replace(['\n', '\r'], " ");
        format!("ACK [{code}@{rank}] {{{command}}} {message}\n")
    }
}

/// Splits a line into its command and arguments. Between quotes, a backslash
/// keeps the next character as it is.
pub(super) fn split_line(line: &str) -> CmdResult<(String, Vec<String>)> {
    let mut words = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(first) = chars.next() else {
            break;
        };
        let mut word = String::new();
        if first == '"' {
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some('\\') => word.extend(chars.next()),
                    Some(c) => word.push(c),
                    None => return Err(bad("Missing closing '\"'")),
                }
            }
        } else {
            word.push(first);
            while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                word.push(c);
            }
        }
        words.push(word);
    }
    let mut words = words.into_iter();
    let command = words.next().unwrap_or_default().to_ascii_lowercase();
    Ok((command, words.collect()))
}

pub(super) fn number<T: FromStr>(word: &str) -> CmdResult<T> {
    word.parse()
        .map_err(|_| bad(format!("Integer expected: {word}")))
}

pub(super) fn seconds(word: &str) -> CmdResult<f64> {
    let secs: Option<f64> = word.parse().ok().filter(|s: &f64| s.is_finite());
    secs.ok_or_else(|| bad(format!("Float expected: {word}")))
}

pub(super) fn switch(word: &str) -> CmdResult<bool> {
    match word {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(bad(format!("Boolean (0/1) expected: {word}"))),
    }
}

/// `START:END`, the end left out of the range and optional, or one position.
/// An open end is `usize::MAX`.
pub(super) fn range(word: &str) -> CmdResult<Range<usize>> {
    match word.split_once(':') {
        Some((start, end)) => {
            let start: usize = number(start)?;
            let end = match end {
                "" => usize::MAX,
                end => number(end)?,
            };
            if end < start {
                return Err(bad(format!("Malformed range: {word}")));
            }
            Ok(start..end)
        }
        None => {
            let at: usize = number(word)?;
            Ok(at..at.saturating_add(1))
        }
    }
}

/// The range cut to the end of a list of `len`: an error when it starts past
/// the end, or names one position that is not there.
pub(super) fn within(word: &str, len: usize) -> CmdResult<Range<usize>> {
    let r = range(word)?;
    let one = !word.contains(':');
    if r.start > len || (one && r.start == len) {
        return Err(bad("Bad song index"));
    }
    Ok(r.start..r.end.min(len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(line: &str) -> (String, Vec<String>) {
        split_line(line).unwrap()
    }

    #[test]
    fn a_line_is_a_command_and_its_arguments_1096() {
        let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(split("PLAY 3"), ("play".into(), words(&["3"])));
        assert_eq!(
            split("add \"My  song.flac\"  extra"),
            ("add".into(), words(&["My  song.flac", "extra"]))
        );
        assert_eq!(
            split(r#"find album "Say \"Yes\" \\ No" """#),
            ("find".into(), words(&["album", r#"Say "Yes" \ No"#, ""]))
        );
        // outside quotes nothing is escaped
        assert_eq!(split(r"add a\b").1, words(&[r"a\b"]));
        assert_eq!(split("   "), (String::new(), vec![]));
        assert_eq!(
            split_line("add \"open").unwrap_err(),
            bad("Missing closing '\"'")
        );
    }

    #[test]
    fn ranges_have_an_open_or_excluded_end_1096() {
        assert_eq!(range("2"), Ok(2..3));
        assert_eq!(range("1:4"), Ok(1..4));
        assert_eq!(range("1:"), Ok(1..usize::MAX));
        assert!(range("4:1").is_err());
        assert!(range("-1").is_err());
        assert_eq!(within("1:9", 3), Ok(1..3));
        assert_eq!(within("3:", 3), Ok(3..3));
        assert!(within("3", 3).is_err());
        assert!(within("4:", 3).is_err());
        assert_eq!(within("2", 3), Ok(2..3));
    }

    #[test]
    fn an_ack_names_code_rank_and_command_1096() {
        assert_eq!(bad("no").line(3, "add"), "ACK [2@3] {add} no\n");
        let unknown = ack(Code::Unknown, "unknown command \"x\"");
        assert_eq!(unknown.line(0, "x"), "ACK [5@0] {} unknown command \"x\"\n");
    }
}
