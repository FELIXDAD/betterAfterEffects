//! BAE, the desktop program: the shell (`bae-shell`) with the Motion workspace.
//! See `docs/spec/app-shell.md`.

// Release builds on Windows are GUI-subsystem executables (no console window on
// double-click); `bae_platform::console` re-attaches to a parent terminal.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    bae_shell::main(bae_shell::Program {
        product: &bae_platform::BAE,
        modules: |app| {
            app.add_module(bae_ui_motion::MotionUiModule);
        },
        packs: &[
            #[cfg(feature = "bai")]
            bae_shell::Pack {
                product: &bae_platform::BAI,
                module: |app| {
                    app.add_module(bae_ui_draw::DrawUiModule);
                },
            },
            #[cfg(feature = "bpr")]
            bae_shell::Pack {
                product: &bae_platform::BPR,
                module: |app| {
                    app.add_module(bae_ui_edit::EditUiModule);
                },
            },
            #[cfg(feature = "bps")]
            bae_shell::Pack {
                product: &bae_platform::BPS,
                module: |app| {
                    app.add_module(bae_ui_photo::PhotoUiModule);
                },
            },
        ],
    })
}
