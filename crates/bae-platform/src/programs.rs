//! Where the other programs of the family are on this computer ([`crate::Product`]). There is no
//! installer that would know: each one says so itself when it starts.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::Product;

const FOLDER: &str = "programs";

/// `exe` is `product` from now on. `state`: the folder all of them share
/// ([`crate::AppDirs::common_state`]).
pub fn remember(state: &Path, product: &Product, exe: &Path) -> io::Result<()> {
    let file = state.join(FOLDER).join(product.binary);
    let place = exe.to_string_lossy();
    if std::fs::read_to_string(&file).is_ok_and(|known| known == place) {
        return Ok(());
    }
    std::fs::create_dir_all(state.join(FOLDER))?;
    std::fs::write(file, place.as_bytes())
}

/// The executable of `product`: the one started last, else one beside this program that never
/// was.
pub fn find(state: &Path, product: &Product) -> Option<PathBuf> {
    let known = std::fs::read_to_string(state.join(FOLDER).join(product.binary)).ok();
    known
        .map(|place| PathBuf::from(place.trim_end()))
        .filter(|exe| exe.is_file())
        .or_else(|| beside(&std::env::current_exe().ok()?, product))
}

/// Where `product` is when it was unpacked next to `exe`: in the same folder, in one of its own
/// beside it, or as another application.
fn beside(exe: &Path, product: &Product) -> Option<PathBuf> {
    let name = format!("{}{}", product.binary, std::env::consts::EXE_SUFFIX);
    let folder = exe.parent()?;
    let own = match bundle(exe) {
        Some(app) => {
            let app = app.with_file_name(format!("{}.app", product.name));
            app.join("Contents/MacOS").join(&name)
        }
        None => folder.parent()?.join(product.name).join(&name),
    };
    [folder.join(&name), own].into_iter().find(|p| p.is_file())
}

/// The application `exe` is the executable of (macOS).
fn bundle(exe: &Path) -> Option<&Path> {
    let app = exe.parent()?.parent()?.parent()?;
    let is = app.extension().is_some_and(|e| e == "app");
    (cfg!(target_os = "macos") && is).then_some(app)
}

/// Starts the program at `exe` with `arguments`. One that runs gets them, and comes to the
/// front.
pub fn start(exe: &Path, arguments: Vec<OsString>) -> io::Result<()> {
    if crate::recorded(crate::Launch::Program(exe.to_owned(), arguments.clone())) {
        return Ok(());
    }
    // Through the system: as the user would start it, not as a part of this one.
    let mut command = match bundle(exe) {
        Some(app) => {
            let mut open = std::process::Command::new("open");
            open.arg("-n").arg("-a").arg(app).arg("--args");
            open
        }
        None => std::process::Command::new(exe),
    };
    command.args(arguments);
    crate::process::without_console(&mut command)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BAE, BAI};

    fn put(file: &Path) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"").unwrap();
    }

    #[test]
    fn the_one_started_last_is_found_while_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let (state, first, second) = (
            dir.path().join("state"),
            dir.path().join("one/bai"),
            dir.path().join("two/bai"),
        );
        assert_eq!(find(&state, &BAI), None);
        put(&first);
        put(&second);
        remember(&state, &BAI, &first).unwrap();
        assert_eq!(find(&state, &BAI), Some(first));
        remember(&state, &BAI, &second).unwrap();
        assert_eq!(find(&state, &BAI), Some(second.clone()));
        std::fs::remove_file(second).unwrap();
        assert_eq!(find(&state, &BAI), None);
    }

    #[test]
    fn one_that_never_ran_is_found_beside_this_one() {
        let dir = tempfile::tempdir().unwrap();
        let name = |p: &Product| format!("{}{}", p.binary, std::env::consts::EXE_SUFFIX);
        let (own, other) = match cfg!(target_os = "macos") {
            true => (
                dir.path().join("BAE.app/Contents/MacOS").join(name(&BAE)),
                dir.path().join("BAI.app/Contents/MacOS").join(name(&BAI)),
            ),
            false => (
                dir.path().join("BAE").join(name(&BAE)),
                dir.path().join("BAI").join(name(&BAI)),
            ),
        };
        put(&own);
        assert_eq!(beside(&own, &BAI), None);
        put(&other);
        assert_eq!(beside(&own, &BAI), Some(other));
    }
}
