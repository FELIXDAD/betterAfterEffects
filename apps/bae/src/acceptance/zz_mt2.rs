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
        let prefs = h
            .state()
            .app
            .resource::<Arc<bae_prefs::PrefsStore>>()
            .unwrap()
            .clone();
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
    for t in texts
        .iter()
        .map(|t| t.chars().take(600).collect::<String>())
    {
        eprintln!("T: {t}");
    }
}

#[test]
fn local_line() {
    let (Ok(src), Ok(lines)) = (std::env::var("BAE_MT2"), std::env::var("BAE_MT2_LINE")) else {
        return;
    };
    let js = bae_script::jsxbin::decode(&std::fs::read_to_string(src).unwrap()).unwrap();
    for l in lines.split(',') {
        let n: usize = l.parse().unwrap();
        let line: String = js
            .lines()
            .nth(n - 1)
            .unwrap_or_default()
            .chars()
            .take(700)
            .collect();
        eprintln!("L{n}: {line}");
    }
}

#[test]
fn local_enums() {
    let Ok(src) = std::env::var("BAE_MT2") else {
        return;
    };
    let js = bae_script::jsxbin::decode(&std::fs::read_to_string(src).unwrap()).unwrap();
    let mut set = std::collections::BTreeSet::new();
    let b = js.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_uppercase()
            && (i == 0
                || !(b[i - 1].is_ascii_alphanumeric()
                    || b[i - 1] == b'.'
                    || b[i - 1] == b'_'
                    || b[i - 1] == b'$'))
        {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let name = &js[s..i];
            if i < b.len() && b[i] == b'.' {
                let t = i + 1;
                let mut j = t;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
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

#[test]
fn local_scriptui_api() {
    let Ok(src) = std::env::var("BAE_MT2") else {
        return;
    };
    let js = bae_script::jsxbin::decode(&std::fs::read_to_string(src).unwrap()).unwrap();
    let words = if let Ok(w) = std::env::var("BAE_MT2_WORDS") {
        Box::leak(w.into_boxed_str()) as &str
    } else {
        "button checkbox dropdownlist edittext flashplayer group iconbutton image item listbox panel progressbar radiobutton scrollbar slider statictext tab tabbedpanel treeview node customBoundedValue customButton customView \
active alignChildren alignment bounds characters children enabled frameBounds frameLocation frameSize graphics helpTip icon indent items justify location margins maximumSize minimumSize maxvalue minvalue opacity orientation parent preferredSize properties selection shortcutKey size spacing stepdelta text textselection title titleLayout type value visible windowBounds jumpdelta layout \
addEventListener removeEventListener center close dispatchEvent find hide notify remove removeAll show update revealItem resize \
onActivate onChange onChanging onClick onDeactivate onDraw onEnterKey onMove onMoving onResize onResizing onShortcutKey onShow onClose onDoubleClick \
backgroundColor disabledBackgroundColor foregroundColor disabledForegroundColor font newBrush newPen newPath moveTo lineTo rectPath ellipsePath closePath fillPath strokePath drawString measureString drawImage drawOSControl BrushType PenType SOLID_COLOR THEME_COLOR currentPath \
ScriptUI newImage newFont environment events FontStyle keyboardState compatibility coreVersion frameworkName \
mouseover mouseout mousedown mouseup mousemove click keydown keyup focus blur \
hasFocus mouseState shiftKey altKey ctrlKey metaKey button detail target clientX clientY screenX screenY"
    };
    let mut out = Vec::new();
    for w in words.split_whitespace() {
        let n = js
            .match_indices(w)
            .filter(|(i, _)| {
                let b = js.as_bytes();
                let before = *i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
                let end = i + w.len();
                let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
                before && after
            })
            .count();
        if n > 0 {
            out.push(format!("{w}:{n}"));
        }
    }
    eprintln!("SCRIPTUI {}", out.join(" "));
}

fn image_rects(h: &Ui) -> Vec<Rect> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<Rect>) {
        let b = match shape {
            egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => m.calc_bounds(),
            egui::Shape::Rect(r)
                if r.brush
                    .as_ref()
                    .is_some_and(|b| b.fill_texture_id != egui::TextureId::default()) =>
            {
                r.rect
            }
            egui::Shape::Vec(v) => return v.iter().for_each(|s| walk(s, clip, out)),
            _ => return,
        };
        let r = b.intersect(clip);
        if r.is_positive() {
            out.push(r);
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, c.clip_rect, &mut out);
    }
    out
}

#[test]
fn local_panel_icons_and_click() {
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
    let prefs = h
        .state()
        .app
        .resource::<Arc<bae_prefs::PrefsStore>>()
        .unwrap()
        .clone();
    let mut p = (*prefs.current()).clone();
    p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
    prefs.set(p).unwrap();
    let id = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.title == name)
        .expect("menu item")
        .id;
    assert!(h.state_mut().menu(&id));
    for _ in 0..200 {
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if let Some(w) = h.state().app.resource::<bae_script::ScriptWindows>() {
        for win in w.windows() {
            fn walk(
                v: &serde_json::Value,
                icons: &mut usize,
                types: &mut std::collections::BTreeMap<String, usize>,
            ) {
                if !v["icon"].is_null() {
                    *icons += 1;
                }
                *types
                    .entry(v["type"].as_str().unwrap_or("?").to_owned())
                    .or_default() += 1;
                if let Some(c) = v["children"].as_array() {
                    for c in c {
                        walk(c, icons, types);
                    }
                }
            }
            let (mut icons, mut types) = (0, std::collections::BTreeMap::new());
            walk(&win.tree, &mut icons, &mut types);
            let kinds: Vec<String> = win
                .images
                .values()
                .take(5)
                .map(|s| {
                    if let Some(d) = s["data"].as_str() {
                        format!(
                            "data {} chars, max {}",
                            d.chars().count(),
                            d.chars().map(|c| c as u32).max().unwrap_or(0)
                        )
                    } else {
                        format!("path {}", s["path"].as_str().unwrap_or("?").len())
                    }
                })
                .collect();
            eprintln!(
                "WINDOW {} images {} icons {} types {:?} kinds {:?}",
                win.id,
                win.images.len(),
                icons,
                types,
                kinds
            );
            fn outline(v: &serde_json::Value, depth: usize) {
                eprintln!(
                    "TREE {}{} {} or={} al={} sz={} mg={} sp={} ch={} just={} chars={}",
                    "  ".repeat(depth),
                    v["id"],
                    v["type"].as_str().unwrap_or("?"),
                    v["orientation"],
                    v["alignChildren"],
                    v["size"],
                    v["margins"],
                    v["spacing"],
                    v["children"].as_array().map_or(0, |c| c.len()),
                    v["justify"],
                    v["characters"]
                );
                if let Some(c) = v["children"].as_array() {
                    for c in c {
                        outline(c, depth + 1);
                    }
                }
            }
            if std::env::var("BAE_MT2_TREE").is_ok() {
                outline(&win.tree, 0);
            }
            for src in win.images.values().take(3) {
                let path = src["path"].as_str().unwrap_or_default();
                let bytes = std::fs::read(path);
                eprintln!(
                    "PATH {path} exists {} head {:?}",
                    bytes.is_ok(),
                    bytes
                        .as_ref()
                        .ok()
                        .map(|b| b.iter().take(8).copied().collect::<Vec<u8>>())
                );
            }
        }
    }
    let tab = find_texts(&h, |t| t == name.trim_end_matches(".jsxbin"));
    eprintln!("TAB {tab:?}");
    let top = tab.iter().map(|r| r.max.y).fold(0.0, f32::max);
    let left = tab.iter().map(|r| r.min.x).fold(f32::MAX, f32::min) - 20.0;
    let all = image_rects(&h);
    eprintln!(
        "ALL IMAGES {} first {:?}",
        all.len(),
        all.iter().take(8).collect::<Vec<_>>()
    );
    let images: Vec<Rect> = all
        .into_iter()
        .filter(|r| r.min.y > top && r.min.x > left)
        .collect();
    eprintln!("IMAGES {}", images.len());
    let mut shown = 0;
    super::visit_painted_text(&h, |clip, t| {
        let r = t.galley.rect.translate(t.pos.to_vec2());
        if r.min.x > left && r.min.y > top && shown < 25 {
            shown += 1;
            eprintln!(
                "TXT {:.0},{:.0} clip {:.0},{:.0}-{:.0},{:.0} {:?}",
                r.min.x,
                r.min.y,
                clip.min.x,
                clip.min.y,
                clip.max.x,
                clip.max.y,
                t.galley.text().chars().take(30).collect::<String>()
            );
        }
    });
    for r in images.iter().take(40) {
        eprintln!(
            "IMG {:.0},{:.0} {:.0}x{:.0}",
            r.min.x,
            r.min.y,
            r.width(),
            r.height()
        );
    }
    if let Some(r) = images.first() {
        click_at(&mut h, r.center());
        for _ in 0..50 {
            settle(&mut h);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let texts = painted_texts(&h);
        for t in texts
            .iter()
            .skip(36)
            .map(|t| t.chars().take(200).collect::<String>())
        {
            eprintln!("AFTER: {t}");
        }
    }
}

fn panel_pictures(h: &Ui, left: f32, top: f32) -> Vec<(Rect, egui::TextureId)> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(Rect, egui::TextureId)>) {
        let (b, t) = match shape {
            egui::Shape::Rect(r)
                if r.brush
                    .as_ref()
                    .is_some_and(|b| b.fill_texture_id != egui::TextureId::default()) =>
            {
                (r.rect, r.brush.as_ref().unwrap().fill_texture_id)
            }
            egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                (m.calc_bounds(), m.texture_id)
            }
            egui::Shape::Vec(v) => return v.iter().for_each(|s| walk(s, clip, out)),
            _ => return,
        };
        let r = b.intersect(clip);
        if r.is_positive() {
            out.push((r, t));
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, c.clip_rect, &mut out);
    }
    out.retain(|(r, _)| r.min.x > left && r.min.y > top);
    out.sort_by(|a, b| {
        (a.0.min.y as i32, a.0.min.x as i32).cmp(&(b.0.min.y as i32, b.0.min.x as i32))
    });
    out
}

#[test]
fn local_panel_hover_and_click() {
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
    let prefs = h
        .state()
        .app
        .resource::<Arc<bae_prefs::PrefsStore>>()
        .unwrap()
        .clone();
    let mut p = (*prefs.current()).clone();
    p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
    prefs.set(p).unwrap();
    comp_with(&mut h, &["shape:rect"]);
    let comp = h.state().active_comp().unwrap();
    let id = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.title == name)
        .expect("menu item")
        .id;
    assert!(h.state_mut().menu(&id));
    let wait = |h: &mut Ui, n: usize| {
        for _ in 0..n {
            settle(h);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut h, 200);
    let tab = find_texts(&h, |t| t == name.trim_end_matches(".jsxbin"));
    let top = tab.iter().map(|r| r.max.y).fold(0.0, f32::max);
    let left = tab.iter().map(|r| r.min.x).fold(f32::MAX, f32::min) - 20.0;
    {
        let mut kinds = std::collections::BTreeMap::new();
        fn count(s: &egui::Shape, k: &mut std::collections::BTreeMap<String, usize>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| count(s, k)),
                egui::Shape::Rect(r) => {
                    *k.entry(format!("rect brush={}", r.brush.is_some()))
                        .or_default() += 1
                }
                egui::Shape::Mesh(m) => {
                    *k.entry(format!(
                        "mesh tex={:?}",
                        m.texture_id != egui::TextureId::default()
                    ))
                    .or_default() += 1
                }
                other => {
                    *k.entry(format!("{:?}", std::mem::discriminant(other)))
                        .or_default() += 1
                }
            }
        }
        for c in &h.output().shapes {
            count(&c.shape, &mut kinds);
        }
        eprintln!("KINDS {kinds:?}");
    }
    let pics = panel_pictures(&h, left, top);
    eprintln!(
        "PICTURES {} tab {tab:?} all {:?}",
        pics.len(),
        panel_pictures(&h, 0.0, 0.0)
            .iter()
            .map(|p| p.0)
            .take(12)
            .collect::<Vec<_>>()
    );
    let about = pics[1];
    send(&mut h, egui::Event::PointerMoved(about.0.center()));
    wait(&mut h, 30);
    let after = panel_pictures(&h, left, top);
    eprintln!("HOVER about texture {:?} -> {:?}", about.1, after[1].1);
    if let Some(w) = h.state().app.resource::<bae_script::ScriptWindows>() {
        for win in w.windows() {
            fn bg(v: &serde_json::Value) {
                if v["type"] == "iconbutton" || v["type"] == "edittext" {
                    eprintln!(
                        "CTRL id {} {} flat {} toggle {} justify {} size {}",
                        v["id"], v["type"], v["flat"], v["toggle"], v["justify"], v["size"]
                    );
                }
                if !v["background"].is_null() || !v["foreground"].is_null() {
                    eprintln!(
                        "BG id {} {} bg {} fg {} flat {} border {}",
                        v["id"],
                        v["type"],
                        v["background"],
                        v["foreground"],
                        v["flat"],
                        v["border"]
                    );
                }
                if let Some(c) = v["children"].as_array() {
                    for c in c {
                        bg(c);
                    }
                }
            }
            bg(&win.tree);
        }
    }
    send(&mut h, egui::Event::PointerMoved(egui::pos2(5.0, 500.0)));
    wait(&mut h, 30);
    eprintln!("OUT about texture {:?}", panel_pictures(&h, left, top)[1].1);
    let layers = |h: &Ui| bae_motion::query::comp_layers(h.state().stage(), &comp).len();
    let before = layers(&h);
    let add_null = pics[26].0.center();
    let seen0: std::collections::BTreeSet<String> = painted_texts(&h).into_iter().collect();
    click_at(&mut h, add_null);
    wait(&mut h, 50);
    for t in painted_texts(&h).into_iter().filter(|t| !seen0.contains(t)) {
        eprintln!("NEWTEXT1 {}", t.chars().take(300).collect::<String>());
    }
    eprintln!("ADD NULL layers {before} -> {}", layers(&h));
    let before = layers(&h);
    let seen: std::collections::BTreeSet<String> = painted_texts(&h).into_iter().collect();
    eprintln!("HOSTCALL ===== shift click");
    click_at_mods(&mut h, add_null, egui::Modifiers::SHIFT);
    wait(&mut h, 150);
    for t in painted_texts(&h).into_iter().filter(|t| !seen.contains(t)) {
        eprintln!("NEWTEXT {}", t.chars().take(300).collect::<String>());
    }
    eprintln!("SHIFT ADD NULL layers {before} -> {}", layers(&h));
    for t in painted_texts(&h).iter().filter(|t| t.contains("rror")) {
        eprintln!("ERRTEXT {}", t.chars().take(200).collect::<String>());
    }
}

#[test]
fn local_panel_every_button() {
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
    let prefs = h
        .state()
        .app
        .resource::<Arc<bae_prefs::PrefsStore>>()
        .unwrap()
        .clone();
    let mut p = (*prefs.current()).clone();
    p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
    prefs.set(p).unwrap();
    comp_with(&mut h, &["shape:rect", "shape:ellipse"]);
    let comp = h.state().active_comp().unwrap();
    let id = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.title == name)
        .expect("menu item")
        .id;
    assert!(h.state_mut().menu(&id));
    let wait = |h: &mut Ui, n: usize| {
        for _ in 0..n {
            settle(h);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut h, 200);
    let tab = find_texts(&h, |t| t == name.trim_end_matches(".jsxbin"));
    let top = tab.iter().map(|r| r.max.y).fold(0.0, f32::max);
    let left = tab.iter().map(|r| r.min.x).fold(f32::MAX, f32::min) - 20.0;
    let pics = panel_pictures(&h, left, top);
    let buttons = [
        5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23, 24, 25, 27, 28, 1,
    ];
    for (n, &i) in buttons.iter().enumerate() {
        let layers = |h: &Ui| bae_motion::query::comp_layers(h.state().stage(), &comp).len();
        let before = layers(&h);
        let seen: std::collections::BTreeSet<String> = painted_texts(&h).into_iter().collect();
        click_at(&mut h, pics[i].0.center());
        wait(&mut h, 60);
        let new: Vec<String> = painted_texts(&h)
            .into_iter()
            .filter(|t| !seen.contains(t))
            .map(|t| t.chars().take(120).collect())
            .collect();
        eprintln!(
            "BUTTON {n} pic {i} layers {before}->{} new {:?}",
            layers(&h),
            new.iter().take(6).collect::<Vec<_>>()
        );
        for label in ["OK", "Cancel", "Close"] {
            if new.iter().any(|t| t == label)
                && let Some(r) = find_texts(&h, |t| t == label).last()
            {
                click_at(&mut h, r.center());
                wait(&mut h, 30);
            }
        }
        key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
        wait(&mut h, 10);
    }
}

#[test]
fn local_panel_key_buttons() {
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
    let prefs = h
        .state()
        .app
        .resource::<Arc<bae_prefs::PrefsStore>>()
        .unwrap()
        .clone();
    let mut p = (*prefs.current()).clone();
    p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
    prefs.set(p).unwrap();
    comp_with(&mut h, &["shape:rect"]);
    let comp = h.state().active_comp().unwrap();
    let layer = bae_motion::query::comp_layers(h.state().stage(), &comp)[0].clone();
    h.state_mut().dispatch(Invocation::with_params(bae_script::RUN_SCRIPT, serde_json::json!({"source":
        "var o = app.project.activeItem.layer(1).opacity; o.setValueAtTime(0, 0); o.setValueAtTime(1, 100); o.setValueAtTime(2, 30);"})));
    settle(&mut h);
    let set_selection = |h: &mut Ui| {
        let session = h.state().session();
        let mut s = session.lock();
        s.selected_layers = vec![layer.clone()];
        s.selected_props = vec![(layer.clone(), "transform:opacity".into())];
        s.selected_keys = [0.0, 1.0]
            .iter()
            .map(|t| {
                bae_motion::keys::KeyRef::new(
                    layer.clone(),
                    "transform:opacity",
                    bae_model::Time::from_seconds(*t),
                )
            })
            .collect();
    };
    set_selection(&mut h);
    let id = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.title == name)
        .expect("menu item")
        .id;
    assert!(h.state_mut().menu(&id));
    let wait = |h: &mut Ui, n: usize| {
        for _ in 0..n {
            settle(h);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut h, 200);
    let tab = find_texts(&h, |t| t == name.trim_end_matches(".jsxbin"));
    let top = tab.iter().map(|r| r.max.y).fold(0.0, f32::max);
    let left = tab.iter().map(|r| r.min.x).fold(f32::MAX, f32::min) - 20.0;
    let pics = panel_pictures(&h, left, top);
    for &i in &[5usize, 6, 7, 16, 21, 22, 23, 17, 18] {
        set_selection(&mut h);
        let keys = |h: &Ui| {
            bae_motion::query::attr_spec(h.state().stage(), &layer, "transform:opacity")
                .map(|s| {
                    s.keyframes
                        .iter()
                        .map(|(t, k)| {
                            format!(
                                "{:.2}:{:?}:{:?}/{}",
                                t.as_seconds(),
                                k.interp_in,
                                k.interp_out,
                                serde_json::to_string(&k.ease_out).unwrap()
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let before = keys(&h);
        let seen: std::collections::BTreeSet<String> = painted_texts(&h).into_iter().collect();
        click_at(&mut h, pics[i].0.center());
        wait(&mut h, 60);
        let new: Vec<String> = painted_texts(&h)
            .into_iter()
            .filter(|t| !seen.contains(t))
            .map(|t| t.chars().take(140).collect())
            .collect();
        let layers = bae_motion::query::comp_layers(h.state().stage(), &comp).len();
        eprintln!(
            "KEYBTN pic {i} layers {layers} keys {:?} -> {:?} new {:?}",
            before,
            keys(&h),
            new.iter().take(4).collect::<Vec<_>>()
        );
        if let Some(r) = find_texts(&h, |t| t == "OK").last() {
            click_at(&mut h, r.center());
            wait(&mut h, 20);
        }
    }
}

/// Local only: FMT's shape extract / merge as its CEP driver runs them
/// (BAE_FMT = the installed com.felix.motiontoolbox folder).
#[test]
fn local_fmt_shape_actions() {
    let Ok(fmt) = std::env::var("BAE_FMT") else {
        return;
    };
    let Some(gpu) = gpu() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut builder = AppBuilder::new();
    builder.insert_resource(bae_platform::AppDirs::under_root(dir.path()));
    let app = crate::assemble_modules(builder).build();
    let mut h = gui_with(Gui::with_app(app));
    let prefs = h
        .state()
        .app
        .resource::<Arc<bae_prefs::PrefsStore>>()
        .unwrap()
        .clone();
    let mut p = (*prefs.current()).clone();
    p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
    prefs.set(p).unwrap();
    h.state()
        .app
        .resource::<bae_ui_motion::script_services::Desktop>()
        .unwrap()
        .use_gpu(&gpu);
    let mut eval = |h: &mut Ui, src: &str| -> String {
        h.state_mut().dispatch(Invocation::with_params(
            bae_script::RUN_SCRIPT,
            serde_json::json!({"source": src, "session": "fmtd"}),
        ));
        for _ in 0..200 {
            frame(h);
            if let Some(r) = h
                .state()
                .app
                .resource::<bae_script::ScriptConsole>()
                .unwrap()
                .take()
            {
                return format!("{:?} {}", r.error, r.result);
            }
        }
        "no report".into()
    };
    let comp = "var c=app.project.items.addComp('FMTD',1920,1080,1,10,25);c.openInViewer();";
    let shape = |v: &str| {
        format!(
            "var {v}=c.layers.addShape();var {v}g={v}.property('ADBE Root Vectors Group').addProperty('ADBE Vector Group');{v}g.property('ADBE Vectors Group').addProperty('ADBE Vector Shape - Rect');{v}g.property('ADBE Vectors Group').addProperty('ADBE Vector Graphic - Stroke');"
        )
    };
    let two_groups = format!(
        "{comp}{}var g2=l.property('ADBE Root Vectors Group').addProperty('ADBE Vector Group');g2.property('ADBE Vectors Group').addProperty('ADBE Vector Shape - Ellipse');l.selected=true;'2 groups'",
        shape("l")
    );
    let two_shapes = format!(
        "{comp}{}{}a.selected=true;b.selected=true;'2 shapes'",
        shape("a"),
        shape("b")
    );
    let host = format!("{fmt}/jsx/host.jsx");
    let invoke = |action: &str| {
        let request = serde_json::json!({"method": "runEffect", "args": {"effectId": "shape.layerStructure", "actionId": action, "options": {"inInfluence": 80, "outInfluence": 80, "duration": 1.5, "random": false}}});
        format!(
            "(function(){{var bridge=$.global.FelixMotionToolboxCEP,f,s;if(!bridge){{f=new File({host:?});f.encoding='UTF-8';f.open('r');s=f.read();f.close();if(s.charCodeAt(0)===65279)s=s.substring(1);eval(s);bridge=$.global.FelixMotionToolboxCEP;}}return bridge.invoke({req:?},{fmt:?});}}())",
            req = request.to_string()
        )
    };
    for (scene, action) in [
        (two_groups.as_str(), "extract"),
        (two_shapes.as_str(), "merge"),
    ] {
        println!("FMT scene {}", eval(&mut h, scene));
        println!("FMT {action}: {}", eval(&mut h, &invoke(action)));
    }
}

/// Local only: MT2's buttons on the scenes the AE run used
/// (/private/tmp/bae-c/mt2gui: scene.jsx, dump.jsx, steps.txt), each result
/// written next to AE's.
#[test]
fn local_panel_compare() {
    let Ok(src) = std::env::var("BAE_MT2") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let dirs = bae_platform::AppDirs::under_root(dir.path());
    let folder = dirs.data.join("Scripts/ScriptUI Panels");
    std::fs::create_dir_all(&folder).unwrap();
    let name = std::path::Path::new(&src).file_name().unwrap().to_string_lossy().into_owned();
    std::fs::copy(&src, folder.join(&name)).unwrap();
    let mut builder = AppBuilder::new();
    builder.insert_resource(dirs);
    let app = crate::assemble_modules(builder).build();
    let mut h = gui_with(Gui::with_app(app));
    let prefs = h.state().app.resource::<Arc<bae_prefs::PrefsStore>>().unwrap().clone();
    let mut p = (*prefs.current()).clone();
    p.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
    prefs.set(p).unwrap();
    h.state_mut().dispatch(Invocation::with_params("comp.create", serde_json::json!({"name": "Main", "width": 1920, "height": 1080, "fps": 30.0, "duration": bae_model::Time::from_seconds(5.0)})));
    settle(&mut h);
    let comp = bae_motion::query::comps(h.state().stage()).pop().unwrap();
    {
        let session = h.state().session();
        session.lock().active_comp = Some(comp.clone());
    }
    let id = h.state().menu_items().into_iter().find(|i| i.title == name).expect("menu item").id;
    assert!(h.state_mut().menu(&id));
    let wait = |h: &mut Ui, n: usize| {
        for _ in 0..n {
            settle(h);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut h, 200);
    let tab = find_texts(&h, |t| t == name.trim_end_matches(".jsxbin"));
    let top = tab.iter().map(|r| r.max.y).fold(0.0, f32::max);
    let left = tab.iter().map(|r| r.min.x).fold(f32::MAX, f32::min) - 20.0;
    let pics = panel_pictures(&h, left, top);
    for (i, (r, _)) in pics.iter().enumerate() {
        eprintln!("PIC {i} {:.0},{:.0} {:.0}x{:.0}", r.min.x, r.min.y, r.width(), r.height());
    }
    let Ok(steps) = std::env::var("BAE_MT2_STEPS") else { return };
    let base = "/private/tmp/bae-c/mt2gui";
    let scene = std::fs::read_to_string(format!("{base}/scene.jsx")).unwrap();
    let dump = std::fs::read_to_string(format!("{base}/dump.jsx")).unwrap();
    let mut run = |h: &mut Ui, source: String| -> String {
        let inv = Invocation::with_params(bae_script::RUN_SCRIPT, serde_json::json!({"source": source}));
        let out = h.state_mut().doc.run_with_output(&inv).1;
        out["result"].as_str().map(str::to_owned).unwrap_or_else(|| out.to_string())
    };
    for step in steps.split(';') {
        let mut it = step.split_whitespace();
        let (scene_name, pic, label) = (it.next().unwrap(), it.next().unwrap().parse::<usize>().unwrap(), it.next().unwrap());
        let made = run(&mut h, format!("var SCENE = '{scene_name}';\n{scene}"));
        settle(&mut h);
        wait(&mut h, 20);
        let tab = find_texts(&h, |t| t == name.trim_end_matches(".jsxbin"));
        let top = tab.iter().map(|r| r.max.y).fold(0.0, f32::max);
        let left = tab.iter().map(|r| r.min.x).fold(f32::MAX, f32::min) - 20.0;
        let pics = panel_pictures(&h, left, top);
        let seen: std::collections::BTreeSet<String> = painted_texts(&h).into_iter().collect();
        if pic >= pics.len() {
            eprintln!("== {label}: only {} pictures visible", pics.len());
            continue;
        }
        eprintln!("   click pic {pic} at {:?} of {}", pics[pic].0.center(), pics.len());
        click_at(&mut h, pics[pic].0.center());
        wait(&mut h, 60);
        let new: Vec<String> = painted_texts(&h).into_iter().filter(|t| !seen.contains(t)).map(|t| t.chars().take(140).collect()).collect();
        let state = run(&mut h, dump.clone());
        eprintln!("== {label} ({made})\n{state}\n   new texts {:?}", new.iter().take(4).collect::<Vec<_>>());
        for l in ["OK", "Cancel", "Close"] {
            if new.iter().any(|t| t == l) && let Some(r) = find_texts(&h, |t| t == l).last() {
                click_at(&mut h, r.center());
                wait(&mut h, 20);
            }
        }
        key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
        wait(&mut h, 10);
    }
}
