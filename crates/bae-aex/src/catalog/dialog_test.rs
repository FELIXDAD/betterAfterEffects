//! Interactive acceptance with an installed plug-in, never copied.
//! Set BAE_AEX_RUNNER, BAE_AEX_DIALOG_PLUGIN (path), BAE_AEX_DIALOG_BUTTON
//! (disk id). Choose a preset which changes both the controls and the image.
//! [`installed_plugin_answers_a_change`] opens nothing: BAE_AEX_DIALOG_CHANGE
//! is a disk id and an integer value (`5=2`).

use super::*;
use crate::effect::dialog::{self, DialogAction, Request};
use bae_app::Registry;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, project::Project};
use bae_render::{AnimEvaluator, CompEvaluator, EffectParams, IRect, testing};
use serde_json::json;

/// The installed effect of BAE_AEX_DIALOG_PLUGIN on a solid.
struct Applied {
    registries: AppEffectRegistries,
    match_name: String,
    commands: CommandRegistry,
    author: AuthorId,
    stage: Stage,
    comp: PrimPath,
    effect: PrimPath,
    dir: PathBuf,
}

fn applied() -> Applied {
    let path = PathBuf::from(std::env::var_os("BAE_AEX_DIALOG_PLUGIN").unwrap());
    let installed = Installed {
        descriptor: bae_aex_host::binary::read_plugin(&path)
            .unwrap()
            .effects
            .remove(0),
        path,
        effect: 0,
        in_ae: false,
    };
    applied_of(&crate::runner_exe().unwrap(), &installed).unwrap()
}

fn applied_of(runner: &Path, installed: &Installed) -> Result<Applied, String> {
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let info = Runner::start(runner)
        .and_then(|mut runner| runner.load(&installed.path, installed.effect))
        .map_err(|e| e.to_string())?;
    let registries = AppEffectRegistries {
        definitions: Arc::new(Registry::default()),
        effects: Arc::new(Registry::default()),
    };
    let dir = std::env::temp_dir().join(format!("bae-dialog-{}-{number}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    register(
        &registries,
        &Notices::default(),
        runner,
        installed,
        &info,
        &Arc::new(crate::learned::Learned::load(dir.join("learned.json"))),
    )
    .unwrap();
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    bae_motion::effect::register_effect_commands(&mut reg, registries.definitions.clone());
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = Stage::new();
    let mut run = |id: &str, params| reg.execute(&mut stage, &author, id, params).unwrap().output;
    let comp = run("comp.create", json!({"width":320,"height":180}));
    let layer = run(
        "layer.create",
        json!({"comp":comp["path"],"kind":"solid","size":[320,180]}),
    );
    let layer = PrimPath::new(layer["path"].as_str().unwrap()).unwrap();
    let out = run(
        "effect.apply",
        json!({"layers":[layer],"match_name":info.match_name}),
    );
    let effect = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    Ok(Applied {
        registries,
        match_name: info.match_name,
        commands: reg,
        author,
        stage,
        comp,
        effect,
        dir,
    })
}

/// Every installed effect with an interface of its own draws its controls and
/// its handles, and hears of the pointer. No clicks: a window may open. What
/// went wrong is printed, and how many there are; `BAE_AEX_EVERY` leaves out
/// the files whose path does not contain it.
#[test]
#[ignore = "loads every installed effect"]
fn every_installed_plugin_draws() {
    use crate::effect::drawn::{self, Modifiers, Over, UiEvent, UiEventKind};
    let name = format!("bae-aex-runner{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().unwrap();
    let built = exe.ancestors().map(|dir| dir.join(&name));
    let runner = built.into_iter().find(|p| p.is_file());
    let runner = runner.or_else(crate::runner_exe).unwrap();
    let only = std::env::var("BAE_AEX_EVERY").unwrap_or_default();
    let mut all = bae_aex_host::scan::scan(&bae_aex_host::scan::ae_folders()).effects;
    all.retain(|i| i.path.to_string_lossy().contains(&only));
    let one = |installed: &Installed| -> Result<Option<usize>, String> {
        let a = applied_of(&runner, installed)?;
        let fx = a.registries.effects.get(&registry_id(&a.match_name));
        let def = fx.ok_or("not registered")?.def().clone();
        let plugin = dialog::registered(&def).ok_or("not a plug-in's")?;
        let over = Over {
            window: drawn::Window::Comp,
            to_comp: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            middle: [160.0, 90.0],
            to_frame: [2.0, 0.0, 0.0, 2.0, 0.0, 0.0],
        };
        let controls = def.params.iter().filter_map(|p| {
            let [_, height] = plugin.own_control(p.id)?;
            Some((p.id, None, [280, height as i32]))
        });
        let handles = plugin
            .may_draw_handles()
            .then_some((drawn::HANDLES, Some(over), [640, 360]));
        let mut most = None;
        for (param, over, [width, height]) in controls.chain(handles) {
            use UiEventKind::{Draw, Hover};
            for (kind, point) in [(Draw, [0, 0]), (Hover, [320, 180]), (Hover, [40, 30])] {
                let event = UiEvent {
                    param,
                    panel: u64::from(over.is_some()),
                    over,
                    kind,
                    frame: [0, 0, width, height],
                    scale: 2.0,
                    interface: drawn::Interface::DARK,
                    point,
                    clicks: 0,
                    modifiers: Modifiers::default(),
                };
                let request = Request {
                    effect: a.effect.clone(),
                    time: Time::ZERO,
                    action: DialogAction::Event(event),
                    step: None,
                };
                let stage = a.stage.reading_copy();
                let no_pixels = || unreachable!();
                let mut changes = dialog::run(&stage, request, 0, |_| {}, no_pixels, None)?;
                let (.., ui) = changes.take_ui().ok_or("no answer")?;
                most = most.max(Some(ui.drawing.len()));
            }
        }
        let _ = std::fs::remove_dir_all(a.dir);
        Ok(most)
    };
    let (next, results) = (Mutex::new(all.iter()), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(installed) = { next.lock().next() } {
                    let began = std::time::Instant::now();
                    let result = one(installed);
                    results.lock().push((installed, result, began.elapsed()));
                }
            });
        }
    });
    let results = results.into_inner();
    let (mut draws, mut nothing, mut without) = (Vec::new(), Vec::new(), Vec::new());
    println!("--> {} effects", results.len());
    for (installed, result, took) in &results {
        let name = installed.descriptor.match_name.as_str();
        if took.as_secs() >= 10 {
            println!("--> {name}: took {took:?}");
        }
        match result {
            Err(e) => println!("--> {name}: {e}"),
            Ok(None) => without.push(name),
            Ok(Some(0)) => nothing.push(name),
            Ok(Some(_)) => draws.push(name),
        }
    }
    for (what, mut names) in [
        ("draws", draws),
        ("draws nothing", nothing),
        ("has no interface of its own", without),
    ] {
        names.sort_unstable();
        println!("--> {what}: {}", names.len());
        for names in names.chunks(10) {
            println!("--> {what}: {}", names.join(", "));
        }
    }
}

/// The plug-in hears that a parameter changed, and says what else changes and
/// what it shows; asked again, it says so sooner.
#[test]
#[ignore = "asks the installed effect"]
fn installed_plugin_answers_a_change() {
    let mut a = applied();
    let change = std::env::var("BAE_AEX_DIALOG_CHANGE").unwrap();
    let (id, value) = change.split_once('=').unwrap();
    let attr = bae_model::effect::param_attr(id.parse().unwrap());
    let value = bae_model::Value::Int(value.parse().unwrap());
    let shown = |a: &mut Applied, what: &str, questions: Vec<(PrimPath, DialogAction)>| {
        for (effect, action) in questions {
            let began = std::time::Instant::now();
            let request = Request {
                effect,
                time: Time::ZERO,
                action,
                step: None,
            };
            let stage = a.stage.snapshot_reader()().unwrap();
            let changes = dialog::run(&stage, request, 0, |_| {}, || unreachable!(), None);
            let answer = changes.unwrap().prepare(&a.stage).unwrap();
            println!("{what}: {action:?} in {:?}", began.elapsed());
            for edit in &answer.edits {
                let (attr, value) = (&edit["attr"], &edit["value"]);
                match attr.as_str() {
                    Some(bae_model::effect::AEX_CONTROLS_ATTR) => {}
                    _ => println!("  {attr} = {value}"),
                }
            }
            if !answer.edits.is_empty() {
                let edits = json!({"edits":answer.edits});
                a.commands
                    .execute(&mut a.stage, &a.author, "attr.set_many", edits)
                    .unwrap();
            }
            for (id, ui) in dialog::controls(&a.stage, &a.effect) {
                println!(
                    "  {id} {} hidden {} disabled {}",
                    ui.name, ui.hidden, ui.disabled
                );
            }
        }
    };
    let update = (a.effect.clone(), DialogAction::Update);
    shown(&mut a, "applied", vec![update]);
    for value in [value.clone(), bae_model::Value::Int(1), value] {
        let before = dialog::before(&a.stage);
        let set = json!({"path":a.effect,"attr":attr,"value":value});
        a.commands
            .execute(&mut a.stage, &a.author, "attr.set", set)
            .unwrap();
        let questions = dialog::questions(&a.stage, before, true);
        shown(&mut a, "changed", questions);
    }
    std::fs::remove_dir_all(a.dir).unwrap();
}

/// The controls and the handles the plug-in draws itself: each as it draws it first, then after
/// each step of `BAE_AEX_OWN_STEPS` ("c10,20 d30,20 l30,20": a click, a drag, its
/// end; "2…": a double-click), as `BAE_AEX_OWN_OUT`-parameter-step.json. A
/// colour it asks for is red. `BAE_AEX_OWN_OVER` (JSON): how the panel shows the layer.
#[test]
#[ignore = "asks the installed effect"]
fn installed_plugin_draws_its_controls() {
    use crate::effect::drawn::{self, Modifiers, UiEvent, UiEventKind};
    let mut a = applied();
    let fx = a
        .registries
        .effects
        .get(&registry_id(&a.match_name))
        .unwrap();
    let def = fx.def().clone();
    let plugin = dialog::registered(&def).unwrap();
    let out = std::env::var("BAE_AEX_OWN_OUT").unwrap();
    let steps = std::env::var("BAE_AEX_OWN_STEPS").unwrap_or_default();
    std::thread::spawn(|| {
        loop {
            if let Some((_, title, from)) = drawn::picking() {
                println!("  picks a colour: {title} from {from:?}");
                drawn::picked(Some([1.0, 0.0, 0.0, 1.0]));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    });
    // Then its handles over the picture: a composition of 320 by 180 at 200 %.
    let over = drawn::Over {
        window: drawn::Window::Comp,
        to_comp: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        middle: [160.0, 90.0],
        to_frame: [2.0, 0.0, 0.0, 2.0, 0.0, 0.0],
    };
    let over = match std::env::var("BAE_AEX_OWN_OVER") {
        Ok(other) => serde_json::from_str(&other).unwrap(),
        Err(_) => over,
    };
    let mut handles = def.params[0].clone();
    handles.id = drawn::HANDLES;
    handles.name = "(handles)".into();
    for param in def.params.iter().chain([&handles]) {
        let over = (param.id == drawn::HANDLES).then_some(over);
        let size = match over {
            Some(_) => Some([640.0, 360.0]),
            None => plugin.own_control(param.id),
        };
        let Some([width, height]) = size else {
            continue;
        };
        let wide = if over.is_some() { 640 } else { 280 };
        println!("{} {:?}: {width} x {height}", param.id, param.name);
        let place = std::env::var("BAE_AEX_OWN_PLACE").unwrap_or_default();
        let place = place.split_once(',').unwrap_or(("0", "0"));
        let (left, top): (i32, i32) = (place.0.parse().unwrap(), place.1.parse().unwrap());
        let draw = (UiEventKind::Draw, [0, 0], 0);
        let mut moved = [0.0; 2];
        let steps = steps.split_whitespace().map(|step| {
            let (kind, at) = step.split_at(1);
            let (x, y) = at.split_once(',').unwrap();
            let at = [x.parse().unwrap(), y.parse().unwrap()];
            match kind {
                "c" => (UiEventKind::Click, at, 1),
                "2" => (UiEventKind::Click, at, 2),
                "h" => (UiEventKind::Hover, at, 0),
                // The layer is somewhere else, by so much.
                "m" => (UiEventKind::Draw, at, 0),
                "d" => (UiEventKind::Drag { last: false }, at, 1),
                _ => (UiEventKind::Drag { last: true }, at, 1),
            }
        });
        for (n, (kind, point, clicks)) in [draw, draw].into_iter().chain(steps).enumerate() {
            let over = over.map(|mut over| {
                if kind == UiEventKind::Draw {
                    moved = point.map(f64::from);
                }
                over.to_comp[2][0] += moved[0];
                over.to_comp[2][1] += moved[1];
                over
            });
            let event = UiEvent {
                param: param.id,
                panel: u64::from(over.is_some()),
                over,
                kind,
                frame: [left, top, left + wide, top + height as i32],
                scale: 2.0,
                interface: drawn::Interface::DARK,
                point,
                clicks,
                modifiers: Modifiers::default(),
            };
            let request = Request {
                effect: a.effect.clone(),
                time: Time::ZERO,
                action: DialogAction::Event(event),
                step: None,
            };
            let began = std::time::Instant::now();
            let changes = dialog::run(
                &a.stage.reading_copy(),
                request,
                0,
                |_| {},
                || unreachable!(),
                None,
            );
            let mut changes = match changes {
                Ok(changes) => changes,
                Err(e) => {
                    println!("  {n} {kind:?}: {e}");
                    break;
                }
            };
            let (.., ui) = changes.take_ui().unwrap();
            println!(
                "  {n} {kind:?} {point:?} in {:?}: {} drawn, drag {}, window {}, on {}",
                began.elapsed(),
                ui.drawing.len(),
                ui.drag,
                ui.window,
                ui.on
            );
            let file = format!("{out}-{}-{n}.json", param.id);
            std::fs::write(file, serde_json::to_vec(&ui.drawing).unwrap()).unwrap();
            let edits = changes.prepare(&a.stage).unwrap().edits;
            for edit in &edits {
                let value = edit["value"].to_string();
                println!("    {} = {:.90}", edit["attr"], value);
            }
            if !edits.is_empty() {
                a.commands
                    .execute(
                        &mut a.stage,
                        &a.author,
                        "attr.set_many",
                        json!({"edits":edits}),
                    )
                    .unwrap();
            }
        }
    }
    std::fs::remove_dir_all(a.dir).unwrap();
}

#[test]
#[ignore = "opens the installed effect's preset browser"]
fn preset_round_trip() {
    let button = std::env::var("BAE_AEX_DIALOG_BUTTON")
        .unwrap()
        .parse()
        .unwrap();
    let Applied {
        registries,
        match_name,
        commands: reg,
        author,
        mut stage,
        comp,
        effect,
        dir,
    } = applied();
    let fx = registries.effects.get(&registry_id(&match_name)).unwrap();
    let gpu = bae_gpu::testing::shared_context().unwrap();
    let roi = IRect::from_size(320, 180);
    let pixels: Vec<_> = (0..320 * 180)
        .map(|n| {
            [
                (n % 320) as f32 / 320.,
                (n / 320) as f32 / 180.,
                (n % 23) as f32 / 23.,
                1.,
            ]
        })
        .collect();
    let input = testing::upload(&gpu, roi, 1., &pixels).unwrap();
    let time = Time::from_flicks(Time::FLICKS_PER_SECOND / 2);
    let read = |stage: &Stage| {
        let scene = AnimEvaluator::new(None)
            .evaluate(stage, &comp, time)
            .unwrap();
        let instance = &scene.layers[0].effects[0];
        let mut params = EffectParams::new(instance);
        params.layer_bounds = roi;
        params.time = time;
        params.comp_time = time;
        params.layer_out = scene.layers[0].out_point;
        params.frame_rate = scene.frame_rate;
        let image = testing::render_effect(&gpu, &*fx, &params, &input, roi).unwrap();
        let mut values = instance.params.clone();
        values.sort_by_key(|p| p.0);
        (
            testing::read_pixels(&gpu, &image).unwrap(),
            values,
            dialog::controls(stage, &effect),
        )
    };
    let def = registries
        .definitions
        .get(&registry_id(&match_name))
        .unwrap();
    assert!(dialog::registered(&def).unwrap().button(button).is_some());
    let before = read(&stage);
    let request = Request {
        effect: effect.clone(),
        time,
        action: DialogAction::Button(button),
        step: None,
    };
    let changes = dialog::run(
        &stage.snapshot_reader()().unwrap(),
        request,
        0,
        |_| {},
        || bae_render::Renderer::new(gpu.clone()),
        None,
    )
    .unwrap()
    .prepare(&stage)
    .unwrap();
    assert!(changes.conflict.is_none());
    println!("{} edits", changes.edits.len());
    reg.execute(
        &mut stage,
        &author,
        "attr.set_many",
        json!({"edits":changes.edits}),
    )
    .unwrap();
    let after = read(&stage);
    let changed = before
        .0
        .iter()
        .zip(&after.0)
        .filter(|(a, b)| a != b)
        .count();
    println!(
        "{changed} changed pixels, {} control overrides",
        after.2.len()
    );
    assert!(changed > 0 && before.1 != after.1 && before.2 != after.2);
    stage.undo(&author).unwrap();
    assert!(
        read(&stage) == before,
        "one undo must restore values, UI and pixels"
    );
    stage.redo(&author).unwrap();
    let file = dir.join("dialog.bae");
    Project::from_stage(stage).save_as(&file).unwrap();
    let reopened = Project::open(&file).unwrap();
    assert!(
        read(&reopened.stage) == after,
        "reopened values, UI and pixels"
    );
    let mut stage = reopened.stage;
    reg.execute(
        &mut stage,
        &author,
        "effect.reset",
        json!({"effects":[effect],"time":time}),
    )
    .unwrap();
    assert!(dialog::controls(&stage, &effect).is_empty());
    stage.undo(&author).unwrap();
    assert!(
        read(&stage) == after,
        "undoing reset must restore the preset"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
