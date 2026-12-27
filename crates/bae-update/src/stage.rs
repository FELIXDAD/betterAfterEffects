//! Unpacking a package beside the installation, and seeing that the new version is whole and
//! starts here, before anything of the old one is touched.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bae_platform::process::without_console;

use crate::patience::patiently;
use crate::place::{Kind, Place};
use crate::state::{Phase, State};
use crate::unpack;
use crate::{Go, Problem, Product, Version};

/// A new program may be looked at by the system for a while when it starts the first time.
const STARTS_WITHIN: Duration = Duration::from_secs(90);

/// Unpacks a package, which was checked, so that `version` waits in `place`; or, where it is
/// what differs (`delta`), makes the version of the installed one.
pub(crate) fn unpack(
    product: &Product,
    place: &Place,
    (package, delta): (&Path, bool),
    version: Version,
    go: &Go,
) -> Result<(), Problem> {
    place.prepare()?;
    // What an earlier one left.
    let of = |error: io::Error| Problem::of(&error, &place.root);
    for old in [place.fresh(), place.kept(), place.waiting.join("step")] {
        if old.exists() {
            patiently(|| fs::remove_dir_all(&old)).map_err(of)?;
        }
    }
    let _ = fs::remove_file(place.state_file());
    patiently(|| fs::create_dir(place.fresh())).map_err(of)?;
    go.wait().map_err(|_| Problem::Stopped)?;
    match package.extension().and_then(|e| e.to_str()) {
        Some("zip") if delta => {
            from_delta(package, product, place, version, go).map_err(|error| {
                match error.kind() {
                    io::ErrorKind::Interrupted => Problem::Stopped,
                    _ => of(error),
                }
            })?;
        }
        Some("zip") => {
            unpack::zip(package, &place.fresh(), product.inside.as_deref(), u64::MAX).map_err(of)?
        }
        Some("dmg") => from_image(package, place).map_err(of)?,
        _ => return Err(Problem::NoPackage),
    }
    let root = place.new_root();
    let program = crate::place::program_in(place.kind, &root, &product.program);
    if !program.is_file() {
        return Err(Problem::Damaged);
    }
    #[cfg(target_os = "macos")]
    if place.kind == Kind::Bundle {
        // What Gatekeeper calls "damaged".
        let checked = Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&root)
            .output()
            .map_err(|e| Problem::Other(e.to_string()))?;
        if !checked.status.success() {
            tracing::warn!("codesign: {}", String::from_utf8_lossy(&checked.stderr));
            return Err(Problem::Damaged);
        }
    }
    starts(&program, version)?;
    go.wait().map_err(|_| Problem::Stopped)?;
    let mut files = match place.kind {
        Kind::Folder => changed(&root, &place.root).map_err(of)?,
        Kind::Bundle => Vec::new(),
    };
    // The program last: the old one can still start until then.
    let last = program
        .strip_prefix(&root)
        .unwrap_or(&program)
        .to_string_lossy()
        .replace('\\', "/");
    files.sort_by_key(|file| (*file == last, file.clone()));
    // What takes its time is done now, not when BAE is closed.
    if place.kind == Kind::Folder {
        crate::step::keep(place, &files).map_err(of)?;
        let step = crate::step::program_for(place, product).map_err(of)?;
        starts(&step, version)?;
    }
    let state = State {
        from: product.version.to_string(),
        to: version.to_string(),
        phase: Phase::Ready,
        added: Vec::new(),
        files,
        starts: 0,
        returns: 0,
        why: None,
    };
    place.set_state(&state).map_err(of)
}

/// Whether the new program starts on this computer and is the version it should be.
pub(crate) fn starts(program: &Path, version: Version) -> Result<(), Problem> {
    let no = |why: String| Err(Problem::DoesNotStart(why));
    let started = without_console(&mut Command::new(program))
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut running = match started {
        Ok(running) => running,
        Err(error) => return no(error.to_string()),
    };
    let began = Instant::now();
    let status = loop {
        match running.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < STARTS_WITHIN => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = running.kill();
                let _ = running.wait();
                return no(bae_i18n::tr("it does not answer").to_owned());
            }
        }
    };
    let mut said = String::new();
    if let Some(mut out) = running.stdout.take() {
        let _ = io::Read::read_to_string(&mut out, &mut said);
    }
    if !status.success() {
        return no(status.to_string());
    }
    let named = |word: &str| Version::parse(word) == Some(version);
    match said.split_whitespace().any(named) {
        true => Ok(()),
        false => no(format!("“{}”", said.trim())),
    }
}

/// The bundle in a disk image. (What macOS's own tools copy has no mark of a download: BAE
/// opens as the old one does.)
fn from_image(package: &Path, place: &Place) -> io::Result<()> {
    let at = place.waiting.join("image");
    fs::create_dir_all(&at)?;
    let done = |out: std::process::Output, what: &str| match out.status.success() {
        true => Ok(()),
        false => Err(io::Error::other(format!(
            "{what}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
    };
    let image = Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-quiet",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
        ])
        .args([&at, package])
        .output()?;
    done(image, "hdiutil")?;
    let name = place.root.file_name().unwrap_or_default();
    // (The user may call theirs something else.)
    let inside = fs::read_dir(&at)?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "app"));
    let copied = match inside {
        Some(app) => Command::new("/usr/bin/ditto")
            .arg(app)
            .arg(place.fresh().join(name))
            .output()
            .and_then(|out| done(out, "ditto")),
        None => Err(io::Error::other("no program in the disk image")),
    };
    for force in [&[][..], &["-force"]] {
        let gone = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet"])
            .args(force)
            .arg(&at)
            .status();
        if gone.is_ok_and(|s| s.success()) {
            break;
        }
    }
    let _ = fs::remove_dir(&at);
    copied
}

/// Makes the new version of the installed one.
fn from_delta(
    package: &Path,
    product: &Product,
    place: &Place,
    version: Version,
    go: &Go,
) -> io::Result<()> {
    let mut archive =
        bae_model::project::open_zip(fs::File::open(package)?).map_err(io::Error::other)?;
    let mut open = |name: &str, take: &mut dyn FnMut(&mut dyn io::Read) -> io::Result<()>| {
        take(&mut archive.by_name(name).map_err(io::Error::other)?)
    };
    let root = place.new_root();
    fs::create_dir_all(&root)?;
    let versions = (product.version.to_string(), version.to_string());
    let versions = (&*versions.0, &*versions.1);
    bae_delta::build(&mut open, versions, &place.root, &root, &|| go.wait()).map(drop)
}

/// The files of the new version in `new` that `old` has otherwise or not at all: the others
/// stay where they are.
fn changed(new: &Path, old: &Path) -> io::Result<Vec<String>> {
    let mut files = files_in(new)?;
    let mut wrong = None;
    files.retain(|file| match same(&new.join(file), &old.join(file)) {
        Ok(same) => !same,
        Err(error) => {
            wrong = Some(error);
            true
        }
    });
    wrong.map_or(Ok(files), Err)
}

/// Whether both are there and hold the same.
pub(crate) fn same(one: &Path, other: &Path) -> io::Result<bool> {
    let open = |path: &Path| match patiently(|| fs::File::open(path)) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    };
    let (Some(mut one), Some(mut other)) = (open(one)?, open(other)?) else {
        return Ok(false);
    };
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (vec![0; 1 << 17], vec![0; 1 << 17]);
    loop {
        let n = io::Read::read(&mut one, &mut a)?;
        if n == 0 {
            return Ok(true);
        }
        match io::Read::read_exact(&mut other, &mut b[..n]) {
            Ok(()) if a[..n] == b[..n] => {}
            Ok(()) => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(error) => return Err(error),
        }
    }
}

/// Every file under `root`, with `/`.
fn files_in(root: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(name) = path.strip_prefix(root) {
                found.push(name.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Ok(found)
}
