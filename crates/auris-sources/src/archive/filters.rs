//! Advanced search filters of archive.org (#755): sub-collection, years,
//! creator, file format and sort. Every value is validated here before it is
//! written into the Lucene query of `advancedsearch.php`: nothing a client
//! sends reaches the query as syntax.

/// File formats offered by the UI, as archive.org names them in `format:`.
const FORMATS: [(&str, &str); 4] = [
    ("flac", "Flac"),
    ("mp3", "VBR MP3"),
    ("dsf", "DSD"),
    ("dff", "DSD"),
];

/// Validated filters; an empty value means "not filtered".
#[derive(Debug, PartialEq)]
pub(crate) struct ArchiveFilters {
    collection: String,
    years: Option<(u32, u32)>,
    creator: String,
    format: &'static str,
    sort: &'static str,
}

fn year(v: &str) -> Option<u32> {
    v.trim()
        .parse::<u32>()
        .ok()
        .filter(|y| (1000..=2999).contains(y))
}

impl ArchiveFilters {
    /// Builds the filters from `(key, value)` pairs (`collection`,
    /// `year_from`, `year_to`, `creator`, `format`, `sort`). An invalid value
    /// is dropped, like an unknown key.
    pub(crate) fn parse(pairs: &[(String, String)]) -> Self {
        let get = |k: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == k)
                .map_or("", |(_, v)| v.trim())
        };
        let collection = get("collection");
        let collection = if !collection.is_empty()
            && collection.len() <= 64
            && collection
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            collection.to_string()
        } else {
            String::new()
        };
        let years = match (year(get("year_from")), year(get("year_to"))) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (Some(a), None) | (None, Some(a)) => Some((a, a)),
            (None, None) => None,
        };
        // Quote-delimited phrase: control characters are dropped, `"` and `\`
        // are escaped when the clause is built.
        let creator: String = get("creator")
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let format = FORMATS
            .iter()
            .find(|(k, _)| *k == get("format"))
            .map_or("", |(_, v)| v);
        let sort = match get("sort") {
            "relevance" => "",
            "downloads" => "downloads desc",
            "date" => "date desc",
            "title" => "titleSorter asc",
            _ => "downloads desc",
        };
        Self {
            collection,
            years,
            creator: creator.trim().to_string(),
            format,
            sort,
        }
    }

    /// `advancedsearch.php` sort expression (`""` = relevance).
    pub(crate) fn sort(&self) -> &'static str {
        self.sort
    }

    /// ` AND …` clauses appended to every query strategy.
    pub(crate) fn clauses(&self) -> String {
        let mut out = String::new();
        if !self.collection.is_empty() {
            out.push_str(&format!(" AND collection:{}", self.collection));
        }
        if let Some((a, b)) = self.years {
            out.push_str(&format!(" AND year:[{a} TO {b}]"));
        }
        if !self.creator.is_empty() {
            let esc = self.creator.replace('\\', "\\\\").replace('"', "\\\"");
            out.push_str(&format!(" AND creator:\"{esc}\""));
        }
        if !self.format.is_empty() {
            out.push_str(&format!(" AND format:\"{}\"", self.format));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(kv: &[(&str, &str)]) -> ArchiveFilters {
        let pairs: Vec<_> = kv
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ArchiveFilters::parse(&pairs)
    }

    #[test]
    fn no_filter_keeps_downloads_sort_and_no_clause() {
        let x = f(&[]);
        assert_eq!(x.clauses(), "");
        assert_eq!(x.sort(), "downloads desc");
    }

    #[test]
    fn builds_every_clause() {
        let x = f(&[
            ("collection", "etree"),
            ("year_from", "1990"),
            ("year_to", "1975"),
            ("creator", "Miles Davis"),
            ("format", "flac"),
            ("sort", "date"),
        ]);
        assert_eq!(
            x.clauses(),
            " AND collection:etree AND year:[1975 TO 1990] AND creator:\"Miles Davis\" AND format:\"Flac\""
        );
        assert_eq!(x.sort(), "date desc");
    }

    #[test]
    fn single_year_and_relevance() {
        let x = f(&[("year_from", "1984"), ("sort", "relevance")]);
        assert_eq!(x.clauses(), " AND year:[1984 TO 1984]");
        assert_eq!(x.sort(), "");
        assert_eq!(f(&[("sort", "title")]).sort(), "titleSorter asc");
    }

    #[test]
    fn injection_attempts_are_dropped_or_escaped() {
        let x = f(&[
            ("collection", "etree OR collection:secret"),
            ("year_from", "1990]) OR (x"),
            ("format", "flac\" OR format:\"x"),
            ("sort", "downloads desc,foo"),
            ("creator", "a\" OR creator:\"b\\"),
        ]);
        assert_eq!(x.clauses(), " AND creator:\"a\\\" OR creator:\\\"b\\\\\"");
        assert_eq!(x.sort(), "downloads desc");
    }
}
