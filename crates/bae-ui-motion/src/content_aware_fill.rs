//! Window > Content-Aware Fill. Preview and baking both use layer-space alpha.
use crate::{
    common,
    gpu_preview::GpuPreview,
    vision_bake::{self, Jobs, Mode, Status},
};
use bae_anim::EvaluatedEffect;
use bae_gpu::{GpuContext, ViewportTextureRegistry, WarmUp};
use bae_model::{PrimPath, Time, Value};
use bae_motion::query;
use bae_ui::dialog;
use bae_ui::form;
use bae_ui::{Panel, PanelContext, PanelKind, tr};
use bae_vision::{FillMethod, FillSettings};
use std::sync::{Arc, Mutex};

struct TargetPreview {
    registry: Arc<ViewportTextureRegistry>,
    gpu: Mutex<Option<GpuPreview>>,
}
impl WarmUp for TargetPreview {
    fn name(&self) -> &str {
        "content-aware fill target"
    }
    fn waits(&self) -> bool {
        true
    }
    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        let mut preview = GpuPreview::with(gpu.clone(), self.registry.clone());
        preview.display.channel = 4;
        *self.gpu.lock().map_err(|e| e.to_string())? = Some(preview);
        Ok(())
    }
}
pub(super) fn register(app: &mut bae_app::AppBuilder) {
    if let Some(registry) = app.resource::<Arc<ViewportTextureRegistry>>().cloned() {
        let preview = Arc::new(TargetPreview {
            registry,
            gpu: Mutex::default(),
        });
        app.insert_resource(preview.clone());
        let _ = app.register_arc::<dyn WarmUp>("vision.fill_target", preview);
    }
    crate::register_panel(
        app,
        "content_aware_fill",
        PanelKind::new("Content-Aware Fill", |_| Box::<FillPanel>::default()),
    );
    bae_ui::i18n::register(&[
        ("Fills", "填充"),
        ("Object", "对象"),
        ("Surface", "表面"),
        ("Edge Blend", "边缘混合"),
        ("Subtle", "精细"),
        ("Moderate", "中等"),
        ("Strong", "强"),
        ("Select a layer to fill.", "选择要填充的图层。"),
        // AE's (dvaui) confirm button of the unused fills alert.
        ("Delete Files", "删除文件"),
        // AE's tooltips for the panel's controls.
        (
            FILL_TARGET_TIP,
            "将根据选择的“填充方法”，填充素材的透明区域。",
        ),
        (ALPHA_EXPANSION_TIP, "增大或减小要填充的区域。"),
        (
            FILL_METHOD_TIP,
            "对象: 将对象从素材中移除 \n表面: 替换对象的表面 \n边缘混合: 混合周围边缘的像素。",
        ),
        (
            RANGE_TIP,
            "指定生成的填充涂层是仅用于工作区还是用于整个合成。",
        ),
        (
            REFERENCE_TIP,
            "打开用于内容识别填充的可编辑静止图像，以便参考何时创建内容。",
        ),
        (GENERATE_TIP, "生成一个用于替换目标的图像序列。"),
        // AE: the reference frame layer and its undo step (创建参照帧).
        ("Reference Frame", "引用帧"),
        ("Delete Unused Fill Footage...", "删除未使用的填充素材..."),
        ("Delete Unused Fill Footage", "删除未使用的填充素材"),
        (
            UNUSED_FILLS,
            "已将 @0 的未使用内容识别填充素材删除。\n\n是否将这 @1 个未使用的填充文件从项目和硬盘上永久删除以释放硬盘空间？\n\n警告: 无法撤销此操作！",
        ),
    ]);
}
/// AE's question before Delete Unused Fill Footage (@0 the size, @1 the
/// number of files).
const UNUSED_FILLS: &str = "Detected @0 of unused Content-Aware Fill footage.\n\nTo reclaim the hard disk space, would you like to permanently delete @1 unused fill files from both the project and the hard drive?\n\nWARNING: This cannot be undone!";

/// Fill footage items no layer uses and the files of each.
type UnusedFills = Vec<(PrimPath, Vec<std::path::PathBuf>)>;

/// Lighting Correction's strength; AE starts with Strong.
struct Strength(usize);
impl Default for Strength {
    fn default() -> Self {
        Self(2)
    }
}
#[derive(Default)]
struct FillPanel {
    eval: common::EvalCache,
    method: usize,
    /// Lighting Correction, and its strength (Subtle, Moderate, Strong).
    light: bool,
    lighting: Strength,
    range: usize,
    message: String,
    /// Delete Unused Fill Footage asks first.
    confirm: Option<UnusedFills>,
    /// Their files go once the items have left the project.
    deleting: Option<UnusedFills>,
}

/// The unused fill footage and its files: every frame of a generated
/// sequence (its own folder).
fn unused_fills(stage: &bae_model::Stage) -> UnusedFills {
    bae_motion::fill::unused_fills(stage)
        .into_iter()
        .map(|item| {
            let file = stage
                .prim(&item)
                .and_then(|v| bae_model::asset::AssetFile::from_prim(&v))
                .map(|f| std::path::PathBuf::from(f.original));
            let files = file
                .and_then(|f| {
                    let dir = f.parent()?.to_owned();
                    let stem = |p: &std::path::Path| {
                        p.file_stem()?
                            .to_str()
                            .map(|s| s.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned())
                    };
                    let prefix = stem(&f)?;
                    let entries = std::fs::read_dir(&dir).ok()?;
                    Some(
                        entries
                            .filter_map(|e| Some(e.ok()?.path()))
                            .filter(|p| stem(p).as_deref() == Some(prefix.as_str()))
                            .collect::<Vec<_>>(),
                    )
                })
                .unwrap_or_default();
            (item, files)
        })
        .collect()
}

impl FillPanel {
    /// AE's Delete Unused Fill Footage question; Delete removes the items
    /// (one undo step) and then their files.
    fn confirm_ui(&mut self, ui: &egui::Ui, cx: &mut PanelContext<'_>) {
        use bae_ui::dialog::Outcome;
        let Some(unused) = &self.confirm else { return };
        let files: Vec<_> = unused.iter().flat_map(|(_, f)| f).collect();
        let bytes: u64 = files
            .iter()
            .filter_map(|f| std::fs::metadata(f).ok())
            .map(|m| m.len())
            .sum();
        let message = tr(UNUSED_FILLS)
            .replace("@0", &crate::project::format_bytes(bytes))
            .replace("@1", &files.len().to_string());
        let id = egui::Id::new("bae-ui-motion.delete-unused-fills");
        let title = tr("Delete Unused Fill Footage");
        let outcome = dialog::window(ui.ctx(), id, title, |ui| {
            ui.set_max_width(420.0);
            ui.label(message);
            ui.add_space(8.0);
            match dialog::buttons_labeled(ui, true, tr("Delete Files"), tr("Ignore")) {
                Outcome::None => dialog::keys(ui.ctx(), true),
                done => done,
            }
        });
        let outcome = match outcome {
            Some(outcome) => outcome,
            None if dialog::closed_by_title_bar(ui.ctx(), id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => {}
            Outcome::Cancel => self.confirm = None,
            Outcome::Ok => {
                cx.invoke_with("vision.delete_unused_fills", serde_json::json!({}));
                self.deleting = self.confirm.take();
            }
        }
    }

    /// Deletes the files of fill footage that has left the project (not when
    /// the command failed and the items are still there).
    fn delete_files(&mut self, cx: &PanelContext<'_>) {
        let Some(unused) = self.deleting.take() else {
            return;
        };
        for (item, files) in unused {
            if cx.stage.has_prim(&item) {
                continue;
            }
            for file in &files {
                let _ = std::fs::remove_file(file);
            }
            // The sequence's folder, when nothing else is in it.
            if let Some(dir) = files.first().and_then(|f| f.parent()) {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}
const FILL_TARGET_TIP: &str =
    "Transparent areas of the footage will be filled based on Fill Method selection.";
const ALPHA_EXPANSION_TIP: &str = "Increase or decrease the area to be filled.";
const FILL_METHOD_TIP: &str = "Object: Removes an object from the footage \nSurface: Replaces the surface of an object \nEdge Blend: Blends surrounding edge pixels.";
const RANGE_TIP: &str =
    "Specify whether to generate the fill layer for just the work area or the entire composition.";
const REFERENCE_TIP: &str =
    "Open an editable still image for Content-Aware Fill to refer to when creating content.";
const GENERATE_TIP: &str = "Generate an image sequence to replace the fill target.";
/// A dropdown across the panel's column.
fn choice(ui: &mut egui::Ui, id: &str, value: &mut usize, options: &[&str], width: f32) {
    let names: Vec<&str> = options.iter().map(|o| tr(o)).collect();
    bae_ui::widgets::dropdown(ui, id, value, &names, width);
}
/// The Fill Target's black box across the column (AE: 158 by 88).
fn target_area(ui: &mut egui::Ui) -> egui::Rect {
    let width = ui.available_width();
    let size = egui::vec2(width, (width * 9. / 16.).round());
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(area, 0., egui::Color32::BLACK);
    area
}
impl FillPanel {
    fn preview(
        &mut self,
        ui: &mut egui::Ui,
        cx: &PanelContext<'_>,
        layer: &PrimPath,
        comp: &query::CompInfo,
        expansion: u32,
    ) {
        let session = common::session(cx.resources);
        let time = session.lock().time(&comp.path);
        let area = target_area(ui);
        let Some(preview) = cx.resources.get::<Arc<TargetPreview>>() else {
            return;
        };
        let Ok(mut lock) = preview.gpu.try_lock() else {
            return;
        };
        let Some(gpu) = lock.as_mut() else { return };
        let eval = crate::viewer::live_evaluator(&mut self.eval, cx, &session);
        let Ok(evaluated) = eval.evaluate_comp(cx.stage, &comp.path, time) else {
            return;
        };
        let Some((mut one, _)) = crate::layer_panel::alone(&evaluated, layer, usize::MAX) else {
            return;
        };
        let source = &mut one.layers[0];
        source.masks = evaluated
            .layer(layer)
            .expect("isolated layer")
            .masks
            .clone();
        if expansion > 0 {
            source.effects.push(EvaluatedEffect {
                path: layer.child("FillTargetPreview").expect("valid path"),
                match_name: "ADBE Minimax".into(),
                enabled: true,
                children: Vec::new(),
                mask: None,
                params: [
                    ("0001", Value::Int(1)),
                    ("0002", Value::Float(f64::from(expansion))),
                    ("0003", Value::Int(6)),
                    ("0005", Value::Bool(true)),
                ]
                .into_iter()
                .map(|(id, v)| (id.to_owned(), v))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into(),
            });
        }
        let dims = egui::vec2(one.width as f32, one.height as f32);
        let scale = (area.width() / dims.x).min(area.height() / dims.y).min(1.);
        let rect = egui::Rect::from_center_size(area.center(), dims * scale);
        let res = (1. / scale.max(0.001)).floor().clamp(1., 8.) as u32;
        if let Some(img) = gpu.frame(cx.resources, cx.stage, &one, [res; 2], None, false) {
            ui.painter().image(
                egui::TextureId::User(img.handle),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
    }
}
impl Panel for FillPanel {
    fn menu(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let any = !bae_motion::fill::unused_fills(cx.stage).is_empty();
        if ui
            .add_enabled(any, egui::Button::new(tr("Delete Unused Fill Footage...")))
            .clicked()
        {
            self.confirm = Some(unused_fills(cx.stage));
            ui.close();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        self.delete_files(cx);
        self.confirm_ui(ui, cx);
        let session = common::session(cx.resources);
        let source = common::active_comp(cx.stage, &session).and_then(|comp| {
            let layer = session.lock().selected_layers.first()?.clone();
            (query::owning_comp(cx.stage, &layer) == Some(comp.path.clone()))
                .then_some((layer, comp))
        });
        let drag_id = ui
            .id()
            .with((EXPANSION, source.as_ref().map(|(layer, _)| layer)));
        let expansion = ui
            .data(|d| d.get_temp::<f64>(drag_id))
            .or_else(|| {
                let (layer, comp) = source.as_ref()?;
                let time = session.lock().time(&comp.path);
                common::current_value(
                    self.eval.get(cx.stage),
                    cx.stage,
                    layer,
                    EXPANSION,
                    query::to_key_time(cx.stage, layer, time),
                )?
                .as_f64()
            })
            .unwrap_or_default();
        form::column(ui, 164.0, |ui, width| {
            self.controls(ui, cx, width, source, expansion, drag_id);
        });
    }
}
const EXPANSION: &str = "vision:fill_expansion";
impl FillPanel {
    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        width: f32,
        source: Option<(PrimPath, query::CompInfo)>,
        mut expansion: f64,
        drag_id: egui::Id,
    ) {
        let session = common::session(cx.resources);
        form::heading(ui, tr("Fill Target")).on_hover_text(tr(FILL_TARGET_TIP));
        if let Some((layer, comp)) = &source {
            self.preview(ui, cx, layer, comp, expansion as u32);
        } else {
            let area = target_area(ui);
            ui.painter().text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                tr("Select a layer to fill."),
                bae_ui::theme::body(),
                bae_ui::widgets::DISABLED_INK,
            );
        }
        // The fill runs on whether this panel is shown or not; its layer is
        // added when it ends.
        let jobs = cx.resources.get::<Jobs>().cloned().unwrap_or_default();
        let status = source.as_ref().and_then(|(layer, _)| jobs.status(layer));
        if let Some(Status::Failed(e)) = &status {
            self.message.clone_from(e);
        }
        let running = match status {
            Some(Status::Running { done, frames }) => Some((done, frames)),
            _ => None,
        };
        dialog::enabled_ui(ui, running.is_none(), |ui| {
            dialog::enabled_ui(ui, source.is_some(), |ui| {
                // The value at the column's end, the slider under both.
                let row = ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 18.0;
                    ui.label(tr("Alpha Expansion"))
                        .on_hover_text(tr(ALPHA_EXPANSION_TIP));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            bae_ui::widgets::HotNumber::new(&mut expansion)
                                .range(0.0..=64.0)
                                .decimals(0)
                                .speed(1.0)
                                .label(tr("Alpha Expansion")),
                        )
                        .on_hover_text(tr(ALPHA_EXPANSION_TIP))
                    })
                    .inner
                });
                let (line, _) =
                    ui.allocate_exact_size(egui::vec2(width, 14.0), egui::Sense::hover());
                let slider = bae_ui::widgets::ae_slider(
                    ui,
                    line,
                    &mut expansion,
                    0.0..=64.0,
                    tr("Alpha Expansion"),
                );
                let pressed = slider.is_pointer_button_down_on();
                let response = row.inner.union(slider);
                if let Some((layer, comp)) = &source {
                    let time = session.lock().time(&comp.path);
                    let v = Value::Int(expansion.round() as i64);
                    let live = response.dragged() || pressed;
                    let was_live = ui.data(|d| d.get_temp::<f64>(drag_id)).is_some();
                    let edit = if live {
                        ui.data_mut(|d| d.insert_temp(drag_id, expansion));
                        common::Edit::Live(v)
                    } else if was_live {
                        ui.data_mut(|d| d.remove::<f64>(drag_id));
                        common::Edit::Commit(v)
                    } else if response.changed() {
                        common::Edit::Commit(v)
                    } else {
                        common::Edit::None
                    };
                    common::apply_edit(cx, &session, layer, EXPANSION, time, edit);
                    if live {
                        ui.ctx().request_repaint();
                    }
                }
            });
            form::heading(ui, tr("Fill Method")).on_hover_text(tr(FILL_METHOD_TIP));
            let methods = ["Object", "Surface", "Edge Blend"];
            choice(ui, "fill_method", &mut self.method, &methods, width);
            dialog::enabled_ui(ui, self.method == 0, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 18.0;
                    bae_ui::widgets::checkbox(ui, &mut self.light, tr("Lighting Correction"));
                });
                dialog::enabled_ui(ui, self.light, |ui| {
                    ui.horizontal(|ui| {
                        // Under the checkbox's text.
                        ui.add_space(18.0);
                        let strengths = ["Subtle", "Moderate", "Strong"];
                        choice(
                            ui,
                            "lighting",
                            &mut self.lighting.0,
                            &strengths,
                            width - 22.0,
                        );
                    });
                });
            });
            // AE's Content-Aware Fill panel words these differently from the
            // timeline's shared "Work Area"/"Entire Duration" strings.
            let zh = bae_ui::i18n::lang() == bae_ui::i18n::Lang::Zh;
            form::heading(ui, tr("Range")).on_hover_text(tr(RANGE_TIP));
            let ranges = if zh {
                ["工作区", "整体持续时间"]
            } else {
                ["Work Area", "Entire Duration"]
            };
            choice(ui, "fill_range", &mut self.range, &ranges, width);
            ui.add_space(4.0);
            let settings = FillSettings {
                method: [
                    FillMethod::Object,
                    FillMethod::Surface,
                    FillMethod::EdgeBlend,
                ][self.method],
                expansion: expansion.round() as u32,
                lighting: if self.light {
                    [0.33, 0.66, 1.][self.lighting.0]
                } else {
                    0.
                },
                whole_frame: false,
            };
            // The current frame filled, as a still layer above the target
            // that later fills follow (AE opens it in Photoshop to touch up;
            // here it is painted on in the Layer panel).
            if form::button_enabled(ui, source.is_some(), tr("Create Reference Frame"), width)
                .on_hover_text(tr(REFERENCE_TIP))
                .clicked()
                && let Some((layer, comp)) = source.clone()
            {
                let frame = comp.frame_duration();
                let time = session.lock().time(&comp.path);
                let start = Time(time.0.div_euclid(frame.0.max(1)) * frame.0);
                let timing = query::layer_timing(cx.stage, &layer);
                self.message.clear();
                let started = if timing.in_point <= start && start < timing.out_point {
                    vision_bake::start(
                        cx,
                        ui.ctx(),
                        layer.clone(),
                        Mode::Reference(layer, settings),
                        [start, start + frame],
                    )
                } else {
                    Err(tr("There are no frames to generate in this range.").to_owned())
                };
                if let Err(e) = started {
                    self.message = e;
                }
            }
            if form::button_enabled(ui, source.is_some(), tr("Generate Fill Layer"), width)
                .on_hover_text(tr(GENERATE_TIP))
                .clicked()
                && let Some((layer, comp)) = source.clone()
            {
                let timing = query::layer_timing(cx.stage, &layer);
                let range = if self.range == 0 {
                    [
                        comp.work_area.start.max(timing.in_point),
                        comp.work_area.end.min(timing.out_point),
                    ]
                } else {
                    [timing.in_point, timing.out_point]
                };
                self.message.clear();
                if let Err(e) = vision_bake::start(
                    cx,
                    ui.ctx(),
                    layer.clone(),
                    Mode::Fill(layer, settings),
                    range,
                ) {
                    self.message = e;
                }
            }
        });
        if let (Some((done, frames)), Some((layer, _))) = (running, &source) {
            ui.add(
                egui::ProgressBar::new(done as f32 / frames as f32)
                    .text(format!("{done} / {frames}")),
            );
            if form::button(ui, tr("Cancel"), width).clicked() {
                jobs.cancel(layer);
            }
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
}
