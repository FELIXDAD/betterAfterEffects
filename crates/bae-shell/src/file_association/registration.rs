//! Windows: what BAE writes for its file types, and when. A BAE that starts
//! takes over what an older one registered; what a newer one or another app has
//! stays. The registry is behind [`Registry`], so tests run all of it on any
//! system.

use std::path::Path;

use super::{AE_PROG_ID, PROJECT_FILE_PROG_ID, PROJECT_PROG_ID};

/// The current user's registry (`HKEY_CURRENT_USER`): string values by key and
/// name ("" for a key's default value).
pub trait Registry {
    fn get(&self, key: &str, name: &str) -> Option<String>;
    /// Creates the key if it is not there.
    fn set(&self, key: &str, name: &str, value: &str) -> std::io::Result<()>;
    /// Removes a value.
    fn remove(&self, key: &str, name: &str) -> std::io::Result<()>;
}

/// Explorer can offer a chooser instead of opening the project when the
/// same BAE appears under two ProgIDs. Keep using its existing verb in
/// that case. A working file handler or a different app keeps its default.
fn project_handler(default: &str, folder_listed: bool, file_missing: bool) -> &'static str {
    if default.eq_ignore_ascii_case(PROJECT_PROG_ID)
        || (folder_listed
            && (default.is_empty()
                || (file_missing && default.eq_ignore_ascii_case(PROJECT_FILE_PROG_ID))))
    {
        PROJECT_PROG_ID
    } else {
        PROJECT_FILE_PROG_ID
    }
}

/// The program of a registered `command` (`"C:\BAE\bae.exe" "%1"`).
fn program(command: &str) -> Option<&Path> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        // As the "Open with" chooser and older versions may write it.
        None => command.split(" \"").next(),
    };
    program.filter(|p| !p.is_empty()).map(Path::new)
}

/// Whether the program of a registered `command` is there no more, or none
/// is registered.
fn opens_with_nothing(command: Option<&str>) -> bool {
    match command.and_then(program) {
        // Not to be seen for another reason: it may be there.
        Some(program) => program.try_exists().is_ok_and(|there| !there),
        None => true,
    }
}

/// The executable's name in every package.
const EXE: &str = "bae.exe";

fn named_bae(program: &Path) -> bool {
    program
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(EXE))
}

/// Whether BAE at `exe` registers itself for its file types: not a copy with
/// another name (made for a test), not a debug build, and not one with its own
/// `BAE_HOME`. They would keep opening projects long after the test.
pub fn registers(exe: &Path, debug: bool, own_home: bool) -> bool {
    named_bae(exe) && !debug && !own_home
}

/// Whether this BAE (`exe`) takes over one of BAE's own classes, registered
/// for `command`: nothing is there, a copy that should never have been
/// registered ([`registers`]), or an older BAE. A newer one keeps it.
fn takes_over(command: Option<&str>, exe: &Path) -> bool {
    opens_with_nothing(command)
        || command
            .and_then(program)
            .is_some_and(|old| !named_bae(old) || older(old, exe))
}

/// [`takes_over`] for a class Windows made when somebody picked a program for
/// the files: only if that is a BAE, by its name. Another app stays.
fn takes_over_choice(command: Option<&str>, exe: &Path) -> bool {
    command.and_then(program).is_some_and(named_bae) && takes_over(command, exe)
}

/// Whether the program `old` was made before `new`. By the time in the
/// executables: a copy can have a new file time, and the times in a zip have no
/// time zone, so one made elsewhere can be hours off. By the files' times if
/// an executable has none.
fn older(old: &Path, new: &Path) -> bool {
    if let (Some(old), Some(new)) = (link_time(old), link_time(new)) {
        return old < new;
    }
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified());
    matches!((modified(old), modified(new)), (Ok(old), Ok(new)) if old < new)
}

/// When a Windows executable was linked, in seconds since 1970 (its COFF
/// header's `TimeDateStamp`).
fn link_time(exe: &Path) -> Option<u32> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(exe).ok()?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos).ok()?;
    let at = u32::from_le_bytes(*dos.last_chunk()?);
    file.seek(SeekFrom::Start(at.into())).ok()?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).ok()?;
    let time = u32::from_le_bytes(*header.last_chunk()?);
    (dos.starts_with(b"MZ") && header.starts_with(b"PE\0\0") && time != 0).then_some(time)
}

const CAPABILITIES: &str = r"Software\BAE\Capabilities";

/// Registers BAE at `exe` for the current user. Whether anything was written
/// (the shell has to read the file types again).
pub fn register(registry: &impl Registry, exe: &Path) -> std::io::Result<bool> {
    let command = format!("\"{}\" \"%1\"", exe.display());
    let files = register_project_files(registry, exe, &command)?;
    let folders = register_project_folders(registry, exe, &command)?;
    let ae = register_ae_projects(registry, exe, &command)?;
    Ok(files || folders || ae)
}

/// Whether this BAE writes the class whose `shell\<verb>\command` is `open`
/// (again): it takes it over, or it has it and something of it is missing
/// (`complete`).
fn writes(
    registry: &impl Registry,
    open: &str,
    exe: &Path,
    command: &str,
    complete: impl FnOnce() -> bool,
) -> bool {
    let registered = registry.get(open, "");
    if registered.as_deref() == Some(command) {
        !complete()
    } else {
        takes_over(registered.as_deref(), exe)
    }
}

/// The class of `.bae` project folders. Whether anything was written.
fn register_project_folders(
    registry: &impl Registry,
    exe: &Path,
    command: &str,
) -> std::io::Result<bool> {
    let class = format!(r"Software\Classes\{PROJECT_PROG_ID}");
    // Not `open`: Open keeps going into the folder.
    let verb = format!(r"{class}\shell\baeopen");
    let open = format!(r"{verb}\command");
    let label = crate::i18n::tr("Open in BAE");
    if !writes(registry, &open, exe, command, || {
        registry.get(&verb, "").as_deref() == Some(label)
    }) {
        return Ok(false);
    }
    registry.set(&class, "", crate::i18n::tr("BAE Project"))?;
    registry.set(&class, "CanUseForDirectory", "")?;
    set_icon(registry, &class, exe)?;
    registry.set(&format!(r"{class}\shell"), "", "baeopen")?;
    registry.set(&verb, "", label)?;
    registry.set(&open, "", command)?;
    Ok(true)
}

/// BAE as a choice for `.aep` files. Whether anything was written.
fn register_ae_projects(
    registry: &impl Registry,
    exe: &Path,
    command: &str,
) -> std::io::Result<bool> {
    let class = format!(r"Software\Classes\{AE_PROG_ID}");
    let open = format!(r"{class}\shell\open\command");
    if !writes(registry, &open, exe, command, || {
        registry
            .get(r"Software\RegisteredApplications", "BAE")
            .is_some()
    }) {
        return Ok(false);
    }
    registry.set(&class, "", "After Effects Project")?;
    set_icon(registry, &class, exe)?;
    registry.set(&open, "", command)?;
    // "Open With" only: the default stays the user's choice.
    registry.set(r"Software\Classes\.aep\OpenWithProgids", AE_PROG_ID, "")?;
    registry.set(CAPABILITIES, "ApplicationName", "BAE")?;
    registry.set(
        CAPABILITIES,
        "ApplicationDescription",
        "BAE motion graphics and visual effects",
    )?;
    registry.set(
        &format!(r"{CAPABILITIES}\FileAssociations"),
        ".aep",
        AE_PROG_ID,
    )?;
    registry.set(r"Software\RegisteredApplications", "BAE", CAPABILITIES)?;
    Ok(true)
}

fn set_icon(registry: &impl Registry, class: &str, exe: &Path) -> std::io::Result<()> {
    registry.set(
        &format!(r"{class}\DefaultIcon"),
        "",
        &format!("\"{}\",0", exe.display()),
    )
}

/// `.bae` and `.baez` files open in this BAE (`command`), unless they open
/// in a newer one or in another app. Whether anything was written.
fn register_project_files(
    registry: &impl Registry,
    exe: &Path,
    command: &str,
) -> std::io::Result<bool> {
    let class = format!(r"Software\Classes\{PROJECT_FILE_PROG_ID}");
    let open = format!(r"{class}\shell\open\command");
    let mut wrote = false;
    let file_missing = opens_with_nothing(registry.get(&open, "").as_deref());
    if writes(registry, &open, exe, command, || true) {
        registry.set(&class, "", crate::i18n::tr("BAE Project"))?;
        set_icon(registry, &class, exe)?;
        registry.set(&open, "", command)?;
        wrote = true;
    }
    // What Windows writes when somebody picks the program itself in the
    // "Open with" chooser, with the path it had: by the program's name...
    let mut choices = vec![format!(r"Applications\{EXE}")];
    for ext in [".bae", ".baez"] {
        let class = format!(r"Software\Classes\{ext}");
        let listed = format!(r"{class}\OpenWithProgids");
        let default = registry.get(&class, "").unwrap_or_default();
        // ...or by the extension.
        choices.push(format!("{}_auto_file", &ext[1..]));
        if default.to_ascii_lowercase().ends_with("_auto_file") {
            choices.push(default.clone());
        }
        let handler = project_handler(
            &default,
            registry.get(&listed, PROJECT_PROG_ID).is_some(),
            file_missing,
        );
        if default.is_empty()
            || (default.eq_ignore_ascii_case(PROJECT_FILE_PROG_ID) && handler == PROJECT_PROG_ID)
        {
            registry.set(&class, "", handler)?;
            wrote = true;
        }
        if handler == PROJECT_PROG_ID && registry.get(&listed, PROJECT_FILE_PROG_ID).is_some() {
            // Remove only our duplicate listing, never the user's choice.
            registry.remove(&listed, PROJECT_FILE_PROG_ID)?;
            wrote = true;
        }
        if registry.get(&listed, handler).is_none() {
            registry.set(&listed, handler, "")?;
            wrote = true;
        }
        let types = format!(r"{CAPABILITIES}\FileAssociations");
        if registry.get(&types, ext).as_deref() != Some(handler) {
            registry.set(&types, ext, handler)?;
            wrote = true;
        }
    }
    for id in choices {
        let open = format!(r"Software\Classes\{id}\shell\open\command");
        if takes_over_choice(registry.get(&open, "").as_deref(), exe) {
            registry.set(&open, "", command)?;
            wrote = true;
        }
    }
    Ok(wrote)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::*;

    #[derive(Default)]
    struct Fake(RefCell<BTreeMap<(String, String), String>>);

    impl Registry for Fake {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            self.0.borrow().get(&(key.into(), name.into())).cloned()
        }
        fn set(&self, key: &str, name: &str, value: &str) -> std::io::Result<()> {
            self.0
                .borrow_mut()
                .insert((key.into(), name.into()), value.into());
            Ok(())
        }
        fn remove(&self, key: &str, name: &str) -> std::io::Result<()> {
            self.0.borrow_mut().remove(&(key.into(), name.into()));
            Ok(())
        }
    }

    /// The keys with a command, all under `Software\Classes`.
    const FILES: &str = r"BAE.ProjectFile\shell\open\command";
    const FOLDERS: &str = r"BAE.Project\shell\baeopen\command";
    const AE: &str = r"BAE.AEProject\shell\open\command";
    const PICKED: [&str; 3] = [
        r"Applications\bae.exe\shell\open\command",
        r"bae_auto_file\shell\open\command",
        r"baez_auto_file\shell\open\command",
    ];

    impl Fake {
        fn command(&self, key: &str) -> Option<String> {
            self.get(&format!(r"Software\Classes\{key}"), "")
        }
        fn set_command(&self, key: &str, exe: &Path) {
            self.set(&format!(r"Software\Classes\{key}"), "", &command(exe))
                .unwrap();
        }
    }

    fn command(exe: &Path) -> String {
        format!("\"{}\" \"%1\"", exe.display())
    }

    /// A program linked at `time` (0: it does not say), in a folder of its own.
    fn exe(dir: &Path, folder: &str, name: &str, time: u32) -> PathBuf {
        let path = dir.join(folder).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut bytes = vec![0; 0x80];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes.extend(b"PE\0\0\x64\x86\x07\0");
        bytes.extend(time.to_le_bytes());
        bytes.extend([0; 32]);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// What a double-click on a `.baez` starts, with no choice of the user's.
    fn opens(registry: &Fake) -> Option<String> {
        let class = registry.get(r"Software\Classes\.baez", "")?;
        let verb = if class == PROJECT_PROG_ID {
            "baeopen"
        } else {
            "open"
        };
        registry.command(&format!(r"{class}\shell\{verb}\command"))
    }

    /// The first start registers everything; the next one writes nothing.
    #[test]
    fn the_first_start_registers_and_the_next_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let me = exe(tmp.path(), "BAE 测试", "bae.exe", 100);
        let registry = Fake::default();
        assert!(register(&registry, &me).unwrap());
        for key in [FILES, FOLDERS, AE] {
            assert_eq!(registry.command(key), Some(command(&me)), "{key}");
        }
        assert_eq!(opens(&registry), Some(command(&me)));
        for key in PICKED {
            assert_eq!(registry.command(key), None, "{key}");
        }
        assert!(!register(&registry, &me).unwrap());
    }

    /// The older BAE is replaced everywhere, also where Windows wrote it
    /// down for the user, and does not come back when it is started again...
    /// even if its file was copied later (12-22: a double-click opened a test
    /// copy from hours ago).
    #[test]
    fn a_newer_bae_takes_over_from_an_older_one() {
        let tmp = tempfile::tempdir().unwrap();
        let new = exe(tmp.path(), "new", "bae.exe", 200);
        let old = exe(tmp.path(), "old", "BAE.exe", 100);
        let registry = Fake::default();
        assert!(register(&registry, &old).unwrap());
        for key in PICKED {
            registry.set_command(key, &old);
        }
        assert!(register(&registry, &new).unwrap());
        for key in [FILES, FOLDERS, AE].into_iter().chain(PICKED) {
            assert_eq!(registry.command(key), Some(command(&new)), "{key}");
        }
        assert_eq!(
            registry.get(r"Software\Classes\BAE.ProjectFile\DefaultIcon", ""),
            Some(format!("\"{}\",0", new.display()))
        );
        assert!(!register(&registry, &old).unwrap());
        assert_eq!(opens(&registry), Some(command(&new)));
    }

    /// Copies that got registered under another name are replaced whatever
    /// their age, and never register themselves; nor do debug builds and a BAE
    /// with its own `BAE_HOME`.
    #[test]
    fn test_copies_do_not_stay_registered() {
        let tmp = tempfile::tempdir().unwrap();
        let me = exe(tmp.path(), "new", "bae.exe", 200);
        let copy = exe(tmp.path(), "Temp", "native-pre.exe", 300);
        let registry = Fake::default();
        assert!(register(&registry, &copy).unwrap());
        assert!(register(&registry, &me).unwrap());
        for key in [FILES, FOLDERS, AE] {
            assert_eq!(registry.command(key), Some(command(&me)), "{key}");
        }
        assert!(registers(&me, false, false));
        assert!(registers(Path::new("BAE.EXE"), false, false));
        assert!(!registers(&copy, false, false));
        assert!(!registers(&me, true, false));
        assert!(!registers(&me, false, true));
    }

    /// Another app the user opens the files with stays, there or not, also in
    /// the classes Windows made for the choice.
    #[test]
    fn other_apps_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let me = exe(tmp.path(), "new", "bae.exe", 200);
        let app = exe(tmp.path(), "other", "archiver.exe", 100);
        let gone = tmp.path().join("gone").join("viewer.exe");
        let registry = Fake::default();
        registry.set_command(r"baez_auto_file\shell\open\command", &app);
        registry.set_command(r"bae_auto_file\shell\open\command", &gone);
        registry.set_command(r"Archiver.File\shell\open\command", &app);
        registry
            .set(r"Software\Classes\.baez", "", "baez_auto_file")
            .unwrap();
        registry
            .set(r"Software\Classes\.bae", "", "Archiver.File")
            .unwrap();
        register(&registry, &me).unwrap();
        assert_eq!(opens(&registry), Some(command(&app)));
        assert_eq!(
            registry.get(r"Software\Classes\.bae", "").as_deref(),
            Some("Archiver.File")
        );
        assert_eq!(
            registry.command(r"Archiver.File\shell\open\command"),
            Some(command(&app))
        );
        assert_eq!(
            registry.command(r"bae_auto_file\shell\open\command"),
            Some(command(&gone))
        );
    }

    /// By the time in the executables, else by the files' times; equal is
    /// not older.
    #[test]
    fn the_older_program() {
        let tmp = tempfile::tempdir().unwrap();
        let file_time = |path: &Path, seconds: u64| {
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(time).unwrap();
        };
        let old = exe(tmp.path(), "old", "bae.exe", 100);
        let new = exe(tmp.path(), "new", "bae.exe", 200);
        assert_eq!(link_time(&old), Some(100));
        // Copied after the new one was made.
        file_time(&old, 9_000);
        file_time(&new, 8_000);
        assert!(older(&old, &new));
        assert!(!older(&new, &old));
        assert!(!older(&new, &new));
        let unknown = exe(tmp.path(), "unknown", "bae.exe", 0);
        assert_eq!(link_time(&unknown), None);
        file_time(&unknown, 7_000);
        assert!(older(&unknown, &new));
        file_time(&unknown, 8_500);
        assert!(!older(&unknown, &new));
        std::fs::write(&unknown, "not a program").unwrap();
        assert_eq!(link_time(&unknown), None);
        assert!(!older(&tmp.path().join("gone.exe"), &new));
    }

    #[test]
    fn one_open_with_entry_for_an_upgraded_project() {
        let folder = PROJECT_PROG_ID;
        let file = PROJECT_FILE_PROG_ID;
        assert_eq!(project_handler("", false, true), file);
        assert_eq!(project_handler(folder, true, false), folder);
        assert_eq!(project_handler("", true, true), folder);
        assert_eq!(project_handler(file, true, true), folder);
        assert_eq!(project_handler(file, true, false), file);
        assert_eq!(project_handler("Other", true, true), file);
    }

    /// Project files registered for a program that was deleted (a test build)
    /// are taken over at the next start of a BAE; those of one that is there
    /// stay.
    #[test]
    fn only_a_program_that_is_gone_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("BAE 测试").join("bae.exe");
        let command = format!("\"{}\" \"%1\"", exe.display());
        let unquoted = format!("{} \"%1\"", exe.display());
        assert!(opens_with_nothing(None));
        assert!(opens_with_nothing(Some("")));
        assert!(opens_with_nothing(Some(&command)));
        assert!(opens_with_nothing(Some(&unquoted)));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert!(!opens_with_nothing(Some(&command)));
        assert!(!opens_with_nothing(Some(&unquoted)));
    }
}
