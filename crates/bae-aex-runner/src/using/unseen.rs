//! Plug-ins open windows of their own when their controls are clicked. On Windows all of
//! them are opened on a desktop of their own, that is never shown: whoever sits at the
//! machine sees nothing.

use std::ptr::null;

use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE, HWND, LPARAM};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::StationsAndDesktops::CreateDesktopW;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, GetExitCodeProcess, IDLE_PRIORITY_CLASS, INFINITE,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};
use windows_sys::core::BOOL;

/// Set for the process that is there.
const THERE: &str = "BAE_USE_UNSEEN";

/// A process and all it starts (Mocha has a program of its own): they end with this.
pub(super) struct Together(HANDLE);

impl Together {
    /// # Safety
    /// `process` is an open process.
    pub(super) unsafe fn with(process: HANDLE) -> Self {
        // SAFETY: a new job; the struct is the one that is asked for.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, process);
            Together(job)
        }
    }
}

impl Drop for Together {
    fn drop(&mut self) {
        // SAFETY: its own.
        unsafe { CloseHandle(self.0) };
    }
}

/// Whether Windows still lists process `id` with a thread.
pub(super) fn is_there(id: u32) -> bool {
    // SAFETY: a list of its own, and an entry that says how large it is.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        let mut found = false;
        while more != 0 && !found {
            found = entry.th32ProcessID == id && entry.cntThreads > 0;
            more = Process32NextW(list, &mut entry);
        }
        CloseHandle(list);
        found
    }
}

/// Runs this very command on the desktop nobody sees: how it ended. `None`: it is there.
pub(super) fn run_there() -> Option<u8> {
    if std::env::var_os(THERE).is_some() {
        return None;
    }
    let mut name: Vec<u16> = "bae-use\0".encode_utf16().collect();
    // SAFETY: strings that end with 0, places for the answers; no other thread runs yet.
    unsafe {
        std::env::set_var(THERE, "1");
        let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null());
        if desktop.is_null() {
            eprintln!("there is no desktop of its own to be had: nothing is run");
            return Some(1);
        }
        let mut length = 0;
        while *GetCommandLineW().add(length) != 0 {
            length += 1;
        }
        let mut line = std::slice::from_raw_parts(GetCommandLineW(), length + 1).to_vec();
        let mut start: STARTUPINFOW = std::mem::zeroed();
        start.cb = size_of::<STARTUPINFOW>() as u32;
        start.lpDesktop = name.as_mut_ptr();
        start.dwFlags = STARTF_USESTDHANDLES;
        start.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        start.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        start.hStdError = GetStdHandle(STD_ERROR_HANDLE);
        let mut it: PROCESS_INFORMATION = std::mem::zeroed();
        let how = CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS;
        let (own, nothing) = (line.as_mut_ptr(), null());
        if CreateProcessW(
            nothing,
            own,
            null(),
            null(),
            1,
            how,
            null(),
            nothing,
            &start,
            &mut it,
        ) == 0
        {
            eprintln!("not started: {}", std::io::Error::last_os_error());
            return Some(1);
        }
        // (Stopped itself, this ends the rest too.)
        let _all = Together::with(it.hProcess);
        WaitForSingleObject(it.hProcess, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(it.hProcess, &mut code);
        Some(code as u8)
    }
}

struct Seen {
    process: u32,
    texts: Vec<String>,
}

unsafe fn text(window: HWND) -> String {
    let mut text = [0u16; 200];
    // SAFETY: the array's own length.
    let n = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

unsafe extern "system" fn child(window: HWND, seen: LPARAM) -> BOOL {
    // SAFETY: what `windows_of` hands on, while it waits.
    unsafe {
        let said = text(window);
        if said.trim().len() > 3 {
            (*(seen as *mut Seen)).texts.push(said);
        }
    }
    1
}

unsafe extern "system" fn window(window: HWND, seen: LPARAM) -> BOOL {
    // SAFETY: as in `child`.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        let to = seen as *mut Seen;
        if process == (*to).process && IsWindowVisible(window) != 0 {
            (*to).texts.push(text(window));
            EnumChildWindows(window, Some(child), seen);
        }
    }
    1
}

/// What the open windows of `process` say, on this desktop.
pub(super) fn windows_of(process: u32) -> Option<String> {
    let mut seen = Seen {
        process,
        texts: Vec::new(),
    };
    // SAFETY: the functions above, with this.
    unsafe { EnumWindows(Some(window), (&raw mut seen) as LPARAM) };
    (!seen.texts.is_empty()).then(|| {
        let mut said = seen.texts.join("; ").replace(['\t', '\r', '\n'], " ");
        while said.len() > 240 {
            said.pop();
        }
        said
    })
}
