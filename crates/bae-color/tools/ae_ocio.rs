//! Location of the OCIO configs installed with After Effects 2026.
//! Shared by the reference tests and the comparison chart, never the renderer.

use std::path::PathBuf;

pub fn directory() -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(std::env::var_os("ProgramFiles").expect("Windows ProgramFiles"))
            .join("Adobe/Adobe After Effects 2026/Support Files/OpenColorIO-Configs")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(
            "/Applications/Adobe After Effects 2026/Adobe After Effects 2026.app/Contents/Resources/OpenColorIO-Configs",
        )
    }
}
