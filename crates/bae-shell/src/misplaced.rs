//! Plug-ins and scripts that lie where BAE does not look for them: beside the program instead of
//! in its `Plug-ins` and `Scripts` folders, in some other folder there, or each in the other's
//! folder. The status bar says so once; files that lie there anew are told again.

use std::path::{Path, PathBuf};

use bae_platform::{AppDirs, OwnFolder};
use bae_ui::{Invocation, tr};

use crate::ui::NoticeAction;

/// The link of the notice.
pub const SHOW: &str = "plugins.show_folder_for_misplaced";

pub const BESIDE_PLUG_INS: &str =
    "Found {n} plug-in(s) beside the BAE program. Move them to its Plug-ins folder.";
pub const BESIDE_SCRIPTS: &str =
    "Found {n} script(s) beside the BAE program. Move them to its Scripts folder.";
pub const PLUG_INS_WITH_SCRIPTS: &str =
    "Found {n} plug-in(s) in the Scripts folder. Move them to the Plug-ins folder.";
pub const SCRIPTS_WITH_PLUG_INS: &str =
    "Found {n} script(s) in the Plug-ins folder. Move them to the Scripts folder.";
pub const OPEN: &str = "Show the Folder";

/// The state file with those that were told.
const TOLD: &str = "misplaced-files.txt";

/// Files of one kind in one kind of wrong place.
#[derive(Debug, PartialEq, Eq)]
struct Group {
    says: &'static str,
    files: Vec<PathBuf>,
    /// Where they belong.
    to: PathBuf,
}

/// What lies in the wrong place.
#[derive(Debug, PartialEq, Eq)]
pub struct Misplaced(Vec<Group>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    PlugIn,
    Script,
}

fn kind(path: &Path) -> Option<Kind> {
    let plug_in = if cfg!(target_os = "macos") {
        "plugin"
    } else {
        "aex"
    };
    let ends = |with: &str| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(with))
    };
    if ends(plug_in) {
        Some(Kind::PlugIn)
    } else if ends("jsx") || ends("jsxbin") {
        Some(Kind::Script)
    } else {
        None
    }
}

/// What is right in `folder`.
fn inside(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| e.path()).collect()
}

/// Those of `paths` that are of a kind.
fn of(wanted: Kind, paths: &[PathBuf]) -> impl Iterator<Item = PathBuf> + '_ {
    let right = move |p: &&PathBuf| kind(p) == Some(wanted);
    paths.iter().filter(right).cloned()
}

impl Misplaced {
    /// Looks beside the program and into BAE's own folders. Reads the disk.
    pub fn find(dirs: &AppDirs) -> Option<Self> {
        let plug_ins = dirs.own_folders(OwnFolder::PlugIns);
        let scripts = dirs.own_folders(OwnFolder::Scripts);
        let mut groups = Vec::new();
        let mut group = |says, files: Vec<PathBuf>, to: &Path| {
            if !files.is_empty() {
                let to = to.to_owned();
                groups.push(Group { says, files, to });
            }
        };
        // The first is the one beside the program, where there is one.
        let user = dirs.user_plugins.as_path();
        if let (Some(plug_ins), Some(scripts)) = (plug_ins.first(), scripts.first())
            && plug_ins != user
            && let Some(program) = plug_ins.parent()
        {
            let beside = inside(program);
            let mut found: Vec<_> = of(Kind::PlugIn, &beside).collect();
            let looked = bae_aex::plugin_folders(dirs, &bae_aex::added_folders());
            for folder in &beside {
                // (A plug-in of a Mac is a folder itself.)
                let known = looked.iter().any(|(_, f)| f.starts_with(folder))
                    || folder == scripts
                    || kind(folder).is_some();
                if !known && folder.is_dir() {
                    found.extend(of(Kind::PlugIn, &inside(folder)));
                }
            }
            group(BESIDE_PLUG_INS, found, plug_ins);
            group(BESIDE_SCRIPTS, of(Kind::Script, &beside).collect(), scripts);
        }
        for (plug_ins, scripts) in plug_ins.iter().zip(&scripts) {
            let mut found = Vec::new();
            for path in inside(scripts) {
                if kind(&path) == Some(Kind::PlugIn) {
                    found.push(path);
                } else if path.is_dir() {
                    found.extend(of(Kind::PlugIn, &inside(&path)));
                }
            }
            group(PLUG_INS_WITH_SCRIPTS, found, plug_ins);
            // (Deeper in it a script may be a plug-in's own.)
            let found = of(Kind::Script, &inside(plug_ins)).collect();
            group(SCRIPTS_WITH_PLUG_INS, found, scripts);
        }
        (!groups.is_empty()).then_some(Self(groups))
    }

    /// [`Self::find`], unless just these were told before.
    pub fn find_untold(dirs: &AppDirs) -> Option<Self> {
        let told = dirs.state_file(TOLD);
        let Some(found) = Self::find(dirs) else {
            let _ = std::fs::remove_file(told);
            return None;
        };
        let before = std::fs::read_to_string(told).unwrap_or_default();
        (before != found.list()).then_some(found)
    }

    /// Remembers that these were told.
    pub fn told(&self, dirs: &AppDirs) {
        let path = dirs.state_file(TOLD);
        let kept = std::fs::create_dir_all(&dirs.state)
            .and_then(|()| bae_platform::settings::write_atomic(&path, self.list().as_bytes()));
        if let Err(e) = kept {
            tracing::warn!("{}: {e}", path.display());
        }
    }

    fn list(&self) -> String {
        let files = self.0.iter().flat_map(|g| &g.files);
        let mut lines: Vec<_> = files.map(|f| f.display().to_string()).collect();
        lines.sort_unstable();
        lines.join("\n")
    }

    /// The line and its link.
    pub fn notice(&self) -> (String, NoticeAction) {
        let line = |g: &Group| tr(g.says).replace("{n}", &g.files.len().to_string());
        let lines: Vec<_> = self.0.iter().map(line).collect();
        let action = NoticeAction {
            label: tr(OPEN).to_owned(),
            invocation: Invocation::with_params(SHOW, serde_json::json!({ "path": self.0[0].to })),
        };
        (lines.join(" "), action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUG_IN: &str = if cfg!(target_os = "macos") {
        "Glow.plugin"
    } else {
        "Glow.AEX"
    };

    fn put(at: PathBuf) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "1").unwrap();
    }

    /// Beside the program, in a folder of their own there, and each in the other's folder; what
    /// is where it belongs is not told.
    #[test]
    fn files_in_the_wrong_place_are_told_once() {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("BAE");
        let mut dirs = AppDirs::under_root(root.path().join("home"));
        dirs.system_plugins = None;
        dirs.bundled_plugins = Some(program.join("Plug-ins"));
        let put = |path: &str| put(program.join(path));
        put("bae.exe");
        put(&format!("Plug-ins/Maker/{PLUG_IN}"));
        put("Plug-ins/Maker/its own.jsx");
        put("Scripts/ScriptUI Panels/panel.jsx");
        put("shaders/fxc/v1/a.dxbc");
        assert_eq!(Misplaced::find(&dirs), None);
        let says = || {
            let found = Misplaced::find_untold(&dirs)?;
            let said: Vec<_> = (found.0.iter())
                .map(|g| (g.says, g.files.len(), g.to.file_name().unwrap().to_owned()))
                .collect();
            Some((found, said))
        };
        put(PLUG_IN);
        put(&format!("Maker's plug-ins/{PLUG_IN}"));
        put(&format!("Maker's plug-ins/deeper/{PLUG_IN}"));
        put("do.jsx");
        put("more.JSXBIN");
        put(&format!("Scripts/Maker/{PLUG_IN}"));
        put("Plug-ins/do.jsx");
        let (found, said) = says().unwrap();
        assert_eq!(
            said,
            [
                (BESIDE_PLUG_INS, 2, "Plug-ins".into()),
                (BESIDE_SCRIPTS, 2, "Scripts".into()),
                (PLUG_INS_WITH_SCRIPTS, 1, "Plug-ins".into()),
                (SCRIPTS_WITH_PLUG_INS, 1, "Scripts".into()),
            ]
        );
        let (text, action) = found.notice();
        assert!(text.starts_with("Found 2 plug-in(s) beside"), "{text}");
        let folder = action.invocation.params["path"].as_str().unwrap();
        assert_eq!(Path::new(folder), program.join("Plug-ins"));
        // Told once; another file is told, and the same ones after they were gone.
        found.told(&dirs);
        assert!(says().is_none());
        put("another.jsx");
        assert_eq!(says().unwrap().1[1].1, 3);
        let away = |path: &str| {
            let path = program.join(path);
            let folder = path.is_dir();
            let gone = if folder {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            gone.unwrap();
        };
        let wrong = [
            PLUG_IN,
            "Maker's plug-ins",
            "do.jsx",
            "more.JSXBIN",
            "another.jsx",
            "Scripts/Maker",
            "Plug-ins/do.jsx",
        ];
        wrong.into_iter().for_each(away);
        assert!(says().is_none());
        put("do.jsx");
        let (found, _) = says().unwrap();
        found.told(&dirs);
        away("do.jsx");
        assert!(says().is_none());
        put("do.jsx");
        assert!(says().is_some());
    }
}
