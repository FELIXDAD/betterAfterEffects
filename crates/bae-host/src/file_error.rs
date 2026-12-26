//! Messages for projects that cannot be opened or saved: which file, and what
//! is wrong in words a user understands ("does not exist", "no permission",
//! "is damaged", "was saved by a newer version"), in the UI language — never the
//! system's English text. The technical cause goes to the log only, at debug
//! level (`--log debug` / `BAE_LOG=debug`).
//!
//! Opening: File ▸ Open, `bae <project>`, `bae --headless <project>`,
//! `bae export-json` ([`describe_open`]). Saving: Save / Save As
//! ([`describe_save`]).

use std::io::ErrorKind;
use std::path::Path;

use bae_model::{ModelError, ProjectError};
use bae_package::PackageError;

use bae_i18n::tr;

/// What is wrong with a project that did not open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Nothing at that path.
    Missing,
    /// A folder without `project.json`.
    FolderWithoutManifest,
    /// Some other kind of file.
    NotAProject,
    /// A `.baez` that is not a readable package (empty, truncated, not a zip).
    DamagedPackage,
    /// `project.json` is not valid.
    DamagedManifest,
    /// Saved by a newer BAE.
    NewerFormat { found: u32, supported: u32 },
    /// A sublayer listed in `project.json` has no data.
    Incomplete(String),
    /// Sublayer data that cannot be decoded.
    DamagedLayers,
    /// The user may not read it.
    NoPermission,
    /// A shared folder with a log of edits saved by a newer BAE
    /// (`SyncError::NewerLog`).
    SharedByNewer,
    /// A shared folder that kept changing while it was read
    /// (`SyncError::FolderBusy`): reading it again usually works.
    SharedBusy,
    /// A Motion Graphics template without an After Effects project
    /// (`true`: made in Premiere Pro).
    TemplateWithoutProject(bool),
    /// A Motion Graphics template that is no readable package.
    DamagedTemplate,
    /// The folder next to a template its project is unpacked into cannot be
    /// written (`true`: the disk is full).
    TemplateNotUnpacked(bool),
    /// Another file system error (the cause is in the details).
    CannotRead,
    /// Anything else.
    Other,
}

/// Classify why `path` did not open.
pub fn classify(path: &Path, error: &anyhow::Error) -> Problem {
    if !path.exists() {
        return Problem::Missing;
    }
    // A folder that cannot be listed would otherwise look like one without
    // project.json.
    let readable = if path.is_dir() {
        std::fs::read_dir(path).map(drop)
    } else {
        std::fs::File::open(path).map(drop)
    };
    if readable.is_err_and(|e| e.kind() == ErrorKind::PermissionDenied) {
        return Problem::NoPermission;
    }
    for cause in error.chain() {
        let project = cause.downcast_ref::<ProjectError>().or_else(|| {
            match cause.downcast_ref::<PackageError>() {
                Some(PackageError::Project(p)) => Some(p),
                _ => None,
            }
        });
        if let Some(p) = project {
            return from_project_error(path, p);
        }
        match cause.downcast_ref::<PackageError>() {
            Some(PackageError::Zip(_)) => return Problem::DamagedPackage,
            Some(PackageError::Io { source, .. }) => return from_io(source),
            Some(PackageError::Model(_)) => return Problem::DamagedLayers,
            _ => {}
        }
        match cause.downcast_ref::<bae_sync::SyncError>() {
            Some(bae_sync::SyncError::NewerLog { .. }) => return Problem::SharedByNewer,
            Some(bae_sync::SyncError::FolderBusy(_)) => return Problem::SharedBusy,
            _ => {}
        }
        if let Some(bae_interop_ae::Error::Template(e)) = cause.downcast_ref() {
            use bae_interop_ae::mogrt::UnpackError as E;
            return match e {
                E::NoProject => Problem::TemplateWithoutProject(false),
                E::Premiere => Problem::TemplateWithoutProject(true),
                E::Damaged(_) => Problem::DamagedTemplate,
                E::Write { source, .. } => {
                    Problem::TemplateNotUnpacked(source.kind() == ErrorKind::StorageFull)
                }
            };
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return from_io(io);
        }
    }
    Problem::Other
}

fn from_project_error(path: &Path, error: &ProjectError) -> Problem {
    match error {
        ProjectError::NotAProject(_) if path.is_dir() => Problem::FolderWithoutManifest,
        // A file that is not even named like a project.
        ProjectError::NotAProject(_) | ProjectError::Zip(_) if !named_like_a_project(path) => {
            Problem::NotAProject
        }
        ProjectError::NotAProject(_) | ProjectError::Zip(_) => Problem::DamagedPackage,
        ProjectError::Manifest(_) | ProjectError::Migration { .. } => Problem::DamagedManifest,
        ProjectError::NewerFormat { found, supported } => Problem::NewerFormat {
            found: *found,
            supported: *supported,
        },
        ProjectError::MissingSublayer(id) => Problem::Incomplete(id.to_string()),
        ProjectError::Io { source, .. } => from_io(source),
        ProjectError::Model(ModelError::Storage(_)) | ProjectError::Model(_) => {
            Problem::DamagedLayers
        }
        ProjectError::NoLocation
        | ProjectError::OtherProject(_)
        | ProjectError::FilesGone(_)
        | ProjectError::Cancelled => Problem::Other,
    }
}

fn named_like_a_project(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case(bae_model::project::BAE_EXTENSION)
            || e.eq_ignore_ascii_case(bae_model::project::BAEZ_EXTENSION)
    })
}

fn from_io(error: &std::io::Error) -> Problem {
    match error.kind() {
        ErrorKind::NotFound => Problem::Missing,
        ErrorKind::PermissionDenied => Problem::NoPermission,
        _ => Problem::CannotRead,
    }
}

/// The sentence for `problem` about `path`, in the UI language.
pub fn sentence(path: &Path, problem: &Problem) -> String {
    let file = path.display().to_string();
    let text = match problem {
        Problem::Missing => tr("“{file}” does not exist.").to_owned(),
        Problem::FolderWithoutManifest => {
            tr("“{file}” is a folder but not a BAE project: it has no project.json.").to_owned()
        }
        Problem::NotAProject => {
            tr("“{file}” is not a BAE project. Open a .bae or .baez file.")
                .to_owned()
        }
        Problem::DamagedPackage => {
            tr("“{file}” is damaged or was not saved by BAE.").to_owned()
        }
        Problem::DamagedManifest => {
            tr("The project description (project.json) in “{file}” is damaged.").to_owned()
        }
        Problem::NewerFormat { found, supported } => tr(
            "“{file}” was saved by a newer version of BAE (format {found}; this version reads up to {supported}). Update BAE to open it.",
        )
        .replace("{found}", &found.to_string())
        .replace("{supported}", &supported.to_string()),
        Problem::Incomplete(id) => {
            tr("“{file}” is incomplete: the data of sublayer “{id}” is missing.").replace("{id}", id)
        }
        Problem::DamagedLayers => tr("The sublayer data in “{file}” is damaged.").to_owned(),
        Problem::NoPermission => tr("You don't have permission to open “{file}”.").to_owned(),
        Problem::SharedByNewer => tr(
            "“{file}” is shared, and some of its edits were saved by a newer version of BAE. Update BAE to open it.",
        )
        .to_owned(),
        Problem::SharedBusy => tr(
            "“{file}” is shared, and it kept changing while it was read. Try again in a moment.",
        )
        .to_owned(),
        Problem::TemplateWithoutProject(true) => tr(
            "“{file}” was made in Premiere Pro. There is no After Effects project in it.",
        )
        .to_owned(),
        Problem::TemplateWithoutProject(false) => {
            tr("There is no After Effects project in “{file}”.").to_owned()
        }
        Problem::DamagedTemplate => {
            tr("“{file}” is damaged or is not a Motion Graphics template.").to_owned()
        }
        Problem::TemplateNotUnpacked(true) => tr(
            "The project in “{file}” is unpacked into a folder next to it, but the disk is full.",
        )
        .to_owned(),
        Problem::TemplateNotUnpacked(false) => tr(
            "The project in “{file}” is unpacked into a folder next to it, but nothing can be written there. Copy the template somewhere else and open the copy.",
        )
        .to_owned(),
        Problem::CannotRead => tr("“{file}” cannot be read.").to_owned(),
        Problem::Other => tr("“{file}” could not be opened.").to_owned(),
    };
    text.replace("{file}", &file)
}

/// The full message: the sentence, then the technical cause (left out for a
/// missing file, where it would only say the same less clearly).
pub fn describe_open(path: &Path, error: &anyhow::Error) -> String {
    let problem = classify(path, error);
    tracing::debug!("cannot open {}: {error:#}", path.display());
    let mut text = sentence(path, &problem);
    if let Some(copy) = saved_copy(path, &problem) {
        text.push_str("\n\n");
        text.push_str(&tr(LAST_COPY).replace("{copy}", &copy.display().to_string()));
    }
    text
}

const LAST_COPY: &str = "The latest auto-saved copy of it is “{copy}”.";

/// The newest auto-saved copy of a project that is damaged, if there is one
/// where they are unless the preferences say otherwise.
fn saved_copy(path: &Path, problem: &Problem) -> Option<std::path::PathBuf> {
    let damaged = matches!(
        problem,
        Problem::NotAProject
            | Problem::DamagedPackage
            | Problem::DamagedManifest
            | Problem::Incomplete(_)
            | Problem::DamagedLayers
    );
    let prefs = Default::default();
    let folder = crate::copies::folder(Some(path), &prefs)?;
    let name = crate::copies::copy_name(Some(path), "", &prefs);
    damaged.then(|| crate::copies::copies(&folder, &name).pop())?
}

/// Why a save failed: the classification the Render Queue uses for the files
/// it writes too (`bae_platform::disk::WriteProblem`).
pub type SaveProblem = bae_platform::disk::WriteProblem;

/// Classify why saving to `path` failed.
pub fn classify_save(error: &anyhow::Error) -> SaveProblem {
    classify_save_chain(error.chain())
}

/// [`classify_save`] for an error and its `source()` chain.
fn classify_save_chain<'a>(
    causes: impl Iterator<Item = &'a (dyn std::error::Error + 'static)>,
) -> SaveProblem {
    io_error(causes).map_or(SaveProblem::Other, SaveProblem::from_error)
}

/// What the system said.
fn io_error<'a>(
    mut causes: impl Iterator<Item = &'a (dyn std::error::Error + 'static)>,
) -> Option<&'a std::io::Error> {
    causes.find_map(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .or_else(|| match cause.downcast_ref::<ProjectError>() {
                Some(ProjectError::Io { source, .. }) => Some(source),
                _ => None,
            })
            .or_else(|| match cause.downcast_ref::<PackageError>() {
                Some(PackageError::Io { source, .. }) => Some(source),
                Some(PackageError::Project(ProjectError::Io { source, .. })) => Some(source),
                _ => None,
            })
    })
}

/// The message for a failed save to `path` (the cause goes to the log).
pub fn describe_save(path: &Path, error: &anyhow::Error) -> String {
    tracing::debug!("cannot save {}: {error:#}", path.display());
    save_sentence(
        path,
        refused_name(path, error.chain()),
        classify_save(error),
    )
}

/// The system refused the file's own name, which is long: more than it, or the
/// share, takes (255 bytes at most, 143 on an encrypted share of some NAS).
fn refused_name<'a>(
    path: &Path,
    causes: impl Iterator<Item = &'a (dyn std::error::Error + 'static)>,
) -> bool {
    let long = path.file_name().is_some_and(|n| n.len() > 100);
    long && io_error(causes).is_some_and(|e| {
        // ERROR_INVALID_NAME: what Windows says for a name that is too long.
        SaveProblem::from_error(e) == SaveProblem::PathTooLong
            || cfg!(windows) && e.raw_os_error() == Some(123)
    })
}

/// [`describe_save`] for any error type (the MCP server's autosave).
pub fn describe_save_error(path: &Path, error: &(dyn std::error::Error + 'static)) -> String {
    tracing::debug!("cannot save {}: {error}", path.display());
    let chain = std::iter::successors(Some(error), |e| e.source());
    save_sentence(
        path,
        refused_name(path, chain.clone()),
        classify_save_chain(chain),
    )
}

fn save_sentence(path: &Path, long_name: bool, problem: SaveProblem) -> String {
    if long_name {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return tr("The name “{name}” is too long. Save the project under a shorter name.")
            .replace("{name}", &name);
    }
    let file = path.display().to_string();
    let folder = path
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| file.clone());
    match problem {
        // An existing project that became read-only, or a folder that is.
        SaveProblem::NoPermission if path.exists() => {
            tr("You don't have permission to change “{file}”.").replace("{file}", &file)
        }
        SaveProblem::NoPermission => {
            tr("You don't have permission to save in “{folder}”.").replace("{folder}", &folder)
        }
        SaveProblem::FolderMissing => {
            tr("The folder “{folder}” does not exist.").replace("{folder}", &folder)
        }
        SaveProblem::DiskFull => {
            tr("There is not enough space to save “{file}”.").replace("{file}", &file)
        }
        SaveProblem::InUse => {
            tr("“{file}” is in use by another program. Close it there, then save again.")
                .replace("{file}", &file)
        }
        SaveProblem::PathTooLong => tr(
            "The path “{file}” is too long. Save it in a shorter folder or under a shorter name.",
        )
        .replace("{file}", &file),
        SaveProblem::Other => tr("“{file}” could not be saved.").replace("{file}", &file),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn problem_of(path: &Path) -> Problem {
        let error = crate::files::load(path).expect_err("should not open");
        classify(path, &error)
    }

    #[test]
    fn broken_projects_are_named_and_explained() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        assert_eq!(problem_of(&d.join("不存在.bae")), Problem::Missing);
        fs::create_dir(d.join("空目录.bae")).unwrap();
        assert_eq!(
            problem_of(&d.join("空目录.bae")),
            Problem::FolderWithoutManifest
        );
        fs::write(d.join("notes.txt"), "hi").unwrap();
        assert_eq!(problem_of(&d.join("notes.txt")), Problem::NotAProject);
        for (name, bytes) in [
            ("empty.baez", &b""[..]),
            ("garbage.baez", &b"PK\x03\x04 not really a zip"[..]),
            ("random.baez", &[7u8; 300][..]),
            ("random.bae", &[7u8; 300][..]),
        ] {
            fs::write(d.join(name), bytes).unwrap();
            assert_eq!(problem_of(&d.join(name)), Problem::DamagedPackage, "{name}");
        }
        for (name, json) in [
            ("bad-json.bae", &b"{\"format\": \"bae.project\", \"vers"[..]),
            ("wrong-schema.bae", &b"{\"hello\": [1, 2, 3]}"[..]),
            ("binary.bae", &[0xffu8, 0xfe, 0x00, 0x01][..]),
        ] {
            fs::create_dir(d.join(name)).unwrap();
            fs::write(d.join(name).join("project.json"), json).unwrap();
            assert_eq!(
                problem_of(&d.join(name)),
                Problem::DamagedManifest,
                "{name}"
            );
        }
        let newer = d.join("newer.bae");
        fs::create_dir(&newer).unwrap();
        fs::write(
            newer.join("project.json"),
            br#"{"format": "bae.project", "version": 99, "layer_stack": ["root"]}"#,
        )
        .unwrap();
        assert!(matches!(
            problem_of(&newer),
            Problem::NewerFormat { found: 99, .. }
        ));
        let incomplete = d.join("incomplete.bae");
        fs::create_dir(&incomplete).unwrap();
        fs::write(
            incomplete.join("project.json"),
            br#"{"format": "bae.project", "version": 1, "layer_stack": ["root"]}"#,
        )
        .unwrap();
        assert_eq!(problem_of(&incomplete), Problem::Incomplete("root".into()));
        let layers = d.join("layers.bae");
        fs::create_dir_all(layers.join("sublayers")).unwrap();
        fs::write(
            layers.join("project.json"),
            br#"{"format": "bae.project", "version": 1, "layer_stack": ["root"]}"#,
        )
        .unwrap();
        fs::write(layers.join("sublayers").join("root.loro"), b"not loro").unwrap();
        assert_eq!(problem_of(&layers), Problem::DamagedLayers);
    }

    /// Templates say what is wrong with them; one where nothing can be
    /// written says so.
    #[test]
    fn templates_that_do_not_open_are_explained() {
        use std::io::Write as _;
        let zip = |name: &str| {
            let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default();
            out.start_file(name, options).unwrap();
            out.write_all(b"x").unwrap();
            out.finish().unwrap().into_inner()
        };
        let dir = tempfile::tempdir().unwrap();
        let problem = |bytes: Vec<u8>| {
            let path = dir.path().join("Title.mogrt");
            fs::write(&path, bytes).unwrap();
            let error = crate::aep::load_ae(&path, &|_| None)
                .err()
                .expect("no project");
            classify(&path, &error)
        };
        assert_eq!(
            problem(zip("project.prgraphic")),
            Problem::TemplateWithoutProject(true)
        );
        assert_eq!(
            problem(zip("definition.json")),
            Problem::TemplateWithoutProject(false)
        );
        assert_eq!(problem(b"no zip".to_vec()), Problem::DamagedTemplate);
        assert_eq!(problem(zip("project.aegraphic")), Problem::DamagedTemplate);
        let path = dir.path().join("Title.mogrt");
        let write = |kind: ErrorKind| {
            let source = std::io::Error::from(kind);
            let path = dir.path().join("Title");
            bae_interop_ae::Error::Template(bae_interop_ae::mogrt::UnpackError::Write {
                path,
                source,
            })
        };
        for (kind, full) in [
            (ErrorKind::PermissionDenied, false),
            (ErrorKind::ReadOnlyFilesystem, false),
            (ErrorKind::StorageFull, true),
        ] {
            let error = anyhow::Error::from(write(kind)).context("Title.mogrt");
            let problem = classify(&path, &error);
            assert_eq!(problem, Problem::TemplateNotUnpacked(full));
            assert!(sentence(&path, &problem).contains("Title.mogrt"));
        }
    }

    #[test]
    fn messages_name_the_file_without_the_raw_cause() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("坏的 文件.baez");
        fs::write(&path, b"PK\x03\x04 not really a zip").unwrap();
        let error = crate::files::load(&path).err().unwrap();
        let message = describe_open(&path, &error);
        assert!(!message.contains('\n'), "one sentence: {message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.contains("damaged"), "{message}");
        for raw in ["EOCD", "zip:", "Details", "is not a BAE project"] {
            assert!(!message.contains(raw), "raw cause {raw:?} shown: {message}");
        }
        // With an auto-saved copy the user is told where it is.
        let copies = dir.path().join(crate::copies::FOLDER);
        fs::create_dir_all(&copies).unwrap();
        let copy = copies.join("坏的 文件.baez auto-save 2.bae");
        bae_model::Project::new().save_as(&copy).unwrap();
        let message = describe_open(&path, &error);
        assert!(
            message.ends_with(&format!("“{}”.", copy.display())),
            "{message}"
        );
        // Any error type (the MCP autosave): our wording, no "os error".
        let io = std::io::Error::from(ErrorKind::PermissionDenied);
        let m = describe_save_error(Path::new("/x/a.bae"), &io);
        assert_eq!(m, "You don't have permission to save in “/x”.");
    }

    /// Unreadable projects get our own sentence, not the system's text.
    #[cfg(unix)]
    #[test]
    fn unreadable_projects_say_permission() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("locked.baez");
        fs::write(&file, b"PK").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        let folder = dir.path().join("locked.bae");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("project.json"), b"{}").unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        let file_problem = problem_of(&file);
        let folder_problem = problem_of(&folder);
        let message = describe_open(&file, &crate::files::load(&file).unwrap_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        if nix_root() {
            return; // root reads anything
        }
        assert_eq!(file_problem, Problem::NoPermission);
        assert_eq!(folder_problem, Problem::NoPermission);
        let first = message.lines().next().unwrap();
        assert!(
            first.starts_with("You don't have permission to open"),
            "{message}"
        );
        assert!(!first.contains("os error"), "{message}");
    }

    #[cfg(unix)]
    fn nix_root() -> bool {
        std::env::var("USER").is_ok_and(|u| u == "root")
    }

    #[test]
    fn save_failures_are_explained() {
        let io = |kind: ErrorKind| {
            anyhow::Error::new(ProjectError::Io {
                path: "/x/a.bae".into(),
                source: std::io::Error::from(kind),
            })
            .context("/x/a.bae")
        };
        assert_eq!(
            classify_save(&io(ErrorKind::PermissionDenied)),
            SaveProblem::NoPermission
        );
        assert_eq!(
            classify_save(&io(ErrorKind::ReadOnlyFilesystem)),
            SaveProblem::NoPermission
        );
        assert_eq!(
            classify_save(&io(ErrorKind::NotFound)),
            SaveProblem::FolderMissing
        );
        // Another program holds the file (Windows: a sharing violation).
        assert_eq!(
            classify_save(&io(ErrorKind::ResourceBusy)),
            SaveProblem::InUse
        );
        assert_eq!(
            describe_save(Path::new("/x/a.bae"), &io(ErrorKind::ResourceBusy)),
            "“/x/a.bae” is in use by another program. Close it there, then save again."
        );
        assert_eq!(
            classify_save(&io(ErrorKind::StorageFull)),
            SaveProblem::DiskFull
        );
        assert_eq!(classify_save(&io(ErrorKind::Other)), SaveProblem::Other);
        let message = describe_save(Path::new("/x/a.bae"), &io(ErrorKind::PermissionDenied));
        let first = message.lines().next().unwrap();
        assert_eq!(first, "You don't have permission to save in “/x”.");
    }

    /// The disk filled up while the project was written into its file: said as
    /// it is, though the file's format has the first word.
    #[cfg(unix)]
    #[test]
    fn a_full_disk_is_said_when_the_package_is_written() {
        let full = std::io::Error::from_raw_os_error(libc::ENOSPC);
        let error = ProjectError::from(zip::result::ZipError::Io(full));
        assert_eq!(classify_save(&error.into()), SaveProblem::DiskFull);
        let torn = std::io::Error::from(ErrorKind::UnexpectedEof);
        let error = ProjectError::from(zip::result::ZipError::Io(torn));
        assert!(matches!(error, ProjectError::Zip(_)));
    }

    /// A name the system, or a share, does not take: the message says that it
    /// is the name.
    #[test]
    fn a_name_that_is_too_long_is_named() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(format!("{}.bae", "长".repeat(300)));
        let error = bae_model::Project::new().save_as(&path);
        let message = describe_save(&path, &error.unwrap_err().into());
        assert!(message.starts_with("The name “长"), "{message}");
        assert!(message.ends_with("under a shorter name."), "{message}");
    }

    /// A shared folder whose logs cannot be read now (sync spec 4.9):
    /// edits saved by a newer BAE, or a folder that kept changing while it
    /// was read. The sentence says which, not "could not be opened".
    #[test]
    fn shared_folders_that_cannot_be_read_say_why() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Shared.bae");
        std::fs::create_dir_all(&dir).unwrap();
        let newer = anyhow::Error::new(bae_sync::SyncError::NewerLog {
            path: dir.join("updates/root/z.log"),
            version: 2,
        });
        assert_eq!(classify(&dir, &newer), Problem::SharedByNewer);
        let busy = anyhow::Error::new(bae_sync::SyncError::FolderBusy(dir.clone()));
        assert_eq!(classify(&dir, &busy), Problem::SharedBusy);
        let said = describe_open(&dir, &busy);
        assert!(
            said.contains("Shared.bae") && said.contains("Try again"),
            "{said}"
        );
    }

    #[test]
    fn every_sentence_has_chinese() {
        bae_i18n::register(crate::ZH);
        let keys = [
            "“{file}” does not exist.",
            "“{file}” is a folder but not a BAE project: it has no project.json.",
            "“{file}” is not a BAE project. Open a .bae or .baez file.",
            "“{file}” is damaged or was not saved by BAE.",
            "The project description (project.json) in “{file}” is damaged.",
            "“{file}” was saved by a newer version of BAE (format {found}; this version reads up to {supported}). Update BAE to open it.",
            "“{file}” is incomplete: the data of sublayer “{id}” is missing.",
            "The sublayer data in “{file}” is damaged.",
            "You don't have permission to open “{file}”.",
            "“{file}” cannot be read.",
            "You don't have permission to save in “{folder}”.",
            "You don't have permission to change “{file}”.",
            "The folder “{folder}” does not exist.",
            "There is not enough space to save “{file}”.",
            "“{file}” could not be saved.",
            super::LAST_COPY,
            "“{file}” is in use by another program. Close it there, then save again.",
            "The name “{name}” is too long. Save the project under a shorter name.",
            "The path “{file}” is too long. Save it in a shorter folder or under a shorter name.",
            "“{file}” could not be opened.",
            "“{file}” is shared, and some of its edits were saved by a newer version of BAE. Update BAE to open it.",
            "“{file}” is shared, and it kept changing while it was read. Try again in a moment.",
            "“{file}” was made in Premiere Pro. There is no After Effects project in it.",
            "There is no After Effects project in “{file}”.",
            "“{file}” is damaged or is not a Motion Graphics template.",
            "The project in “{file}” is unpacked into a folder next to it, but the disk is full.",
            "The project in “{file}” is unpacked into a folder next to it, but nothing can be written there. Copy the template somewhere else and open the copy.",
        ];
        let missing: Vec<_> = keys
            .iter()
            .filter(|k| !bae_i18n::has_translation(k))
            .collect();
        assert!(missing.is_empty(), "no Chinese for {missing:?}");
    }
}
