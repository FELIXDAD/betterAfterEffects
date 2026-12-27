//! Projects as files: reading one, where one is saved to, who else has it open, and what to
//! say when it does not work.

use std::path::{Path, PathBuf};

use bae_i18n::tr;
use bae_package::OpenedProject;

use crate::aep::AeRefused;

/// File name inside a `.bae` folder that identifies it.
const MANIFEST: &str = "project.json";
/// Extension of the single-file package.
const BAEZ: &str = bae_model::project::BAEZ_EXTENSION;

/// Why Save As does not replace a shared project's folder (`{file}`: it).
pub const SHARED_TARGET: &str = "“{file}” is a shared project. Replacing it would delete the changes and versions your collaborators keep in it. Choose another name.";

/// Saving a project whose file held footage and is not there any more.
pub const FILES_GONE: &str = "“{file}” was moved or deleted, and it holds footage of this project. Put it back and save again, or use Save As to save the project without that footage.";

/// Why a project is not saved where it was opened from (`{file}`: there).
pub const REPLACED_MEANWHILE: &str = "“{file}” was replaced by another project since it was opened. Save this project under another name.";

/// Reads the BAE project at `path`: its file, a `.bae` folder, or the `project.json` inside
/// one.
pub fn load(path: &Path) -> anyhow::Result<OpenedProject> {
    let path = project_path(path);
    bae_package::open_project(&path).map_err(|error| {
        // Name the file unless the error already does.
        let shown = path.display().to_string();
        if error.to_string().contains(&shown) {
            anyhow::Error::new(error)
        } else {
            anyhow::Error::new(error).context(shown)
        }
    })
}

/// The project a path names: the folder of a `project.json` picked inside a `.bae`
/// folder, otherwise the path itself.
pub fn project_path(path: &Path) -> PathBuf {
    match path.parent() {
        Some(dir) if path.file_name().is_some_and(|n| n == MANIFEST) && path.is_file() => {
            dir.to_owned()
        }
        _ => path.to_owned(),
    }
}

/// Whether `path` names a single-file package (the model's rule: exactly the
/// `.baez` extension; `files` lower-cases chosen extensions first).
pub fn is_baez(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == BAEZ)
}

/// Two paths name the same file or folder (symlinks and `..` resolved).
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// A folder that has been shared: the logs of the people editing it
/// (`Document::share` makes the folder for them).
pub fn was_shared(project: &Path) -> bool {
    project.join("updates").is_dir()
}

/// Somebody has the project at `location` open, or it is a `.bae` folder
/// with edits of others since its last save: it may not be replaced by
/// another project. Touches the disk.
pub fn others_edit(location: &Path) -> bool {
    was_shared(location) || bae_sync::is_open(location)
}

/// Merge into `stage` (and `history`) the edits of everyone sharing the
/// project at `path` since its last save: they are in the logs next to it
/// (`bae_sync::read_logs`, sync spec 4.9). For reading a
/// project without joining its sharing: `bae render`, `bae export-json`,
/// `bae mcp`, `bae pack`, `bae --headless`. The folder is only read, so
/// whoever shares it does not notice. Nothing to do for a project that is
/// not a shared folder. Blocks while the folder is read. Without `history`
/// the folder's is read all the same: it says where the sublayers made while
/// shared go (sync spec 2.5).
pub fn read_shared(
    path: &Path,
    stage: &mut bae_model::Stage,
    history: Option<&mut bae_sync::History>,
) -> Result<(), bae_sync::SyncError> {
    let folder = project_path(path);
    let mut own = None;
    let history = match history {
        Some(history) => Some(history),
        None if was_shared(&folder) || folder.is_file() => Some(own.insert(
            bae_sync::History::load(&folder).unwrap_or_else(|error| {
                tracing::warn!("{}: {error}", folder.display());
                bae_sync::History::new()
            }),
        )),
        None => None,
    };
    let read = bae_sync::read_logs(&folder, stage, history, None)?;
    if !read.incomplete.is_empty() {
        tracing::warn!(
            "{}: some edits are in no file of the shared folder (a log was deleted or cut              short after others read it): {:?} lack them",
            folder.display(),
            read.incomplete
        );
    }
    if !read.skipped.is_empty() {
        tracing::warn!(
            "{}: files left out because they are damaged: {:?}",
            folder.display(),
            read.skipped
        );
    }
    for (layer, existing) in &read.not_added {
        tracing::warn!(
            "{}: sublayer {layer} left out: its name differs from {existing}'s only in case or \
             Unicode form, so the two would share their files (spec sync 4.1); its edits are not \
             in what is read",
            folder.display()
        );
    }
    Ok(())
}

/// The alert text when `path` does not open.
pub fn open_error(path: &Path, error: &anyhow::Error) -> String {
    format!(
        "{}\n\n{}",
        tr("Could not open the project."),
        crate::file_error::describe_open(path, error)
    )
}

/// An After Effects project file.
pub fn is_ae_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(bae_interop_ae::AEP_EXTENSION))
        && !path.is_dir()
}

/// An After Effects project, or a Motion Graphics template with one in it
/// (opened only; never a place to save to).
pub fn opens_as_ae(path: &Path) -> bool {
    is_ae_project(path) || bae_interop_ae::mogrt::is_template(path)
}

/// Whether `path`, dropped where no panel takes it, is opened (it is no footage).
pub fn opens_on_drop(path: &Path) -> bool {
    opens_as_ae(path) || bae_model::project::is_named_project_or_package(path)
}

/// A Premiere project, in the program that has a timeline for it. (BAE imports the sequences
/// of one as comps, as After Effects does.)
pub fn opens_as_premiere(path: &Path) -> bool {
    bae_platform::product().workspace == bae_platform::BPR.workspace && is_premiere_project(path)
}

pub fn is_premiere_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("prproj"))
        && !path.is_dir()
}

/// Where Save As writes `picked`: the outermost `.bae` project folder it lies
/// in, or `picked` itself.
pub fn save_target(picked: &Path) -> PathBuf {
    let mut chain: Vec<&Path> = picked.ancestors().collect();
    chain.reverse(); // root first
    chain
        .into_iter()
        .find(|p| is_bae_project_dir(p) && !leaves_alone(p))
        .unwrap_or(picked)
        .to_owned()
}

/// Where a script's `project.save(new File(picked))` writes when there is no window:
/// nobody is asked, so no project folder is replaced, and none others have open.
/// `here`: where the project is.
pub fn place_for_script(picked: PathBuf, here: Option<&Path>) -> Result<PathBuf, String> {
    let picked = with_project_extension(picked);
    let path = save_target(&picked);
    let is_open = here.is_some_and(|h| same_path(h, &path));
    let refused = if !is_open && !is_ae_project(&path) && others_edit(&path) {
        SHARED_TARGET
    } else if path != picked || is_bae_project_dir(&path) && !is_open {
        "“{file}” already exists. Choose another name."
    } else if is_foreign_folder(&path) {
        "“{file}” is a folder but not a BAE project. Choose another name."
    } else {
        return Ok(path);
    };
    Err(tr(refused).replace("{file}", &path.display().to_string()))
}

/// A `.bae` folder holding a project.
pub fn is_bae_project_dir(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bae"))
        && path.join("project.json").is_file()
}

/// A non-empty folder named like a project that is not one (writing there
/// would mix the project into someone else's files).
pub fn is_foreign_folder(path: &Path) -> bool {
    path.is_dir()
        && !is_bae_project_dir(path)
        && std::fs::read_dir(path).is_ok_and(|mut d| d.next().is_some())
}

/// Whether the project `path` names is another program's, and this one is a package to try
/// ([`bae_platform::trial`]): it opens a copy, and saves under a name of its own.
pub fn leaves_alone(path: &Path) -> bool {
    bae_platform::trial().is_some() && of_another(&project_path(path), bae_platform::product())
}

fn of_another(project: &Path, program: &bae_platform::Product) -> bool {
    let own = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case(program.extension);
    bae_model::project::is_named_project_or_package(project)
        && !project.extension().is_some_and(own)
}

/// `MyFilm` → `MyFilm.bae` (in BAI `.bai`, in BPR `.bpr`, in BPS `.bps`); names that have one of our
/// extensions are kept (the extension
/// lower-cased: the model recognizes exactly `.baez`).
pub fn with_project_extension(path: PathBuf) -> PathBuf {
    if is_ae_project(&path) {
        return path;
    }
    let known = path.extension().and_then(|e| e.to_str()).and_then(|e| {
        bae_model::project::PROJECT_EXTENSIONS
            .into_iter()
            .chain([bae_model::project::BAEZ_EXTENSION])
            .find(|k| e.eq_ignore_ascii_case(k))
    });
    match known {
        Some(_) if leaves_alone(&path) => path.with_extension(bae_platform::product().extension),
        Some(ext) => path.with_extension(ext),
        None => {
            let mut name = path.into_os_string();
            name.push(".");
            name.push(bae_platform::product().extension);
            PathBuf::from(name)
        }
    }
}

/// Under the list of what an AE project cannot have.
pub const WITHOUT_QUESTION: &str =
    "Save anyway, without these? They stay in the open project until it is closed.";
/// Under the list of what BAE did not read of an AE project.
pub const UNREAD_QUESTION: &str = "Save anyway, without these?";

/// The alert text when the project could not be saved to `path`.
pub fn save_error(path: &Path, error: &anyhow::Error) -> String {
    // The alert says it in the user's words; the log keeps what went wrong.
    tracing::warn!("{} was not saved: {error:#}", path.display());
    let mut reason = crate::file_error::describe_save(path, error);
    // "Save as AE project" refused: what and where, as it says.
    let refused = error.downcast_ref::<AeRefused>();
    let replaced = error.chain().any(|e| {
        matches!(
            e.downcast_ref::<bae_model::ProjectError>(),
            Some(bae_model::ProjectError::OtherProject(_))
        )
    });
    let files_gone = error.chain().any(|e| {
        matches!(
            e.downcast_ref::<bae_model::ProjectError>(),
            Some(bae_model::ProjectError::FilesGone(_))
        )
    });
    if let Some(refused) = refused {
        reason = refused.text.clone();
    } else if files_gone {
        reason = tr(FILES_GONE).replace("{file}", &path.display().to_string());
    } else if replaced {
        reason = tr(REPLACED_MEANWHILE).replace("{file}", &path.display().to_string());
    } else if is_ae_project(path) {
        match error.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
            Some(std::io::ErrorKind::AlreadyExists) => reason=tr("The file changed on disk. Save as a different file to keep both versions.").to_owned(),
            None => reason=tr("This edit cannot be saved in an After Effects project. Save as a BAE project to keep it.").to_owned(),
            _=>{}
        }
    }
    format!("{}\n\n{}", tr("Could not save the project."), reason)
}

/// What a project that carries its footage was saved without.
pub fn left_out_text(target: &Path, left_out: &bae_package::LeftOut) -> String {
    const SHOWN: usize = 10;
    let mut text = tr(
        "“{file}” is saved, but these are not in it. It may look different on another computer.",
    )
    .replace(
        "{file}",
        &target.file_name().unwrap_or_default().to_string_lossy(),
    );
    let mut list = |title: &str, lines: Vec<String>| {
        if lines.is_empty() {
            return;
        }
        text.push_str("\n\n");
        text.push_str(tr(title));
        for line in lines.iter().take(SHOWN) {
            text.push_str("\n• ");
            text.push_str(line);
        }
        if lines.len() > SHOWN {
            text.push('\n');
            text.push_str(&tr("and {n} more").replace("{n}", &(lines.len() - SHOWN).to_string()));
        }
    };
    list(
        "Footage that is missing:",
        left_out
            .missing
            .iter()
            .map(|(name, place)| format!("{name}  ({place})"))
            .collect(),
    );
    list(
        "Fonts that are not installed on this computer:",
        left_out.missing_fonts.clone(),
    );
    list(
        "Fonts of the system, or whose license does not allow it:",
        left_out.fonts.clone(),
    );
    list("Other projects it refers to:", left_out.projects.clone());
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package to try leaves alone what is not its own.
    #[test]
    fn projects_of_the_other_programs() {
        use bae_platform::{BAE, BPR};
        for name in ["Film.bae", "Film.BAE", "Film.baez", "Film.bai"] {
            assert!(of_another(Path::new(name), &BPR), "{name}");
        }
        for name in ["Film.bpr", "Film.BPR", "Film.aep", "Film.prproj", "Film"] {
            assert!(!of_another(Path::new(name), &BPR), "{name}");
        }
        assert!(of_another(Path::new("Film.bpr"), &BAE));
        // What is no package to try has them all.
        let left = leaves_alone(Path::new("Film.bpr"));
        assert_eq!(left, bae_platform::trial().is_some());
    }
}
