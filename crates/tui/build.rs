//! Build metadata: commit sha and repo path for the self-updater.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=SPOTE_GIT_SHA");
    // El sha cambia al hacer commit aunque los fuentes no cambien.
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads/main");
    println!("cargo:rerun-if-changed=../../.git/packed-refs");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let repo = std::fs::canonicalize(&repo).unwrap_or(repo);
    println!("cargo:rustc-env=SPOTE_REPO_DIR={}", repo.display());

    // `SPOTE_VERSION` solo la pone el workflow de releases: marca el binario
    // como «publicado» y la TUI compara versiones en vez de shas. En una
    // compilación desde el checkout no existe y el updater recompila.
    println!("cargo:rerun-if-env-changed=SPOTE_VERSION");
    if let Some(version) = std::env::var("SPOTE_VERSION")
        .ok()
        .map(|value| value.trim().trim_start_matches('v').to_string())
        .filter(|value| !value.is_empty())
    {
        println!("cargo:rustc-env=SPOTE_VERSION={version}");
    }

    let sha = std::env::var("SPOTE_GIT_SHA")
        .ok()
        .filter(|sha| !sha.trim().is_empty())
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short=12", "HEAD"])
                .current_dir(&repo)
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        })
        .unwrap_or_default();
    println!("cargo:rustc-env=SPOTE_GIT_SHA={sha}");
}
