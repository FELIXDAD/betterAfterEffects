//! How large the pointer is made in Windows' settings (Accessibility ▸ Mouse
//! pointer and touch). Windows makes its own pointers that large, and leaves a
//! program's as they are; [`bae_ui::cursor`] makes BAE's follow. macOS enlarges
//! every pointer itself.

/// Reads the setting again: at the start, and when a window comes to the front.
pub(super) fn read() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        use windows::core::w;
        /// The side of a pointer nobody has made larger.
        const USUAL: f32 = 32.0;
        let mut side = 0u32;
        let mut len = 4u32;
        // SAFETY: a value of four bytes into a variable of four, as `len` says.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Control Panel\Cursors"),
                w!("CursorBaseSize"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut side).cast()),
                Some(&mut len),
            )
        };
        if read.is_ok() {
            bae_ui::cursor::set_system_size(side as f32 / USUAL);
        }
    }
}
