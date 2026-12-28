//! Looking, downloading, installing: each a thread of its own, and one [`Status`] that says
//! how far it is. The interface shows it, the command prints it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::patience::patiently;
use crate::signature::Statement;
use crate::state::{Phase, State, locked};
use crate::step::{self, Then};
use crate::{Go, Place, Problem, Product, Version, fetch, stage};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Looking,
    /// Asked for, and there is none.
    Newest,
    Found(Version),
    /// `size` is 0 until it is known.
    Downloading {
        version: Version,
        done: u64,
        size: u64,
    },
    /// It is all there and is looked at.
    Checking(Version),
    /// It waits: BAE has to end.
    Ready(Version),
    Failed {
        version: Option<Version>,
        problem: Problem,
    },
}

/// What is kept from one start to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    /// When it was looked the last time (seconds since 1970).
    #[serde(default)]
    pub looked: Option<u64>,
    /// Who answered then, or where the last package came from: `GitHub`, or a host.
    #[serde(default)]
    pub from: Option<String>,
    /// The version the user does not want.
    #[serde(default)]
    pub skipped: Option<String>,
}

pub struct Updater {
    pub product: Product,
    exe: PathBuf,
    /// Where the packages are downloaded to.
    downloads: PathBuf,
    memory: PathBuf,
    status: Mutex<Status>,
    go: Go,
    changed: Box<dyn Fn() + Send + Sync>,
}

/// The newest release of `product`, if it is newer than this one. Nobody is asked where the
/// program `exe` is another one ([`Product::is`]).
pub fn newest(product: &Product, exe: &Path) -> Result<Option<Version>, Problem> {
    newest_from(product, exe).map(|(version, _)| version)
}

/// [`newest`], and which of its places said so.
fn newest_from(product: &Product, exe: &Path) -> Result<(Option<Version>, String), Problem> {
    if !product.is(exe) {
        return Err(Problem::NotAPackage);
    }
    let (version, from) = fetch::first(&product.releases, |releases| {
        Ok((fetch::latest(releases)?, releases.to_owned()))
    })?;
    Ok(((version > product.version).then_some(version), from))
}

/// What the user knows a place by: `GitHub`, or its host.
fn known_as(releases: &str) -> String {
    let after = releases
        .split_once("://")
        .map_or(releases, |(_, rest)| rest);
    match after.split('/').next().unwrap_or(after) {
        "github.com" => "GitHub".into(),
        host => host.into(),
    }
}

/// Beside the downloads: whoever gets one holds it.
const LOCK: &str = "lock";

/// Where a file of `version` is among `releases`.
fn url_of(releases: &str, version: Version, file: &str) -> String {
    format!("{releases}/download/v{version}/{file}")
}

/// Downloads `version`, checks it and has it wait beside `exe`: what differs from the version
/// that is installed, where there is such a package, or else the whole. `at` hears how far it is.
/// Which place it came from ([`Remembered::from`]); none where it was here already.
pub fn ready(
    product: &Product,
    exe: &Path,
    downloads: &Path,
    version: Version,
    go: &Go,
    at: &dyn Fn(Status),
) -> Result<Option<String>, Problem> {
    let place = Place::of(product, exe)?;
    // It is there already: another BAE of this folder got it (`bae update`, or the one with the
    // window in the background).
    let there = |state: State| {
        let (from, to) = (product.version.to_string(), version.to_string());
        state.phase == Phase::Ready && (state.from, state.to) == (from, to)
    };
    if place.read_state().is_ok_and(|s| s.is_some_and(there)) {
        return Ok(None);
    }
    // (Before anything is downloaded that could not be installed.)
    place.prepare()?;
    at(Status::Downloading {
        version,
        done: 0,
        size: 0,
    });
    let names = [product.delta_to(version), product.package_of(version)];
    std::fs::create_dir_all(downloads).map_err(|e| Problem::of(&e, downloads))?;
    let _one_at_a_time = match locked(&downloads.join(LOCK)) {
        Ok(Some(held)) => held,
        Ok(None) => return Err(Problem::Elsewhere),
        Err(error) => return Err(Problem::of(&error, downloads)),
    };
    // Of other versions nothing is needed any more.
    let left = std::fs::read_dir(downloads).map_err(|e| Problem::of(&e, downloads))?;
    for old in left.flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name != LOCK && !names.iter().any(|ours| name.starts_with(ours)) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let one = |file: &str, delta: bool| {
        let began = Instant::now();
        let (package, from) = fetch_signed(product, version, file, downloads, &place, go, at)?;
        let size = package.metadata().map_or(0, |m| m.len());
        let took = began.elapsed();
        tracing::info!("{file}: {size} bytes in {took:.1?} from {from}");
        at(Status::Checking(version));
        let began = Instant::now();
        let unpacked = stage::unpack(product, &place, (&package, delta), version, go);
        match &unpacked {
            Ok(()) => tracing::info!("{version} waits, {:.1?} later", began.elapsed()),
            Err(_) => place.clear(),
        }
        let _ = std::fs::remove_file(&package);
        unpacked.map(|()| Some(from))
    };
    let [delta, whole] = &names;
    match one(delta, true) {
        Ok(from) => Ok(from),
        // (The whole one would not go better.)
        Err(
            problem @ (Problem::Stopped
            | Problem::NoSpace
            | Problem::NoPermission(_)
            | Problem::DoesNotStart(_)),
        ) => Err(problem),
        // There is none from this version, the installation is not as it was, or one of the
        // places did not answer and the others have none.
        Err(problem) => {
            tracing::info!("{delta}: {problem:?}, so the whole package");
            one(whole, false)
        }
    }
}

/// The package `file` of `version` in `downloads`, as it was signed, and who had it.
fn fetch_signed(
    product: &Product,
    version: Version,
    file: &str,
    downloads: &Path,
    place: &Place,
    go: &Go,
    at: &dyn Fn(Status),
) -> Result<(PathBuf, String), Problem> {
    let statement = fetch::first(&product.releases, |releases| {
        let signed = fetch::text(&url_of(releases, version, &format!("{file}.sig")), 65536)?;
        let statement = Statement::read(&signed, &product.keys).ok_or(Problem::NotSigned)?;
        // (One that is signed, but for something else.)
        let of = (&*statement.product, &*statement.version, &*statement.file);
        match of == (&*product.name, &*version.to_string(), file) {
            true => Ok(statement),
            false => Err(Problem::NotSigned),
        }
    })?;
    let other = |error: std::io::Error| Problem::of(&error, downloads);
    // The package, it unpacked, and the old version kept. (Of a small one it is not much less.)
    let needed = statement.size.saturating_mul(6).max(256 << 20);
    for folder in [downloads, place.waiting.as_path()] {
        if bae_platform::disk::available_bytes(folder).is_some_and(|free| free < needed) {
            return Err(Problem::NoSpace);
        }
    }
    let part = downloads.join(format!("{file}.part"));
    let size = statement.size;
    let progress = |done: u64| {
        at(Status::Downloading {
            version,
            done,
            size,
        })
    };
    let from = fetch::first(&product.releases, |releases| {
        let url = url_of(releases, version, file);
        // (It goes on where another place stopped: the file is the same.)
        loop {
            go.wait().map_err(|_| Problem::Stopped)?;
            match fetch::file_while(&url, &part, size, &|| !go.paused(), &progress) {
                Err(Problem::Stopped) if !go.stopped() => {}
                done => break done?,
            }
        }
        match statement.is_of(&part).map_err(other)? {
            true => Ok(known_as(releases)),
            false => {
                let _ = std::fs::remove_file(&part);
                Err(Problem::Damaged)
            }
        }
    })?;
    let package = downloads.join(file);
    patiently(|| std::fs::rename(&part, &package)).map_err(other)?;
    Ok((package, from))
}

/// Has the waiting version put in place as soon as this program ends, and then `then`.
pub fn install_now(product: &Product, exe: &Path, then: &Then) -> Result<(), Problem> {
    let place = Place::of(product, exe)?;
    let state = place.state().map_err(|e| Problem::of(&e, &place.root))?;
    if state.is_none_or(|s| s.phase != Phase::Ready) {
        return Err(Problem::Other("no version waits".into()));
    }
    // (Its own processes for plug-ins end with it.)
    let running = bae_platform::process::run_from(&place.root);
    let programs = place.program(product);
    let same = |p: &Path| {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
        name(p) == name(&programs)
    };
    if running
        .iter()
        .any(|(_, p)| same(p) && !p.starts_with(&place.waiting))
    {
        let problem = Problem::in_use(&running, &place);
        // (Nobody sees it now: BAE is being closed.)
        if *then == Then::Nothing
            && let Ok(Some(mut state)) = place.state()
        {
            state.why = Some(problem.clone());
            let _ = place.set_state(&state);
        }
        return Err(problem);
    }
    step::begin(product, &place, false, then).map_err(|e| Problem::of(&e, &place.root))
}

impl Updater {
    /// `changed` is called from other threads whenever [`Self::status`] is another one.
    pub fn new(
        product: Product,
        exe: PathBuf,
        dirs: &bae_platform::AppDirs,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        if let Some(trying) = crate::keys::TRYING {
            tracing::warn!("{trying}");
        }
        Arc::new(Updater {
            product,
            exe,
            downloads: dirs.cache.join("updates"),
            memory: dirs.state_file("updates.json"),
            status: Mutex::default(),
            go: Go::default(),
            changed: Box::new(changed),
        })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    /// (Also for what the interface knows by itself: a version that waited at the start.)
    pub fn set(&self, status: Status) {
        let mut now = self.status.lock().unwrap();
        // Of a download every percent is news, not every byte: whoever hears of it draws.
        let same = match (&*now, &status) {
            (
                Status::Downloading {
                    version,
                    done,
                    size,
                },
                Status::Downloading {
                    version: other,
                    done: more,
                    size: whole,
                },
            ) => {
                let percent = |done: u64, size: u64| (done * 100).checked_div(size);
                version == other && percent(*done, *size) == percent(*more, *whole)
            }
            (now, status) => now == status,
        };
        *now = status;
        drop(now);
        if !same {
            (self.changed)();
        }
    }

    pub fn remembered(&self) -> Remembered {
        let bytes = std::fs::read(&self.memory).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    fn remember(&self, change: impl FnOnce(&mut Remembered)) {
        let mut memory = self.remembered();
        change(&mut memory);
        let written = serde_json::to_vec(&memory).map_err(std::io::Error::from);
        let written = written.and_then(|b| bae_platform::settings::write_atomic(&self.memory, &b));
        if let Err(error) = written {
            tracing::warn!("updates.json: {error}");
        }
    }

    /// Whether something is going on that a new look would disturb.
    fn busy(&self) -> bool {
        matches!(
            self.status(),
            Status::Looking | Status::Downloading { .. } | Status::Checking(_) | Status::Ready(_)
        )
    }

    /// Looks for a new version. When the user `asked`, they hear also that there is none or
    /// that it cannot be told; otherwise only the log does. `install`: it is downloaded at
    /// once, without asking.
    pub fn look(self: &Arc<Self>, asked: bool, install: bool) {
        if self.busy() {
            return;
        }
        let before = self.status();
        self.set(Status::Looking);
        let this = self.clone();
        self.thread("bae-update-look", move || {
            let found = newest_from(&this.product, &this.exe);
            if let Ok((_, from)) = &found {
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                this.remember(|m| {
                    m.looked = now.ok().map(|t| t.as_secs());
                    m.from = Some(known_as(from));
                });
            }
            match found.map(|(version, _)| version) {
                Ok(Some(version)) => {
                    let skipped = this.remembered().skipped == Some(version.to_string());
                    if skipped && !asked {
                        return this.set(Status::Idle);
                    }
                    this.set(Status::Found(version));
                    if install {
                        this.download(version);
                    }
                }
                Ok(None) => this.set(if asked { Status::Newest } else { Status::Idle }),
                Err(problem) if asked => this.set(Status::Failed {
                    version: None,
                    problem,
                }),
                Err(problem) => {
                    tracing::info!("no look for a new version: {problem:?}");
                    // (What was there to see stays.)
                    this.set(match before {
                        Status::Found(_) => before,
                        _ => Status::Idle,
                    });
                }
            }
        });
    }

    /// While `hold`, nothing is downloaded, unpacked or made: BAE plays, renders or saves.
    pub fn hold(&self, hold: bool) {
        self.go.hold(hold);
    }

    /// Downloads `version` and has it wait.
    pub fn download(self: &Arc<Self>, version: Version) {
        self.go.stop(false);
        self.set(Status::Downloading {
            version,
            done: 0,
            size: 0,
        });
        let this = self.clone();
        self.thread("bae-update", move || {
            let at = |status| this.set(status);
            let done = ready(
                &this.product,
                &this.exe,
                &this.downloads,
                version,
                &this.go,
                &at,
            );
            if let Ok(Some(from)) = &done {
                this.remember(|m| m.from = Some(from.clone()));
            }
            this.set(match done {
                Ok(_) => Status::Ready(version),
                Err(Problem::Stopped) => Status::Idle,
                Err(problem) => {
                    tracing::warn!("{version} is not installed: {problem:?}");
                    Status::Failed {
                        version: Some(version),
                        problem,
                    }
                }
            });
        });
    }

    fn thread(&self, name: &str, work: impl FnOnce() + Send + 'static) {
        let work = move || {
            bae_platform::process::lower_this_thread();
            work();
        };
        let started = std::thread::Builder::new().name(name.into()).spawn(work);
        if let Err(error) = started {
            let problem = Problem::Other(error.to_string());
            self.set(Status::Failed {
                version: None,
                problem,
            });
        }
    }

    /// Stops a download. What is there already is used by the next try.
    pub fn stop(&self) {
        self.go.stop(true);
    }

    /// The user does not want this one.
    pub fn skip(&self, version: Version) {
        self.remember(|m| m.skipped = Some(version.to_string()));
        // (One that waits is not installed when BAE is closed.)
        if self.status() == Status::Ready(version)
            && let Ok(place) = Place::of(&self.product, &self.exe)
        {
            place.clear();
        }
        self.set(Status::Idle);
    }

    /// See [`install_now`].
    pub fn install(&self, then: &Then) -> Result<(), Problem> {
        install_now(&self.product, &self.exe, then)
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[("it does not answer", "没有反应")];
