// Commit stamp of the build (#952), shared by both build scripts and tested in
// `tests/build_stamp.rs` (included with `include!`, so no inner doc comment).

/// `GIT_REV` names the commit when the build has no git checkout (the Docker
/// image); without it, `git describe` does.
fn commit_stamp(git_rev: Option<&str>, describe: impl FnOnce() -> Option<String>) -> String {
    match git_rev
        .map(str::trim)
        .filter(|r| !r.is_empty() && *r != "unknown")
    {
        // A full sha is cut to what `git describe --always` gives in CI.
        Some(sha) if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) => {
            sha[..7].to_string()
        }
        Some(other) => other.to_string(),
        None => describe().unwrap_or_else(|| "unknown".into()),
    }
}
