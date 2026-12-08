//! Local only: a ScriptUI panel file from BAE_MT2 (not committed).

use super::*;

#[test]
fn local_panel_opens() {
    let Ok(src) = std::env::var("BAE_MT2") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let dirs = bae_platform::AppDirs::under_root(dir.path());
    let folder = dirs.data.join("Scripts/ScriptUI Panels");
    std::fs::create_dir_all(&folder).unwrap();
    let name = std::path::Path::new(&src)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    std::fs::copy(&src, folder.join(&name)).unwrap();
    let mut builder = AppBuilder::new();
    builder.insert_resource(dirs);
    let app = crate::assemble_modules(builder).build();
    let mut h = gui_with(Gui::with_app(app));
    if std::env::var("BAE_MT2_WRITE").is_ok() {
        let prefs = h.state().app.resource::<Arc<bae_prefs::PrefsStore>>().unwrap().clone();
        let mut p = (*prefs.current()).clone();
        p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
        prefs.set(p).unwrap();
    }
    let id = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.title == name)
        .expect("menu item")
        .id;
    assert!(h.state_mut().menu(&id));
    for _ in 0..300 {
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let texts = painted_texts(&h);
    eprintln!("TEXTS {}", texts.len());
    for t in texts.iter().map(|t| t.chars().take(600).collect::<String>()) {
        eprintln!("T: {t}");
    }
}

#[test]
fn local_line() {
    let (Ok(src), Ok(lines)) = (std::env::var("BAE_MT2"), std::env::var("BAE_MT2_LINE")) else { return };
    let js = bae_script::jsxbin::decode(&std::fs::read_to_string(src).unwrap()).unwrap();
    for l in lines.split(',') {
        let n: usize = l.parse().unwrap();
        let line: String = js.lines().nth(n - 1).unwrap_or_default().chars().take(700).collect();
        eprintln!("L{n}: {line}");
    }
}

#[test]
fn local_enums() {
    let Ok(src) = std::env::var("BAE_MT2") else { return };
    let js = bae_script::jsxbin::decode(&std::fs::read_to_string(src).unwrap()).unwrap();
    let mut set = std::collections::BTreeSet::new();
    let b = js.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_uppercase() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.' || b[i - 1] == b'_' || b[i - 1] == b'$')) {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
            let name = &js[s..i];
            if i < b.len() && b[i] == b'.' {
                let t = i + 1;
                let mut j = t;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
                set.insert(format!("{name}.{}", &js[t..j]));
            } else {
                set.insert(name.to_owned());
            }
        } else {
            i += 1;
        }
    }
    eprintln!("NAMES {}", set.into_iter().collect::<Vec<_>>().join(" "));
}
