//! BPR on its own starts, under its own name and with its own folders.
#![cfg(any(target_os = "macos", windows))]

use std::process::Command;

fn bpr(home: &std::path::Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_bpr"));
    c.env("BAE_HOME", home)
        .env("BAE_LOG", "warn")
        .env("BAE_LANG", "en");
    c
}

#[test]
fn it_has_its_own_name_and_folders() {
    let home = tempfile::tempdir().unwrap();
    let out = bpr(home.path()).arg("--version").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("bpr "), "{text}");

    // Three frames of its window, drawn without one.
    let out = bpr(home.path())
        .args(["--headless", "--smoke-test", "3"])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{errors}");
    assert!(!errors.contains("ERROR"), "{errors}");
    // Its own state, and BAE's folder for what the programs share.
    assert!(home.path().join("bpr/state").is_dir());
    assert!(home.path().join("config").is_dir());
    assert!(!home.path().join("logs").exists());
}
