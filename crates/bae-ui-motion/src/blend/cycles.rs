//! Progressive overlay shared by the two BetterBlend layouts. The real-time
//! view stays visible until a pass for this exact scene arrives.
use super::{text, theme};
use crate::common;
use bae_anim::EvaluatedComp;
use bae_model::PrimPath;
use bae_render::{AssetFiles, Camera, cycles};
use bae_ui::PanelContext;
use egui::{Align2, Color32, FontId, Id, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::time::{Duration, Instant};

pub(super) fn select(ui: &Ui, cx: &mut PanelContext<'_>, on: bool) {
    let Some(path) = common::session(cx.resources).lock().active_comp.clone() else {
        return;
    };
    if on && cycles::program().is_none() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("cycles.install"), true));
        return;
    }
    if on != cycles::enabled(cx.stage, &path) {
        cx.invoke_with("attr.set",serde_json::json!({"path":path,"attr":"cycles:enabled","value":{"type":"bool","value":on}}));
    }
}

#[derive(Default)]
pub(crate) struct Viewport {
    client: Option<cycles::Preview>,
    texture: Option<TextureHandle>,
    status: String,
    pending: bool,
    last_change: Option<Instant>,
    last_scene: Option<(PrimPath, Camera, bae_model::Time, u64)>,
    assets: Option<AssetFiles>,
    shown: Option<std::sync::Arc<cycles::Scene>>,
}

impl Viewport {
    pub fn clear(&mut self) {
        if self.client.is_some() || self.last_scene.is_some() {
            *self = Self::default();
        }
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        area: Rect,
        blender: bool,
        enabled: bool,
    ) {
        if !blender {
            let at = pos2(area.right() - 8., area.top() + 6.);
            egui::Area::new(Id::new("cycles.shading"))
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(at)
                .show(ui.ctx(), |ui| {
                    if ui
                        .add(egui::Button::new(text("Rendered · Cycles")).selected(enabled))
                        .clicked()
                    {
                        select(ui, cx, !enabled);
                    }
                });
        }
        if enabled && !self.status.is_empty() {
            let at = if blender {
                area.left_top() + vec2(theme::TOOL_W + 10., theme::HEADER + 26.)
            } else {
                area.left_top() + vec2(8., 8.)
            };
            let painter = ui.painter_at(area);
            let line = painter.layout_no_wrap(
                self.status.clone(),
                FontId::proportional(11.),
                Color32::WHITE,
            );
            painter.rect_filled(
                Rect::from_min_size(at, line.size()).expand(4.),
                3.,
                Color32::from_black_alpha(170),
            );
            painter.galley(at, line, Color32::WHITE);
        }
        installation(ui);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        comp: &EvaluatedComp,
        camera: Camera,
        clip: &egui::Painter,
        rect: Rect,
        editing: bool,
    ) {
        let key = (comp.path.clone(), camera, comp.time, cx.stage.revision());
        let project = common::project_place(cx.resources);
        if self
            .assets
            .as_ref()
            .is_none_or(|a| a.location() != project.as_deref())
        {
            self.assets = Some(crate::import::asset_files(project.as_deref()));
            self.last_scene = None;
        }
        if self.last_scene.as_ref() != Some(&key) || editing || self.shown.is_none() {
            if self.last_scene.is_some() {
                self.last_change = Some(Instant::now());
            }
            self.last_scene = Some(key);
            self.shown = cycles::Scene::evaluate(
                cx.stage,
                comp,
                camera,
                self.assets.as_ref().unwrap(),
                false,
            );
        }
        let Some(scene) = self.shown.as_ref() else {
            self.texture = None;
            self.status.clear();
            return;
        };
        let fast = editing
            || self
                .last_change
                .is_some_and(|t| t.elapsed() < Duration::from_millis(180));
        if self.client.is_none() {
            self.client = cycles::Preview::spawn().ok();
        }
        let Some(client) = self.client.as_mut() else {
            return;
        };
        if client.request(scene.clone(), fast) {
            self.pending = true;
            self.status = format!("Cycles · {}", text("Preparing…"));
            if fast {
                self.texture = None;
            }
        }
        if let Some(result) = client.take() {
            match result {
                Ok(frame) => {
                    self.pending = !frame.done;
                    self.status = format!(
                        "Cycles · {} · {} {}",
                        frame.device,
                        frame.samples,
                        text("samples")
                    );
                    let image = egui::ColorImage::from_rgba_unmultiplied(frame.size, &frame.rgba);
                    if let Some(texture) = self.texture.as_mut() {
                        texture.set(image, TextureOptions::LINEAR);
                    } else {
                        self.texture = Some(ui.ctx().load_texture(
                            "Cycles",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                Err(error) => {
                    tracing::warn!("Cycles preview: {error}");
                    self.pending = false;
                    self.status = text("Cycles unavailable. Showing real-time view.");
                    self.texture = None;
                }
            }
        }
        if self.pending || fast {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        } else if cfg!(target_os = "macos") && self.status.contains("CPU") {
            ui.ctx().request_repaint_after(Duration::from_secs(2));
        }
        if let Some(texture) = &self.texture {
            clip.rect_filled(rect, 0., Color32::from_gray(46));
            clip.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }
}

fn installation(ui: &Ui) {
    let id = Id::new("cycles.install");
    let mut open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(id).unwrap_or_default());
    if !open {
        return;
    }
    egui::Window::new(text("Rendered · Cycles"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |ui| {
            ui.label(text(
                "Install the optional Cycles component to render this view.",
            ));
            ui.hyperlink_to(
                text("Download Cycles"),
                "https://github.com/FELIXDAD/BetterEffects/releases",
            );
        });
    ui.ctx().data_mut(|d| d.insert_temp(id, open));
}
