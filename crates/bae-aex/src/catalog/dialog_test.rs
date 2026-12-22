//! Interactive acceptance with an installed plug-in, never copied.
//! Set BAE_AEX_RUNNER, BAE_AEX_DIALOG_PLUGIN (path), BAE_AEX_DIALOG_BUTTON
//! (disk id). Choose a preset which changes both the controls and the image.

use super::*;
use crate::effect::dialog::{self, DialogAction, Request};
use bae_app::Registry;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, project::Project};
use bae_render::{AnimEvaluator, CompEvaluator, EffectParams, IRect, testing};
use serde_json::json;

#[test]
#[ignore = "opens the installed effect's preset browser"]
fn preset_round_trip() {
    let runner = crate::runner_exe().unwrap();
    let path = PathBuf::from(std::env::var_os("BAE_AEX_DIALOG_PLUGIN").unwrap());
    let button = std::env::var("BAE_AEX_DIALOG_BUTTON")
        .unwrap()
        .parse()
        .unwrap();
    let installed = Installed {
        descriptor: bae_aex_host::binary::read_plugin(&path)
            .unwrap()
            .effects
            .remove(0),
        path,
        effect: 0,
        in_ae: false,
    };
    let info = Runner::start(&runner)
        .unwrap()
        .load(&installed.path, 0)
        .unwrap();
    let registries = AppEffectRegistries {
        definitions: Arc::new(Registry::default()),
        effects: Arc::new(Registry::default()),
    };
    let dir = std::env::temp_dir().join(format!("bae-dialog-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    register(
        &registries,
        &Notices::default(),
        &runner,
        &installed,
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
    let fx = registries
        .effects
        .get(&registry_id(&info.match_name))
        .unwrap();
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
        .get(&registry_id(&info.match_name))
        .unwrap();
    assert!(dialog::registered(&def).unwrap().button(button).is_some());
    let before = read(&stage);
    let request = Request {
        effect: effect.clone(),
        time,
        action: DialogAction::Button(button),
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
