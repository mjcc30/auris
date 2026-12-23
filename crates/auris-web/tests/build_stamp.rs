//! The commit stamp the build scripts embed (#952).

include!("../build_stamp.rs");

const SHA: &str = "fd85eb8a9b5824b9a98dd615ec7b8318901763be";

#[test]
fn git_rev_names_the_commit_of_a_build_without_git() {
    // Same short form as a CI build (`git describe --always`, shallow clone):
    // the nightly check compares it with the release's commit.
    assert_eq!(commit_stamp(Some(SHA), || None), "fd85eb8");
    assert_eq!(commit_stamp(Some(SHA), || Some("other".into())), "fd85eb8");
}

#[test]
fn a_git_rev_that_is_not_a_full_sha_is_kept_as_written() {
    assert_eq!(commit_stamp(Some("v0.9.0"), || None), "v0.9.0");
    assert_eq!(commit_stamp(Some(" fd85eb8 \n"), || None), "fd85eb8");
}

#[test]
fn without_git_rev_git_is_the_source() {
    for absent in [None, Some(""), Some("unknown")] {
        let describe = || Some("v0.9.0-3-gfd85eb8".into());
        assert_eq!(commit_stamp(absent, describe), "v0.9.0-3-gfd85eb8");
        assert_eq!(commit_stamp(absent, || None), "unknown");
    }
}
