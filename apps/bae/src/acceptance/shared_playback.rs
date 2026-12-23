//! Full offscreen GUI with an independent 60 Hz editor on the same project.
//! Run with profile-sync and the delayed-folder
//! environment of document::sync_perf. The UI test owns no native windows.
use super::*;
use crate::ui::{UiOutput, UiRenderer};
use bae_gpu::{viewport::ViewportTextureRegistry, wgpu};
use bae_ui::Node;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_nanos(16_666_667);
fn cmd(d: &mut Document, id: &str, args: Json) -> Json {
    let (status, out) = d.run_with_output(&Invocation::with_params(id, args));
    assert!(
        matches!(status, Outcome::Changed | Outcome::Unchanged),
        "{id} {status:?}"
    );
    out
}

fn setup(gui: &mut Gui) -> (PrimPath, Vec<PrimPath>) {
    let mut state = gui.workspace.state();
    let active = state.active.clone().unwrap();
    let layout = state.current.get_mut(&active).unwrap();
    layout.root = Node::column(vec![
        (
            630.,
            Node::row(vec![
                (
                    350.,
                    Node::column(vec![
                        (300., Node::tabs(&["effect_controls"])),
                        (330., Node::tabs(&["properties"])),
                    ]),
                ),
                (840., Node::tabs(&["composition"])),
                (
                    410.,
                    Node::column(vec![
                        (210., Node::tabs(&["collaborators"])),
                        (420., Node::tabs(&["activity_log"])),
                    ]),
                ),
            ]),
        ),
        (370., Node::tabs(&["timeline"])),
    ]);
    gui.workspace = Workspace::new(&mut gui.app, state);
    let d = &mut gui.doc;
    let comp = cmd(
        d,
        "comp.create",
        json!({"name":"Film","width":640,"height":360,"fps":60}),
    )["path"]
        .clone();
    let layers:Vec<_>=(0..300).map(|i|json!({"name":format!("L{i}"),"comp":comp,"kind":"solid","size":[24,24],"position":[(i*59%620) as f64,(i*43%340) as f64]})).collect();
    let layers: Vec<PrimPath> = serde_json::from_value(
        cmd(d, "layer.create_many", json!({"layers":layers}))["paths"].clone(),
    )
    .unwrap();
    cmd(
        d,
        "effect.apply",
        json!({"layers":[layers[299]],"match_name":"ADBE Gaussian Blur 2"}),
    );
    for p in layers.iter().step_by(5) {
        cmd(
            d,
            "attr.set_expression",
            json!({"path":p,"attr":"transform:opacity","source":"50 + 20 * Math.sin(time)"}),
        );
    }
    cmd(
        d,
        "attr.set",
        json!({"path":layers[297],"attr":"enabled","value":{"type":"bool","value":false}}),
    );
    let other = cmd(
        d,
        "comp.create",
        json!({"name":"Other","width":640,"height":360,"fps":60}),
    )["path"]
        .clone();
    let separate = cmd(
        d,
        "layer.create",
        json!({"name":"OtherLayer","comp":other,"kind":"solid"}),
    )["path"]
        .clone();
    let comp: PrimPath = serde_json::from_value(comp).unwrap();
    let session = gui.session();
    let mut s = session.lock();
    s.open_comp(&comp);
    s.selected_layers = vec![layers[299].clone()];
    (
        comp,
        vec![
            layers[299].clone(),
            layers[298].clone(),
            layers[297].clone(),
            serde_json::from_value(separate).unwrap(),
        ],
    )
}
fn editor(file: &Path, comp: PrimPath, paths: Vec<PrimPath>, phase: Arc<AtomicUsize>) {
    let mut peer = Document::new(None);
    peer.open(file).unwrap();
    peer.share(bae_sync::ClientId::new("other").unwrap(), Arc::new(|| {}))
        .unwrap();
    let mut i = 0;
    let mut next = Instant::now();
    loop {
        let p = phase.load(Ordering::Relaxed);
        if p == 6 {
            break;
        }
        if p >= 2 {
            cmd(
                &mut peer,
                "attr.set",
                json!({"path":paths[p-2],"attr":"transform:rotation","value":{"type":"float","value":i as f64},"undo_group":p}),
            );
        }
        if p >= 1 {
            let link = peer.sharing_mut().unwrap().connection_mut().unwrap();
            let mut state = link.local_presence().cloned().unwrap_or_default();
            state.pointer = Some(bae_sync::PointerPos {
                comp: Some(comp.clone()),
                at: Some([(i * 3 % 640) as f64, 165.]),
                ..Default::default()
            });
            link.set_presence(state);
        }
        peer.pump_sync();
        i += 1;
        next += STEP;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    peer.stop_sharing();
}
fn publish(gui: &Gui) {
    let link = gui.doc.sharing().unwrap().connection().unwrap();
    let peers = link.presence();
    let versions = gui.doc.versions().lock();
    if let Some(p) = gui.app.resource::<bae_ui::pointers::Pointers>() {
        p.set(
            "collaborators",
            crate::collab::pointers_of(&peers, &versions.line),
        );
    }
    if let Some(c) = gui.app.resource::<bae_ui::presence::Collaborators>() {
        c.set(
            peers
                .into_iter()
                .map(|peer| crate::collab::collaborator(peer, &versions.line, &versions.history))
                .collect(),
        );
    }
}
fn report(name: &str, mut data: Vec<f64>) {
    data.sort_by(f64::total_cmp);
    if !data.is_empty() {
        eprintln!(
            "PANEL {name} {} {:.3} {:.3} {:.3} {}",
            data.len(),
            data[data.len() / 2],
            data[(data.len() * 95).div_ceil(100) - 1],
            data.last().unwrap(),
            data.iter().filter(|x| **x > 16.667).count()
        );
    }
}
fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

#[test]
#[ignore = "requires GPU, delayed-folder and panel profiling features"]
fn shared_playback_panels() {
    let mut gui = Gui::new();
    let gpu = gpu().expect("offscreen GPU");
    gui.app.insert_resource(gpu.clone());
    let registry = Arc::new(ViewportTextureRegistry::new());
    gui.app.insert_resource(registry.clone());
    let (tx, rx) = mpsc::channel::<(String, Duration)>();
    gui.app.insert_resource(tx);
    let (comp, paths) = setup(&mut gui);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Work.bae");
    gui.doc.save_as(&file).unwrap();
    gui.doc
        .share(bae_sync::ClientId::new("viewer").unwrap(), Arc::new(|| {}))
        .unwrap();
    let phase = Arc::new(AtomicUsize::new(0));
    let peer = std::thread::spawn({
        let (phase, comp) = (phase.clone(), comp.clone());
        move || editor(&file, comp, paths, phase)
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = [1600, 1000];
    let target = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("shared playback"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let ctx = egui::Context::default();
    bae_ui::theme::apply(&ctx);
    let mut renderer = UiRenderer::new(&gpu, format);
    let mut status = StatusInfo {
        size_px: size,
        pixels_per_point: 1.,
        ..Default::default()
    };
    let base = Instant::now();
    let info = bae_motion::query::comp_info(gui.doc.stage(), &comp).unwrap();
    gui.session().lock().play(&info);
    let mut samples: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (p, name) in ["warm", "pointer", "selected", "visible", "hidden", "other"]
        .iter()
        .enumerate()
    {
        phase.store(p, Ordering::Relaxed);
        let start = Instant::now();
        let mut count = 0;
        let mut presented = 0;
        while count < 60 || start.elapsed() < Duration::from_secs(if p < 2 { 5 } else { 10 }) {
            let tick = Instant::now();
            let old_time = gui.now();
            let got = gui.doc.pump_sync().unwrap().outcome;
            if got.presence_changed || got.status_changed {
                publish(&gui);
            }
            let mut parts = BTreeMap::new();
            parts.insert("sync".to_owned(), ms(tick));
            let t = Instant::now();
            gui.doc.tick_versions(t);
            gui.doc.prepare_versions();
            let queue = gui.app.resource::<bae_ui_motion::SharedRenderQueue>();
            gui.autosave.tick(t, &gui.prefs.current(), &gui.doc, queue);
            parts.insert("timers".into(), ms(t));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600., 1000.))),
                time: Some(base.elapsed().as_secs_f64()),
                max_texture_side: Some(gpu.limits().max_texture_dimension_2d as usize),
                ..Default::default()
            };
            let t = Instant::now();
            let mut inv = vec![];
            let out = ctx.run_ui(input, |ui| {
                inv = gui.workspace.ui(ui, &status, &gui.doc, gui.app.resources())
            });
            for i in inv {
                gui.dispatch(i);
            }
            let ui_time = ms(t);
            for (panel, duration) in rx.try_iter() {
                *parts.entry(panel).or_default() += duration.as_secs_f64() * 1000.;
            }
            parts.insert("ui".into(), ui_time);
            let t = Instant::now();
            renderer.sync_viewports(&gpu, &registry);
            renderer.render(
                &gpu,
                &ctx,
                UiOutput {
                    shapes: out.shapes,
                    textures_delta: out.textures_delta,
                    pixels_per_point: out.pixels_per_point,
                },
                &view,
                size,
                ctx.global_style().visuals.panel_fill,
            );
            gpu.poll();
            gui.session().lock().frame_presented(Instant::now());
            parts.insert("submit".into(), ms(t));
            parts.insert("total".into(), ms(tick));
            let kind = if !got.events.is_empty() {
                "arrival"
            } else if got.presence_changed {
                "cursor"
            } else {
                "regular"
            };
            if (count > 10 && start.elapsed() > Duration::from_millis(900)) || kind == "arrival" {
                for (part, cost) in parts {
                    samples
                        .entry(format!("{name}/{part}"))
                        .or_default()
                        .push(cost);
                    samples
                        .entry(format!("{kind}/{part}"))
                        .or_default()
                        .push(cost);
                }
            }
            if gui.now() != old_time {
                presented += 1;
            }
            count += 1;
            status.frames += 1;
            std::thread::sleep(STEP.saturating_sub(tick.elapsed()));
        }
        eprintln!(
            "PHASE {name} {count} advanced={presented} play={} time={:.2}",
            gui.is_playing(),
            gui.session().lock().time(&comp).as_seconds()
        );
    }
    phase.store(6, Ordering::Relaxed);
    peer.join().unwrap();
    gpu.wait_idle().unwrap();
    assert!(samples.contains_key("selected/timeline"));
    for (key, s) in samples {
        report(&key, s);
    }
    let prefs = gui.prefs.current();
    let mut auto = Vec::new();
    let mut snapshots = Vec::new();
    for i in 0..4 {
        cmd(
            &mut gui.doc,
            "attr.set",
            json!({"path":comp,"attr":"name","value":{"type":"string","value":format!("Film {i}")}}),
        );
        let t = Instant::now();
        let due = gui.autosave.deadline(&prefs).unwrap();
        let made = gui
            .autosave
            .tick(due, &prefs, &gui.doc, None)
            .transpose()
            .unwrap()
            .is_some();
        if made {
            auto.push(ms(t));
        }
        let now = Instant::now() + Duration::from_secs(601 * (i + 1));
        let t = Instant::now();
        gui.doc.tick_versions(now);
        snapshots.push(ms(t));
    }
    eprintln!(
        "TIMERS {:?} {}",
        prefs.auto_save_minutes(),
        bae_ui_collab::DEFAULT_INTERVAL_MINUTES
    );
    report("save", auto);
    report("version", snapshots);
    gui.doc.stop_sharing();
}
