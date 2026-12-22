//! GDI+ for the plug-ins on Windows. AE has it running before it calls any of
//! them, so some draw their own windows with it without starting it (Optical
//! Flares, at its global setup, crashed in `gdiplus.dll`).

use windows_sys::Win32::Graphics::GdiPlus::{
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, Ok as OK,
};

/// GDI+, running until this is dropped.
pub struct GdiPlus {
    token: usize,
}

impl GdiPlus {
    /// Starts it for the whole process. `None` (said on the error output):
    /// Windows refused, and a plug-in that relies on it may crash.
    pub fn start() -> Option<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0;
        // SAFETY: both pointers are valid for the call; no output is asked for
        // (only without GDI+'s own thread is there one).
        let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        if status != OK {
            eprintln!("bae-aex-runner: GDI+ did not start ({status})");
            return None;
        }
        Some(GdiPlus { token })
    }
}

impl Drop for GdiPlus {
    fn drop(&mut self) {
        // SAFETY: the token of the start above, once.
        unsafe { GdiplusShutdown(self.token) };
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Graphics::GdiPlus::{GdipCreateSolidFill, GdipDeleteBrush};

    use super::*;

    /// What a plug-in makes with GDI+ is there while it runs.
    #[test]
    fn plugins_can_draw_with_it() {
        let gdiplus = GdiPlus::start().expect("GDI+ starts");
        let mut brush = std::ptr::null_mut();
        // SAFETY: GDI+ runs; the brush is deleted once.
        unsafe {
            assert_eq!(GdipCreateSolidFill(0xFF00_0000, &mut brush), OK);
            assert!(!brush.is_null());
            assert_eq!(GdipDeleteBrush(brush.cast()), OK);
        }
        drop(gdiplus);
    }
}
