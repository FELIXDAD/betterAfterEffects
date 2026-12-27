//! BAE brings itself up to date from its releases.
//!
//! - It asks which release is the newest ([`newest`]), and downloads its package with the
//!   system's curl. Nothing of the user or the computer is in what it asks.
//! - Only a package that is signed with BAE's key is unpacked ([`signature`]). What the page
//!   says beside it counts for nothing.
//! - The new version waits beside the installed one ([`Place`]), was checked and has started
//!   once, before the old one is touched. The files are exchanged when BAE ends ([`step`]);
//!   what the user put into the folder stays.
//! - A new version that ends before it has shown its window makes room for the old one again.
//!
//! The parts are there for others, too, that bring something signed onto the computer:
//! [`fetch`] (text and files, going on where they stopped), [`signature`] (what a file has to
//! be, said by who has the key), [`unpack`] and [`patience`] (files somebody else has open).
//!
//! What is asked of the user, and when, is the interface's matter ([`Updater`]) or the
//! command's (`bae update`). Each product has its own [`Product`].

mod command;
pub mod fetch;
mod go;
mod keys;
pub mod patience;
mod place;
mod problem;
mod product;
pub mod signature;
mod stage;
mod state;
pub mod step;
pub mod unpack;
mod updater;
mod version;

pub use command::UpdateCliModule;
pub use go::Go;
pub use place::{Kind, Place};
pub use problem::Problem;
pub use product::Product;
pub use state::{Phase, State};
pub use step::Then;
pub use updater::{Remembered, Status, Updater, install_now, newest, ready};
pub use version::Version;

use std::ffi::OsString;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Puts the Chinese of what this crate says into the table.
pub fn register_words() {
    bae_i18n::register(problem::ZH);
    bae_i18n::register(updater::ZH);
}

/// First of all in every program that is brought up to date: whether it was started for the
/// step between two versions ([`step`]), and that then. What it does goes to `update.log`
/// beside the other logs.
pub fn step_if_asked(product: &Product) -> Option<ExitCode> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next()? != step::ARGUMENT {
        return None;
    }
    let logs = bae_platform::AppDirs::resolve().ok().map(|d| d.logs);
    let file = logs.and_then(|logs| {
        std::fs::create_dir_all(&logs).ok()?;
        let mut open = std::fs::OpenOptions::new();
        open.create(true)
            .append(true)
            .open(logs.join("update.log"))
            .ok()
    });
    let say = |line: &str| {
        if let Some(mut file) = file.as_ref() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let _ = writeln!(file, "{} {line}", now.map_or(0, |t| t.as_secs()));
        }
    };
    Some(step::run(product, arguments.collect(), &say))
}

/// What a program finds of an update when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Nothing,
    /// A new version was downloaded and waits. `why`: what was in its way when BAE was closed
    /// the last time (said once).
    Waiting {
        version: Version,
        why: Option<Problem>,
    },
    /// This version is new and starts for the first time: [`good`] once its window is there.
    First,
    /// The new version did not work, this is the old one again.
    WentBack {
        version: String,
        why: Option<Problem>,
    },
    /// This one ends at once: the old version is being put back, and starts then.
    End,
    /// Some files could not be put back, however often it was tried: whatever is there now runs.
    Incomplete,
}

/// (Longer than a step waits for a file that is in use.)
const EXCHANGED_WITHIN: Duration = Duration::from_secs(60);
/// How often the old version is tried to be put back before BAE opens all the same.
const RETURNS: u32 = 2;

/// To be asked first when BAE with its window starts, `arguments` being its own. Without an
/// update under way it only looks whether there is a file.
pub fn at_start(product: &Product, exe: &std::path::Path, arguments: &[OsString]) -> Start {
    let Ok(place) = Place::of(product, exe) else {
        return Start::Nothing;
    };
    let mut state = match place.state() {
        Ok(Some(state)) => state,
        Ok(None) => return Start::Nothing,
        // (BAE opens whatever is wrong with it.)
        Err(error) => {
            tracing::error!("update state: {error}");
            return Start::Nothing;
        }
    };
    // Started in the moment the files are exchanged: that is over soon, one way or the other.
    let began = Instant::now();
    while matches!(state.phase, Phase::Swapping | Phase::Returning)
        && began.elapsed() < EXCHANGED_WITHIN
        && place.hold().is_ok_and(|held| held.is_none())
    {
        std::thread::sleep(Duration::from_millis(50));
        match place.read_state() {
            Ok(Some(now)) => state = now,
            Ok(None) => return Start::Nothing,
            // (It is just being written: the next time.)
            Err(_) => {}
        }
    }
    let now = product.version.to_string();
    let back = |state: &State| {
        let then = Then::Start(arguments.to_vec());
        match step::begin(product, &place, true, &then) {
            Ok(()) => Start::End,
            Err(error) => {
                tracing::error!("{} cannot be put back: {error}", state.from);
                Start::Nothing
            }
        }
    };
    match state.phase {
        Phase::Ready => match Version::parse(&state.to) {
            Some(version) if version > product.version && state.from == now => {
                let why = state.why.take();
                if why.is_some() {
                    let _ = place.set_state(&state);
                }
                Start::Waiting { version, why }
            }
            _ => {
                place.clear();
                Start::Nothing
            }
        },
        // Interrupted.
        Phase::Swapping | Phase::Returning => {
            state.returns += 1;
            state.why.get_or_insert(Problem::Interrupted);
            if state.returns > RETURNS || place.set_state(&state).is_err() {
                return Start::Incomplete;
            }
            back(&state)
        }
        Phase::Trying if state.to == now => {
            if state.starts > 0 {
                return back(&state); // (It ended, nobody knows how: without a reason.)
            }
            state.starts = 1;
            match place.set_state(&state) {
                Ok(()) => Start::First,
                Err(error) => {
                    tracing::warn!("update state: {error}");
                    Start::Nothing
                }
            }
        }
        Phase::Trying => Start::Nothing,
        Phase::Good => {
            place.clear();
            Start::Nothing
        }
        Phase::Back => {
            place.clear();
            // (The step may still run from there. It is told once all the same.)
            if let Ok(Some(mut left)) = place.state() {
                left.phase = Phase::Good;
                let _ = place.set_state(&left);
            }
            let State { to, why, .. } = state;
            Start::WentBack { version: to, why }
        }
    }
}

/// The new version works ([`Start::First`]): the old one is not needed any more.
pub fn good(product: &Product, exe: &std::path::Path) {
    let Ok(place) = Place::of(product, exe) else {
        return;
    };
    let done = place.state().and_then(|state| match state {
        Some(state) => place.set_state(&State {
            phase: Phase::Good,
            ..state
        }),
        None => Ok(()),
    });
    if let Err(error) = done {
        tracing::warn!("update state: {error}");
    }
}
