//! BPS, the photo pack of BAE as a program of its own: the shell (`bae-shell`) with
//! its workspace. See `docs/packs.md`.

// As BAE: no console window on double-click.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    bae_shell::main(bae_shell::Program {
        product: &bae_platform::BPS,
        modules: |app| {
            app.add_module(bae_ui_photo::PhotoUiModule);
        },
        packs: &[],
    })
}
