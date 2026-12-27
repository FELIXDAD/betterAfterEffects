//! The installed fonts, for every panel that sets text.

/// The installed fonts, scanned once in the background (by who starts the program) so the
/// panel never waits for the scan.
pub static FONTS: std::sync::OnceLock<std::sync::Mutex<bae_text::FontSystem>> =
    std::sync::OnceLock::new();

/// Runs `f` with the installed fonts; `None`: they are still being scanned, or
/// used right now.
pub fn with_fonts<T>(f: impl FnOnce(&mut bae_text::FontSystem) -> T) -> Option<T> {
    let mut fonts = FONTS.get()?.try_lock().ok()?;
    Some(f(&mut fonts))
}
