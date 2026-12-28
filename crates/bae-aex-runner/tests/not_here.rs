//! A plug-in that needs a library which is not on the computer: BAE says which one, and takes
//! the plug-in once the library is there. With plug-ins made for this test, which Windows
//! loads like any other (`bae_aex_host::testing::effect_aex`).
#![cfg(windows)]

use std::path::Path;
use std::sync::Arc;

use bae_aex::catalog::{CacheFile, NotLoaded, Registered, register_installed};
use bae_aex_host::testing::{effect_aex, library};
use bae_plugin::{AppEffectRegistries, Notices};

/// BAE started with the plug-ins in `root`: what it registered, and what it said of the others.
fn start(root: &Path) -> (Registered, Vec<String>) {
    let registries = AppEffectRegistries {
        definitions: Arc::new(bae_app::Registry::default()),
        effects: Arc::new(bae_app::Registry::default()),
    };
    let notices = Notices::default();
    let done = register_installed(
        &registries,
        &notices,
        Path::new(env!("CARGO_BIN_EXE_bae-aex-runner")),
        &CacheFile::new(root.join("cache.json")),
        &[root.join("Plug-ins")],
        bae_app::PendingRegistrations::start().1,
        false,
    );
    let said = notices.take().into_iter().map(|n| n.detail).collect();
    (done, said)
}

#[test]
fn a_plug_in_is_taken_once_what_it_needs_is_there() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    // (In a folder with a Chinese name, as many are.)
    let folder = root.join("Plug-ins").join("辉光");
    let glow = |needs: &[&str]| effect_aex(&folder.join("Glow.aex"), "BAE Glow", "Glow", 1, needs);

    glow(&["bae-test-beside.dll", "KERNEL32.dll", "msvcp999.dll"]);
    let (done, said) = start(root);
    assert_eq!((done.effects, said.len()), (0, 1), "{said:?}");
    let missing = "bae-test-beside.dll, msvcp999.dll";
    assert_eq!(
        NotLoaded::of(&said[0]),
        Some(NotLoaded::Files(missing)),
        "{said:?}"
    );

    // The one next to it needs one more, which only that says.
    let beside = |needs| {
        std::fs::write(
            folder.join("bae-test-beside.dll"),
            library("needed", needs, &[]),
        )
    };
    glow(&["bae-test-beside.dll"]);
    beside(&["vcruntime999.dll"]).unwrap();
    let (done, said) = start(root);
    assert_eq!(done.effects, 0);
    assert_eq!(
        NotLoaded::of(&said[0]),
        Some(NotLoaded::Runtime("vcruntime999.dll")),
        "{said:?}"
    );
    // Started again, it is not said again; with what was missing the plug-in is there.
    let (done, said) = start(root);
    assert_eq!((done.effects, said.len(), done.problems.len()), (0, 0, 1));
    beside(&[]).unwrap();
    let (done, said) = start(root);
    assert_eq!((done.effects, said.len()), (1, 0), "{:?}", done.problems);
}

/// Another copy in a folder further down is used where the first does not start.
#[test]
fn a_whole_copy_is_used_where_the_first_lacks_a_file() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Plug-ins");
    let needs = ["bae-test-not-there.dll"];
    effect_aex(&folder.join("a/Glow.aex"), "BAE Glow", "Glow", 1, &needs);
    effect_aex(&folder.join("b/Glow.aex"), "BAE Glow", "Glow", 1, &[]);
    let (done, said) = start(root.path());
    assert_eq!((done.effects, said.len()), (1, 0), "{:?}", done.problems);
}
