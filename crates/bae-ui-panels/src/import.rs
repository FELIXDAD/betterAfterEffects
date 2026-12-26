//! Files into the project, for a craft without questions of its own about them: read on a thread,
//! imported with one command, and what could not be is said.

use std::path::PathBuf;
use std::sync::Arc;

use bae_import::{ImportDefaults, Probed, UnlabeledAlpha, photoshop, probe, settle_unlabeled};
use bae_media::MediaLibrary;
use bae_model::PrimPath;
use bae_ui::action::ids::NOTICE;
use bae_ui::{Actions, Invocation, PanelContext, tr};
use serde_json::json;

/// Imports `files` (and folders) into the folder `into`, else where the project keeps footage.
/// Images with numbers come as sequences, folders with what is in them. Photoshop files are one
/// picture each. Where the user would be asked about an alpha channel, it is guessed. Without a
/// window nothing happens ([`Actions`]).
pub fn start(
    cx: &PanelContext<'_>,
    files: Vec<PathBuf>,
    into: Option<PrimPath>,
    defaults: ImportDefaults,
) {
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    if files.is_empty() {
        return;
    }
    let library = crate::media_library::for_reading(cx.resources);
    let work = {
        let actions = actions.clone();
        move || {
            for inv in read(&files, into.as_ref(), &defaults, &library) {
                actions.send(inv);
            }
        }
    };
    let thread = std::thread::Builder::new().name("import files".into());
    if let Err(e) = thread.spawn(work) {
        actions.send(notice(&e.to_string()));
    }
}

fn notice(text: &str) -> Invocation {
    Invocation::with_params(NOTICE, json!({ "text": text }))
}

/// The command that imports `files`, and what is to be said of them. On any thread.
pub fn read(
    files: &[PathBuf],
    into: Option<&PrimPath>,
    defaults: &ImportDefaults,
    library: &Arc<MediaLibrary>,
) -> Vec<Invocation> {
    let mut found = probe(files, defaults);
    let alpha = match defaults.unlabeled_alpha {
        UnlabeledAlpha::AskUser => UnlabeledAlpha::Guess,
        other => other,
    };
    settle_unlabeled(Some(library), alpha, &mut found);
    for (path, folder) in std::mem::take(&mut found.photoshop) {
        match photoshop::merged_footage(&path) {
            Ok(mut file) => {
                file.folder = folder;
                found.files.push(file);
            }
            Err(why) => found.failed.push(why),
        }
    }
    let mut out = Vec::new();
    if !found.files.is_empty() {
        let mut params = json!({ "files": found.files });
        if let Some(folder) = into {
            params["parent"] = json!(folder);
        }
        out.push(Invocation::with_params("item.import", params));
    }
    out.extend(said(&found).map(|text| notice(&text)));
    out
}

const NOT_IMPORTED: &str = "Not imported: {names}";

fn said(found: &Probed) -> Option<String> {
    let mut all = found.notices.clone();
    if !found.failed.is_empty() {
        all.insert(
            0,
            tr(NOT_IMPORTED).replace("{names}", &found.failed.join(", ")),
        );
    }
    (!all.is_empty()).then(|| all.join("  "))
}

/// Chinese of this module, and of what is said of drawings.
pub fn register_text() {
    bae_ui::i18n::register(bae_import::ZH);
    bae_ui::i18n::register(&[(NOT_IMPORTED, "没有导入：{names}")]);
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// Files and a folder come with one command, into the folder; what is no footage is said.
    #[test]
    fn files_come_with_one_command() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(path("cube.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        std::fs::write(path("list.csv"), "a,b\n1,2\n").unwrap();
        std::fs::write(path("notes.xyz"), "?").unwrap();
        std::fs::create_dir(path("more")).unwrap();
        std::fs::write(path("more/also.csv"), "a\n1\n").unwrap();
        let files = ["cube.obj", "list.csv", "notes.xyz", "more"].map(path);
        let into = PrimPath::new("/day").unwrap();
        let library = crate::media_library::own();
        let done = read(&files, Some(&into), &ImportDefaults::default(), &library);
        assert_eq!(done.len(), 2, "{done:?}");
        assert_eq!(done[0].id, "item.import");
        assert_eq!(done[0].params["parent"], "/day");
        let names = |v: &Value| v["name"].as_str().unwrap().to_owned();
        let all = done[0].params["files"].as_array().unwrap();
        let all: Vec<_> = all.iter().map(names).collect();
        assert_eq!(all, ["cube.obj", "list.csv", "also.csv"]);
        assert_eq!(done[0].params["files"][2]["folder"], "more");
        assert_eq!(done[1].id, NOTICE);
        assert!(
            done[1].params["text"]
                .as_str()
                .unwrap()
                .contains("notes.xyz")
        );
        let nothing = read(&[], None, &ImportDefaults::default(), &library);
        assert!(nothing.is_empty());
    }
}
