//! What a plug-in asks in its idle time: BAE goes on and says that it waits; once the user wants
//! to see it the plug-in starts again where they are, and asks there. With one of BAE's own
//! (`examples/opens_windows.rs`).
#![cfg(windows)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_aex_host::windows;
use bae_model::PrimPath;
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::{LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer};
use windows_sys::Win32::UI::WindowsAndMessaging as win;
use windows_sys::core::w;

const RUNNER: &str = env!("CARGO_BIN_EXE_bae-aex-runner");

/// The message box, where the user is.
fn question() -> windows_sys::Win32::Foundation::HWND {
    // SAFETY: strings that end with 0.
    unsafe { win::FindWindowW(w!("#32770"), w!("BAE asks")) }
}

#[test]
fn what_is_asked_in_idle_time_waits_for_the_user() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder = std::env::temp_dir().join(format!("bae-aex-unseen-idle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let library = Path::new(RUNNER).with_file_name("examples");
    let library = library.join(libloading::library_filename("opens_windows"));
    std::fs::copy(library, folder.join("opens_windows.aex")).unwrap();
    let (asks, log) = (folder.join("asks"), folder.join("log"));
    // SAFETY: nothing else reads them yet.
    unsafe {
        std::env::set_var("BAE_OPENS_WINDOWS_ASKS", &asks);
        std::env::set_var("BAE_OPENS_WINDOWS_LOG", &log);
    }
    let said = || std::fs::read_to_string(&log).unwrap_or_default();
    let count = |what: &str| said().matches(what).count();
    windows::watch(|| {});
    let registries = AppEffectRegistries {
        definitions: Arc::new(bae_app::Registry::default()),
        effects: Arc::new(bae_app::Registry::default()),
    };
    let done = bae_aex::catalog::register_installed(
        &registries,
        &Notices::default(),
        Path::new(RUNNER),
        &bae_aex::catalog::CacheFile::new(folder.join("cache.json")),
        std::slice::from_ref(&folder),
        bae_app::PendingRegistrations::start().1,
        false,
    );
    assert_eq!(done.effects, 1, "{:?}", done.problems);

    // It draws: it has its process, and idle time as it should.
    let mut renderer = Renderer::new(gpu);
    renderer.sync_effects(&registries.effects);
    let content = LayerContent::Solid {
        color: [0.5, 0.5, 0.25, 1.0],
        width: 64,
        height: 32,
    };
    let path = PrimPath::new("/comp/layers/solid").unwrap();
    let mut layer = RenderLayer::new(path.clone(), content);
    layer.effects = vec![RenderEffect {
        path: path.child("effects").unwrap().child("it").unwrap(),
        effect: "BAE Opens Windows".into(),
        enabled: true,
        params: Vec::new(),
    }];
    let mut comp = RenderComp::new(PrimPath::new("/comp").unwrap(), 64, 32);
    comp.layers = vec![layer];
    renderer
        .render_frame(&comp, &RenderRequest::default())
        .unwrap();
    assert_eq!(count("draws"), 1, "{}", said());
    let mut stamp = 0;
    let mut idle = || {
        stamp += 1;
        let began = Instant::now();
        let script = &mut |_: &str, _: &str| (Err("no scripts here".to_owned()), 0);
        bae_aex::effect::idle(None, stamp, script);
        began.elapsed()
    };
    // (BAE never stands still for it.)
    let mut idle = || assert!(idle() < Duration::from_secs(1));
    let mut until = |what: &str, is: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(60);
        while !is() {
            assert!(Instant::now() < end, "{what}: {}", said());
            idle();
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    until("idle time", &|| count("idles") > 0);
    let starts = count("starts");

    // It asks something: nobody sees it, BAE says so.
    std::fs::write(&asks, "idle").unwrap();
    until("it waits", &|| !windows::waiting().is_empty());
    let waiting = windows::waiting();
    assert!(waiting[0].says.contains("Is it all right?"), "{waiting:?}");
    assert!(question().is_null());
    assert_eq!(count("starts"), starts, "{}", said());

    // The user wants to see it, and answers after a while: longer than a hook may take that
    // asks nothing. Later questions they see at once.
    windows::show(&waiting[0].plugin);
    for wait in [12, 1] {
        let answered = count("idle answered 6");
        std::fs::write(&asks, "idle").unwrap();
        until("the question is seen", &|| !question().is_null());
        assert_eq!(windows::waiting(), []);
        let since = Instant::now();
        until("time", &|| since.elapsed() > Duration::from_secs(wait));
        // SAFETY: the box found; "Yes".
        unsafe { win::PostMessageW(question(), win::WM_COMMAND, win::IDYES as usize, 0) };
        until("the answer", &|| count("idle answered 6") > answered);
        assert_eq!(count("starts"), starts + 1, "{}", said());
    }

    // From then on it is as before, in the same process.
    let idles = count("idles");
    until("idle time again", &|| count("idles") > idles + 2);
    assert_eq!(count("starts"), starts + 1, "{}", said());
    let _ = std::fs::remove_dir_all(&folder);
}
