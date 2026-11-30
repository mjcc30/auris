//! Tampon de build (#192) : commit git + date de compilation embarqués dans le
//! binaire, exposés via /api/system/info et affichés dans la sidebar de l'UI.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn main() {
    let describe =
        git(&["describe", "--tags", "--always", "--dirty"]).unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=AURIS_GIT_DESCRIBE={describe}");
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=AURIS_BUILD_UNIX={secs}");
}
