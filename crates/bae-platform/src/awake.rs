//! Keeping the computer awake while it works without the user: a render that
//! runs for hours must not stop when the machine would go to sleep, nor slow
//! down because the app is in the background (macOS' App Nap). The display
//! may turn off.

/// The system does not go to sleep by itself while one of these exists.
#[derive(Debug)]
#[must_use]
pub struct KeepAwake(#[allow(dead_code)] Option<system::Request>);

impl KeepAwake {
    /// `reason` is what the system's power tools show (`pmset -g assertions`,
    /// `powercfg /requests`).
    pub fn new(reason: &str) -> Self {
        let request = system::Request::new(reason);
        if request.is_none() {
            tracing::warn!("the system may go to sleep during: {reason}");
        }
        Self(request)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{CString, c_char, c_void};

    type CFString = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const c_char,
            encoding: u32,
        ) -> CFString;
        fn CFRelease(object: *const c_void);
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            kind: CFString,
            level: u32,
            name: CFString,
            id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }

    const UTF8: u32 = 0x0800_0100;
    /// `kIOPMAssertionLevelOn`.
    const ON: u32 = 255;

    #[derive(Debug)]
    pub struct Request(u32);

    impl Request {
        pub fn new(reason: &str) -> Option<Self> {
            let reason = CString::new(reason).ok()?;
            let mut id = 0;
            // SAFETY: the strings are NUL-terminated UTF-8; what is created
            // is released once.
            let status = unsafe {
                let string = |s: &std::ffi::CStr| {
                    CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), UTF8)
                };
                let (kind, name) = (string(c"PreventUserIdleSystemSleep"), string(&reason));
                let status = if kind.is_null() || name.is_null() {
                    -1
                } else {
                    IOPMAssertionCreateWithName(kind, ON, name, &mut id)
                };
                for s in [kind, name] {
                    if !s.is_null() {
                        CFRelease(s);
                    }
                }
                status
            };
            (status == 0).then_some(Self(id))
        }
    }

    impl Drop for Request {
        fn drop(&mut self) {
            // SAFETY: an assertion of this process, released once.
            unsafe { IOPMAssertionRelease(self.0) };
        }
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Power::{
        PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
    };
    use windows_sys::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
    };

    #[derive(Debug)]
    pub struct Request(HANDLE);

    // SAFETY: a power request handle belongs to the process, not to a thread.
    unsafe impl Send for Request {}
    // SAFETY: as above; it is only used when dropped.
    unsafe impl Sync for Request {}

    impl Request {
        pub fn new(reason: &str) -> Option<Self> {
            let mut text: Vec<u16> = reason.encode_utf16().chain([0]).collect();
            let context = REASON_CONTEXT {
                Version: 0,
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 {
                    SimpleReasonString: text.as_mut_ptr(),
                },
            };
            // SAFETY: the context and its text live through the call, which
            // copies them.
            let handle = unsafe { PowerCreateRequest(&context) };
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                return None;
            }
            let request = Self(handle);
            // SAFETY: the handle was just made.
            (unsafe { PowerSetRequest(handle, PowerRequestSystemRequired) } != 0).then_some(request)
        }
    }

    impl Drop for Request {
        fn drop(&mut self) {
            // SAFETY: this request's own handle, closed once.
            unsafe {
                PowerClearRequest(self.0, PowerRequestSystemRequired);
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    #[derive(Debug)]
    pub struct Request;

    impl Request {
        pub fn new(_: &str) -> Option<Self> {
            Some(Self)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn the_system_knows_the_reason_while_it_lasts() {
        let reason = format!("BAE test {}", std::process::id());
        let listed = || {
            let out = std::process::Command::new("/usr/bin/pmset")
                .args(["-g", "assertions"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|l| l.contains(&reason) && l.contains("PreventUserIdleSystemSleep"))
        };
        let awake = KeepAwake::new(&reason);
        assert!(listed());
        drop(awake);
        assert!(!listed());
    }

    #[test]
    fn it_is_granted() {
        assert!(KeepAwake::new("BAE test").0.is_some());
    }
}
