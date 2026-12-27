//! `bae --headless`: no window. Creates the shared GPU context, then runs the
//! requested batch work. `--smoke-test N` renders N frames of the UI offscreen
//! through the same egui renderer and viewport bridge the window uses.
//! `bae --headless <project>` opens the project (`.bae` folder or `.baez` file)
//! and prints a one-line summary; with `--smoke-test N` the UI is rendered with
//! that project open. A project that cannot be opened exits with status 1.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use bae_app::App;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_gpu::{GpuContext, GpuContextDescriptor, transfer, wgpu};
use bae_platform::GlobalOptions;
use bae_platform::crash;

use crate::document::Document;
use crate::ui::{self, PlaceholderViewer, StatusInfo, UiOutput, UiRenderer, Workspace};

/// Offscreen size of the headless smoke test.
const SMOKE_SIZE: [u32; 2] = [1280, 720];
/// When set, the headless smoke test writes its last frame to this path (BMP), for
/// screenshots in PRs and CI artifacts.
const SCREENSHOT_ENV: &str = "BAE_SMOKE_SCREENSHOT";
/// `BAE_SMOKE_SIZE=<width>x<height>`: the offscreen window's size in points.
const SIZE_ENV: &str = "BAE_SMOKE_SIZE";
/// `BAE_SMOKE_SCALE=1.5`: the display scale the UI is drawn at.
const SCALE_ENV: &str = "BAE_SMOKE_SCALE";
/// `BAE_SMOKE_PANELS=<panel>@<width>x<height>[,…]`: draw these panels side by
/// side, each at its own size, instead of the workbench (screenshots of a
/// panel's layout at several widths).
const PANELS_ENV: &str = "BAE_SMOKE_PANELS";

/// Runs headless mode.
pub fn run(app: &mut App, global: &GlobalOptions) -> ExitCode {
    // A deliberate crash with an emergency save, before any GPU work (CI).
    if std::env::var_os(crate::emergency::DEBUG_PANIC).is_some() {
        let untitled = recovery_dir(app);
        return crate::emergency::debug_crash(global.open.first().map(|p| p.as_path()), untitled);
    }
    if global.smoke_test.is_some() {
        // The smoke test draws the UI: load its system fonts during GPU setup.
        bae_ui::theme::prefetch_system_ui_fonts();
    }
    crate::i18n::init_from_env();
    let desc = app
        .resource::<GpuContextDescriptor>()
        .cloned()
        .unwrap_or_default();
    let gpu = match GpuContext::new_headless(desc) {
        Ok(gpu) => gpu,
        Err(error) => {
            tracing::error!("{error}");
            eprintln!("{}: {error}", bae_platform::product().binary);
            return ExitCode::FAILURE;
        }
    };
    crash::set_context("gpu", gpu.summary());
    app.insert_resource(gpu.clone());
    if let Some(desktop) = app.resource::<bae_ui_motion::script_services::Desktop>() {
        desktop.use_gpu(&gpu);
    }

    let project = global.open.first().map(std::path::PathBuf::as_path);
    if global.open.len() > 1 {
        tracing::warn!("only the first project is opened");
    }
    if let Some(frames) = global.smoke_test {
        return smoke_test(app, &gpu, frames, project);
    }
    if let Some(path) = project {
        let mut document = Document::new(None);
        return match document.open_with_logs(path) {
            Ok(()) => {
                let stage = document.stage();
                println!(
                    "opened {}: {} sublayer(s), {} prim(s)",
                    path.display(),
                    stage.layer_stack().len(),
                    stage.sublayers().map(|l| l.len()).sum::<usize>()
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!(
                    "{}: {}",
                    bae_platform::product().binary,
                    crate::file_error::describe_open(path, &error)
                );
                ExitCode::FAILURE
            }
        };
    }
    tracing::info!("headless mode ready on {}; nothing to do", gpu.summary());
    ExitCode::SUCCESS
}

fn smoke_test(
    app: &mut App,
    gpu: &Arc<GpuContext>,
    frames: u32,
    project: Option<&std::path::Path>,
) -> ExitCode {
    match render_offscreen(app, gpu, frames, project) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::debug!("smoke test failed: {error:#}");
            eprintln!("smoke test failed: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn render_offscreen(
    app: &mut App,
    gpu: &Arc<GpuContext>,
    frames: u32,
    project: Option<&std::path::Path>,
) -> anyhow::Result<String> {
    let scale: f32 = std::env::var(SCALE_ENV)
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|s| (0.5..=4.0).contains(s))
        .unwrap_or(1.0);
    let points = std::env::var(SIZE_ENV)
        .ok()
        .and_then(|s| parse_size(&s))
        .unwrap_or(SMOKE_SIZE.map(|v| v as f32));
    let size = points.map(|v| (v * scale).round().max(1.0) as u32);
    let [width, height] = size;
    let sheet = parse_panels(&std::env::var(PANELS_ENV).unwrap_or_default());
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("bae.smoke-test"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let registry = app.resource::<Arc<ViewportTextureRegistry>>().cloned();
    let viewer = registry
        .as_deref()
        .and_then(|registry| ui::publish_placeholder_comp(gpu, registry));
    if let Some(viewer) = viewer {
        app.insert_resource(PlaceholderViewer(viewer));
    }
    let egui_ctx = egui::Context::default();
    bae_ui::theme::apply(&egui_ctx);
    // `BAE_SMOKE_SKIN=<id>`: Preferences ▸ Appearance ▸ Skin (screenshots),
    // in default preferences that are not saved.
    if let Ok(skin) = std::env::var("BAE_SMOKE_SKIN") {
        let mut prefs = bae_prefs::Preferences::default();
        prefs.set(bae_prefs::keys::SKIN, skin);
        bae_ui::settings::apply(&prefs);
        app.insert_resource(Arc::new(bae_prefs::PrefsStore::new(prefs)));
    }
    let mut renderer = UiRenderer::new(gpu, format);
    // Always the default layout: smoke tests never read or write user state.
    let mut workspace = Workspace::new(app, bae_ui::WorkbenchState::default());
    let workspaces = workspace.workspaces();
    let mut document = Document::new(app.resource::<Arc<bae_ui::history::HistoryLog>>().cloned());
    document.add_module_commands(app);
    if let Some(path) = project {
        document
            .open_with_logs(path)
            .map_err(|error| anyhow::anyhow!(crate::file_error::describe_open(path, &error)))?;
        crate::view_state::restore(app, &document);
    }
    // `BAE_SMOKE_DEMO=1`: a demo project open in the Motion workspace (screenshots).
    let demo = std::env::var_os("BAE_SMOKE_DEMO").is_some();
    if demo {
        for inv in bae_ui_motion::demo::steps() {
            if let crate::document::Outcome::Failed(e) = document.run(&inv) {
                anyhow::bail!("demo step `{}` failed: {e}", inv.id);
            }
        }
        bae_ui_motion::demo::open(app.resources(), document.stage());
    }
    let mut status = StatusInfo {
        size_px: size,
        pixels_per_point: scale,
        ..StatusInfo::default()
    };

    let pointer = std::env::var("BAE_SMOKE_POINTER").unwrap_or_default();
    let start = Instant::now();
    for frame in 0..frames {
        let frame_start = Instant::now();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::from(points),
            )),
            viewports: std::iter::once((
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(scale),
                    ..Default::default()
                },
            ))
            .collect(),
            time: Some(start.elapsed().as_secs_f64()),
            max_texture_side: Some(gpu.limits().max_texture_dimension_2d as usize),
            events: smoke_pointer(&pointer, frame),
            ..Default::default()
        };
        let mut invocations = Vec::new();
        let resources = app.resources();
        let output = egui_ctx.run_ui(input, |ui| {
            invocations = if sheet.is_empty() {
                workspace.ui(ui, &status, &document, resources)
            } else {
                workspace.panel_sheet(ui, &sheet, &document, resources)
            };
        });
        // `BAE_SMOKE_INVOKE=<action>[,<action>…][|<action>…]`: run actions after
        // the first frame (screenshots of dialogs, e.g.
        // `motion.comp.composition_settings`); each `|` group a frame later
        // (select a layer, then open its dialog).
        let group = (frame as usize).checked_sub(1);
        if let (Some(group), Some(ids)) = (group, std::env::var_os("BAE_SMOKE_INVOKE"))
            && let Some(ids) = ids.to_string_lossy().split('|').nth(group)
        {
            // `<action>{json params}` passes parameters, e.g.
            // `app.settings{"page":"appearance"}`.
            for id in split_actions(ids).into_iter().filter(|s| !s.is_empty()) {
                let (id, params) = id.split_at(id.find('{').unwrap_or(id.len()));
                invocations.push(match serde_json::from_str(params) {
                    Ok(params) => bae_ui::Invocation::with_params(id.trim(), params),
                    Err(_) => bae_ui::Invocation::new(id.trim()),
                });
            }
        }
        // Cycle through every workspace so each preset's panels get drawn.
        let invoking = std::env::var_os("BAE_SMOKE_INVOKE").is_some();
        if !demo && !invoking && frame % 10 == 9 && !workspaces.is_empty() {
            let next = &workspaces[(frame as usize / 10 + 1) % workspaces.len()].0;
            invocations.push(bae_ui::Invocation::with_params(
                bae_ui::action::ids::SWITCH_WORKSPACE,
                serde_json::json!({ "id": next }),
            ));
        }
        for inv in invocations {
            // Preferences is opened by the shell; show it here too (screenshots
            // of its pages).
            if inv.id == bae_ui::settings::ACTION {
                workspace.show_settings(inv.params.get("page").and_then(|p| p.as_str()));
                continue;
            }
            // `smoke.time{"frame":n}`: the active comp's current time at frame
            // `n` (screenshots of a given moment).
            if inv.id == "smoke.time" {
                if let Some(session) = resources.get::<bae_ui_motion::SharedSession>() {
                    let comp = session.lock().active_comp.clone();
                    if let Some(comp) = comp
                        && let Some(info) = bae_motion::query::comp_info(document.stage(), &comp)
                    {
                        let f = inv.params["frame"].as_i64().unwrap_or(0);
                        session
                            .lock()
                            .set_time(&info, info.frame_rate.frame_to_time(f));
                    }
                }
                continue;
            }
            // `smoke.select{"layers":[...],"keys":"...","items":[...]}`: the selection a
            // dialog works on (screenshots of Layer Settings and the like).
            if inv.id == "smoke.select" {
                if let Some(session) = resources.get::<bae_ui_motion::SharedSession>() {
                    let paths = |key: &str| -> Vec<bae_model::PrimPath> {
                        inv.params[key]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|p| p.as_str())
                            .filter_map(|p| bae_model::PrimPath::new(p).ok())
                            .collect()
                    };
                    let mut layers = paths("layers");
                    // Or by name, in the active comp ("names": ["Light 1"]).
                    let comp = session.lock().active_comp.clone();
                    if let (Some(names), Some(comp)) = (inv.params["names"].as_array(), comp) {
                        let stage = document.stage();
                        for layer in bae_motion::query::comp_layers(stage, &comp) {
                            let name = bae_motion::query::display_name_of(stage, &layer);
                            if names.iter().any(|n| n.as_str() == Some(name.as_str())) {
                                layers.push(layer);
                            }
                        }
                    }
                    // `"keys":"transform:position"`: that property's keyframes
                    // on the layers (the keyframe dialogs).
                    let mut keys = Vec::new();
                    if let Some(attr) = inv.params["keys"].as_str() {
                        for layer in &layers {
                            let spec = bae_motion::query::attr_spec(document.stage(), layer, attr);
                            let times = spec.iter().flat_map(|spec| spec.keyframes.keys());
                            keys.extend(times.map(|time| bae_motion::KeyRef {
                                path: layer.clone(),
                                attr: attr.to_owned(),
                                time: *time,
                            }));
                        }
                    }
                    let mut s = session.lock();
                    s.selected_layers = layers;
                    s.selected_keys = keys;
                    s.selected_items = paths("items");
                }
                continue;
            }
            let Some(rest) = workspace.handle(inv, &document, resources) else {
                continue;
            };
            // File commands as in the shell, without file dialogs: their
            // questions and errors are alerts (screenshots of them).
            if crate::files::is_file_command(&rest.id) {
                let mut none = crate::files::NoDialogs;
                let mut asking = crate::files::Asking::new(&mut none, &rest);
                let outcome = crate::files::run(&mut document, &mut asking, &rest, None);
                for alert in asking.alerts(&rest) {
                    workspace.alert(alert);
                }
                // As the shell, read at once (no worker).
                if let Some(crate::files::FileOutcome::Read(path)) = outcome {
                    let lookup = bae_ui_motion::ae_effect_lookup(resources);
                    match crate::files::read_project(&path, &lookup) {
                        Ok((opened, read)) => {
                            document.replace_read(opened, read.and_then(|(source, _)| source));
                        }
                        Err(error) => workspace.alert(crate::ui::PendingAlert::new(
                            bae_ui::dialog::Alert::ok(
                                bae_ui::dialog::AlertKind::Error,
                                crate::files::open_error(&path, &error),
                            ),
                        )),
                    }
                }
                continue;
            }
            // What no panel takes is a model command, as in the shell.
            if let crate::document::Outcome::Unknown | crate::document::Outcome::Failed(_) =
                document.run(&rest)
            {
                tracing::debug!("headless: unhandled `{}`", rest.id);
            }
        }
        if let Some(registry) = registry.as_deref() {
            renderer.sync_viewports(gpu, registry);
        }
        let background = egui_ctx.global_style().visuals.panel_fill;
        renderer.render(
            gpu,
            &egui_ctx,
            UiOutput {
                shapes: output.shapes,
                textures_delta: output.textures_delta,
                pixels_per_point: output.pixels_per_point,
            },
            &view,
            size,
            background,
        );
        gpu.poll();
        status.frames = u64::from(frame) + 1;
        let ms = frame_start.elapsed().as_secs_f32() * 1000.0;
        status.frame_ms = if frame == 0 {
            ms
        } else {
            status.frame_ms * 0.9 + ms * 0.1
        };
    }
    gpu.wait_idle()?;
    let elapsed = start.elapsed();

    let image = transfer::read_texture(gpu, &target)?;
    if let Some(path) = std::env::var_os(SCREENSHOT_ENV) {
        write_bmp(std::path::Path::new(&path), &image)?;
    }
    let first = image.pixel(0, 0).to_vec();
    let varied = (0..height)
        .step_by(7)
        .flat_map(|y| (0..width).step_by(13).map(move |x| (x, y)))
        .any(|(x, y)| image.pixel(x, y) != first.as_slice());
    anyhow::ensure!(varied, "the rendered UI is a uniform color");
    anyhow::ensure!(
        gpu.uncaptured_error_count() == 0,
        "{} wgpu validation errors",
        gpu.uncaptured_error_count()
    );
    anyhow::ensure!(!gpu.is_lost(), "the GPU device was lost");
    Ok(format!(
        "smoke test passed: {frames} frames {width}×{height} offscreen in {:.1} ms ({:.2} ms/frame) on {}",
        elapsed.as_secs_f64() * 1000.0,
        elapsed.as_secs_f64() * 1000.0 / f64::from(frames),
        gpu.summary()
    ))
}

/// Writes an RGBA8 image as an uncompressed 32-bit BMP (no image codec needed).
fn write_bmp(path: &std::path::Path, image: &transfer::ImageData) -> anyhow::Result<()> {
    let (w, h) = (image.width, image.height);
    let size = 54 + w * h * 4;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    for v in [size, 0, 54, 40] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes()); // top-down rows
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    for v in [0u32, w * h * 4, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for y in 0..h {
        for x in 0..w {
            let p = image.pixel(x, y);
            out.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    std::fs::write(path, out)?;
    Ok(())
}

/// Where an untitled project's recovery copy goes after a crash.
pub fn recovery_dir(app: &App) -> std::path::PathBuf {
    app.resource::<bae_platform::AppDirs>()
        .map(|d| d.data.join("Crash Recovery"))
        .unwrap_or_else(std::env::temp_dir)
}

/// `300x420` as a width and a height.
fn parse_size(text: &str) -> Option<[f32; 2]> {
    let (w, h) = text.trim().split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

/// [`PANELS_ENV`]'s panels with their sizes.
fn parse_panels(text: &str) -> Vec<(bae_ui::PanelId, egui::Vec2)> {
    text.split(',')
        .filter_map(|p| {
            let (id, size) = p.trim().split_once('@')?;
            Some((bae_ui::PanelId::new(id), parse_size(size)?.into()))
        })
        .collect()
}

/// `a,b{"x":1,"y":2},c` → `a`, `b{"x":1,"y":2}`, `c`: commas inside JSON
/// parameters do not split.
/// `BAE_SMOKE_POINTER=<x>,<y>[,down|up][,right][,cmd]|…`: one pointer step per
/// frame from frame 1 on (screenshots of a drag in progress, e.g. a panel tab
/// dragged over a drop zone). `right`: the other button (context menus); `cmd`
/// holds Command (macOS) / Ctrl.
fn smoke_pointer(script: &str, frame: u32) -> Vec<egui::Event> {
    let Some(step) = smoke_step(script, frame) else {
        return Vec::new();
    };
    let mut parts = step.split(',').map(str::trim);
    let (Some(Ok(x)), Some(Ok(y))) = (
        parts.next().map(str::parse::<f32>),
        parts.next().map(str::parse::<f32>),
    ) else {
        return Vec::new();
    };
    let pos = egui::pos2(x, y);
    let modifiers = if parts.clone().any(|p| p == "cmd") {
        egui::Modifiers::COMMAND
    } else {
        egui::Modifiers::NONE
    };
    let button = match parts.clone().any(|p| p == "right") {
        true => egui::PointerButton::Secondary,
        false => egui::PointerButton::Primary,
    };
    let mut events = vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::PointerMoved(pos),
    ];
    for part in parts {
        if let pressed @ ("down" | "up") = part {
            events.push(egui::Event::PointerButton {
                pos,
                button,
                pressed: pressed == "down",
                modifiers,
            });
        }
    }
    events
}

fn smoke_step(script: &str, frame: u32) -> Option<&str> {
    let index = (frame as usize).checked_sub(1)?;
    script
        .split('|')
        .nth(index)
        .filter(|s| !s.trim().is_empty())
}

fn split_actions(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}
