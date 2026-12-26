//! The scripts that run in Premiere (`bridges/pr`) without Premiere:
//! `bridges/pr/tests/harness.js` runs them against a small mock of its
//! scripting with ES3's functions only. On Windows the script that watches
//! Premiere (`check/run.ps1`) is rehearsed too, with the mock in Premiere's
//! place: it ends in the middle once and stops answering once. Without node
//! both are skipped and say so.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bridge() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bridges/pr")
}

fn node() -> Option<Command> {
    let node = std::env::var_os("BAE_NODE").unwrap_or_else(|| "node".into());
    if Command::new(&node).arg("--version").output().is_err() {
        eprintln!("skipped: no node (BAE_NODE)");
        return None;
    }
    Some(Command::new(node))
}

#[test]
fn scripts_against_a_mock_of_premiere() {
    let Some(mut node) = node() else { return };
    let out = node
        .current_dir(bridge().join("tests"))
        .arg("harness.js")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && said.contains(" checks, 0 failed"),
        "{said}{errors}"
    );
}

/// ExtendScript reads a script without a byte order mark in the system's
/// encoding.
#[test]
fn scripts_are_ascii() {
    for f in ["panel/host.jsx", "check/check.jsx", "check/ae.jsx"] {
        let bytes = std::fs::read(bridge().join(f)).unwrap();
        let at = bytes.iter().position(|b| !b.is_ascii());
        let line = at.map(|at| bytes[..at].iter().filter(|b| **b == b'\n').count() + 1);
        assert_eq!(line, None, "{f}: not ASCII");
    }
    // PowerShell takes curly quotes for quotes.
    let script = std::fs::read_to_string(bridge().join("check/run.ps1")).unwrap();
    assert!(!script.contains(['\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}']));
}

/// The panel as it is installed: all of its files, signed as they are. (After
/// a change there: `python3 bridges/pr/sign.py`.)
#[test]
fn the_panel_is_signed_and_whole() {
    use bae_interop_edit::panel::{install, installed};
    let folder = tempfile::tempdir().unwrap();
    let extensions = folder.path().join("CEP/extensions");
    assert_eq!(installed(&extensions), None);
    install(&extensions).unwrap();
    assert_eq!(installed(&extensions), Some(true));
    let panel = extensions.join("org.bae.premiere");
    assert_eq!(
        bae_cep::signature::check(&panel),
        bae_cep::signature::Signature::Matches
    );
    let names = |dir: &Path| {
        let mut out = Vec::new();
        let mut dirs = vec![dir.to_owned()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    out.push(path.strip_prefix(dir).unwrap().to_owned());
                }
            }
        }
        out.sort();
        out
    };
    assert_eq!(names(&panel), names(&bridge().join("panel")));
    // An older one makes room.
    std::fs::write(panel.join("app.js"), "old").unwrap();
    std::fs::write(panel.join("gone.js"), "old").unwrap();
    assert_eq!(installed(&extensions), Some(false));
    install(&extensions).unwrap();
    assert_eq!(installed(&extensions), Some(true));
    assert!(!panel.join("gone.js").exists());
    assert_eq!(std::fs::read_dir(&extensions).unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn the_unattended_check_gets_over_a_crash_and_a_hang() {
    let Some(mut make) = node() else { return };
    let exe = make.get_program().to_owned();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("check");
    std::fs::create_dir_all(root.join("extension")).unwrap();
    let rehearse = bridge().join("tests/rehearse.js");
    let made = make
        .arg(&rehearse)
        .arg(&root)
        .env("BAE_REHEARSE_FOLDER", "1")
        .status();
    assert!(made.unwrap().success());
    for f in ["runner.js", "index.html"] {
        let from = bridge().join("check/extension").join(f);
        std::fs::copy(from, root.join("extension").join(f)).unwrap();
    }
    let script = root.join("run.ps1");
    std::fs::copy(bridge().join("check/run.ps1"), &script).unwrap();
    std::fs::write(
        root.join("files/base.xml.template"),
        "@ROOTURL@/files/media|@ROOT@",
    )
    .unwrap();
    let extensions = folder.path().join("extensions");
    let quoted = |p: &Path| format!("'{}'", p.display());
    let command = format!(
        "& {} -Rehearsal -NoAfterEffects -Patience 0.05 -StartMinutes 0.5 -Extensions {} -Premiere '{}' -PremiereArguments @({}, {}, {})",
        quoted(&script),
        quoted(&extensions),
        exe.to_string_lossy(),
        quoted(&rehearse),
        quoted(&root),
        quoted(&extensions.join("org.bae.prcheck")),
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
        .arg(command + "; exit $LASTEXITCODE")
        .env("BAE_REHEARSE_CRASH", "movie_check")
        .env("BAE_REHEARSE_HANG", "panel_swap")
        .output()
        .unwrap();
    let results = root.join("results");
    let read = |f: &str| std::fs::read_to_string(results.join(f)).unwrap_or_default();
    let said = format!(
        "{}{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        read("RESULT.txt")
    );
    assert_eq!(out.status.code(), Some(0), "{said}");
    let failed = |step: &str| read(&format!("steps/{step}.json")).contains("\"error\"");
    assert!(failed("movie_check") && failed("panel_swap"), "{said}");
    assert!(
        !failed("frames_check") && !failed("panel_take") && !failed("movie_otio"),
        "{said}"
    );
    let xml = std::fs::read_to_string(root.join("files/base.xml")).unwrap();
    assert!(xml.contains("%3a/") && !xml.contains("@ROOT"), "{xml}");
    // Nothing of it stays.
    assert!(!extensions.join("org.bae.prcheck").exists());
}
