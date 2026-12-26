//! The commit a release comes from, and the Objective-C parts of the shell (macOS).

use std::env;
use std::process::Command;

fn main() {
    build_sha();
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rerun-if-changed=src/shell/mac_panels.m");
        println!("cargo:rerun-if-changed=src/file_association.m");
        cc::Build::new()
            .file("src/shell/mac_panels.m")
            .file("src/file_association.m")
            .flag("-fobjc-arc")
            .compile("bae_mac_panels");
        println!("cargo:rustc-link-lib=framework=UserNotifications");
        println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
    }
}

/// `BAE_BUILD_SHA`: the commit a release build comes from, written into crash
/// reports so their frames are symbolized with that commit's symbols
/// (tools/crash/symbolize.py). Set explicitly, else CI's `GITHUB_SHA`, else
/// `git rev-parse HEAD`; empty in debug and test builds, which then do not
/// rebuild on every commit.
fn build_sha() {
    println!("cargo:rerun-if-env-changed=BAE_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let set = |name: &str| env::var(name).ok().filter(|v| !v.is_empty());
    let release = env::var("PROFILE").is_ok_and(|p| p == "release");
    let sha = set("BAE_BUILD_SHA")
        .or_else(|| set("GITHUB_SHA"))
        .or_else(|| if release { git_head() } else { None })
        .unwrap_or_default();
    println!("cargo:rustc-env=BAE_BUILD_SHA={sha}");
}

/// The checked-out commit; reruns the build script when HEAD or its branch moves.
fn git_head() -> Option<String> {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    if let Some(head) = git(&["rev-parse", "--git-path", "HEAD"]) {
        println!("cargo:rerun-if-changed={head}");
    }
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&["rev-parse", "--git-path", &branch])
    {
        println!("cargo:rerun-if-changed={path}");
    }
    git(&["rev-parse", "HEAD"])
}
