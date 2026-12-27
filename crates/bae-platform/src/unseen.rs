//! Windows: programs whose windows nobody is to see (plug-ins open some whenever they like).
//! They run on a desktop of BAE's own that is never shown: what they and all they start
//! open is there, and Windows gives no window there the keyboard or the front of the
//! user's.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, HWND, LPARAM, RECT, SetHandleInformation,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CreateDesktopW, EnumDesktopWindows, SetThreadDesktop,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DispatchMessageW, EnumChildWindows, GetClassNameW,
    GetMessageW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, MSG,
    SetForegroundWindow, WS_OVERLAPPEDWINDOW,
};
use windows_sys::core::BOOL;

use crate::process::{Helper, Window};

/// The desktop, open for as long as BAE runs, and its name. None: Windows gives no more.
fn desktop() -> Option<(HANDLE, &'static [u16])> {
    static DESKTOP: OnceLock<Option<(usize, Vec<u16>)>> = OnceLock::new();
    let desktop = DESKTOP.get_or_init(|| {
        let name = format!("bae-unseen-{}\0", std::process::id());
        let name: Vec<u16> = name.encode_utf16().collect();
        // SAFETY: a name that ends with 0; all else is as Windows has it.
        let desktop =
            unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null()) };
        if desktop.is_null() {
            let why = io::Error::last_os_error();
            tracing::warn!("plug-ins' windows are seen: no desktop for them: {why}");
            return None;
        }
        Some((desktop as usize, name))
    });
    let (desktop, name) = desktop.as_ref()?;
    Some((*desktop as HANDLE, name))
}

/// What stands in for BAE's main window on that desktop (its HWND; 0: there is none): a window
/// there cannot belong to one of the user's. It never shows, not even there.
pub fn owner() -> usize {
    static OWNER: OnceLock<usize> = OnceLock::new();
    *OWNER.get_or_init(|| {
        let (made, window) = std::sync::mpsc::channel();
        let began = std::thread::Builder::new()
            .name("bae-unseen".into())
            .spawn(move || {
                let Some((desktop, _)) = desktop() else {
                    return;
                };
                let (class, title) = (
                    windows_sys::core::w!("STATIC"),
                    windows_sys::core::w!("BAE"),
                );
                let (none, style) = (null_mut(), WS_OVERLAPPEDWINDOW);
                // SAFETY: a thread without windows yet; then a window of a class of the
                // system's, and its messages for as long as BAE runs.
                unsafe {
                    if SetThreadDesktop(desktop) == 0 {
                        return;
                    }
                    let window = CreateWindowExW(
                        0,
                        class,
                        title,
                        style,
                        0,
                        0,
                        1920,
                        1080,
                        none,
                        none,
                        none,
                        null(),
                    );
                    let _ = made.send(window as usize);
                    let mut message: MSG = std::mem::zeroed();
                    while GetMessageW(&mut message, none, 0, 0) > 0 {
                        DispatchMessageW(&message);
                    }
                }
            });
        began.ok().and_then(|_| window.recv().ok()).unwrap_or(0)
    })
}

/// A program that was started, and the other ends of its input and its two outputs.
pub struct Started {
    pub process: Helper,
    pub stdin: File,
    pub stdout: File,
    pub stderr: File,
    /// Its windows are on the desktop nobody sees.
    pub unseen: bool,
}

/// Starts `program`, without a console and with the variables `set` besides BAE's own, on the
/// desktop nobody sees if it is to be `unseen`.
pub fn start(program: &Path, set: &[(&str, &str)], unseen: bool) -> io::Result<Started> {
    let (its_input, stdin) = io::pipe()?;
    let (stdout, its_output) = io::pipe()?;
    let (stderr, its_errors) = io::pipe()?;
    let its = [
        OwnedHandle::from(its_input),
        OwnedHandle::from(its_output),
        OwnedHandle::from(its_errors),
    ];
    let handles = its.each_ref().map(|h| h.as_raw_handle());
    let mut line: Vec<u16> = "\"".encode_utf16().collect();
    line.extend(program.as_os_str().encode_wide());
    line.extend("\"\0".encode_utf16());
    let set = (!set.is_empty()).then(|| environment(set));
    let desktop = unseen.then(desktop).flatten();
    // SAFETY: a list of its own size with the three handles, which outlive it; strings that
    // end with 0; the process and its thread are closed once.
    unsafe {
        for handle in handles {
            if SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        let mut list = vec![0_u64; size.div_ceil(8)];
        let list = list.as_mut_ptr().cast();
        // (No other handle that can be inherited at the moment goes along.)
        if InitializeProcThreadAttributeList(list, 1, 0, &mut size) == 0
            || UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(&handles),
                null_mut(),
                null(),
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut start: STARTUPINFOEXW = std::mem::zeroed();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [
            start.StartupInfo.hStdInput,
            start.StartupInfo.hStdOutput,
            start.StartupInfo.hStdError,
        ] = handles;
        if let Some((_, name)) = desktop {
            // (It is not written to.)
            start.StartupInfo.lpDesktop = name.as_ptr().cast_mut();
        }
        start.lpAttributeList = list;
        let mut it: PROCESS_INFORMATION = std::mem::zeroed();
        let started = CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            set.as_ref().map_or(null(), |s| s.as_ptr().cast()),
            null(),
            (&raw const start).cast(),
            &mut it,
        );
        let why = io::Error::last_os_error();
        DeleteProcThreadAttributeList(list);
        if started == 0 {
            return Err(why);
        }
        drop(OwnedHandle::from_raw_handle(it.hThread));
        Ok(Started {
            process: Helper::new(OwnedHandle::from_raw_handle(it.hProcess), it.dwProcessId),
            stdin: OwnedHandle::from(stdin).into(),
            stdout: OwnedHandle::from(stdout).into(),
            stderr: OwnedHandle::from(stderr).into(),
            unseen: desktop.is_some(),
        })
    }
}

/// BAE's variables with `set` in place of those of the same name, as a process gets them.
fn environment(set: &[(&str, &str)]) -> Vec<u16> {
    let is_set = |name: &OsStr| set.iter().any(|(n, _)| name.eq_ignore_ascii_case(n));
    let mut all = Vec::new();
    let mut add = |name: &OsStr, value: &OsStr| {
        all.extend(name.encode_wide());
        all.push(u16::from(b'='));
        all.extend(value.encode_wide().chain([0]));
    };
    for (name, value) in std::env::vars_os().filter(|(name, _)| !is_set(name)) {
        add(&name, &value);
    }
    for (name, value) in set {
        add(name.as_ref(), value.as_ref());
    }
    all.push(0);
    all
}

/// The largest window the process `pid` has open, on the desktop nobody sees (`unseen`) or
/// on the user's, besides those of `but` ([`Window::id`]).
pub fn window_of(pid: u32, unseen: bool, but: &[usize]) -> Option<Window> {
    struct Search<'a> {
        pid: u32,
        but: &'a [usize],
        found: Option<(i64, HWND)>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: the search below; a window the system just named.
        unsafe {
            let search = &mut *(search as *mut Search<'_>);
            let (mut pid, mut place): (u32, RECT) = (0, std::mem::zeroed());
            GetWindowThreadProcessId(window, &mut pid);
            if pid == search.pid
                && !search.but.contains(&(window as usize))
                && IsWindowVisible(window) != 0
                && GetWindowRect(window, &mut place) != 0
            {
                let (width, height) = (place.right - place.left, place.bottom - place.top);
                let area = i64::from(width) * i64::from(height);
                if area > search.found.map_or(LEAST, |(area, _)| area) {
                    search.found = Some((area, window));
                }
            }
        }
        1
    }
    let desktop = match unseen {
        true => desktop()?.0,
        false => null_mut(),
    };
    let mut search = Search {
        pid,
        but,
        found: None,
    };
    // SAFETY: the callback gets the search, which outlives the call.
    unsafe { EnumDesktopWindows(desktop, Some(look), (&raw mut search) as LPARAM) };
    let (_, window) = search.found?;
    let mut class = [0_u16; 16];
    // SAFETY: writes at most the length of `class`.
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    Some(Window {
        id: window as usize,
        says: says(window),
        // The class of every message box.
        asks: String::from_utf16_lossy(&class[..length.max(0) as usize]) == "#32770",
    })
}

/// Smaller ones, in pixels, are nothing to answer (some programs keep one of a pixel).
const LEAST: i64 = 2000;

fn text(window: HWND) -> String {
    let mut text = [0_u16; 512];
    // SAFETY: writes at most the length of `text`. (Of another program's window Windows gives
    // the text it knows, and asks nobody.)
    let length = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) };
    let text = String::from_utf16_lossy(&text[..length.max(0) as usize]);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What is written in `window`: its title, and the longest text in it (a message).
fn says(window: HWND) -> String {
    unsafe extern "system" fn child(window: HWND, longest: LPARAM) -> BOOL {
        let text = text(window);
        // SAFETY: the text below.
        let longest = unsafe { &mut *(longest as *mut String) };
        if text.len() > longest.len() {
            *longest = text;
        }
        1
    }
    let (title, mut longest) = (text(window), String::new());
    // SAFETY: the callback gets the text, which outlives the call.
    unsafe { EnumChildWindows(window, Some(child), (&raw mut longest) as LPARAM) };
    match (title.is_empty(), longest.is_empty()) {
        (_, true) => title,
        (true, _) => longest,
        _ => format!("{title}: {longest}"),
    }
}

/// Puts `window` of the process `pid`, on the user's desktop, before BAE's, which has to be
/// the one in front: no other may do that.
pub fn bring_forward(pid: u32, window: usize) {
    // SAFETY: a process id, and a window that may be gone.
    unsafe {
        AllowSetForegroundWindow(pid);
        SetForegroundWindow(window as HWND);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn powershell() -> std::path::PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap();
        Path::new(&root).join("System32/WindowsPowerShell/v1.0/powershell.exe")
    }

    /// It gets its input, BAE's variables and the ones set for it, and says when it ends.
    /// (`cmd` takes a slash in its own path for a switch.)
    #[test]
    fn a_program_starts_with_its_pipes_and_variables() {
        for unseen in [true, false] {
            let program =
                Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
            let set = [("BAE_UNSEEN_TEST", "it is"), ("path", "elsewhere")];
            let mut it = start(&program, &set, unseen).unwrap();
            assert_eq!(it.unseen, unseen);
            assert!(it.process.try_wait().unwrap().is_none());
            let ask = b"echo %BAE_UNSEEN_TEST% %PATH% %SystemRoot%\r\nexit 7\r\n";
            it.stdin.write_all(ask).unwrap();
            let mut said = String::new();
            it.stdout.read_to_string(&mut said).unwrap();
            let root = std::env::var("SystemRoot").unwrap();
            assert!(said.contains(&format!("it is elsewhere {root}")), "{said}");
            assert_eq!(it.process.wait().unwrap().code(), Some(7));
            assert_eq!(it.process.try_wait().unwrap().unwrap().code(), Some(7));
        }
    }

    #[test]
    fn a_window_stands_in_for_the_main_one() {
        let window = owner();
        // SAFETY: looks at any handle.
        let there =
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(window as HWND) };
        assert!(window != 0 && there != 0);
        assert_eq!(owner(), window);
        assert_eq!(window_of(std::process::id(), true, &[]), None, "it shows");
    }

    /// Its windows are found where they are, with what they say, and only there.
    #[test]
    fn windows_nobody_sees_are_found() {
        let mut it = start(&powershell(), &[], true).unwrap();
        let ask = "Add-Type -A PresentationFramework\r\n\
            [Windows.MessageBox]::Show('Is it all right?', 'A question')\r\n";
        it.stdin.write_all(ask.as_bytes()).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let found = loop {
            if let Some(found) = window_of(it.process.id(), true, &[]) {
                break found;
            }
            assert!(std::time::Instant::now() < end, "no window");
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        assert!(found.asks, "{found:?}");
        assert_eq!(found.says, "A question: Is it all right?");
        assert_eq!(window_of(it.process.id(), false, &[]), None);
        assert_eq!(window_of(it.process.id(), true, &[found.id]), None);
        it.process.kill().unwrap();
        it.process.wait().unwrap();
        assert_eq!(window_of(it.process.id(), true, &[]), None);
    }
}
