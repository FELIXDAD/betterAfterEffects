//! BAE platform layer.
//!
//! Everything that touches the operating system outside of graphics lives here, so
//! that the rest of the code base stays portable:
//!
//! * [`dirs`] — per-user config / data / cache / log directories and the user,
//!   system and bundled plugin directories.
//! * [`logging`] — `tracing` setup: stderr + a per-session log file with pruning
//!   and size-based rotation, filtered by `BAE_LOG` / `RUST_LOG` / `--log`.
//! * [`crash`] — panic hook that writes a crash report and runs registered
//!   emergency-save callbacks so the user's project survives a crash.
//! * [`single_instance`] — one GUI instance per user.
//! * [`settings`] — versioned JSON settings files with migration and atomic writes.
//! * [`background`] — whether work goes on that would be lost if the program ended now.
//! * [`cli`] — the `bae` command line with an extensible subcommand registry.
//! * [`clipboard`] — vector artwork other programs copied.
//! * [`console`] — Windows console attachment for the GUI-subsystem binary.

mod awake;
pub mod background;
pub mod cli;
pub mod clipboard;
#[cfg(windows)]
pub mod code_page;
pub mod console;
pub mod crash;
pub mod dirs;
pub mod disk;
pub mod links;
pub mod logging;
pub mod memory;
pub mod process;
mod product;
pub mod programs;
pub mod registry;
pub mod settings;
pub mod single_instance;
pub mod sound;
mod stack;
pub mod system;
mod time;
#[cfg(windows)]
pub mod unseen;
pub mod watch;
pub use awake::KeepAwake;

pub use cli::{CliSubcommand, GlobalOptions, Invocation};
pub use dirs::{AppDirs, OwnFolder, PluginDir, PluginScope};
pub use product::{BAE, BAI, BPR, BPS, PRODUCTS, Product, product, set_product, trial};
pub use settings::{SettingsFile, VersionedSettings};
pub use single_instance::SingleInstance;

/// Application version (workspace version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What BAE asked the system to open: a file or URL in its application, or
/// a file shown in Finder / Explorer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    Open(std::path::PathBuf),
    Reveal(std::path::PathBuf),
    /// The system's alert sound ([`alert_sound`]).
    Sound,
    /// Another program of the family, with these arguments ([`programs::start`]).
    Program(std::path::PathBuf, Vec<std::ffi::OsString>),
}

static RECORDED: std::sync::Mutex<Option<Vec<Launch>>> = std::sync::Mutex::new(None);

/// Tests and acceptance runs: [`open`] and [`reveal`] are recorded (see
/// [`take_launches`]) instead of starting the browser, Finder or Explorer.
pub fn record_launches() {
    let mut r = RECORDED.lock().unwrap();
    if r.is_none() {
        *r = Some(Vec::new());
    }
}

/// The launches recorded since the last call ([`record_launches`]).
pub fn take_launches() -> Vec<Launch> {
    RECORDED
        .lock()
        .unwrap()
        .as_mut()
        .map(std::mem::take)
        .unwrap_or_default()
}

/// Records `launch` instead of starting it when recording; a debug build
/// running a test (a libtest thread, named after the test) always records,
/// so no test opens the user's browser or Finder.
fn recorded(launch: Launch) -> bool {
    let mut r = RECORDED.lock().unwrap();
    let test_thread = std::thread::current()
        .name()
        .is_some_and(|n| n != "main" && n.contains("::"));
    if r.is_none() && cfg!(debug_assertions) && test_thread {
        *r = Some(Vec::new());
    }
    match r.as_mut() {
        Some(list) => {
            tracing::debug!("not launched while testing: {launch:?}");
            list.push(launch);
            true
        }
        None => false,
    }
}

/// Opens `path` (a file, or a URL) in the application the system uses for it
/// (Edit ▸ Edit Original, the Help menu's pages).
pub fn open(path: &std::path::Path) {
    if recorded(Launch::Open(path.to_owned())) {
        return;
    }
    #[cfg(windows)]
    if let Some(address) = path.to_str().filter(|p| p.starts_with("https://")) {
        return open_address(address);
    }
    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(path).spawn()
    } else if cfg!(windows) {
        // `start` is a cmd built-in; the empty title keeps a quoted path a path.
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", ""]).arg(path);
        process::without_console(&mut command).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    if let Err(error) = result {
        tracing::warn!("could not open {}: {error}", path.display());
    }
}

/// A web address, in the browser. (Not by `cmd`: there `&` and `%` mean something.)
#[cfg(windows)]
fn open_address(address: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (what, address_w) = (wide("open"), wide(address));
    let none = std::ptr::null();
    // SAFETY: two texts that end with 0 and outlive the call.
    let done = unsafe {
        let window = std::ptr::null_mut();
        ShellExecuteW(
            window,
            what.as_ptr(),
            address_w.as_ptr(),
            none,
            none,
            SW_SHOWNORMAL,
        )
    };
    // (32 and less are errors.)
    if done as usize <= 32 {
        tracing::warn!("could not open {address}: {}", done as usize);
    }
}

/// Shows `path` selected in Finder / Explorer (other systems: its folder).
pub fn reveal(path: &std::path::Path) {
    if recorded(Launch::Reveal(path.to_owned())) {
        return;
    }
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        // explorer parses its own command line: a quoted "/select,…" argument
        // (what `arg` makes of a path with spaces) is not recognised and it
        // opens Documents instead. Quote only the path.
        std::process::Command::new("explorer")
            .raw_arg(explorer_select_arg(path))
            .spawn()
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let result = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    if let Err(error) = result {
        tracing::warn!("could not reveal {}: {error}", path.display());
    }
}

/// Shows `path`, or the nearest folder above it that is there. It looks for that on a thread
/// of its own: a share that is gone takes seconds to say so.
pub fn reveal_nearest(path: std::path::PathBuf) {
    let caller = std::thread::current();
    // (What a test starts belongs to it: nothing is opened, see `recorded`.)
    let test = caller.name().filter(|name| name.contains("::"));
    let looks = std::thread::Builder::new()
        .name(test.unwrap_or("bae-reveal").to_owned())
        .spawn(move || {
            let there = path.ancestors().find(|p| p.exists());
            reveal(there.unwrap_or(&path));
        });
    if let Err(error) = looks {
        tracing::warn!("nothing revealed: {error}");
    }
}

/// Plays the system's alert sound (Export ▸ Play Sound When Render
/// Finishes).
pub fn alert_sound() {
    if !recorded(Launch::Sound) {
        beep();
    }
}

#[cfg(target_os = "macos")]
fn beep() {
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }
    // SAFETY: AppKit's NSBeep takes no arguments and may be called from
    // any thread.
    unsafe { NSBeep() };
}

#[cfg(windows)]
fn beep() {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_OK;
    // SAFETY: MessageBeep only queues the sound.
    unsafe { MessageBeep(MB_OK) };
}

/// Other systems have none.
#[cfg(not(any(target_os = "macos", windows)))]
fn beep() {}

/// explorer.exe's argument selecting `path`: `/select,"<path>"`.
#[cfg_attr(not(windows), allow(dead_code))]
fn explorer_select_arg(path: &std::path::Path) -> String {
    format!("/select,\"{}\"", path.display())
}

/// One-line version string for logs and crash reports, e.g.
/// `BAE 0.1.0 (aarch64-macos, release)`.
pub fn version_line() -> String {
    format!("{} {}", product().name, version_details())
}

/// Version with build details, e.g. `0.1.0 (aarch64-macos, release)`; clap
/// prefixes it with the binary name for `bae --version`.
pub fn version_details() -> String {
    let version = trial().map_or_else(
        || VERSION.to_owned(),
        |day| format!("{VERSION} trial {day}"),
    );
    format!(
        "{version} ({}-{}, {})",
        std::env::consts::ARCH,
        std::env::consts::OS,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    )
}

/// The platform app module: registers the reserved CLI subcommands
/// (see [`cli::reserved_subcommands`]) so other modules can implement them.
#[derive(Debug, Default)]
pub struct PlatformModule;

impl bae_app::AppModule for PlatformModule {
    fn name(&self) -> &str {
        "bae-platform"
    }

    fn build(&self, app: &mut bae_app::AppBuilder) {
        let registry = app.registry::<CliSubcommand>();
        let owner = app.current_owner();
        registry.batch(|tx| {
            for subcommand in cli::reserved_subcommands() {
                let name = subcommand.name().to_owned();
                // Implementations registered earlier (module order) win.
                if !tx.contains(&name) {
                    tx.register(owner.clone(), name, subcommand)
                        .expect("reserved subcommand names are valid ids");
                }
            }
        });
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn explorer_selects_paths_with_spaces() {
        // The whole argument must not be quoted, only the path.
        assert_eq!(
            explorer_select_arg(std::path::Path::new(
                r"E:\bae-test\rq final\png\Comp1_0000.png"
            )),
            r#"/select,"E:\bae-test\rq final\png\Comp1_0000.png""#
        );
    }

    /// Tests never start the browser or Finder: open and reveal are recorded.
    #[test]
    fn tests_record_launches_instead_of_starting_programs() {
        record_launches();
        open(std::path::Path::new("https://example.invalid/page"));
        reveal(std::path::Path::new("/tmp/x.png"));
        let launched = take_launches();
        assert!(launched.contains(&Launch::Open("https://example.invalid/page".into())));
        assert!(launched.contains(&Launch::Reveal("/tmp/x.png".into())));
    }
}
