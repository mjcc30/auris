//! Build stamp (#192): git commit + build date embedded in the
//! binary, exposed via /api/system/info and shown in the UI sidebar.

use std::process::Command;

include!("../auris-web/build_stamp.rs");

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn main() {
    // Declaring a trigger drops cargo's default one (any file of the package),
    // so that one is declared too.
    println!("cargo:rerun-if-changed=.");
    println!("cargo:rerun-if-changed=../auris-web/build_stamp.rs");
    println!("cargo:rerun-if-env-changed=GIT_REV");
    let describe = commit_stamp(std::env::var("GIT_REV").ok().as_deref(), || {
        git(&["describe", "--tags", "--always", "--dirty"])
    });
    println!("cargo:rustc-env=AURIS_GIT_DESCRIBE={describe}");
    // Date of the commit, empty without a git checkout (#971).
    let commit_unix = git(&["show", "-s", "--format=%ct", "HEAD"]).unwrap_or_default();
    println!("cargo:rustc-env=AURIS_COMMIT_UNIX={commit_unix}");
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=AURIS_BUILD_UNIX={secs}");
}
