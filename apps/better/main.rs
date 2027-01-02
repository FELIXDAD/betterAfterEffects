//! The preview installs each domain once. Switching only changes the workbench.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    bae_shell::main(bae_shell::Program {
        product: &bae_platform::SUITE,
        modules: |app| {
            bae_ui::suite::install(
                app,
                bae_ui::suite::Suite {
                    import: |resources, path| match bae_ui::suite::face_for(&path) {
                        "draw" => bae_ui_draw::open_document(resources, path),
                        "photo" => bae_ui_photo::open_document(resources, path),
                        "blend" => bae_ui_motion::blend::open(resources, path),
                        _ => {}
                    },
                    prepare: |resources, files, params| {
                        bae_shell::prepare_drop(
                            resources,
                            files,
                            params,
                            bae_ui_photo::prepare_drop,
                            bae_ui_draw::prepare_drop,
                        )
                    },
                    reduce_motion: reduce_motion(),
                    viewport: bae_ui_motion::blend::viewport,
                },
            );
            app.add_module(bae_ui_motion::MotionUiModule);
            app.add_module(bae_ui_draw::DrawUiModule);
            app.add_module(bae_ui_edit::EditUiModule);
            app.add_module(bae_ui_photo::PhotoUiModule);
            bae_shell::photo_source(app, bae_ui_photo::footage);
        },
    })
}

fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    return std::process::Command::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .is_ok_and(|r| r.status.success() && String::from_utf8_lossy(&r.stdout).trim() == "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        return std::process::Command::new("reg")
            .creation_flags(0x08000000)
            .args([
                "query",
                r"HKCU\Control Panel\Desktop\WindowMetrics",
                "/v",
                "MinAnimate",
            ])
            .output()
            .is_ok_and(|r| {
                r.status.success() && String::from_utf8_lossy(&r.stdout).trim().ends_with('0')
            });
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}
