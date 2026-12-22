use super::*;
use bae_model::effect::{ParamKind, param_attr};
use bae_ui::dialog::{self, Choice, Outcome};
use bae_ui::widgets::HotNumber;
#[derive(Default)]
pub(super) struct Target {
    layer: Option<PrimPath>,
    effect: bool,
    point: Option<(PrimPath, String)>,
}
pub(super) struct Options {
    name: String,
    channel: String,
    subpixel: bool,
    fields: bool,
    radius: f64,
    adapt: bool,
    enhance: String,
    policy: String,
    threshold: f64,
    /// The name field took the focus when the dialog opened.
    focused: bool,
}
pub(super) enum Dialog {
    Target(Target),
    Options(Options),
    Apply(String),
}
impl Dialog {
    pub fn target(cx: &PanelContext<'_>, track: &PrimPath) -> Self {
        let dest = model::setting(cx.stage, track, "target").and_then(|v| v.as_prim_ref().cloned());
        let layer = dest.as_ref().and_then(|p| query::owning_layer(cx.stage, p));
        let point = dest
            .filter(|p| Some(p) != layer.as_ref())
            .map(|p| (p, token(cx.stage, track, "target_property")));
        Self::Target(Target {
            layer,
            effect: point.is_some(),
            point,
        })
    }
    pub fn options(stage: &Stage, track: &PrimPath) -> Self {
        Self::Options(Options {
            name: query::display_name_of(stage, track),
            channel: token(stage, track, "channel"),
            subpixel: flag(stage, track, "subpixel"),
            fields: flag(stage, track, "track_fields"),
            radius: model::setting(stage, track, "enhance_radius")
                .and_then(|v| v.as_f64())
                .unwrap_or(2.),
            adapt: flag(stage, track, "adapt"),
            enhance: token(stage, track, "enhance"),
            policy: token(stage, track, "low_confidence"),
            threshold: model::setting(stage, track, "threshold")
                .and_then(|v| v.as_f64())
                .unwrap_or(80.),
            focused: false,
        })
    }
    /// Draws the dialog; `false` once it closed.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        track: &PrimPath,
    ) -> bool {
        let title = match self {
            Self::Target(_) => "Motion Target",
            Self::Options(_) => "Motion Tracker Options",
            Self::Apply(_) => "Motion Tracker Apply Options",
        };
        let id = egui::Id::new("motion_tracker_dialog");
        let shown = dialog::window(ctx, id, tr(title), |ui| {
            let valid = match self {
                Self::Target(target) => target.draw(ui, cx, track),
                Self::Options(opts) => {
                    opts.draw(ui);
                    !opts.name.trim().is_empty()
                }
                Self::Apply(axes) => {
                    ui.set_width(290.);
                    apply_dimensions(ui, axes);
                    true
                }
            };
            dialog::buttons(ui, valid)
        });
        match shown {
            Some(Outcome::Ok) => {
                self.commit(cx, track);
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }
    fn commit(&self, cx: &mut PanelContext<'_>, track: &PrimPath) {
        match self {
            Self::Target(t) => {
                let (dest, prop) = if t.effect {
                    t.point.clone().expect("selected effect point")
                } else {
                    (t.layer.clone().expect("selected layer"), String::new())
                };
                configure(
                    cx,
                    track,
                    BTreeMap::from([
                        ("target".into(), Value::PrimRef(dest)),
                        ("target_property".into(), Value::String(prop)),
                    ]),
                );
            }
            Self::Options(opts) => configure(cx, track, opts.values()),
            Self::Apply(axes) => {
                cx.invoke_with("tracker.apply", json!({"tracker":track,"axes":axes}));
            }
        }
    }
}
/// A dropdown of tokens in a dialog; `selected` becomes the one chosen.
fn choose(ui: &mut Ui, id: &str, selected: &mut String, items: &[(&str, &str)], width: f32) {
    let choices: Vec<Choice<'_>> = items.iter().map(|(_, n)| Choice::Item(tr(n))).collect();
    let mut index = items
        .iter()
        .position(|(key, _)| *key == *selected)
        .unwrap_or(usize::MAX);
    if dialog::dropdown(ui, id, &mut index, &choices, width).changed()
        && let Some((key, _)) = items.get(index)
    {
        *selected = (*key).to_owned();
    }
}
/// A dropdown of names with nothing chosen yet possible; returns the index
/// chosen.
fn choose_name(
    ui: &mut Ui,
    id: &str,
    names: &[String],
    current: Option<usize>,
    width: f32,
) -> Option<usize> {
    let choices: Vec<Choice<'_>> = names.iter().map(|n| Choice::Item(n)).collect();
    let mut index = current.unwrap_or(usize::MAX);
    dialog::dropdown(ui, id, &mut index, &choices, width)
        .changed()
        .then_some(index)
}
fn apply_dimensions(ui: &mut Ui, axes: &mut String) {
    let label = tr("Apply Dimensions:");
    dialog::line(ui, dialog::CONTROL_H, |ui| {
        ui.label(label);
        ui.add_space(8.);
        let items = [("xy", "X and Y"), ("x", "X Only"), ("y", "Y Only")];
        choose(ui, "axes", axes, &items, 150.);
    });
}
impl Target {
    fn draw(&mut self, ui: &mut Ui, cx: &PanelContext<'_>, track: &PrimPath) -> bool {
        let stage = cx.stage;
        let layers = query::owning_comp(stage, track)
            .map(|p| query::comp_layers(stage, &p))
            .unwrap_or_default();
        let source = query::owning_layer(stage, track);
        if self.layer.is_none() {
            // AE's default: the layer just above the source (never the source).
            self.layer = source
                .as_ref()
                .and_then(|s| bae_motion::tracker::layer_above(stage, s));
        }
        let mut choices = Vec::new();
        if let Some(layer) = &self.layer
            && let Some(reg) = crate::effects::registries(cx.resources)
        {
            for fx in bae_motion::effect::effects_of(stage, layer) {
                if let Some(def) = reg.def(&token(stage, &fx, "match_name")) {
                    for p in &def.params {
                        if p.kind == ParamKind::Point && !p.flags.hidden {
                            choices.push((
                                (fx.clone(), param_attr(p.id)),
                                format!("{} / {}", query::display_name_of(stage, &fx), tr(&p.name)),
                            ));
                        }
                    }
                }
            }
        }
        let permitted = !matches!(
            model::mode(stage, track).as_str(),
            "parallel" | "perspective"
        ) && !choices.is_empty();
        if !permitted {
            self.effect = false;
        }
        if !choices.iter().any(|(v, _)| Some(v) == self.point.as_ref()) {
            self.point = choices.first().map(|(v, _)| v.clone());
        }
        // AE 26: the two targets in one group, the dropdowns lined up.
        ui.set_width(316.);
        dialog::group(ui, tr("Apply Motion To:"), |ui| {
            ui.spacing_mut().item_spacing.y = 7.;
            let rows = [("Layer:", false), ("Effect Point Control:", true)];
            let start = rows
                .iter()
                .map(|(label, _)| widgets::checkbox_width(ui, tr(label)))
                .fold(90., f32::max)
                + 12.;
            let width = ui.available_width() - start;
            for (label, effect) in rows {
                dialog::enabled_ui(ui, !effect || permitted, |ui| {
                    dialog::line(ui, dialog::CONTROL_H, |ui| {
                        widgets::radio_value(ui, &mut self.effect, effect, tr(label));
                        dialog::at_x(ui, start);
                        if effect {
                            let names: Vec<String> =
                                choices.iter().map(|(_, name)| name.clone()).collect();
                            let current = choices
                                .iter()
                                .position(|(v, _)| Some(v) == self.point.as_ref());
                            if let Some(k) = choose_name(ui, "epc", &names, current, width) {
                                self.point = Some(choices[k].0.clone());
                                self.effect = true;
                            }
                        } else {
                            // AE writes the layers with their numbers.
                            let names: Vec<String> = layers
                                .iter()
                                .enumerate()
                                .map(|(k, l)| {
                                    format!("{}. {}", k + 1, query::display_name_of(stage, l))
                                })
                                .collect();
                            let current =
                                layers.iter().position(|l| Some(l) == self.layer.as_ref());
                            if let Some(k) = choose_name(ui, "layer", &names, current, width) {
                                self.layer = Some(layers[k].clone());
                                self.effect = false;
                            }
                        }
                    });
                });
            }
        });
        self.layer
            .as_ref()
            .is_some_and(|l| !query::is_locked(stage, l))
    }
}
impl Options {
    fn draw(&mut self, ui: &mut Ui) {
        const WIDTH: f32 = 318.;
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 10.;
        let labels = [tr("Track Name:"), tr("Tracker Plug-in:")];
        let label = labels
            .iter()
            .map(|l| {
                let font = bae_ui::theme::body();
                let ink = egui::Color32::WHITE;
                let galley = ui.painter().layout_no_wrap((*l).to_owned(), font, ink);
                galley.size().x
            })
            .fold(0., f32::max)
            .ceil();
        let start = label + 8.;
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::label_to(ui, label, labels[0]);
            dialog::at_x(ui, start);
            let id = ui.id().with("track_name");
            crate::dialogs::fields::name_field(
                ui,
                id,
                &mut self.name,
                WIDTH - start,
                labels[0],
                &mut self.focused,
            );
        });
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::label_to(ui, label, labels[1]);
            dialog::at_x(ui, start);
            dialog::fixed_dropdown(ui, "plug_in", tr("Built-in"), 120.);
        });
        dialog::group(ui, tr("Channel"), |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            for (key, name) in [
                ("rgb", "RGB"),
                ("luminance", "Luminance"),
                ("saturation", "Saturation"),
            ] {
                widgets::radio_value(ui, &mut self.channel, key.into(), tr(name));
            }
        });
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            let mut on = self.enhance != "none";
            if widgets::checkbox(ui, &mut on, tr("Enhance Before Match")).changed() {
                self.enhance = if on { "blur" } else { "none" }.into();
            }
            if on {
                ui.add_space(12.);
                let items = [("blur", "Blur"), ("sharpen", "Sharpen")];
                choose(ui, "enhance", &mut self.enhance, &items, 90.);
                ui.add_space(8.);
                ui.add(
                    HotNumber::new(&mut self.radius)
                        .label(tr("Enhance Before Match"))
                        .range(1.0..=32.0)
                        .suffix(&format!(" {}", tr("px"))),
                );
            }
        });
        for (on, name) in [
            (&mut self.fields, "Track Fields"),
            (&mut self.subpixel, "Subpixel Positioning"),
            (&mut self.adapt, "Adapt Feature On Every Frame"),
        ] {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                widgets::checkbox(ui, on, tr(name));
            });
        }
        if self.adapt && self.policy == "adapt" {
            self.policy = "continue".into();
        }
        let policies = [
            ("continue", "Continue Tracking"),
            ("stop", "Stop Tracking"),
            ("extrapolate", "Extrapolate Motion"),
            ("adapt", "Adapt Feature"),
        ];
        let policies = &policies[..if self.adapt { 3 } else { 4 }];
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            choose(ui, "low_confidence", &mut self.policy, policies, 160.);
            ui.add_space(12.);
            let below = tr("If Confidence Is Below");
            ui.label(below);
            ui.add_space(8.);
            ui.add(
                HotNumber::new(&mut self.threshold)
                    .label(below)
                    .range(0.0..=100.0)
                    .suffix(" %"),
            );
        });
    }
    fn values(&self) -> BTreeMap<String, Value> {
        [
            ("name", Value::String(self.name.trim().into())),
            ("channel", Value::Enum(self.channel.clone())),
            ("enhance", Value::Enum(self.enhance.clone())),
            ("low_confidence", Value::Enum(self.policy.clone())),
            ("threshold", Value::Float(self.threshold)),
            ("subpixel", Value::Bool(self.subpixel)),
            ("track_fields", Value::Bool(self.fields)),
            ("enhance_radius", Value::Float(self.radius)),
            ("adapt", Value::Bool(self.adapt)),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v))
        .collect()
    }
}
pub(super) const ZH: &[(&str, &str)] = &[
    ("Motion Trackers", "动态跟踪器"),
    ("Feature Center", "功能中心"),
    ("Feature Size", "功能大小"),
    ("Search Offset", "搜索位移"),
    ("Search Size", "搜索大小"),
    ("Confidence", "可信度"),
    ("Attach Point", "附加点"),
    ("Attach Point Offset", "附加点位移"),
    ("Stabilize", "稳定"),
    ("Parallel Corner Pin", "平行边角定位"),
    ("Perspective Corner Pin", "透视边角定位"),
    ("Raw", "原始"),
    ("Motion Target", "运动目标"),
    ("Motion Tracker Options", "动态跟踪器选项"),
    ("Motion Tracker Apply Options", "动态跟踪器应用选项"),
    ("Apply Motion To:", "将运动应用于:"),
    ("Layer:", "图层:"),
    ("Effect Point Control:", "效果点控制:"),
    ("Apply Dimensions:", "应用维度:"),
    ("X and Y", "X 和 Y"),
    ("X Only", "仅 X"),
    ("Y Only", "仅 Y"),
    ("Track Name:", "轨道名称:"),
    ("Tracker Plug-in:", "跟踪器增效工具:"),
    ("Built-in", "内置"),
    ("Luminance", "明亮度"),
    ("Enhance Before Match", "匹配前增强"),
    ("Track Fields", "跟踪场"),
    ("Subpixel Positioning", "子像素定位"),
    ("Adapt Feature On Every Frame", "每帧上的自适应特性"),
    ("If Confidence Is Below", "如果置信度低于"),
    ("Continue Tracking", "继续跟踪"),
    ("Stop Tracking", "停止跟踪"),
    ("Extrapolate Motion", "预测运动"),
    ("Adapt Feature", "自适应特性"),
    ("Analyze One Frame Backward", "向后分析一帧"),
    ("Analyze Backward", "向后分析"),
    ("Analyze Forward", "向前分析"),
    ("Analyze One Frame Forward", "向前分析一帧"),
    ("Tracker is warming up", "正在准备跟踪器"),
    ("No frame in this direction", "该方向没有可分析的帧"),
    (
        "Analysis stopped because the project changed",
        "工程已更改，跟踪分析已停止",
    ),
    ("Analysis interrupted", "分析中断"),
    (
        "Tracking stopped below the confidence threshold",
        "可信度低于阈值，跟踪已停止",
    ),
    ("Missing motion source", "找不到运动源"),
    ("Missing composition", "找不到合成"),
];
