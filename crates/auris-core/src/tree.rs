//! The one tree of folders that the tracks of all the sources make (#1096):
//! `<name of the source>/<path in the source>`.

use std::borrow::Cow;

use crate::{Source, fold};

/// The folder of each source at the top of the tree.
#[derive(Debug, Clone, Default)]
pub struct Roots(Vec<(String, String)>);

impl Roots {
    /// A folder has the name of its source; a number tells two of one name apart.
    pub fn new(sources: &[Source]) -> Self {
        let mut folders: Vec<(String, String)> = Vec::new();
        for source in sources {
            let name = source.name.replace(['/', '\n', '\r'], "_");
            let name = match name.trim() {
                "" => source.id.as_str(),
                name => name,
            };
            let mut folder = name.to_string();
            let mut n = 1;
            while folders.iter().any(|(_, f)| *f == folder) {
                n += 1;
                folder = format!("{name} ({n})");
            }
            folders.push((source.id.clone(), folder));
        }
        Roots(folders)
    }

    /// Where `uri` is in the tree. An address that is not in a source, as it is.
    pub fn path<'a>(&self, uri: &'a str) -> Cow<'a, str> {
        let Some(rest) = uri.strip_prefix("src://") else {
            return Cow::Borrowed(uri);
        };
        let (id, path) = rest.split_once('/').unwrap_or((rest, ""));
        match self.0.iter().find(|(source, _)| source == id) {
            Some((_, folder)) if path.is_empty() => Cow::Owned(folder.clone()),
            Some((_, folder)) => Cow::Owned(format!("{folder}/{path}")),
            None => Cow::Borrowed(uri),
        }
    }

    /// The address of a place of the tree, `None` outside every source.
    pub fn uri(&self, path: &str) -> Option<String> {
        let (folder, rest) = path.split_once('/').unwrap_or((path, ""));
        let (id, _) = self.0.iter().find(|(_, f)| f == folder)?;
        Some(match rest {
            "" => format!("src://{id}"),
            rest => format!("src://{id}/{rest}"),
        })
    }

    /// Id of the source whose folder `path` is in.
    pub fn source_of(&self, path: &str) -> Option<&str> {
        let folder = path.split('/').next()?;
        let found = self.0.iter().find(|(_, f)| f == folder)?;
        Some(&found.0)
    }
}

/// Whether `path` is `folder` or in it. Everything is in "".
pub fn is_under(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Key that sorts paths as a tree shows them: in each folder the files before
/// the folders, by name without regard to case and accents.
pub fn tree_key(path: &str) -> String {
    let mut key = String::with_capacity(path.len() * 2 + 8);
    let mut names = path.split('/').peekable();
    while let Some(name) = names.next() {
        key.push(if names.peek().is_some() {
            '\u{2}'
        } else {
            '\u{1}'
        });
        key.push_str(&fold(name));
        key.push('\0');
        key.push_str(name);
        key.push('\0');
    }
    key
}

/// A line of a folder listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node<'a> {
    Folder(&'a str),
    /// Index of the file in the list given to [`walk`].
    File(usize),
}

/// What `folder` holds, at any depth when `recursive`; each folder comes before
/// its content. `files`: the path of every file, in the order of [`tree_key`].
/// `None` when the folder holds no file; a file holds itself.
pub fn walk<'a>(
    files: &'a [impl AsRef<str>],
    folder: &str,
    recursive: bool,
) -> Option<Vec<Node<'a>>> {
    let mut out = Vec::new();
    // the folders above the last file, under `folder`
    let mut open: Vec<&str> = Vec::new();
    let skip = if folder.is_empty() {
        0
    } else {
        folder.len() + 1
    };
    let mut found = false;
    for (i, file) in files.iter().enumerate() {
        let path = file.as_ref();
        if !is_under(path, folder) {
            continue;
        }
        found = true;
        if path == folder {
            out.push(Node::File(i));
            continue;
        }
        // a web address has slashes that are no folders
        let folders = if path.contains("://") {
            0
        } else {
            path[skip..].matches('/').count()
        };
        let mut end = skip;
        for depth in 0..folders {
            let Some(slash) = path[end..].find('/') else {
                break;
            };
            let dir = &path[..end + slash];
            end += slash + 1;
            if open.get(depth) != Some(&dir) {
                open.truncate(depth);
                open.push(dir);
                if recursive || depth == 0 {
                    out.push(Node::Folder(dir));
                }
            }
        }
        if recursive || folders == 0 {
            out.push(Node::File(i));
        }
    }
    (found || folder.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceKind;

    fn source(id: &str, name: &str) -> Source {
        Source {
            id: id.into(),
            name: name.into(),
            kind: SourceKind::Archive,
            enabled: true,
        }
    }

    #[test]
    fn each_source_has_a_folder_of_its_own_and_paths_go_both_ways_1096() {
        let roots = Roots::new(&[
            source("a", "NAS"),
            source("b", "NAS"),
            source("c", "AC/DC\nbox"),
            source("d", " "),
        ]);
        for (uri, path) in [
            ("src://a/Björk/01.flac", "NAS/Björk/01.flac"),
            ("src://b/x.flac", "NAS (2)/x.flac"),
            ("src://c/x.flac", "AC_DC_box/x.flac"),
            ("src://d/x.flac", "d/x.flac"),
            ("src://a", "NAS"),
        ] {
            assert_eq!(roots.path(uri), path);
            assert_eq!(roots.uri(path).as_deref(), Some(uri));
        }
        assert_eq!(roots.source_of("NAS (2)/x.flac"), Some("b"));
        assert_eq!(roots.source_of("Nope/x.flac"), None);
        // not in a source: as it is, and no way back
        for other in ["http://radio.example/live", "src://gone/x.flac"] {
            assert_eq!(roots.path(other), other);
            assert_eq!(roots.uri(other), None);
        }
    }

    #[test]
    fn a_folder_holds_its_path_and_what_is_below_1096() {
        for (path, folder, inside) in [
            ("a/b", "", true),
            ("a/b", "a", true),
            ("a/b", "a/b", true),
            ("ab/c", "a", false),
            ("a", "a/b", false),
        ] {
            assert_eq!(is_under(path, folder), inside, "{path} in {folder}");
        }
    }

    fn sorted() -> Vec<&'static str> {
        let mut files = vec![
            "M/b/Z/1.flac",
            "M/b/1.flac",
            "M/a/1.flac",
            "M/a/2.flac",
            "M/x.flac",
            "M/É/1.flac",
            "M/f/1.flac",
        ];
        files.sort_by_cached_key(|p| tree_key(p));
        files
    }

    #[test]
    fn files_come_before_folders_and_accents_do_not_count_in_the_order_1096() {
        assert_eq!(
            sorted(),
            [
                "M/x.flac",
                "M/a/1.flac",
                "M/a/2.flac",
                "M/b/1.flac",
                "M/b/Z/1.flac",
                "M/É/1.flac",
                "M/f/1.flac",
            ]
        );
    }

    fn lines(files: &[&str], folder: &str, recursive: bool) -> Option<Vec<String>> {
        let line = |n| match n {
            Node::Folder(d) => format!("{d}/"),
            Node::File(i) => files[i].to_string(),
        };
        Some(
            walk(files, folder, recursive)?
                .into_iter()
                .map(line)
                .collect(),
        )
    }

    #[test]
    fn a_walk_names_each_folder_once_before_its_content_1096() {
        let files = sorted();
        assert_eq!(lines(&files, "", false).unwrap(), ["M/"]);
        assert_eq!(
            lines(&files, "M", false).unwrap(),
            ["M/x.flac", "M/a/", "M/b/", "M/É/", "M/f/"]
        );
        assert_eq!(
            lines(&files, "M/b", true).unwrap(),
            ["M/b/1.flac", "M/b/Z/", "M/b/Z/1.flac"]
        );
        assert_eq!(lines(&files, "M/x.flac", true).unwrap(), ["M/x.flac"]);
        assert_eq!(lines(&files, "M/nope", true), None);
        assert_eq!(lines(&[], "", true).unwrap(), Vec::<String>::new());
    }
}
