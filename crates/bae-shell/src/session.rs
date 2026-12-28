//! Whether the last session ended normally. A marker is written when BAE
//! starts and removed when it exits; found at the next start, the session
//! before ended some other way (a crash, a kill). The system's crash
//! reports of BAE and its plug-in runner written since are then kept in
//! BAE's crash folder: macOS clears its own copies.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use bae_platform::AppDirs;

/// The marker of the running session.
static MARKER: OnceLock<PathBuf> = OnceLock::new();
/// See [`ended_badly`].
static ENDED_BADLY: OnceLock<SystemTime> = OnceLock::new();

/// When the last session began, if it did not end normally.
pub(crate) fn ended_badly() -> Option<SystemTime> {
    ENDED_BADLY.get().copied()
}

/// Marks this session as running; if the last one did not end normally,
/// keeps the system's crash reports from it.
pub(crate) fn begin(dirs: &AppDirs) {
    let marker = dirs.state_file("session-running");
    if let Ok(started) = std::fs::metadata(&marker).and_then(|m| m.modified()) {
        let _ = ENDED_BADLY.set(started);
        let kept = system_reports()
            .map(|from| keep_reports(&from, &dirs.crash_reports, started))
            .unwrap_or_default();
        tracing::warn!(
            "the last session did not end normally; system crash reports kept: {}",
            if kept.is_empty() {
                "none".to_owned()
            } else {
                kept.join(", ")
            }
        );
    }
    if let Err(e) = std::fs::write(&marker, std::process::id().to_string()) {
        tracing::warn!("cannot mark the session: {e}");
    }
    let _ = MARKER.set(marker);
}

/// This session ends normally.
pub(crate) fn end() {
    if let Some(marker) = MARKER.get() {
        let _ = std::fs::remove_file(marker);
    }
}

/// Where the system writes crash reports.
fn system_reports() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    return std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Logs/DiagnosticReports"));
    #[cfg(not(target_os = "macos"))]
    None
}

/// Copies the newest crash report of BAE and of its plug-in runner written
/// in `from` since `since` into `to`; their names.
fn keep_reports(from: &Path, to: &Path, since: SystemTime) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Vec::new();
    };
    let mut newest: [Option<(SystemTime, PathBuf)>; 2] = [None, None];
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".ips") else {
            continue;
        };
        // `bae-<date>`, `bae-aex-runner-<date>`.
        let which = match stem.strip_prefix("bae-") {
            Some(rest) if rest.starts_with("aex-runner-") => 1,
            Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => 0,
            _ => continue,
        };
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if modified >= since && newest[which].as_ref().is_none_or(|(t, _)| modified > *t) {
            newest[which] = Some((modified, entry.path()));
        }
    }
    let _ = std::fs::create_dir_all(to);
    newest
        .into_iter()
        .flatten()
        .filter_map(|(_, path)| {
            let name = path.file_name()?.to_owned();
            std::fs::copy(&path, to.join(&name)).ok()?;
            Some(name.to_string_lossy().into_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The newest report of each, written since the session started, is kept;
    /// older ones and other programs' are not.
    #[test]
    fn the_newest_reports_since_the_session_are_kept() {
        let dir = std::env::temp_dir().join(format!("bae-session-test-{}", std::process::id()));
        let (from, to) = (dir.join("from"), dir.join("to"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&from).unwrap();
        let since = SystemTime::now() - Duration::from_secs(60);
        let write = |name: &str, age: u64| {
            let path = from.join(name);
            std::fs::write(&path, name).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
                .unwrap();
        };
        write("bae-aex-runner-2026-12-14-181427.ips", 30);
        write("bae-aex-runner-2026-12-14-181420.ips", 40);
        write("bae-2026-12-14-181431.ips", 20);
        write("bae-2026-12-13-101010.ips", 3600);
        write("ge-2026-12-14-181400.ips", 10);
        let mut kept = keep_reports(&from, &to, since);
        kept.sort();
        assert_eq!(
            kept,
            [
                "bae-2026-12-14-181431.ips",
                "bae-aex-runner-2026-12-14-181427.ips"
            ]
        );
        assert!(to.join("bae-2026-12-14-181431.ips").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
