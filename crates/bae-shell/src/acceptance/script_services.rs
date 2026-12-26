use super::*;
use bae_motion::query;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn script_locale_follows_the_desktop_in_file_and_session_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut ui = desktop_with(dir.path(), false);
    let locale = bae_ui::i18n::lang().locale();
    let source = r#"[app.isoLanguage, $.locale, BridgeTalk.appLocale,
        localize({zh_CN:"zh_CN", en_US:"en_US"}), localize({zh:"zh_CN", en:"en_US"})].join("|")"#;
    for args in [
        json!({"source": source}),
        json!({"source": source, "session": "main"}),
    ] {
        let inv = Invocation::with_params(bae_script::RUN_SCRIPT, args);
        let out = ui.state_mut().doc.run_with_output(&inv).1;
        assert_eq!(out["result"], [locale; 5].join("|"), "{out}");
    }
}

struct FolderPicker(PathBuf);
impl bae_ui::files::FilePicker for FolderPicker {
    fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_folder(&self, _: &str) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

/// The app with "Allow Scripts to Write Files and Access Network" on and
/// `Folder.current` at `dir`.
fn desktop(dir: &Path) -> Ui {
    let mut ui = desktop_with(dir, true);
    run(
        &mut ui,
        &format!(
            "Folder.current = new Folder({});",
            serde_json::to_string(dir).unwrap()
        ),
    );
    ui
}

fn desktop_with(dir: &Path, write_files: bool) -> Ui {
    let mut b = AppBuilder::new();
    b.insert_resource(bae_platform::AppDirs::under_root(dir.join("app")));
    let mut app = crate::assemble_modules(b).build();
    app.insert_resource(bae_ui::files::SharedFilePicker::new(FolderPicker(
        dir.into(),
    )));
    let mut ui = gui_with(Gui::with_app(app));
    let prefs = ui
        .state()
        .app
        .resource::<Arc<bae_prefs::PrefsStore>>()
        .unwrap()
        .clone();
    let mut p = (*prefs.current()).clone();
    p.set(
        bae_ui_motion::script_services::WRITE_FILES_PREF,
        write_files,
    );
    prefs.set(p).unwrap();
    settle(&mut ui);
    ui
}

fn run(h: &mut Ui, source: &str) {
    run_with(h, json!({"source":source,"interactive":true}));
}

fn run_with(h: &mut Ui, mut params: serde_json::Value) {
    let limits = params.as_object_mut().expect("script.run's parameters");
    limits
        .entry("time_limit")
        .or_insert(json!(PATIENCE.as_secs()));
    h.state_mut()
        .dispatch(Invocation::with_params(bae_script::RUN_SCRIPT, params));
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        frame(h);
        if h.state()
            .app
            .resource::<bae_script::ScriptWindows>()
            .unwrap()
            .windows()
            .is_empty()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "JSX is still waiting for an application operation"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    settle(h);
    if let Some(report) = h
        .state()
        .app
        .resource::<bae_script::ScriptConsole>()
        .unwrap()
        .take()
    {
        assert_eq!(report.error, None);
    }
    let dialogs = h
        .state()
        .app
        .resource::<bae_ui_motion::dialogs::SharedDialogs>()
        .unwrap()
        .lock();
    assert!(dialogs.open.is_none(), "{:?}", dialogs.open);
}

/// A script finds a layer's visible edges as FMT's anchor buttons do: in a
/// duplicate comp, with a white Fill, a binary search of `sampleImage` areas
/// 16384 px wide in one text expression; then the same for the next click.
/// Solids answer in their own pixels, shapes in the comp's (AE 26.2).
#[test]
fn a_script_measures_visible_edges_through_sample_image() {
    let Some(gpu) = gpu() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    h.state()
        .app
        .resource::<bae_ui_motion::script_services::Desktop>()
        .unwrap()
        .use_gpu(&gpu);
    run(
        &mut h,
        r#"
        function edges(layer) {
            var comp = layer.containingComp.duplicate(), copy = comp.layer(layer.index), out;
            copy.property("ADBE Effect Parade").addProperty("ADBE Fill").property("ADBE Fill-0002").setValue([1, 1, 1, 1]);
            var probe = comp.layers.addText("");
            probe.moveToEnd();
            probe.enabled = false;
            var doc = probe.property("ADBE Text Properties").property("ADBE Text Document");
            doc.expression = [
                "var L=thisComp.layer(" + copy.index + "),X0=-30000,Y0=-30000,X1=31000,Y1=31000;",
                "function hit(l,t,r,b){var x,y,x1,y1;for(y=t;y<b;y+=16384){y1=Math.min(y+16384,b);for(x=l;x<r;x+=16384){x1=Math.min(x+16384,r);if(L.sampleImage([(x+x1-1)/2,(y+y1-1)/2],[(x1-x)/2,(y1-y)/2],true,0)[0]>0){return true;}}}return false;}",
                "function edge(axis,high){var lo=axis==0?X0:Y0,hi=axis==0?X1:Y1,mid,present;while(hi-lo>1){mid=Math.floor((lo+hi)/2);present=axis==0?(high?hit(mid,Y0,hi,Y1):hit(lo,Y0,mid,Y1)):(high?hit(X0,mid,X1,hi):hit(X0,lo,X1,mid));if(present){if(high){lo=mid;}else{hi=mid;}}else{if(high){hi=mid;}else{lo=mid;}}}return high?hi:lo;}",
                "[edge(0,false),edge(1,false),edge(0,true),edge(1,true)].join(',');"
            ].join("\n");
            out = doc.valueAtTime(0, false).text;
            comp.remove();
            return out;
        }
        function check(layer, want) {
            var got = edges(layer);
            if (got !== want) throw Error(layer.name + ": " + got + ", expected " + want);
        }
        var c = app.project.items.addComp("Edges", 400, 300, 1, 2, 25);
        var solid = c.layers.addSolid([0, 0, 1], "solid", 200, 100, 1);
        solid.property("ADBE Transform Group").property("ADBE Position").setValue([120, 90]);
        solid.property("ADBE Transform Group").property("ADBE Rotate Z").setValue(30);
        var mask = solid.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), path = new Shape();
        path.vertices = [[20, 10], [150, 10], [150, 80], [20, 80]];
        path.closed = true;
        mask.property("ADBE Mask Shape").setValue(path);
        var shape = c.layers.addShape(), xf = shape.property("ADBE Transform Group");
        shape.name = "shape";
        var items = shape.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group").property("ADBE Vectors Group");
        items.addProperty("ADBE Vector Shape - Rect").property("ADBE Vector Rect Size").setValue([100, 50]);
        items.addProperty("ADBE Vector Graphic - Fill");
        items.addProperty("ADBE Vector Graphic - Stroke").property("ADBE Vector Stroke Width").setValue(10);
        xf.property("ADBE Position").setValue([40, 200]);
        xf.property("ADBE Scale").setValue([200, 100]);
        // The stroke's outline is 110 × 60: 220 × 60 around 40, 200.
        for (var click = 0; click < 2; click += 1) {
            check(solid, "20,10,150,80");
            check(shape, "-70,170,150,230");
        }
        "#,
    );
}

/// `valueAtTime(t, false)` runs the expression, and the pixels its
/// `sampleImage` reads are drawn by the app's renderer (as FMT's anchor
/// buttons measure a layer's visible bounds), as the project stands after
/// the run's edits: FMT measures in a duplicate comp it deletes after, and
/// the next duplicate takes the same path.
#[test]
fn value_at_time_runs_expressions_with_sampled_pixels() {
    let Some(gpu) = gpu() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    h.state()
        .app
        .resource::<bae_ui_motion::script_services::Desktop>()
        .unwrap()
        .use_gpu(&gpu);
    run(
        &mut h,
        r#"
        function sample(color) {
            var c = app.project.items.addComp("S", 100, 100, 1, 2, 25);
            var red = c.layers.addSolid(color, "Red", 100, 100, 1);
            var doc = c.layers.addText("x").property("ADBE Text Properties").property("ADBE Text Document");
            doc.expression = 'thisComp.layer("Red").sampleImage([50, 50], [2, 2]).map(function (v) { return Math.round(v * 100) / 100; }).join(",")';
            var got = [doc.valueAtTime(0, false).text];
            red.property("ADBE Effect Parade").addProperty("ADBE Fill").property("ADBE Fill-0002").setValue([0, 0, 1, 1]);
            got.push(doc.valueAtTime(0, false).text);
            c.remove();
            return got.join(" ");
        }
        var got = [sample([1, 0, 0]), sample([0, 1, 0])].join(" ");
        if (got !== "1,0,0,1 0,0,1,1 0,1,0,1 0,0,1,1") throw Error("sampled " + got);
        "#,
    );
}

/// `saveFrameToPng` writes the frame; a sample area reaching far past the
/// layer (FMT measures bounds with ±30000 px) reads the layer's pixels only;
/// `app.quit()` runs the app's Quit.
#[test]
fn scripts_save_frames_sample_past_the_layer_and_quit() {
    let Some(gpu) = gpu() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let desktop = h
        .state()
        .app
        .resource::<bae_ui_motion::script_services::Desktop>()
        .unwrap()
        .clone();
    desktop.use_gpu(&gpu);
    let quit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let asked = quit.clone();
    desktop.use_actions(move |inv| {
        if inv.id == bae_ui::action::ids::QUIT {
            asked.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    let png = dir.path().join("frame.png");
    run(
        &mut h,
        &format!(
            r#"
        var c = app.project.items.addComp("S", 100, 100, 1, 2, 25);
        c.layers.addSolid([1, 0, 0], "Red", 100, 100, 1);
        var doc = c.layers.addText("x").property("ADBE Text Properties").property("ADBE Text Document");
        doc.expression = 'var v = thisComp.layer("Red").sampleImage([50, 50], [30000, 30000]); v[3] > 0 && v[3] < 0.001 ? "far" : v.join(",")';
        var got = doc.valueAtTime(0, false).text;
        if (got !== "far") throw Error("sampled " + got);
        c.saveFrameToPng(0, new File({}));
        app.quit();
        "#,
            serde_json::to_string(&png).unwrap()
        ),
    );
    let (w, hgt, pixels) = bae_render::png_out::read_rgba8(&png).unwrap();
    assert_eq!((w, hgt), (100, 100));
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
    assert!(quit.load(std::sync::atomic::Ordering::Relaxed));
}

/// FMT's shape merge: `executeCommand` Copy and Paste of selected shape
/// groups inside the run (the result read at once); a shape layer's pixels
/// for `sampleImage`; `project.close(DO_NOT_SAVE_CHANGES)` closes at once, so
/// that the `app.quit()` after it, which runs after the script, asks nothing.
#[test]
fn scripts_copy_paste_groups_sample_shapes_and_close_before_quitting() {
    let Some(gpu) = gpu() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let desktop = h
        .state()
        .app
        .resource::<bae_ui_motion::script_services::Desktop>()
        .unwrap()
        .clone();
    desktop.use_gpu(&gpu);
    let posted = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = posted.clone();
    desktop.use_actions(move |inv| log.lock().unwrap().push((inv.id, inv.params)));
    run(
        &mut h,
        r#"
        var c = app.project.items.addComp("S", 200, 200, 1, 2, 25);
        var s = c.layers.addShape();
        var root = s.property("ADBE Root Vectors Group");
        var a = root.addProperty("ADBE Vector Group");
        a.property("ADBE Vectors Group").addProperty("ADBE Vector Shape - Rect");
        a.property("ADBE Vectors Group").addProperty("ADBE Vector Graphic - Fill");
        var b = root.addProperty("ADBE Vector Group");
        a.selected = true;
        app.executeCommand(app.findMenuCommandId("Copy"));
        a.selected = false;
        b.selected = true;
        app.executeCommand(app.findMenuCommandId("Paste"));
        if (root.numProperties !== 3) throw Error("groups after Paste: " + root.numProperties);
        // Shape contents paste above the selected group (AE).
        if (root.property(2).property("ADBE Vectors Group").numProperties !== 2) throw Error("pasted group is empty");
        // Selected, a group's Contents takes the pasted items inside it.
        b.selected = false;
        b.property("ADBE Vectors Group").selected = true;
        app.executeCommand(app.findMenuCommandId("Paste"));
        if (b.property("ADBE Vectors Group").numProperties !== 1) throw Error("not pasted inside the Contents");
        var doc = c.layers.addText("x").property("ADBE Text Properties").property("ADBE Text Document");
        // AE samples a shape layer in a comp-sized image, its origin at the centre.
        doc.expression = 'var l = thisComp.layer(2); l.sampleImage([100, 100], [5, 5])[3] > 0.9 && l.sampleImage([0, 0], [5, 5])[3] === 0 ? "shape" : "none"';
        var got = doc.valueAtTime(0, false);
        if (got.text !== "shape") throw Error("sampled " + got.text);
        if (got.autoKernType !== AutoKernType.METRIC_KERN) throw Error("kerning " + got.autoKernType);
        app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
        if (app.project.numItems !== 0) throw Error("not closed");
        app.quit();
        "#,
    );
    assert_eq!(
        *posted.lock().unwrap(),
        vec![(
            bae_ui::action::ids::QUIT.to_owned(),
            serde_json::Value::Null
        )]
    );
    assert!(query::comps(h.state().doc.stage()).is_empty());
    assert!(!h.state().doc.is_dirty());
}

#[test]
fn jsx_folder_settings_and_render_queue_use_application_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    run(
        &mut h,
        include_str!("../../../../crates/bae-script/tests/compat/files-settings.jsx"),
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("reports/caption.txt")).unwrap(),
        if cfg!(windows) {
            "Alpha\r\nBeta"
        } else {
            "Alpha\nBeta"
        }
    );
    run(
        &mut h,
        include_str!("../../../../crates/bae-script/tests/compat/render-queue.jsx"),
    );
    let q = h
        .state()
        .app
        .resource::<bae_ui_motion::SharedRenderQueue>()
        .unwrap()
        .lock();
    assert_eq!(q.items().len(), 1);
    assert!(!q.items()[0].render);
    drop(q);
    let comp = query::comps(h.state().stage())[0].clone();
    h.state().session().lock().open_comp(&comp);
    run(
        &mut h,
        "var id = app.findMenuCommandId('Add to Render Queue'); if (id !== 2161) throw Error('menu lookup: ' + id); app.executeCommand(2161); if (app.project.renderQueue.numItems !== 2) throw Error('menu dispatch');",
    );
    assert_eq!(
        h.state()
            .app
            .resource::<bae_ui_motion::SharedRenderQueue>()
            .unwrap()
            .lock()
            .items()
            .len(),
        2
    );
    drop(h);
    let mut reopened = desktop(dir.path());
    run(
        &mut reopened,
        "if (app.settings.getSetting('Caption tool','Last title') !== 'Beta') throw Error('settings were not saved');",
    );
}

#[test]
fn jsx_render_waits_for_all_output_modules() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    h.state_mut().app.insert_resource(gpu);
    run(
        &mut h,
        "var comp = app.project.items.addComp('Frame',32,32,1,1,1); app.project.renderQueue.items.add(comp);",
    );
    {
        let mut queue = h
            .state()
            .app
            .resource::<bae_ui_motion::SharedRenderQueue>()
            .unwrap()
            .lock();
        let id = queue.items()[0].id;
        let modules = &mut queue.item_mut(id).unwrap().outputs;
        modules[0].set_format(bae_render::ExportFormat::Png);
        modules.push(modules[0].clone());
    }
    run(
        &mut h,
        r#"
        var queue = app.project.renderQueue, item = queue.item(1);
        if (item.numOutputModules !== 2) throw Error("output count");
        item.outputModule(1).file = new File("first_####.png");
        item.outputModule(2).file = new File("second_####.png");
        // Settings without a result do not stop it, and read back as written.
        item.comment = "night"; item.logType = LogType.ERRORS_AND_SETTINGS; item.queueItemNotify = true;
        item.outputModule(2).includeSourceXMP = true;
        item.outputModule(1).postRenderAction = PostRenderAction.NONE;
        var again = queue.item(1);
        if (again.comment !== "night" || again.logType !== LogType.ERRORS_AND_SETTINGS || !again.queueItemNotify ||
            !again.outputModule(2).includeSourceXMP || again.outputModule(1).includeSourceXMP) throw Error("kept");
        queue.render();
        if (queue.rendering || !new File("second_0000.png").exists) throw Error("render incomplete");
    "#,
    );
    for name in ["first_0000.png", "second_0000.png"] {
        let image = std::fs::read(dir.path().join(name)).unwrap();
        assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}

/// The scripts that run or wait.
fn scripts(h: &Ui) -> Vec<bae_script::ScriptWindow> {
    let all = h.state().app.resource::<bae_script::ScriptWindows>();
    all.unwrap().windows()
}

/// Draws until the script the user started is `there`.
fn until_script(h: &mut Ui, what: &str, there: impl Fn(&[bae_script::ScriptWindow]) -> bool) {
    let begun = std::time::Instant::now();
    while !there(&scripts(h)) {
        assert!(begun.elapsed() < PATIENCE, "{what}: {:?}", scripts(h));
        frame(h);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn comp_names(h: &Ui) -> Vec<String> {
    let stage = h.state().doc.stage();
    let comps = query::comps(stage);
    let name = |comp| query::display_name_of(stage, comp);
    comps.iter().map(name).collect()
}

/// File ▸ Scripts: a script that takes long says that it runs, unless Show
/// Scripts Progress Dialog is off; nothing else can be used meanwhile. Esc stops
/// it, and what it did is one undo step.
#[test]
fn a_script_of_the_user_says_that_it_runs_and_escape_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let file = dir.path().join("Endless.jsx");
    let source = "var n = 0; while (true) { try { \
        if (++n < 4) app.project.items.addComp('C' + n, 64, 64, 1, 1, 24); $.sleep(20); \
        } catch (e) {} }";
    std::fs::write(&file, source).unwrap();
    for shows in [true, false] {
        let prefs = h.state().app.resource::<Arc<bae_prefs::PrefsStore>>();
        let prefs = prefs.unwrap().clone();
        let mut p = (*prefs.current()).clone();
        p.set("scripting_expressions.show_scripts_progress_dialog", shows);
        prefs.set(p).unwrap();
        let run =
            Invocation::with_params(bae_ui_motion::scripts::RUN_INSTALLED, json!({"path": file}));
        h.state_mut().dispatch(run);
        until_script(&mut h, "no script", |all| {
            all.first().is_some_and(|w| w.is_running())
        });
        settle(&mut h);
        assert_eq!(h.query_by_label("Endless.jsx").is_some(), shows);
        let title = h.query_all_by_label("Running Script").next();
        assert_eq!(title.is_some(), shows);
        assert!(bae_ui::modal_open(&h.ctx));
        key(&mut h, Modifiers::NONE, Key::Escape);
        until_script(&mut h, "it goes on", |all| all.is_empty());
        settle(&mut h);
        assert!(!bae_ui::modal_open(&h.ctx));
        assert_eq!(comp_names(&h), ["C1", "C2", "C3"]);
        let undo = Invocation::new(bae_ui::action::ids::UNDO);
        h.state_mut().dispatch(undo);
        settle(&mut h);
        assert_eq!(comp_names(&h), Vec::<String>::new());
    }
}

/// `renderQueue.render()` in a script without a time limit: it goes on when the
/// render has ended. Esc ends both, also a script that would go on.
#[test]
fn a_script_of_the_user_renders_and_escape_stops_both() {
    use bae_ui_motion::render_queue::{RenderEvent, RenderFeedback};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    h.state_mut().app.insert_resource(gpu);
    // The long render stands still after three pictures until Escape was
    // pressed (or the test failed): it keeps the GPU from nobody.
    let (escaped, hold) = std::sync::mpsc::channel::<()>();
    let hold = std::sync::Mutex::new(hold);
    let feedback = move |event| {
        if matches!(event, RenderEvent::Progress(3)) {
            let _ = hold.lock().unwrap().recv();
        }
    };
    (h.state_mut().app).insert_resource(RenderFeedback(Arc::new(feedback)));
    let mut escaped = Some(escaped);
    let queue = |h: &Ui| {
        let queue = h.state().app.resource::<bae_ui_motion::SharedRenderQueue>();
        queue.unwrap().clone()
    };
    let pictures = || {
        let files = std::fs::read_dir(dir.path()).unwrap();
        let name = |file: std::io::Result<std::fs::DirEntry>| file.unwrap().file_name();
        let frames = files.map(name).filter(|name| {
            let name = name.to_string_lossy();
            name.starts_with("frames_") && name.ends_with(".png")
        });
        frames.count()
    };
    for (seconds, after) in [(0.2, vec!["Render", "After"]), (4.0, vec!["Render"])] {
        let begin = format!(
            "var comp = app.project.items.addComp('Render', 32, 18, 1, {seconds}, 25); \
             comp.layers.addSolid([1, 0, 0], 'S', 32, 18, 1); \
             app.project.renderQueue.items.add(comp);"
        );
        run(&mut h, &begin);
        {
            let queue = queue(&h);
            let mut queue = queue.lock();
            let id = queue.items().last().unwrap().id;
            let module = &mut queue.item_mut(id).unwrap().outputs[0];
            module.set_format(bae_render::ExportFormat::Png);
        }
        let source = "var all = app.project.renderQueue, item = all.item(all.numItems); \
            item.outputModule(1).file = new File('frames_####.png'); \
            try { all.render(); } catch (e) {} \
            app.project.items.addComp('After', 64, 64, 1, 1, 24);";
        let params = json!({"source": source, "interactive": true, "by_user": true,
            "name": "Render all.jsx"});
        let run = Invocation::with_params(bae_script::RUN_SCRIPT, params);
        h.state_mut().dispatch(run);
        if seconds > 1.0 {
            until_script(&mut h, "no render", |all| {
                all.first().is_some_and(|w| {
                    w.tree["op"] == "render" && w.since.elapsed().as_millis() > 1200
                })
            });
            assert!(queue(&h).lock().is_running());
            settle(&mut h);
            assert!(h.query_by_label("Render all.jsx").is_some());
            // The Render Queue can be used.
            assert!(!bae_ui::modal_open(&h.ctx));
            let pressed = std::time::Instant::now();
            key(&mut h, Modifiers::NONE, Key::Escape);
            drop(escaped.take());
            until_script(&mut h, "the script goes on", |all| all.is_empty());
            let took = pressed.elapsed();
            println!("{} pictures, over {took:?} after Escape", pictures());
        }
        until_script(&mut h, "the script goes on", |all| all.is_empty());
        settle(&mut h);
        assert!(!queue(&h).lock().is_running());
        // Escape stopped it, it did not come to its end before.
        let (drawn, all) = (pictures(), (seconds * 25.0) as usize);
        assert_eq!(drawn == all, seconds < 1.0, "{drawn} of {all} pictures");
        assert!(drawn > 0);
        assert_eq!(comp_names(&h), after);
        let report = h.state().app.resource::<bae_script::ScriptConsole>();
        assert_eq!(report.unwrap().take().and_then(|r| r.error), None);
        for _ in 0..2 {
            let undo = Invocation::new(bae_ui::action::ids::UNDO);
            h.state_mut().dispatch(undo);
            settle(&mut h);
        }
        assert_eq!(comp_names(&h), Vec::<String>::new());
    }
}

/// A script that waits for another program on the network does not hold up the
/// UI, and its palette stays. It goes on with the answer, and what it left open
/// is closed when it ends.
#[test]
fn a_script_waits_for_the_network_beside_the_ui() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::time::{Duration, Instant};

    const ANSWER_AFTER: Duration = Duration::from_millis(1500);
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let companion = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream);
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        std::thread::sleep(ANSWER_AFTER);
        lines.get_mut().write_all("你好\n".as_bytes()).unwrap();
        // Until the script closes it.
        lines.read_to_end(&mut Vec::new()).unwrap();
        line
    });
    let source = format!(
        r#"var w = new Window("palette", "Companion");
        w.add("button", undefined, "Ask").onClick = function () {{
            var s = new Socket();
            s.timeout = 10;
            if (!s.open("{address}", "UTF-8")) throw Error(s.error);
            s.writeln("ping");
            var name = s.readln();
            app.project.items.addComp(name || s.error, 100, 100, 1, 1, 25);
            w.close();
        }};
        w.show();"#
    );
    let start = |h: &mut Ui, params| {
        h.state_mut()
            .dispatch(Invocation::with_params(bae_script::RUN_SCRIPT, params));
    };
    let windows = |h: &Ui| {
        let all = h.state().app.resource::<bae_script::ScriptWindows>();
        all.unwrap().windows()
    };
    start(&mut h, json!({"source": source, "interactive": true}));
    let palette = windows(&h).pop().expect("the palette");
    let button = palette.tree["children"][0]["id"].clone();
    let click = json!({"id": button, "kind": "onClick"});
    start(&mut h, json!({"window": palette.id, "event": click}));
    let (begun, mut slowest, mut frames) = (Instant::now(), Duration::ZERO, 0);
    while let Some(window) = windows(&h).pop() {
        assert!(begun.elapsed() < Duration::from_secs(30), "no answer");
        assert_eq!(window.tree["type"], "application");
        assert_eq!(window.behind.unwrap()["type"], "palette");
        let frame_began = Instant::now();
        frame(&mut h);
        slowest = slowest.max(frame_began.elapsed());
        frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(begun.elapsed() >= ANSWER_AFTER);
    assert!(
        frames > 5 && slowest < ANSWER_AFTER / 2,
        "{frames}: {slowest:?}"
    );
    let stage = h.state().doc.stage();
    let names: Vec<_> = query::comps(stage)
        .iter()
        .map(|comp| query::display_name_of(stage, comp))
        .collect();
    assert_eq!(names, ["你好"]);
    assert_eq!(companion.join().unwrap(), "ping\n");
}

/// `app.scheduleTask` in a script with a palette and in one without: the UI runs
/// the tasks, which call the scripts' own functions, but none while a dialog
/// is open.
#[test]
fn scheduled_tasks_call_the_functions_of_their_script() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let start = |h: &mut Ui, params| {
        h.state_mut()
            .dispatch(Invocation::with_params(bae_script::RUN_SCRIPT, params));
    };
    let names = |h: &Ui| -> Vec<String> {
        let stage = h.state().doc.stage();
        let comps = query::comps(stage);
        let name = |comp| query::display_name_of(stage, comp);
        comps.iter().map(name).collect()
    };
    let until = |h: &mut Ui, wanted: &[&str]| {
        let begun = Instant::now();
        while names(h) != wanted {
            assert!(begun.elapsed() < Duration::from_secs(20), "{:?}", names(h));
            frame(h);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let task = r#"var n = 0;
        function make() { app.project.items.addComp(NAME + (++n), 64, 64, 1, 1, 24); }
        app.scheduleTask("make()", 10, false);"#;
    let alone = task.replace("NAME", "'Alone '");
    start(&mut h, json!({"source": alone, "interactive": true}));
    until(&mut h, &["Alone 1"]);
    let palette = task.replace("NAME", "'Palette '")
        + r#"var w = new Window("palette", "T");
        w.add("button", undefined, "Ask").onClick = function () {
            app.scheduleTask("make()", 10, false);
            confirm("Go on?");
        };
        w.show();"#;
    start(&mut h, json!({"source": palette, "interactive": true}));
    until(&mut h, &["Alone 1", "Palette 1"]);

    let windows = h.state().app.resource::<bae_script::ScriptWindows>();
    let windows = windows.unwrap().clone();
    let palette = windows.windows().remove(0);
    let click = |button: &serde_json::Value| json!({"id": button["id"], "kind": "onClick"});
    let ask = click(&palette.tree["children"][0]);
    start(&mut h, json!({"window": palette.id, "event": ask}));
    let dialog = windows.windows().remove(0);
    assert_eq!(dialog.tree["type"], "dialog");
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(400) {
        frame(&mut h);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(names(&h), ["Alone 1", "Palette 1"]);
    let ok = click(&dialog.tree["children"][1]["children"][0]);
    start(&mut h, json!({"window": dialog.id, "event": ok}));
    until(&mut h, &["Alone 1", "Palette 1", "Palette 2"]);
}

/// `app.setTimeout` runs a function once, with what it closes over;
/// `app.cancelTimeout` stops it.
#[test]
fn timeouts_run_functions_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    run(
        &mut h,
        r#"(function () {
            var made = [];
            function make(name) { made.push(app.project.items.addComp(name, 64, 64, 1, 1, 24).name); }
            var late = app.setTimeout(function () { make("Cancelled"); }, 30);
            if (typeof late !== "number") throw Error("no id");
            app.setTimeout(function () {
                make("First");
                app.setTimeout(function () { make("Second after " + made.join()); });
            }, 10);
            app.cancelTimeout(late);
        })();"#,
    );
    // The script has ended; its functions run as the time comes.
    let begun = std::time::Instant::now();
    while query::comps(h.state().doc.stage()).len() < 2 {
        assert!(begun.elapsed() < std::time::Duration::from_secs(20));
        frame(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for _ in 0..20 {
        frame(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let stage = h.state().doc.stage();
    let comps = query::comps(stage);
    let names = comps.iter().map(|c| query::display_name_of(stage, c));
    assert_eq!(names.collect::<Vec<_>>(), ["First", "Second after First"]);
}

#[test]
fn jsx_import_and_save_use_the_active_document() {
    // A generated 2-by-1 opaque white RGBA PNG.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("input.png"),
        [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1,
            8, 6, 0, 0, 0, 244, 34, 127, 138, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15,
            5, 0, 35, 229, 7, 249, 138, 52, 120, 179, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ],
    )
    .unwrap();
    let mut h = desktop(dir.path());
    run(
        &mut h,
        include_str!("../../../../crates/bae-script/tests/compat/import-and-save.jsx"),
    );
    let file = dir.path().join("demo.baez");
    assert_eq!(h.state().doc.location(), Some(file.as_path()));
    let saved = bae_model::Project::open(file).unwrap();
    assert_eq!(
        query::comp_layers(&saved.stage, &query::comps(&saved.stage)[0]).len(),
        1
    );
}

/// As in AE: without "Allow Scripts to Write Files and Access Network" a
/// script reads any file, its first write fails with AE's permission error,
/// and the alert words it as AE does.
#[test]
fn jsx_writes_need_the_preference() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.txt"), "kept").unwrap();
    let mut h = desktop_with(dir.path(), false);
    let folder = serde_json::to_string(dir.path()).unwrap();
    run(
        &mut h,
        &format!(
            r#"
        var dir = new Folder({folder}), f = new File(dir.fsName + "/in.txt");
        if (!f.open("r") || f.read() !== "kept") throw Error("read");
        f.close();
        if (app.preferences.getPrefAsLong("Main Pref Section v2", "Pref_SCRIPTING_FILE_NETWORK_SECURITY") !== 0) throw Error("pref");
        var out = new File(dir.fsName + "/out.txt"), denied = "";
        if (!out.open("w")) throw Error("open");
        try {{ out.write("x"); }} catch (e) {{ denied = e.message; }}
        if (denied.indexOf("Permission denied (is Preferences > Scripting & Expressions") !== 0) throw Error(denied);
        var calls = 0;
        try {{ system.callSystem("echo hi"); }} catch (e) {{ calls++; }}
        try {{ new Folder(dir.fsName + "/sub").create(); }} catch (e) {{ calls++; }}
        if (calls !== 2) throw Error("callSystem and create");
    "#
        ),
    );
    assert!(!dir.path().join("out.txt").exists());
    assert!(!dir.path().join("sub").exists());
    h.state_mut().dispatch(Invocation::with_params(
        bae_script::RUN_SCRIPT,
        json!({"source": format!("\nvar f = new File({folder} + '/out.txt'); f.open('w');\nf.write('x');"), "interactive": true, "name": "w.jsx"}),
    ));
    settle(&mut h);
    h.state_mut()
        .dispatch(Invocation::new("motion.file.script_report"));
    settle(&mut h);
    let dialogs = h
        .state()
        .app
        .resource::<bae_ui_motion::dialogs::SharedDialogs>()
        .unwrap()
        .lock();
    let shown = format!("{:?}", dialogs.open);
    assert!(
        shown.contains("Unable to execute script at line 3. Permission denied (is Preferences"),
        "{shown}"
    );
}

/// `#include` and `$.evalFile` run other script files (relative to
/// `$.fileName`); reading them needs no preference.
#[test]
fn jsx_include_and_eval_file_run_other_scripts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.jsx"), "var fromLib = 7;").unwrap();
    std::fs::write(dir.path().join("more.jsx"), "fromLib * 2").unwrap();
    let mut h = desktop_with(dir.path(), false);
    run_with(
        &mut h,
        json!({
            "source": "#include \"lib.jsx\"\nvar n = $.evalFile(File($.fileName).parent.fsName + '/more.jsx');\nif (n !== 14 || File($.fileName).displayName !== 'main.jsx') throw Error(String(n));",
            "interactive": true,
            "file": dir.path().join("main.jsx"),
        }),
    );
}

/// As in AE, a docked panel that never calls `layout.layout()` shows its
/// controls at their bounds and leaves out those without; a number given as
/// a control's text shows as text; an iconbutton draws
/// the PNG embedded in the script, its mouseover listener runs under the
/// pointer and its click runs the callback.
#[test]
fn scriptui_panel_controls_sit_at_their_bounds_with_icons_and_hover() {
    let mut icon = Vec::new();
    let mut png = png::Encoder::new(&mut icon, 4, 4);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&[255, 0, 0, 255].repeat(16)).unwrap();
    png.finish().unwrap();
    let icon: String = icon.iter().map(|b| format!("\\x{b:02x}")).collect();
    let dir = tempfile::tempdir().unwrap();
    let dirs = bae_platform::AppDirs::under_root(dir.path());
    let folder = dirs.data.join("Scripts/ScriptUI Panels");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("Bounds.jsx"),
        format!(
            r#"(function (panel) {{
    var top = panel.add("statictext", [10, 10, 200, 30], "Top label");
    panel.add("statictext", [10, 40, 200, 60], "Lower label");
    panel.add("statictext", undefined, "Without bounds");
    panel.add("edittext", [60, 70, 120, 90], 4217);
    var b = panel.add("iconbutton", [10, 70, 42, 102], "{icon}", {{style: "toolbutton"}});
    b.addEventListener("mouseover", function () {{ top.text = "Hovered"; }});
    b.onClick = function () {{ app.project.items.addComp("From icon", 320, 180, 1, 1, 24); }};
}})(this);"#
        ),
    )
    .unwrap();
    let mut builder = AppBuilder::new();
    builder.insert_resource(dirs);
    let app = crate::assemble_modules(builder).build();
    let mut h = gui_with(Gui::with_app(app));
    let id = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.title == "Bounds.jsx")
        .unwrap()
        .id;
    assert!(h.state_mut().menu(&id));
    let wait_for = |h: &mut Ui, text: &str| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while find_texts(h, |t| t == text).is_empty() {
            assert!(std::time::Instant::now() < until, "{text} never shown");
            settle(h);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        find_texts(h, |t| t == text)[0]
    };
    let top = wait_for(&mut h, "Top label");
    let lower = wait_for(&mut h, "Lower label");
    assert_eq!((lower.min.x, lower.min.y - top.min.y), (top.min.x, 30.0));
    assert!(find_texts(&h, |t| t == "Without bounds").is_empty());
    // A number as the text shows as text, as in AE.
    wait_for(&mut h, "4217");
    // The 4×4 icon, centered in the 32×32 button.
    let center = top.min + egui::vec2(16.0, 76.0);
    let textured = |shape: &egui::Shape| match shape {
        egui::Shape::Mesh(m) => {
            m.texture_id != egui::TextureId::default() && m.calc_bounds().contains(center)
        }
        _ => false,
    };
    fn any(shape: &egui::Shape, f: &dyn Fn(&egui::Shape) -> bool) -> bool {
        match shape {
            egui::Shape::Vec(v) => v.iter().any(|s| any(s, f)),
            s => f(s),
        }
    }
    assert!(
        h.output().shapes.iter().any(|c| any(&c.shape, &textured)),
        "no icon at {center:?}"
    );
    send(&mut h, egui::Event::PointerMoved(center));
    wait_for(&mut h, "Hovered");
    click_at(&mut h, center);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !query::comps(h.state().stage())
        .iter()
        .any(|p| query::display_name_of(h.state().stage(), p) == "From icon")
    {
        assert!(
            std::time::Instant::now() < until,
            "the icon's click made no comp"
        );
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// AE's selection API reads the Timeline: `selectedProperties` of the comp
/// and of a layer, `prop.selected`, `selectedKeys`, `keySelected`;
/// `setSelectedAtKey` and `layer.selected` change the Timeline's selection;
/// `sourceRectAtTime` measures a layer; `openInViewer` opens a comp in a
/// viewer.
#[test]
fn scripts_read_the_timeline_selection_and_measure_layers() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    run(
        &mut h,
        r#"
        var c = app.project.items.addComp("Picked", 400, 300, 1, 5, 25);
        var s = c.layers.addSolid([1, 0, 0], "Red", 120, 80, 1);
        s.opacity.setValueAtTime(0, 100);
        s.opacity.setValueAtTime(1, 50);
        s.opacity.setValueAtTime(2, 0);
        app.project.items.addComp("Other", 100, 100, 1, 5, 25);
    "#,
    );
    let named = |h: &Ui, name: &str| {
        let stage = h.state().stage();
        query::comps(stage)
            .into_iter()
            .find(|p| query::display_name_of(stage, p) == name)
            .unwrap()
    };
    let comp = named(&h, "Picked");
    let layer = query::comp_layers(h.state().stage(), &comp)[0].clone();
    {
        let session = h.state().session();
        let mut s = session.lock();
        s.open_comp(&comp);
        s.selected_props = vec![(layer.clone(), "transform:opacity".into())];
        s.selected_keys = vec![bae_motion::keys::KeyRef::new(
            layer.clone(),
            "transform:opacity",
            bae_model::Time::from_seconds(1.0),
        )];
    }
    run(
        &mut h,
        r#"
        var c = app.project.activeItem, l = c.layer(1), o = l.opacity;
        var picked = c.selectedProperties;
        if (picked.length !== 1 || picked[0].name !== "Opacity" || l.selectedProperties.length !== 1)
            throw Error("selectedProperties " + picked.length);
        if (!o.selected || String(o.selectedKeys) !== "2" || !o.keySelected(2) || o.keySelected(1))
            throw Error("selectedKeys " + o.selectedKeys);
        o.setSelectedAtKey(3, true);
        o.setSelectedAtKey(2, false);
        if (String(o.selectedKeys) !== "3") throw Error("setSelectedAtKey " + o.selectedKeys);
        l.selected = true;
        c.selected = true;
        var r = l.sourceRectAtTime(0, false);
        if ([r.left, r.top, r.width, r.height].join() !== "0,0,120,80") throw Error("sourceRectAtTime " + [r.left, r.top, r.width, r.height]);
    "#,
    );
    // The Timeline shows what the script selected, for the next run (a CEP
    // panel's next evalScript).
    {
        let session = h.state().session();
        let s = session.lock();
        assert_eq!(s.selected_layers, vec![layer.clone()]);
        assert_eq!(s.selected_items, vec![comp.clone()]);
        assert_eq!(
            s.selected_keys,
            vec![bae_motion::keys::KeyRef::new(
                layer.clone(),
                "transform:opacity",
                bae_model::Time::from_seconds(2.0),
            )]
        );
    }
    run(
        &mut h,
        r#"
        if (String(app.project.activeItem.layer(1).opacity.selectedKeys) !== "3") throw Error("next run");
        if (app.project.selection.length !== 1 || app.project.selection[0] !== app.project.activeItem) throw Error("project selection");
        var viewer = null;
        for (var i = 1; i <= app.project.numItems; i++)
            if (app.project.item(i).name === "Other") viewer = app.project.item(i).openInViewer();
        if (app.project.activeItem.name !== "Other") throw Error("openInViewer");
        if (!(viewer instanceof Viewer) || app.activeViewer.type !== ViewerType.VIEWER_COMPOSITION) throw Error("viewer");
    "#,
    );
    let other = named(&h, "Other");
    assert_eq!(h.state().session().lock().active_comp, Some(other));
}

/// A script session (a CEP page's `evalScript`) shows the system's folder
/// and file dialogs, as in AE; ScriptUI windows stay unavailable there.
#[test]
fn sessions_show_the_system_file_dialogs() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop_with(dir.path(), false);
    let mut run_in_session = |source: &str| {
        let inv = Invocation::with_params(
            bae_script::RUN_SCRIPT,
            json!({ "session": "main", "source": source }),
        );
        h.state_mut().doc.run_with_output(&inv).1
    };
    let picked = run_in_session("Folder.selectDialog('Asset library').fsName");
    assert_eq!(picked["error"], serde_json::Value::Null, "{picked}");
    assert_eq!(picked["result"], json!(dir.path().to_string_lossy()));
    // The picker opens no file: File.openDialog answers null, as when cancelled.
    let opened = run_in_session("File.openDialog('Open') === null");
    assert_eq!(opened["result"], json!(true), "{opened}");
    let window = run_in_session("new Window('dialog', 'x').show()");
    assert!(
        window["error"]
            .as_str()
            .is_some_and(|e| e.contains("not available in this script session")),
        "{window}"
    );
}

/// Compare the JS values and the actual bytes separately. A reader and
/// writer that both ignore File.encoding would also pass a round trip.
#[cfg(windows)]
#[test]
fn windows_script_text_encodings_and_line_feeds() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    std::fs::write(dir.path().join("bom.txt"), "\u{feff}中文\r\n").unwrap();
    run(
        &mut h,
        r#"
        function check(value, expected) {
            if (value !== expected) throw Error(value + " != " + expected);
        }
        function save(name, encoding, feed) {
            var file = new File(name);
            file.encoding = encoding;
            if (feed) file.lineFeed = feed;
            if (!file.open("w") || !file.writeln("中文")) throw Error(file.error);
            file.close();
            var reader = new File(name);
            reader.encoding = encoding;
            if (!reader.open("r")) throw Error(reader.error);
            check(reader.readln(), "中文");
            check(reader.eof, true);
            reader.close();
        }
        check(File.fs, "Windows");
        check(new File("text").lineFeed, "Windows");
        check(File.isEncodingAvailable("GBK"), true);
        check(File.isEncodingAvailable(new File("text").encoding), true);
        save("中文 1.txt", "GBK");
        save("中文 2.txt", "UTF-8", "Unix");
        save("中文 3.txt", "UTF-8", "Macintosh");
        var f = new File("bom.txt");
        if (!f.open("r")) throw Error(f.error);
        check(f.read(), "中文\r\n");
        f.close();
        "#,
    );
    let bytes = |name: &str| std::fs::read(dir.path().join(name)).unwrap();
    assert_eq!(bytes("中文 1.txt"), b"\xd6\xd0\xce\xc4\r\n");
    assert_eq!(bytes("中文 2.txt"), "中文\n".as_bytes());
    assert_eq!(bytes("中文 3.txt"), "中文\r".as_bytes());
}

#[cfg(windows)]
#[test]
fn windows_script_native_paths_and_uris() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    run(
        &mut h,
        r#"
        function check(value, expected) {
            if (value !== expected) throw Error(value + " != " + expected);
        }
        var include = new File("模块 1.jsx");
        if (!include.open("w")) throw Error(include.error);
        include.write("21 * 2");
        include.close();
        check($.evalFile(include), 42);
        check($.evalFile(include.absoluteURI), 42);
        var f = new File("C:/a/../A B/中文.txt");
        check(f.fsName, "C:\\A B\\中文.txt");
        check(f.absoluteURI, "/c/A%20B/%E4%B8%AD%E6%96%87.txt");
        check(f.parent.fsName, "C:\\A B");
        check(new File(f.absoluteURI).fsName, f.fsName);
        check(new File("file:///C:/a%20b.txt").fsName, "C:\\a b.txt");
        check(new Folder("/c").fsName, "C:\\");
        check(new Folder("/c").parent, null);
        var share = new File("//localhost/share/图 层.txt");
        check(share.fsName, "\\\\localhost\\share\\图 层.txt");
        check(new File(share.absoluteURI).fsName, share.fsName);
        check(Folder.system.displayName, "SYSTEM32");
        check(new Folder(Folder.system + "/tools").parent.fsName, Folder.system.fsName);
        "#,
    );
}

/// `app.newProject`, `app.open` and `project.close` put another project in the
/// open one's place, and the script goes on with that (AE 26.2.1).
#[test]
fn a_script_goes_on_in_the_project_it_opens() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let told = || std::fs::read_to_string(dir.path().join("told.txt")).unwrap_or_default();
    let tell = r#"function tell(x) {
            var f = new File("told.txt"); f.open("a"); f.write(x + "|"); f.close();
        }
        function names() {
            var out = [], i;
            for (i = 1; i <= app.project.numItems; i++) out.push(app.project.item(i).name);
            return out.join(",");
        }
        "#;
    run(
        &mut h,
        &format!(
            r#"{tell}
            app.project.items.addComp("First", 100, 80, 1, 2, 25);
            app.project.save(new File("first.bae"));
            tell(app.newProject() === app.project);
            tell(names() + " " + app.project.file);
            var c = app.project.items.addComp("Second", 320, 240, 1, 2, 25);
            c.layers.addSolid([1, 0, 0], "Red", 320, 240, 1);
            tell(names().indexOf("Second") >= 0);
            app.project.save(new File("second.bae"));
            tell(app.open(new File("first.bae")) === app.project);
            tell(names() + " " + app.project.file.name + " " + app.project.dirty);
            app.project.item(1).name = "First again";
            tell(app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES));
            tell(names() + " " + app.project.file);
            app.openFast(new File("second.bae"));
            tell(app.project.file.name + " " + app.project.dirty);
            app.project.item(1).comment = "kept";
            tell(app.project.close(CloseOptions.SAVE_CHANGES));
            app.open(new File("second.bae"));
            tell(app.project.item(1).comment);
            try {{ app.open(new File("none.bae")); }} catch (e) {{ tell(e.message.indexOf("not valid") > 0); }}
            try {{ app.open("second.bae"); }} catch (e) {{ tell(e.message.indexOf("File or Folder") > 0); }}
            var broken = new File("broken.bae"); broken.open("w"); broken.write("no project"); broken.close();
            try {{ app.open(broken); tell("opened"); }} catch (e) {{ tell("refused"); }}
            tell(app.project.file.name);
            "#
        ),
    );
    assert_eq!(
        told().split('|').collect::<Vec<_>>(),
        [
            "true",
            " null",
            "true",
            "true",
            "First first.bae false",
            "true",
            " null",
            "second.bae false",
            "true",
            "kept",
            "true",
            "true",
            "refused",
            "second.bae",
            ""
        ]
    );
    assert!(h.state().dialogs.unexpected.is_empty() && h.state().dialogs.errors.is_empty());
    assert_eq!(query::comps(h.state().doc.stage()).len(), 1);
    // After Effects' projects too. (This one has a font of the Mac's: elsewhere
    // the warning opens, as soon as the computer's fonts are listed.)
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("type.do_not_warn_missing_fonts", true);
    h.state().prefs.set(prefs).unwrap();
    ae_pictures::from_ae("eyes", dir.path());
    run(
        &mut h,
        r#"app.open(new File("eyes.aep"));
        if (!app.project.numItems || app.project.item(1).name === "Second") throw Error("not opened");"#,
    );
    // Undo goes back in the project that is open now.
    run(
        &mut h,
        r#"app.newProject(); app.project.items.addComp("Third", 10, 10, 1, 1, 25);"#,
    );
    h.state_mut()
        .invoke(Invocation::new(bae_ui::action::ids::UNDO));
    settle(&mut h);
    assert!(query::comps(h.state().doc.stage()).is_empty());
}

/// An AE project with a value no AE project has a place for: where a clip that was
/// packed trimmed starts (`file:trim_start`). Returns the item.
fn with_a_value_of_ours(h: &mut Ui, dir: &Path) -> PrimPath {
    let file = ae_pictures::from_ae("t2", dir);
    h.state_mut().dialogs.open.push_back(Some(file));
    h.state_mut()
        .invoke(Invocation::new(bae_ui::action::ids::OPEN_PROJECT));
    settle(h);
    let stage = h.state().stage();
    let comp = &query::comps(stage)[0];
    let source = |l: PrimPath| stage.prim(&l)?.value("source")?.as_prim_ref().cloned();
    let mut layers = query::comp_layers(stage, comp).into_iter();
    let item = layers.find_map(source).expect("a layer with a source");
    set_start(h, &item, 1.0);
    item
}

fn set_start(h: &mut Ui, item: &PrimPath, seconds: f64) {
    let start = bae_model::Value::Time(bae_model::Time::from_seconds(seconds));
    let set = json!({"path": item, "attr": "file:trim_start", "value": start});
    let set = Invocation::with_params("attr.set", set);
    let done = h.state_mut().doc.run(&set);
    assert!(
        matches!(done, crate::document::Outcome::Changed),
        "{done:?}"
    );
}

/// Nobody is asked about a script's save: what an AE project has no place for
/// is left out, and said in the script's log and the status bar. What cannot
/// be saved is the script's error, with the reason.
#[test]
fn a_script_saves_an_ae_project_and_hears_what_is_not_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    h.state_mut().alerts = true;
    let item = with_a_value_of_ours(&mut h, dir.path());
    let save = |file: &str| format!(r#"app.project.save(new File("{file}"));"#);
    // The script's log (the app takes the report).
    let log = dir.path().join("log.txt");
    let logged = |h: &mut Ui, source: &str| {
        let _ = std::fs::remove_file(&log);
        let keep = r#"$.writeln = function (t) {
            var f = new File("log.txt"); f.encoding = "UTF-8";
            f.open("a"); f.write(t + "|"); f.close();
        };"#;
        run(h, &format!("{keep} {source}"));
        std::fs::read_to_string(&log).unwrap_or_default()
    };
    let said = logged(&mut h, &save("out.aep"));
    assert!(said.contains("file:trim_start"), "{said}");
    assert_eq!(
        h.state().doc.location(),
        Some(dir.path().join("out.aep").as_path())
    );
    assert!(!h.state().doc.is_dirty());
    let notes = h.state_mut().doc.take_save_notes();
    assert!(
        notes.len() == 1 && notes[0].contains("file:trim_start") && !notes[0].contains('\n'),
        "{notes:?}"
    );
    // Closing with the changes saved asks nothing either.
    set_start(&mut h, &item, 4.0);
    run(
        &mut h,
        "if (!app.project.close(CloseOptions.SAVE_CHANGES)) throw Error('still open');",
    );
    assert!(h.state().doc.location().is_none());
    // A .bae file has all of it.
    ae_pictures::from_ae("t2", dir.path());
    let quiet = format!(
        r#"app.open(new File("t2.aep")); {} app.project.save();"#,
        save("out.bae")
    );
    assert_eq!(logged(&mut h, &quiet), "");
    let refused = format!(
        r#"function why(f) {{ try {{ f(); return "saved"; }} catch (e) {{ return e.message; }} }}
        $.writeln(why(function () {{ {} }}));
        $.writeln(why(function () {{ {} }}));"#,
        save("nowhere/out.aep"),
        save("out.txt")
    );
    let said = logged(&mut h, &refused);
    let [no_folder, no_kind, _] = said.split('|').collect::<Vec<_>>()[..] else {
        panic!("{said}")
    };
    let failed = crate::i18n::tr("Could not save the project.");
    assert!(no_folder.starts_with(failed), "{no_folder}");
    assert!(no_kind.contains(".aep"), "{no_kind}");
    let dialogs = &h.state().dialogs;
    assert!(dialogs.unexpected.is_empty() && dialogs.errors.is_empty());
}

/// An agent's script saves after it ran; the agent's reply waits for that and
/// says what is not in the file, or why there is none.
#[test]
fn an_agent_hears_how_its_scripts_save_went() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = desktop(dir.path());
    let (send, asked) = std::sync::mpsc::channel();
    h.state()
        .app
        .resource::<bae_ui_motion::script_services::Desktop>()
        .unwrap()
        .use_actions(move |inv| send.send(inv).unwrap());
    let service = crate::agent_host::AgentService::new(Arc::new(bae_agent::AuditLog::new()));
    let mailbox = service.mailbox().clone();
    let server =
        bae_agent::BaeMcpServer::with_host(mailbox.clone(), crate::agent_host::app_options());
    // As `Shell::run_agent_calls`, and the app's actions after it.
    let call = |h: &mut Ui, source: String| {
        let server = server.clone();
        let reply =
            std::thread::spawn(move || server.call("script_run", json!({"source": source})));
        while !reply.is_finished() {
            let Gui { app, doc, .. } = h.state_mut();
            doc.with_agent_workspace(&bae_agent::Selection::default, |ws| {
                crate::agent_host::await_saves(ws, app);
                mailbox.take().into_iter().for_each(|job| job(ws));
            });
            asked.try_iter().for_each(|inv| h.state_mut().dispatch(inv));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let reply = reply.join().unwrap();
        assert!(!reply.is_error, "{reply:?}");
        let reply = reply.structured.unwrap();
        assert_eq!(reply["output"]["error"], serde_json::Value::Null, "{reply}");
        reply["saved"].clone()
    };
    let save = |file: &str| {
        let file = json!(dir.path().join(file));
        format!("app.project.save(new File({file})); 1")
    };
    let nothing = call(&mut h, "app.project.numItems".into());
    assert_eq!(nothing, serde_json::Value::Null);
    let untitled = call(&mut h, "app.project.save()".into());
    assert!(
        untitled.as_str().unwrap().contains("no file yet"),
        "{untitled}"
    );
    with_a_value_of_ours(&mut h, dir.path());
    let said = call(&mut h, save("out.aep"));
    assert!(said.as_str().unwrap().contains("file:trim_start"), "{said}");
    assert!(dir.path().join("out.aep").is_file());
    assert_eq!(call(&mut h, save("out.bae")), true);
    assert_eq!(
        h.state().doc.location(),
        Some(dir.path().join("out.bae").as_path())
    );
    // A file that carries its footage lacks what is not there any more.
    let gone = dir.path().join("gone.png");
    let mut png = png::Encoder::new(std::fs::File::create(&gone).unwrap(), 2, 2);
    png.set_color(png::ColorType::Rgba);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&[255; 16]).unwrap();
    png.finish().unwrap();
    run(
        &mut h,
        "app.project.importFile(new ImportOptions(new File('gone.png')));",
    );
    std::fs::remove_file(&gone).unwrap();
    let said = call(&mut h, save("out.baez"));
    assert!(said.as_str().unwrap().contains("gone.png"), "{said}");
    // Two saves: how both went.
    let both = call(&mut h, save("two.aep") + ";" + &save("nowhere/out.aep"));
    let both = both.as_str().unwrap();
    assert!(
        both.contains("file:trim_start") && both.contains("save failed"),
        "{both}"
    );
    let dialogs = &h.state().dialogs;
    assert!(dialogs.unexpected.is_empty() && dialogs.errors.is_empty());
}

/// Unsaved changes: the user is asked as with the menu's commands, and Cancel
/// gives the script null and the project it had.
#[test]
fn a_script_that_replaces_a_changed_project_asks() {
    for (key_, told) in [(Key::Escape, "null 1"), (Key::D, "true 0")] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = desktop(dir.path());
        h.state_mut().alerts = true;
        let source = r#"app.project.items.addComp("Mine", 100, 80, 1, 2, 25);
            var p = app.newProject();
            var f = new File("told.txt"); f.open("w");
            f.write((p === null ? "null" : p === app.project) + " " + app.project.numItems); f.close();"#;
        let args = json!({"source": source, "interactive": true});
        h.state_mut()
            .dispatch(Invocation::with_params(bae_script::RUN_SCRIPT, args));
        for _ in 0..20 {
            frame(&mut h);
        }
        assert!(h.state().workspace.current_alert().is_some(), "{key_:?}");
        assert!(!dir.path().join("told.txt").exists());
        key(&mut h, Modifiers::NONE, key_);
        for _ in 0..20 {
            frame(&mut h);
        }
        settle(&mut h);
        let text = std::fs::read_to_string(dir.path().join("told.txt")).unwrap();
        assert_eq!(text, told, "{key_:?}");
        assert!(h.state().workspace.current_alert().is_none());
    }
}
