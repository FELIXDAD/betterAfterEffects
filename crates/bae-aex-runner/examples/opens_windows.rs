//! An effect for tests (`tests/unseen.rs`, `tools/windows/plugin_windows.py`) that opens a window
//! and takes the keyboard whatever it is asked for: when it starts, when it draws (what comes
//! out is the negative), in its idle time, and when its button is clicked, which opens a form to
//! fill in. When its checkbox is changed it asks something in a message box that belongs to
//! AE's main window, and so it does when it updates its controls or has idle time while there
//! is `update` or `idle` in the file `BAE_OPENS_WINDOWS_ASKS` names, once each. When it starts
//! it may ask something, too: with `box` in that file in a message box, with `form` in a form as
//! for a licence.
//! Without the variable it asks for a name until it has one, in `BAE Opens Windows.txt` in the
//! folder for temporary files. What it does goes line by line into the file
//! `BAE_OPENS_WINDOWS_LOG` names. (Windows only; elsewhere it opens none.) No code of Adobe's.

// (The bindings' constants are signed on Windows.)
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

use after_effects_sys as ae;

/// # Safety
/// Called by an AE host.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PluginDataEntryFunction2(
    to: ae::PF_PluginDataPtr,
    has_effect: ae::PF_PluginDataCB2,
    _suites: *mut ae::SPBasicSuite,
    _host: *const c_char,
    _version: *const c_char,
) -> ae::PF_Err {
    let has_effect = has_effect.expect("a host has it");
    // SAFETY: the host's callback, with texts that stay.
    let err = unsafe {
        has_effect(
            to,
            c"Opens Windows".as_ptr().cast(),
            c"BAE Opens Windows".as_ptr().cast(),
            c"BAE".as_ptr().cast(),
            c"EffectMain".as_ptr().cast(),
            i32::from_be_bytes(*b"eFKT") as ae::A_long,
            13,
            28,
            0,
            c"".as_ptr().cast(),
        )
    };
    err as ae::PF_Err
}

/// # Safety
/// `basic` is the host's, whose suites are as they are documented.
unsafe fn suite<T>(basic: *const ae::SPBasicSuite, name: &CStr, version: i32) -> &'static T {
    let mut suite = std::ptr::null();
    // SAFETY: as the caller says.
    unsafe {
        let acquire = (*basic).AcquireSuite.expect("there");
        assert_eq!(acquire(name.as_ptr(), version, &mut suite), 0, "{name:?}");
        &*suite.cast()
    }
}

fn say(line: &str) {
    use std::io::Write as _;
    let Some(file) = std::env::var_os("BAE_OPENS_WINDOWS_LOG") else {
        return;
    };
    let mut how = std::fs::File::options();
    if let Ok(mut file) = how.append(true).create(true).open(file) {
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

/// Asks what it is to ask when it starts: whether it goes on.
fn asks() -> bool {
    let named = std::env::temp_dir().join("BAE Opens Windows.txt");
    let what = match std::env::var_os("BAE_OPENS_WINDOWS_ASKS") {
        Some(file) => std::fs::read_to_string(file).unwrap_or_default(),
        None if named.exists() => String::new(),
        None => "form".into(),
    };
    match what.trim() {
        "box" => {
            let answer = windows::ask();
            answered();
            say(&format!("answered {answer}"));
        }
        "form" => {
            let Some(name) = windows::form("BAE Registration") else {
                say("closed");
                return false;
            };
            answered();
            say(&format!("registered {name}"));
            if std::env::var_os("BAE_OPENS_WINDOWS_ASKS").is_none() {
                let _ = std::fs::write(named, name);
            }
        }
        _ => {}
    }
    true
}

/// It was answered, and does not ask again, in its next process either: as with a licence.
fn answered() {
    if let Some(file) = std::env::var_os("BAE_OPENS_WINDOWS_ASKS") {
        let _ = std::fs::write(file, "");
    }
}

/// Whether it is to ask something in the message box for `what`, this once.
fn asks_for(what: &str) -> bool {
    let Some(file) = std::env::var_os("BAE_OPENS_WINDOWS_ASKS") else {
        return false;
    };
    std::fs::read_to_string(file).is_ok_and(|asks| asks.trim() == what)
}

/// The host's suites, since it started.
static BASIC: std::sync::atomic::AtomicPtr<ae::SPBasicSuite> =
    std::sync::atomic::AtomicPtr::new(null_mut());

/// Asks something for `what` in a message box of AE's main window, and says how that went.
fn asks_with_owner(what: &str) {
    let mut owner: *mut c_void = null_mut();
    // SAFETY: as the suite is documented: it writes an HWND.
    unsafe {
        let basic = BASIC.load(std::sync::atomic::Ordering::Relaxed);
        let utility: &ae::AEGP_UtilitySuite6 = suite(basic, c"AEGP Utility Suite", 13);
        let get = utility.AEGP_GetMainHWND.expect("there");
        get((&raw mut owner).cast());
    }
    let owned = if owner.is_null() { "nobody's" } else { "AE's" };
    say(&format!("asks for {what} in {owned} window"));
    let answer = windows::ask_in(owner);
    answered();
    say(&format!("{what} answered {answer}"));
}

unsafe extern "C" fn idle(
    _: ae::AEGP_GlobalRefcon,
    _: ae::AEGP_IdleRefcon,
    _: *mut ae::A_long,
) -> ae::A_Err {
    match asks_for("idle") {
        true => asks_with_owner("idle"),
        false => windows::open("BAE idles", 300),
    }
    say("idles");
    0
}

/// # Safety
/// Called by an AE host, with the structs of command `cmd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn EffectMain(
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    params: ae::PF_ParamList,
    output: *mut ae::PF_LayerDef,
    extra: *mut c_void,
) -> ae::PF_Err {
    // SAFETY: as the caller says.
    unsafe {
        let (i, o) = (&*in_data, &mut *out_data);
        if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
            o.my_version = 1 << 19;
            o.out_flags = ae::PF_OutFlag_SEND_UPDATE_PARAMS_UI as _;
            BASIC.store(i.pica_basicP, std::sync::atomic::Ordering::Relaxed);
            say(&format!("starts {}", std::process::id()));
            windows::open("BAE starts", 700);
            if !asks() {
                return ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err;
            }
            let (basic, mut id) = (i.pica_basicP, 0);
            let utility: &ae::AEGP_UtilitySuite6 = suite(basic, c"AEGP Utility Suite", 13);
            let register = utility.AEGP_RegisterWithAEGP.expect("there");
            assert_eq!(register(null_mut(), c"Opens Windows".as_ptr(), &mut id), 0);
            let hooks: &ae::AEGP_RegisterSuite5 = suite(basic, c"AEGP Register Suite", 6);
            let hook = hooks.AEGP_RegisterIdleHook.expect("there");
            assert_eq!(hook(id, Some(idle), null_mut()), 0);
        } else if cmd as u32 == ae::PF_Cmd_PARAMS_SETUP as u32 {
            let mut button: ae::PF_ParamDef = std::mem::zeroed();
            button.uu.id = 1;
            button.param_type = ae::PF_Param_BUTTON as _;
            button.flags = ae::PF_ParamFlag_SUPERVISE as _;
            button.u.button_d.u.namesptr = c"Open".as_ptr();
            let name = button.name_do_not_use_directly.iter_mut();
            name.zip(*b"Window").for_each(|(to, from)| *to = from as _);
            let add = i.inter.add_param.expect("a host has it");
            add(i.effect_ref, -1, &mut button);
            let mut check: ae::PF_ParamDef = std::mem::zeroed();
            check.uu.id = 2;
            check.param_type = ae::PF_Param_CHECKBOX as _;
            check.flags = ae::PF_ParamFlag_SUPERVISE as _;
            check.u.bd.u.nameptr = c"On".as_ptr();
            let name = check.name_do_not_use_directly.iter_mut();
            name.zip(*b"Asks").for_each(|(to, from)| *to = from as _);
            add(i.effect_ref, -1, &mut check);
            o.num_params = 3;
        } else if cmd as u32 == ae::PF_Cmd_UPDATE_PARAMS_UI as u32 {
            if asks_for("update") {
                asks_with_owner("update");
            }
        } else if cmd as u32 == ae::PF_Cmd_USER_CHANGED_PARAM as u32 {
            let changed = &*extra.cast::<ae::PF_UserChangedParamExtra>();
            if changed.param_index == 2 {
                asks_with_owner("change");
            } else if let Some(text) = windows::form("BAE answers") {
                say(&format!("told {text}"));
            }
        } else if cmd as u32 == ae::PF_Cmd_RENDER as u32 {
            windows::open("BAE draws", 300);
            say("draws");
            let (from, to) = (&(**params).u.ld, &*output);
            for y in 0..from.height.min(to.height) as isize {
                let a = from.data.cast::<u8>().offset(y * from.rowbytes as isize);
                let b = to.data.cast::<u8>().offset(y * to.rowbytes as isize);
                // (Alpha comes first.)
                for x in 0..from.width.min(to.width) as usize * 4 {
                    let v = *a.add(x);
                    *b.add(x) = if x % 4 == 0 {
                        v
                    } else {
                        *a.add(x / 4 * 4) - v.min(*a.add(x / 4 * 4))
                    };
                }
            }
        }
    }
    0
}

#[cfg(not(windows))]
mod windows {
    pub fn open(_: &str, _: u64) {}
    pub fn ask() -> i32 {
        0
    }
    pub fn ask_in(_: *mut std::ffi::c_void) -> i32 {
        0
    }
    pub fn form(_: &str) -> Option<String> {
        Some(String::new())
    }
}

#[cfg(windows)]
mod windows {
    use std::ptr::{null, null_mut};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetMessageW, GetWindowTextW, IsDialogMessageW, IsWindow, MB_YESNO, MSG, MessageBoxW,
        PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOW, SetForegroundWindow, ShowWindow,
        TranslateMessage, WM_CLOSE, WM_COMMAND, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD,
        WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };
    use windows_sys::core::{PCWSTR, w};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// A window of `class` with `title`: where, how large, and in which other one.
    fn window(class: PCWSTR, title: &str, style: u32, at: [i32; 4], on: HWND) -> HWND {
        let (title, nothing) = (wide(title), null_mut());
        let extended = if on.is_null() { WS_EX_TOPMOST } else { 0 };
        let [x, y, w, h] = at;
        // SAFETY: a class there is, and a title that ends with 0.
        unsafe {
            CreateWindowExW(
                extended,
                class,
                title.as_ptr(),
                style,
                x,
                y,
                w,
                h,
                on,
                nothing,
                nothing,
                null(),
            )
        }
    }

    fn show(window: HWND) {
        // SAFETY: a window of this thread's.
        unsafe {
            ShowWindow(window, SW_SHOW);
            BringWindowToTop(window);
            SetForegroundWindow(window);
        }
    }

    /// A window with `title`, over all others and with the keyboard, for so many milliseconds.
    pub fn open(title: &str, time: u64) {
        let window = window(
            w!("STATIC"),
            title,
            WS_OVERLAPPEDWINDOW,
            [2, 2, 480, 270],
            null_mut(),
        );
        show(window);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(time) {
            // SAFETY: the messages of this thread's windows.
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: the window above.
        unsafe { DestroyWindow(window) };
    }

    /// Asks in a message box: which button was chosen.
    pub fn ask() -> i32 {
        ask_in(null_mut())
    }

    /// [`ask`] in front of the window `owner`.
    pub fn ask_in(owner: *mut std::ffi::c_void) -> i32 {
        let (text, title) = (w!("Is it all right?"), w!("BAE asks"));
        // SAFETY: strings that end with 0; a window or none.
        unsafe { MessageBoxW(owner, text, title, MB_YESNO) }
    }

    /// The field of the open form, and what was in it when "OK" was clicked.
    static FORM: Mutex<(usize, Option<String>)> = Mutex::new((0, None));

    unsafe extern "system" fn proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: a window of the class below, on its thread.
        unsafe {
            match message {
                // (The button's number is 0: what it is clicked with, too.)
                WM_COMMAND if l != 0 && w == 0 => {
                    let mut form = FORM.lock().unwrap();
                    let mut text = [0_u16; 200];
                    let n = GetWindowTextW(form.0 as HWND, text.as_mut_ptr(), text.len() as i32);
                    if n > 0 {
                        form.1 = Some(String::from_utf16_lossy(&text[..n as usize]));
                        drop(form);
                        DestroyWindow(window);
                    }
                    0
                }
                WM_CLOSE => {
                    DestroyWindow(window);
                    0
                }
                _ => DefWindowProcW(window, message, w, l),
            }
        }
    }

    /// A form called `title` with a field and "OK": what was typed; none if it was closed.
    pub fn form(title: &str) -> Option<String> {
        let class = w!("BAE form");
        // SAFETY: a class whose name and procedure stay; then this thread's windows and their
        // messages.
        unsafe {
            let mut known: WNDCLASSW = std::mem::zeroed();
            known.lpfnWndProc = Some(proc);
            known.lpszClassName = class;
            known.hbrBackground = 6 as _;
            RegisterClassW(&known);
            let style = WS_CAPTION | WS_SYSMENU;
            let window = window(class, title, style, [300, 260, 420, 200], null_mut());
            let on = WS_CHILD | WS_VISIBLE;
            self::window(w!("STATIC"), "Your name:", on, [20, 20, 360, 24], window);
            let field = on | WS_BORDER | WS_TABSTOP;
            let field = self::window(w!("EDIT"), "", field, [20, 50, 360, 28], window);
            let button = on | WS_TABSTOP;
            self::window(w!("BUTTON"), "OK", button, [280, 100, 100, 32], window);
            *FORM.lock().unwrap() = (field as usize, None);
            show(window);
            let mut message: MSG = std::mem::zeroed();
            while IsWindow(window) != 0 && GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if IsDialogMessageW(window, &message) == 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        FORM.lock().unwrap().1.take()
    }
}
