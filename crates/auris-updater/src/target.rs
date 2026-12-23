//! Target triple of the release assets this binary updates from.

use crate::Updater;

impl Updater {
    pub(crate) fn target() -> String {
        Self::target_for(std::env::consts::ARCH, std::env::consts::OS)
    }

    /// `arch` and `os` as `std::env::consts` spells them.
    fn target_for(arch: &str, os: &str) -> String {
        let (arch, os) = match (arch, os) {
            // #983: `ARCH` says `arm`, the only 32-bit ARM build is armv7 hard-float.
            ("arm", "linux") => ("armv7", "unknown-linux-gnueabihf"),
            (_, "linux") => (arch, "unknown-linux-gnu"),
            (_, "macos") => (arch, "apple-darwin"),
            (_, "windows") => (arch, "pc-windows-msvc"),
            _ => (arch, os),
        };
        format!("{arch}-{os}")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// `(ARCH, OS)` reported by each published build, and its release target.
    const PUBLISHED: [(&str, &str, &str); 5] = [
        ("x86_64", "linux", "x86_64-unknown-linux-gnu"),
        ("aarch64", "linux", "aarch64-unknown-linux-gnu"),
        ("arm", "linux", "armv7-unknown-linux-gnueabihf"),
        ("aarch64", "macos", "aarch64-apple-darwin"),
        ("x86_64", "windows", "x86_64-pc-windows-msvc"),
    ];

    #[test]
    fn each_published_build_asks_for_its_own_archive_983() {
        for (arch, os, published) in PUBLISHED {
            assert_eq!(Updater::target_for(arch, os), published, "{arch}/{os}");
        }
    }

    #[test]
    fn the_published_list_is_the_one_of_the_workflows_983() {
        let listed: BTreeSet<&str> = PUBLISHED.iter().map(|p| p.2).collect();
        for (name, workflow) in [
            (
                "release.yml",
                include_str!("../../../.github/workflows/release.yml"),
            ),
            (
                "nightly.yml",
                include_str!("../../../.github/workflows/nightly.yml"),
            ),
        ] {
            let built: BTreeSet<&str> = workflow
                .lines()
                .filter_map(|l| {
                    l.trim()
                        .trim_start_matches("- ")
                        .strip_prefix("target: ")
                        .map(str::trim)
                })
                .collect();
            assert_eq!(built, listed, "{name}");
        }
    }
}
