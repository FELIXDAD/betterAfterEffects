//! No window a plug-in opens by itself comes over BAE's or takes the keyboard, with one of
//! BAE's own (`examples/opens_windows.rs`); what the user clicks on opens as ever, and one
//! that waits for them can be seen.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_aex_host::ipc::{
    Depth, Dialog, DialogAction, DialogResult, Frame, FrameContext, FrameTime, LayerInfo,
    LayerKind, Rect, Runner, RunnerError,
};
use bae_aex_host::params::ParamValue;
use bae_aex_host::windows;
use bae_platform::unseen::window_of;
use windows_sys::Win32::UI::WindowsAndMessaging as win;

const RUNNER: &str = env!("CARGO_BIN_EXE_bae-aex-runner");

/// The window that has the front, as BAE's has: its title.
const OURS: &str = "BAE's own";

fn title_of(window: windows_sys::Win32::Foundation::HWND) -> String {
    let mut title = [0_u16; 100];
    // SAFETY: writes at most the length of `title`.
    let length = unsafe { win::GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

/// Puts `window` of this program in front. Windows lets a program do that which has had the
/// last key, whatever was used before.
fn bring_to_front(window: usize) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn keybd_event(key: u8, scan: u8, flags: u32, extra: usize);
    }
    const ALT: u8 = 0x12;
    const UP: u32 = 2;
    let window = window as windows_sys::Win32::Foundation::HWND;
    wait("the front", || {
        // SAFETY: a window of this program's; a key that goes down and up again.
        unsafe {
            win::SetForegroundWindow(window);
            let there = win::GetForegroundWindow() == window;
            if !there {
                keybd_event(ALT, 0, 0, 0);
                keybd_event(ALT, 0, UP, 0);
                std::thread::sleep(Duration::from_millis(50));
            }
            there
        }
    });
}

/// Watches what is in front.
struct Front {
    /// The titles it had, one after the other.
    seen: Arc<Mutex<Vec<String>>>,
    over: Arc<AtomicBool>,
    /// Its HWND.
    ours: usize,
}

impl Front {
    /// With a window of this program in front.
    fn with_ours() -> Self {
        let (seen, over) = (Arc::default(), Arc::new(AtomicBool::new(false)));
        let ready = Arc::new(AtomicUsize::new(0));
        let (open, end) = (ready.clone(), over.clone());
        std::thread::spawn(move || {
            let title: Vec<u16> = OURS.encode_utf16().chain([0]).collect();
            let (none, class) = (std::ptr::null_mut(), windows_sys::core::w!("STATIC"));
            let style = win::WS_OVERLAPPEDWINDOW | win::WS_VISIBLE;
            // SAFETY: a window of a class of the system's, and its messages, on this thread.
            unsafe {
                let window = win::CreateWindowExW(
                    0,
                    class,
                    title.as_ptr(),
                    style,
                    300,
                    300,
                    600,
                    400,
                    none,
                    none,
                    none,
                    std::ptr::null(),
                );
                open.store(window as usize, Ordering::Relaxed);
                while !end.load(Ordering::Relaxed) {
                    let mut message: win::MSG = std::mem::zeroed();
                    while win::PeekMessageW(&mut message, none, 0, 0, win::PM_REMOVE) != 0 {
                        win::DispatchMessageW(&message);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        });
        wait("a window", || ready.load(Ordering::Relaxed) != 0);
        let ours = ready.load(Ordering::Relaxed);
        bring_to_front(ours);
        let front = Front { seen, over, ours };
        let (seen, over) = (front.seen.clone(), front.over.clone());
        std::thread::spawn(move || {
            while !over.load(Ordering::Relaxed) {
                // SAFETY: gives a window or null.
                let title = title_of(unsafe { win::GetForegroundWindow() });
                let mut seen: std::sync::MutexGuard<'_, Vec<String>> = seen.lock().unwrap();
                if seen.last() != Some(&title) {
                    seen.push(title);
                }
                drop(seen);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        front
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    /// Ours is in front again, and what was before that is forgotten.
    fn again(&self) {
        bring_to_front(self.ours);
        std::thread::sleep(Duration::from_millis(100));
        *self.seen.lock().unwrap() = vec![OURS.to_owned()];
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// Chooses "Yes" in the message box called `title` once the user sees one.
fn answer(title: &str) {
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut window = std::ptr::null_mut();
    wait("a message box", || {
        // SAFETY: strings that end with 0.
        window = unsafe { win::FindWindowW(windows_sys::core::w!("#32770"), title.as_ptr()) };
        !window.is_null()
    });
    std::thread::sleep(Duration::from_millis(300));
    // SAFETY: the box found.
    unsafe { win::PostMessageW(window, win::WM_COMMAND, win::IDYES as usize, 0) };
}

fn wait(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "{what} did not come");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn layer() -> LayerInfo {
    LayerInfo {
        start: 0.0,
        in_point: 0.0,
        out_point: 1.0,
        stretch: 1.0,
        draft: false,
        pixel_aspect: 1.0,
        duration: 1.0,
        adjustment: false,
        three_d: false,
        solid: true,
        bounds: [0.0, 0.0, 16.0, 4.0],
        comp_background: [0.0; 3],
        to_world: None,
        kind: LayerKind::Av,
        id: 1,
    }
}

const AT: FrameTime = FrameTime {
    time: 0,
    step: 1,
    scale: 30,
};

/// Of its button and its checkbox.
const VALUES: [ParamValue; 2] = [ParamValue::None, ParamValue::Bool(false)];

fn draw(runner: &mut Runner) {
    let (width, height) = (16, 4);
    let frame = Frame {
        width,
        height,
        origin: [0, 0],
        depth: Depth::Eight,
        scale: 1.0,
        output: Rect::sized(width, height),
        asked: None,
        layer: layer(),
        linear: false,
    };
    let input: Vec<u8> = (0..=255).collect();
    let context = FrameContext::default();
    let drawn = runner.render(
        1,
        AT,
        &VALUES,
        frame,
        &input,
        &[],
        &Default::default(),
        &context,
    );
    // The negative. (All of it was brighter than its alpha.)
    let negative = |(is, was): (&[u8], &[u8])| is == [was[0], 0, 0, 0];
    let pixels = drawn.unwrap().chunks(4).zip(input.chunks(4));
    assert_eq!(pixels.filter(|p| negative(*p)).count(), 64);
}

fn ask(
    runner: &mut Runner,
    plugin: &Path,
    action: DialogAction,
    owner: usize,
) -> Result<DialogResult, RunnerError> {
    let dialog = Dialog {
        action,
        instance: 1,
        owner: match runner.is_unseen() {
            true => windows::unseen_owner(),
            false => owner,
        },
        at: AT,
        layer: layer(),
        values: VALUES.to_vec(),
        controls: Default::default(),
        comp: Vec::new(),
        context: FrameContext::default(),
    };
    let script = &mut |_: &str| (Err("no scripts here".to_owned()), 0);
    let (plugin, pick) = (plugin.to_owned(), &mut |_: &str, _| None);
    runner.dialog(plugin, 0, dialog, |_, _| None, pick, script)
}

#[test]
fn only_windows_the_user_asked_for_are_seen() {
    let folder = std::env::temp_dir().join(format!("bae-aex-unseen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let plugin: PathBuf = folder.join("opens_windows.aex");
    let library = libloading::library_filename("opens_windows");
    let library = Path::new(RUNNER).with_file_name("examples").join(library);
    std::fs::copy(library, &plugin).unwrap();
    let (asks, log) = (folder.join("asks"), folder.join("log"));
    let said = || std::fs::read_to_string(&log).unwrap_or_default();
    // SAFETY: nothing else reads them yet.
    unsafe {
        std::env::set_var("BAE_OPENS_WINDOWS_ASKS", &asks);
        std::env::set_var("BAE_OPENS_WINDOWS_LOG", &log);
    }
    windows::watch(|| {});
    let front = Front::with_ours();
    let start = || Runner::start_for(Path::new(RUNNER), &plugin).unwrap();

    // It opens one and wants the front when it is read, when it starts to draw, with each
    // frame and in its idle time.
    let began = Instant::now();
    assert_eq!(start().describe(&plugin).unwrap().len(), 1);
    assert!(began.elapsed() > Duration::from_millis(700));
    let mut runner = start();
    assert!(runner.is_unseen());
    let its = Arc::new(Mutex::new(Vec::new()));
    let (pid, seen, over) = (runner.pid(), its.clone(), front.over.clone());
    let watches = std::thread::spawn(move || {
        while !over.load(Ordering::Relaxed) {
            seen.lock().unwrap().extend(window_of(pid, false, &[]));
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    runner.load(&plugin, 0).unwrap();
    draw(&mut runner);
    draw(&mut runner);
    let script = &mut |_: &str| (Err("no scripts here".to_owned()), 0);
    let began = Instant::now();
    runner.idle(None, 1, script).unwrap();
    assert!(began.elapsed() > Duration::from_millis(300), "no idle hook");
    // Nor when the user changes something: only if that opens one BAE is told, and starts
    // the plug-in where the user is.
    ask(&mut runner, &plugin, DialogAction::Update, 0).unwrap();
    runner.set_clicked(true);
    let opened = ask(&mut runner, &plugin, DialogAction::Changed(1), 0);
    assert!(matches!(opened, Err(RunnerError::Unseen)), "{opened:?}");
    assert!(!runner.alive());

    // A message box of what stands for BAE's main window opens there, too...
    let owner = front.ours;
    let changes = DialogAction::Changed(2);
    let mut runner = start();
    ask(&mut runner, &plugin, DialogAction::Update, 0).unwrap();
    runner.set_clicked(true);
    let opened = ask(&mut runner, &plugin, changes, 0);
    assert!(matches!(opened, Err(RunnerError::Unseen)), "{opened:?}");
    assert!(
        said().contains("asks for change in AE's window"),
        "{}",
        said()
    );
    assert!(!said().contains("change answered"), "{}", said());
    assert_eq!(front.seen(), [OURS]);
    assert_eq!(*its.lock().unwrap(), []);
    // ...and one of BAE's where the user is, who answers it.
    let answers = std::thread::spawn(|| answer("BAE asks"));
    let mut runner = Runner::start_for_user(Path::new(RUNNER), &plugin).unwrap();
    ask(&mut runner, &plugin, changes, owner).unwrap();
    answers.join().unwrap();
    assert!(said().contains("change answered 6"), "{}", said());
    ask(&mut runner, &plugin, DialogAction::Update, owner).unwrap();
    drop(runner);
    front.again();

    // What nobody clicked on asks where nobody sees it, until the user wants to.
    std::fs::write(&asks, "update").unwrap();
    let mut runner = start();
    let file = plugin.clone();
    let updates = std::thread::spawn(move || ask(&mut runner, &file, DialogAction::Update, 0));
    wait("a question", || !windows::waiting().is_empty());
    assert!(windows::waiting()[0].says.contains("Is it all right?"));
    assert_eq!(front.seen(), [OURS]);
    windows::show(&plugin);
    let shown = updates.join().unwrap();
    assert!(matches!(shown, Err(RunnerError::Unseen)), "{shown:?}");
    let mut runner = start();
    assert!(!runner.is_unseen());
    let answers = std::thread::spawn(|| answer("BAE asks"));
    ask(&mut runner, &plugin, DialogAction::Update, owner).unwrap();
    answers.join().unwrap();
    assert!(said().contains("update answered 6"), "{}", said());
    assert_eq!(windows::waiting(), []);
    drop(runner);
    front.again();

    // One that asks something waits for the user, and says what.
    std::fs::write(&asks, "box").unwrap();
    let read = || {
        let (runner, plugin) = (start(), plugin.clone());
        std::thread::spawn(move || {
            let mut runner = runner;
            (
                runner.describe(&plugin).map(|e| e.len()),
                runner.is_unseen(),
            )
        })
    };
    let reads = read();
    wait("a question", || !windows::waiting().is_empty());
    let waiting = windows::waiting();
    assert_eq!((&waiting[0].plugin, waiting[0].asks), (&plugin, true));
    assert!(waiting[0].says.contains("Is it all right?"), "{waiting:?}");
    std::thread::sleep(Duration::from_secs(1));
    assert!(!reads.is_finished());
    assert_eq!(front.seen(), [OURS]);
    // They want to see it: it asks again, in front of them.
    windows::show(&plugin);
    let (read_it, _) = reads.join().unwrap();
    assert!(matches!(read_it, Err(RunnerError::Unseen)), "{read_it:?}");
    assert_eq!(windows::waiting(), []);
    let reads = read();
    let asked = || front.seen().iter().any(|t| t == "BAE asks");
    wait("the question in front", asked);
    answer("BAE asks");
    let (read_it, unseen) = reads.join().unwrap();
    assert_eq!((read_it.unwrap(), unseen), (1, false));
    assert_eq!(windows::waiting(), []);
    std::fs::remove_file(&asks).unwrap();
    assert!(start().is_unseen(), "that once only");

    // What the user clicked on is seen.
    let fills = std::thread::spawn(|| {
        let title = windows_sys::core::w!("BAE answers");
        let mut window = std::ptr::null_mut();
        wait("a form", || {
            // SAFETY: strings that end with 0.
            window = unsafe { win::FindWindowW(std::ptr::null(), title) };
            !window.is_null()
        });
        std::thread::sleep(Duration::from_millis(500));
        // SAFETY: the form's own controls; the button's number is 0.
        unsafe {
            let (none, any) = (std::ptr::null_mut(), std::ptr::null());
            let edit = win::FindWindowExW(window, none, windows_sys::core::w!("EDIT"), any);
            let button = win::FindWindowExW(window, none, windows_sys::core::w!("BUTTON"), any);
            let text = windows_sys::core::w!("A name");
            win::SendMessageW(edit, win::WM_SETTEXT, 0, text as isize);
            win::SendMessageW(window, win::WM_COMMAND, 0, button as isize);
        }
    });
    let mut runner = Runner::start_for_user(Path::new(RUNNER), &plugin).unwrap();
    ask(&mut runner, &plugin, DialogAction::Button(1), 0).unwrap();
    fills.join().unwrap();
    assert!(
        front.seen().iter().any(|t| t == "BAE answers"),
        "{:?}",
        front.seen()
    );

    drop(front);
    watches.join().unwrap();
    drop(runner);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The copy of the test's plug-in that [`it_waits_and_bae_ends`] is to read.
const PART: &str = "BAE_TEST_UNSEEN_PART";

/// BAE's side of the next test, in a process of its own: it ends while a plug-in waits for
/// the user where nobody sees it.
#[test]
fn it_waits_and_bae_ends() {
    let Some(plugin) = std::env::var_os(PART).map(PathBuf::from) else {
        return;
    };
    windows::watch(|| {});
    let mut runner = Runner::start_for(Path::new(RUNNER), &plugin).unwrap();
    assert!(runner.is_unseen());
    let pid = runner.pid();
    std::thread::spawn(move || runner.describe(&plugin));
    wait("a question", || !windows::waiting().is_empty());
    println!("\nwaits {pid}");
    std::process::exit(0);
}

#[test]
fn a_plugin_that_waits_unseen_ends_with_bae() {
    let folder = std::env::temp_dir().join(format!("bae-aex-ends-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let (plugin, asks) = (folder.join("opens_windows.aex"), folder.join("asks"));
    let library = libloading::library_filename("opens_windows");
    let library = Path::new(RUNNER).with_file_name("examples").join(library);
    std::fs::copy(library, &plugin).unwrap();
    std::fs::write(&asks, "box").unwrap();
    let said = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "it_waits_and_bae_ends", "--nocapture"])
        .env(PART, &plugin)
        .env("BAE_OPENS_WINDOWS_ASKS", &asks)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let pid = said.lines().find_map(|l| l.strip_prefix("waits "));
    let pid: u32 = pid.unwrap_or_else(|| panic!("{said}")).parse().unwrap();
    let there = || bae_platform::process::program_name(pid).is_some();
    assert!(there(), "it has time to set itself down");
    wait("its end", || !there());
    // (Windows lets go of the files of a program a moment after it.)
    wait("its files", || std::fs::remove_dir_all(&folder).is_ok());
}

/// Which of the plug-ins installed here open windows by themselves, and what each draws: a
/// line for each effect, on a desktop nobody sees, or with `BAE_TEST_SEEN` on the user's. Both
/// lists are to be the same. (`BAE_TEST_RUNNER` is the runner's path, on a computer where this
/// was not built.)
#[test]
#[ignore = "a list; needs After Effects' plug-ins"]
fn what_plugins_draw_and_open() {
    let runner = std::env::var_os("BAE_TEST_RUNNER").map_or(RUNNER.into(), PathBuf::from);
    let found = bae_aex_host::scan::scan(&bae_aex_host::scan::ae_folders()).effects;
    let mut files: Vec<_> = found.iter().map(|e| &e.path).collect();
    files.dedup();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let name = file.file_name().unwrap().to_string_lossy();
                    let lines = drawn_and_opened(&runner, file);
                    print!(
                        "{}",
                        lines
                            .iter()
                            .fold(String::new(), |all, l| format!("{all}{name}\t{l}\n"))
                    );
                }
            });
        }
    });
    println!("{} plug-in files", files.len());
}

fn drawn_and_opened(runner: &Path, plugin: &Path) -> Vec<String> {
    let seen = std::env::var_os("BAE_TEST_SEEN").is_some();
    let start = match seen {
        true => Runner::start_for_user,
        false => Runner::start_for,
    };
    let mut runner = match start(runner, plugin) {
        Ok(runner) => runner,
        Err(e) => return vec![e.to_string()],
    };
    let (pid, over, began) = (
        runner.pid(),
        Arc::new(AtomicBool::new(false)),
        Instant::now(),
    );
    let end = over.clone();
    let looks = std::thread::spawn(move || {
        let mut said: Vec<(String, f64, f64)> = Vec::new();
        while !end.load(Ordering::Relaxed) {
            if let Some(window) = window_of(pid, !seen, &[]) {
                let now = began.elapsed().as_secs_f64();
                match said.iter_mut().find(|(says, ..)| *says == window.says) {
                    Some((_, _, last)) => *last = now,
                    None => said.push((window.says, now, now)),
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        said
    });
    let mut lines = Vec::new();
    match runner.describe(plugin) {
        Ok(effects) => {
            for (i, effect) in effects.iter().enumerate() {
                lines.push(match effect {
                    Ok(effect) => {
                        let drawn = drawn(&mut runner, plugin, i as u32, effect);
                        format!("{}\t{drawn}", effect.name)
                    }
                    Err(e) => format!("effect {i}\t{e}"),
                });
            }
        }
        Err(e) => lines.push(e.to_string()),
    }
    over.store(true, Ordering::Relaxed);
    drop(runner);
    for (says, first, last) in looks.join().unwrap() {
        lines.push(format!("WINDOW\t{first:.1} s to {last:.1} s\t{says}"));
    }
    lines
}

/// What effect `i` with its own values makes of a picture: the mean of each channel.
fn drawn(
    runner: &mut Runner,
    plugin: &Path,
    i: u32,
    effect: &bae_aex_host::ipc::EffectInfo,
) -> String {
    if let Err(e) = runner.load(plugin, i) {
        return format!("not loaded: {e}");
    }
    let side = 128;
    let frame = Frame {
        width: side,
        height: side,
        origin: [0, 0],
        depth: Depth::Eight,
        scale: 1.0,
        output: Rect::sized(side, side),
        asked: None,
        layer: LayerInfo {
            bounds: [0.0, 0.0, f64::from(side), f64::from(side)],
            ..layer()
        },
        linear: false,
    };
    let default_of = bae_aex_runner::using::default_of;
    let values: Vec<_> = effect.params.iter().map(default_of).collect();
    // Alpha first; a ramp in each channel.
    let ramp = |at: usize| match at % 4 {
        0 => 255,
        channel => ((at / 4 % 128) * channel / 2) as u8,
    };
    let input: Vec<u8> = (0..frame.input_len()).map(ramp).collect();
    let context = FrameContext::default();
    match runner.render(
        1,
        AT,
        &values,
        frame,
        &input,
        &[],
        &Default::default(),
        &context,
    ) {
        Ok(pixels) => {
            let mean = |channel: usize| {
                let of = pixels.iter().skip(channel).step_by(4);
                of.map(|v| f64::from(*v)).sum::<f64>() / (pixels.len() / 4) as f64
            };
            format!(
                "{:.1} {:.1} {:.1} {:.1}",
                mean(0),
                mean(1),
                mean(2),
                mean(3)
            )
        }
        Err(e) => format!("not drawn: {e}"),
    }
}
