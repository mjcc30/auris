//! Reads the two ways a client says which songs it wants: `TYPE VALUE` pairs,
//! and expressions such as `((Album == "x") AND (!(artist == "y")))`.

use std::iter::Peekable;
use std::str::Chars;

use auris_core::{Compare, Field, Roots, TrackFilter, TrackOrder};

use super::format::{NamedTag, tag_by_name};
use super::protocol::{CmdResult, bad, number, range};

/// Beyond this depth an expression is refused: each level is a call.
const MAX_DEPTH: usize = 32;

/// What a command asks of the library.
#[derive(Debug)]
pub(super) struct Query {
    pub filter: TrackFilter,
    pub sort: Option<(TrackOrder, bool)>,
    pub window: Option<std::ops::Range<usize>>,
    /// Tags to group by, in the order they were asked.
    pub group: Vec<NamedTag>,
}

/// `folded`: case and accents do not count, and a pair matches a part of the
/// value (`search`); otherwise it matches the whole value (`find`).
pub(super) fn parse(args: &[String], roots: &Roots, folded: bool) -> CmdResult<Query> {
    let mut query = Query {
        filter: TrackFilter::All(Vec::new()),
        sort: None,
        window: None,
        group: Vec::new(),
    };
    let mut all = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg.starts_with('(') {
            all.push(expression(arg, roots, folded)?);
            continue;
        }
        let Some(value) = args.next() else {
            return Err(bad("Incorrect number of filter arguments"));
        };
        match arg.to_ascii_lowercase().as_str() {
            "sort" => query.sort = order(value)?,
            "window" => query.window = Some(range(value)?),
            "group" => query
                .group
                .push(tag_by_name(value).ok_or_else(|| bad("Unknown tag type"))?),
            word => {
                let compare = match folded {
                    true => Compare::Contains,
                    false => Compare::Equals,
                };
                all.push(condition(word, compare, value, roots, folded)?);
            }
        }
    }
    query.filter = TrackFilter::All(all);
    Ok(query)
}

/// `None` by a tag that no song has: all are equal.
fn order(word: &str) -> CmdResult<Option<(TrackOrder, bool)>> {
    let (name, descending) = match word.strip_prefix('-') {
        Some(name) => (name, true),
        None => (word, false),
    };
    let order = match name.to_ascii_lowercase().as_str() {
        "added" => Some(TrackOrder::Added),
        "last-modified" => Some(TrackOrder::Modified),
        _ => {
            let named = tag_by_name(name).ok_or_else(|| bad("Unknown sort tag"))?;
            named.tag.map(TrackOrder::Tag)
        }
    };
    Ok(order.map(|order| (order, descending)))
}

/// One condition: `word` is what it looks at.
fn condition(
    word: &str,
    compare: Compare,
    value: &str,
    roots: &Roots,
    folded: bool,
) -> CmdResult<TrackFilter> {
    let field = match word.to_ascii_lowercase().as_str() {
        "base" => return Ok(TrackFilter::Under(place(value, roots))),
        "added-since" => return Ok(TrackFilter::AddedSince(time(value)?)),
        "any" => Field::Any,
        "file" | "filename" => Field::File,
        word => match tag_by_name(word)
            .ok_or_else(|| bad("Unknown filter type"))?
            .tag
        {
            Some(tag) => Field::Tag(tag),
            // empty for every song
            None if value.is_empty() => return Ok(TrackFilter::All(Vec::new())),
            None => return Ok(TrackFilter::Not(Box::new(TrackFilter::All(Vec::new())))),
        },
    };
    let value = match field {
        Field::File if compare == Compare::Equals => place(value, roots),
        _ => value.to_string(),
    };
    Ok(TrackFilter::field(field, compare, &value, folded))
}

/// A path as the tree writes it, from what a client sends.
pub(super) fn place(path: &str, roots: &Roots) -> String {
    let path = roots.path(path);
    match path.contains("://") {
        true => path.into_owned(),
        false => path.trim_matches('/').to_string(),
    }
}

/// Unix seconds, or ISO 8601.
fn time(value: &str) -> CmdResult<i64> {
    if let Ok(secs) = number::<i64>(value) {
        return Ok(secs);
    }
    let at = chrono::DateTime::parse_from_rfc3339(value);
    at.map(|at| at.timestamp())
        .map_err(|_| bad(format!("Malformed time stamp: {value}")))
}

fn expression(text: &str, roots: &Roots, folded: bool) -> CmdResult<TrackFilter> {
    let mut parser = Parser {
        chars: text.chars().peekable(),
        roots,
        folded,
    };
    let filter = parser.group(0)?;
    parser.space();
    match parser.chars.next() {
        None => Ok(filter),
        Some(_) => Err(bad("Unparsed garbage after expression")),
    }
}

struct Parser<'a> {
    chars: Peekable<Chars<'a>>,
    roots: &'a Roots,
    folded: bool,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.chars.next_if(|c| c.is_whitespace()).is_some() {}
    }

    fn expect(&mut self, wanted: char) -> CmdResult {
        self.space();
        match self.chars.next_if_eq(&wanted) {
            Some(_) => Ok(()),
            None => Err(bad(format!("'{wanted}' expected"))),
        }
    }

    /// Letters, digits and the signs of the operators.
    fn word(&mut self) -> String {
        self.space();
        let mut word = String::new();
        while let Some(c) = self
            .chars
            .next_if(|&c| !c.is_whitespace() && !"()\"'".contains(c))
        {
            word.push(c);
        }
        word
    }

    fn quoted(&mut self) -> CmdResult<String> {
        self.space();
        let Some(quote) = self.chars.next_if(|&c| c == '"' || c == '\'') else {
            return Err(bad("Quoted string expected"));
        };
        let mut value = String::new();
        loop {
            match self.chars.next() {
                Some(c) if c == quote => return Ok(value),
                Some('\\') => value.extend(self.chars.next()),
                Some(c) => value.push(c),
                None => return Err(bad("Closing quote not found")),
            }
        }
    }

    /// `( … )`.
    fn group(&mut self, depth: usize) -> CmdResult<TrackFilter> {
        if depth > MAX_DEPTH {
            return Err(bad("Expression too deep"));
        }
        self.expect('(')?;
        self.space();
        let filter = match self.chars.peek() {
            Some('!') => {
                self.chars.next();
                TrackFilter::Not(Box::new(self.group(depth + 1)?))
            }
            Some('(') => {
                let mut all = vec![self.group(depth + 1)?];
                loop {
                    self.space();
                    if self.chars.peek() == Some(&')') {
                        break;
                    }
                    if !self.word().eq_ignore_ascii_case("and") {
                        return Err(bad("'AND' expected"));
                    }
                    all.push(self.group(depth + 1)?);
                }
                TrackFilter::All(all)
            }
            _ => self.comparison()?,
        };
        self.expect(')')?;
        Ok(filter)
    }

    fn comparison(&mut self) -> CmdResult<TrackFilter> {
        let what = self.word();
        if what.eq_ignore_ascii_case("base") || what.ends_with("-since") {
            let value = self.quoted()?;
            return condition(&what, Compare::Equals, &value, self.roots, self.folded);
        }
        let operator = self.word().to_ascii_lowercase();
        let value = self.quoted()?;
        let (negated, operator) = match operator.as_str() {
            "!=" => (true, "=="),
            o => match o.strip_prefix('!') {
                Some(o) => (true, o),
                None => (false, o),
            },
        };
        // `_cs` and `_ci` say whether the case counts, whatever the command
        let (operator, folded) = match operator.rsplit_once('_') {
            Some((o, "cs")) => (o, false),
            Some((o, "ci")) => (o, true),
            _ => (operator, self.folded),
        };
        let compare = match operator {
            "==" | "eq" => Compare::Equals,
            "contains" => Compare::Contains,
            "starts_with" => Compare::StartsWith,
            _ => return Err(bad("Unknown filter operator")),
        };
        let filter = condition(&what, compare, &value, self.roots, folded)?;
        Ok(match negated {
            true => TrackFilter::Not(Box::new(filter)),
            false => filter,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::{Tag, Track};

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn passes(words: &[&str], folded: bool) -> bool {
        let mut t = Track::new("http://a/Song.flac".into(), "http".into());
        t.album = r#"Say "Yes""#.into();
        t.title = "Été".into();
        t.added_at = 100;
        let roots = Roots::default();
        let query = parse(&args(words), &roots, folded).unwrap();
        query.filter.matches(&t, &roots)
    }

    #[test]
    fn pairs_are_whole_for_find_and_parts_for_search_1096() {
        assert!(passes(&["title", "Été"], false));
        assert!(!passes(&["title", "été"], false));
        assert!(passes(&["TITLE", "ete"], true));
        assert!(passes(&["any", "yes"], true));
        assert!(!passes(&["any", "yes"], false));
        assert!(passes(&["added-since", "100"], false));
        assert!(!passes(&["added-since", "1970-01-01T00:01:41Z"], false));
        assert!(passes(&[], false));
    }

    #[test]
    fn expressions_nest_and_say_how_they_compare_1096() {
        assert!(passes(&[r#"(Album == "Say \"Yes\"")"#], false));
        assert!(passes(&[r#"(!(title != "Été"))"#], false));
        assert!(passes(
            &[r#"((title eq_ci "été") AND (album contains 'Yes'))"#],
            false
        ));
        assert!(!passes(&[r#"(title contains_cs "été")"#], true));
        assert!(passes(&[r#"(title !starts_with "x")"#], false));
        assert!(passes(&[r#"(added-since "99")"#], false));
    }

    #[test]
    fn sort_window_and_group_are_set_apart_1096() {
        let words = args(&[
            "sort", "-track", "window", "2:5", "group", "date", "genre", "x",
        ]);
        let q = parse(&words, &Roots::default(), false).unwrap();
        assert_eq!(q.sort, Some((TrackOrder::Tag(Tag::Track), true)));
        assert_eq!(q.window, Some(2..5));
        assert_eq!(q.group, [tag_by_name("Date").unwrap()]);
    }

    #[test]
    fn what_cannot_be_read_is_refused_1096() {
        let roots = Roots::default();
        let refused = |w: &[&str]| parse(&args(w), &roots, false).unwrap_err().message;
        assert_eq!(refused(&["album"]), "Incorrect number of filter arguments");
        assert_eq!(refused(&["foo", "x"]), "Unknown filter type");
        assert_eq!(refused(&[r#"(album = "x")"#]), "Unknown filter operator");
        assert_eq!(refused(&[r#"(album == "x""#]), "')' expected");
        assert_eq!(
            refused(&[r#"(album == "x") x"#]),
            "Unparsed garbage after expression"
        );
        assert_eq!(refused(&[&"(!".repeat(20_000)]), "Expression too deep");
    }
}
