//! The .ai file that pasted artwork is from. The clipboard does not say where the document is:
//! it is looked for by its name in the project's folder and among the files Illustrator opened
//! last, and is it when it has the same artboards; the panel in Illustrator says it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bae_actions::Invocation;
use bae_interop_ai::read_own_data;
use bae_model::BY_ITSELF;
use serde_json::json;

use crate::job::Job;

/// Where the document called `title` with these artboards may be: `said`, else in the project's
/// folder, else among the files Illustrator opened last.
pub fn find(
    title: &str,
    boards: &[String],
    said: Option<&Path>,
    project: Option<&Path>,
) -> Option<PathBuf> {
    let is_it = |path: &Path| {
        let ours = read_own_data(path).ok()?.boards;
        let ids: Vec<_> = ours
            .iter()
            .map(|b| &b.id)
            .filter(|id| !id.is_empty())
            .collect();
        // (An old file has none: then the name has to do.)
        let same = boards.is_empty() || boards.iter().any(|b| ids.contains(&b));
        same.then(|| path.to_owned())
    };
    if let Some(said) = said {
        return is_it(said);
    }
    let named = |path: &Path| {
        let is = path.file_name().map(|n| n.to_string_lossy().into_owned());
        is.is_some_and(|n| n.eq_ignore_ascii_case(title)) && path.is_file()
    };
    if title.is_empty() {
        return None;
    }
    let beside = project
        .and_then(Path::parent)
        .map(|dir| within(dir, &named));
    let opened = || recent_files().into_iter().filter(|p| named(p));
    let mut all = beside.into_iter().flatten().chain(opened());
    all.find_map(|p| is_it(&p))
}

/// The files in `dir` that `are`, a few folders deep.
fn within(dir: &Path, are: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    const DEEP: usize = 4;
    const MOST: usize = 20_000;
    let mut out = Vec::new();
    let mut left = VecDeque::from([(dir.to_owned(), 0)]);
    let mut seen = 0;
    while let Some((dir, depth)) = left.pop_front() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOST {
                return out;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() && depth < DEEP => left.push_back((path, depth + 1)),
                Ok(_) if are(&path) => out.push(path),
                _ => {}
            }
        }
    }
    out
}

/// The files Illustrator opened last, the newest version's first.
fn recent_files() -> Vec<PathBuf> {
    use bae_platform::dirs;
    let base = match cfg!(windows) {
        true => dirs::user_config_dir().map(|d| d.join("Adobe")),
        false => dirs::home_dir().map(|d| d.join("Library/Preferences")),
    };
    let Some(base) = base else { return Vec::new() };
    let folders = |dir: &Path| {
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
        all.map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect::<Vec<_>>()
    };
    let ours = |p: &PathBuf| {
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        name.starts_with("Adobe Illustrator") && name.ends_with("Settings")
    };
    let mut settings: Vec<PathBuf> = folders(&base).into_iter().filter(ours).collect();
    settings.sort();
    let mut out = Vec::new();
    for dir in settings.iter().rev().flat_map(|s| folders(s)) {
        // (Its name is in the language Illustrator is in.)
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let size = file.metadata().map_or(0, |m| m.len());
            if name.starts_with("Adobe Illustrator ") && size < 4 << 20 {
                let data = std::fs::read(file.path()).unwrap_or_default();
                out.extend(paths_in(&String::from_utf8_lossy(&data)));
            }
        }
    }
    out
}

/// The values of `/path [ length` in Illustrator's settings: their bytes in hexadecimal.
fn paths_in(settings: &str) -> Vec<PathBuf> {
    let mut lines = settings.split(['\r', '\n']).map(str::trim);
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        let Some(length) = line.strip_prefix("/path [ ") else {
            continue;
        };
        let length: usize = length.parse().unwrap_or(0);
        let mut bytes = Vec::with_capacity(length.min(4096));
        for hex in lines.by_ref().take(256).take_while(|l| *l != "]") {
            let two = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            bytes.extend((0..hex.len()).step_by(2).filter_map(two));
        }
        if bytes.len() == length
            && let Ok(path) = String::from_utf8(bytes)
        {
            out.push(PathBuf::from(path));
        }
    }
    out
}

/// After the paste `job`: the file of its layers is looked for, on this thread, and `run` is
/// given what connects them. `said`: Illustrator said which it is.
pub fn connect(job: &Job, said: Option<&Path>, project: Option<&Path>, run: &dyn Fn(Invocation)) {
    let Some((link, title, boards)) = job.link.lock().clone() else {
        return;
    };
    let started = Instant::now();
    let Some(path) = find(&title, &boards, said, project) else {
        tracing::info!("“{title}” was not found: its layers follow no file");
        return;
    };
    tracing::info!(
        "the layers follow a file, found in {:.0?}",
        started.elapsed()
    );
    let params = json!({"link": link, "file": path, BY_ITSELF: true});
    run(Invocation::with_params("layer.connect_artwork", params));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_from_illustrators_settings() {
        let hex = |s: &str| {
            let hex: String = s.bytes().map(|b| format!("{b:02x}")).collect();
            let lines: Vec<_> = hex.as_bytes().chunks(64).collect();
            let lines = lines.iter().map(|l| std::str::from_utf8(l).unwrap());
            format!(
                "[ {}\r\t\t{}\r\t]",
                s.len(),
                lines.collect::<Vec<_>>().join("\r\t\t")
            )
        };
        let long = format!("/work/{}/海报.ai", "deep/".repeat(12));
        let text = format!(
            "/a {{\r\t/path {}\r\t/name {}\r}}\r/b {{\r\t/path {}\r}}\r/path [ 9\r\t12\r]\r",
            hex("/work/a.ai"),
            hex("a.ai"),
            hex(&long)
        );
        assert_eq!(
            paths_in(&text),
            [PathBuf::from("/work/a.ai"), PathBuf::from(long)]
        );
    }
}
