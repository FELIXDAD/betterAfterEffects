//! What the Composition panel shows around the comp: View ▸ View Options
//! (Cmd/Ctrl+Alt+U, which layer controls are drawn), View ▸ Panel Background
//! Color (the pasteboard) and View ▸ Resolution ▸ Custom… (AE's Custom
//! Resolution dialog).
//!
//! The choices live in the session, so every viewer follows them, like AE's
//! menu applies them to the Composition panel.

use bae_app::Resources;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{Invocation, PanelContext, tr};
use egui::{Color32, Id, Ui};

use crate::common;
use crate::dialogs::{self, Dialog};

/// Catalog action ids.
pub(crate) mod ids {
    pub const VIEW_OPTIONS: &str = "motion.view.view_options";
    /// `{"color": "black" | "dark_gray" | "medium_gray" | "light_gray" | "white" | "custom"}`.
    pub const PANEL_BACKGROUND: &str = "motion.view.panel_background_color";
    pub const CUSTOM_BACKGROUND: &str = "motion.view.select_custom_background_color";
    pub const CUSTOM_RESOLUTION: &str = "motion.view.resolution_custom";
}

/// `(action id, English title)` for the action registry (AE's names).
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    (ids::VIEW_OPTIONS, "View Options"),
    (ids::PANEL_BACKGROUND, "Panel Background Color"),
    (ids::CUSTOM_BACKGROUND, "Select Custom Background Color..."),
    (ids::CUSTOM_RESOLUTION, "Custom Resolution"),
];

/// The Set Composition Resolution to Custom shortcuts: `(params, English
/// title)` (AE's names; one row each in the shortcut editor).
pub(crate) const VARIANTS: &[(&str, &str)] = &[
    ("null", "Set Composition Resolution to Custom"),
    (
        r#"{"nested":true}"#,
        "Set Composition Resolution to Custom for the Focused and Nested Comps",
    ),
];

/// When a camera or light wireframe is drawn in the 3D views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wireframes {
    On,
    Off,
    #[default]
    WhenSelected,
}

impl Wireframes {
    const ALL: [Wireframes; 3] = [Wireframes::On, Wireframes::Off, Wireframes::WhenSelected];

    fn title(self) -> &'static str {
        match self {
            Wireframes::On => "On",
            Wireframes::Off => "Off",
            Wireframes::WhenSelected => "When Selected",
        }
    }
}

/// View Options: the layer controls the Composition panel draws (AE's
/// defaults: all on, wireframes when selected).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerControls {
    pub handles: bool,
    pub masks: bool,
    pub mask_feather: bool,
    pub effect_controls: bool,
    pub keyframes: bool,
    pub motion_paths: bool,
    pub tangents: bool,
    pub gizmo_3d: bool,
    pub cameras: Wireframes,
    pub lights: Wireframes,
    pub pixel_aspect: bool,
}

impl Default for LayerControls {
    fn default() -> Self {
        LayerControls {
            handles: true,
            masks: true,
            mask_feather: true,
            effect_controls: true,
            keyframes: true,
            motion_paths: true,
            tangents: true,
            gizmo_3d: true,
            cameras: Wireframes::WhenSelected,
            lights: Wireframes::WhenSelected,
            pixel_aspect: false,
        }
    }
}

/// View ▸ Panel Background Color: the color around the comp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    Black,
    DarkGray,
    #[default]
    MediumGray,
    LightGray,
    White,
    Custom,
}

impl Background {
    const ALL: [(Background, &'static str); 6] = [
        (Background::Black, "black"),
        (Background::DarkGray, "dark_gray"),
        (Background::MediumGray, "medium_gray"),
        (Background::LightGray, "light_gray"),
        (Background::White, "white"),
        (Background::Custom, "custom"),
    ];

    fn parse(key: &str) -> Option<Background> {
        Self::ALL.iter().find(|(_, k)| *k == key).map(|(b, _)| *b)
    }
}

/// The pasteboard choice and the custom color (8-bit RGB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelBackground {
    pub choice: Background,
    pub custom: [u8; 3],
}

impl Default for PanelBackground {
    fn default() -> Self {
        PanelBackground {
            choice: Background::MediumGray,
            custom: MEDIUM_GRAY,
        }
    }
}

/// The default pasteboard (AE's Medium Gray: #1d1d1d measured in AE 26).
const MEDIUM_GRAY: [u8; 3] = [29, 29, 29];

impl PanelBackground {
    pub fn color(self) -> Color32 {
        let [r, g, b] = match self.choice {
            Background::Black => [0, 0, 0],
            Background::DarkGray => [20, 20, 20],
            Background::MediumGray => MEDIUM_GRAY,
            Background::LightGray => [80, 80, 80],
            Background::White => [255, 255, 255],
            Background::Custom => self.custom,
        };
        Color32::from_rgb(r, g, b)
    }
}

/// The session's view options.
impl LayerControls {
    /// Nothing shown (View ▸ Show Layer Controls off); the pixel aspect
    /// correction is not a layer control and stays.
    pub(crate) fn hidden(self) -> Self {
        LayerControls {
            handles: false,
            masks: false,
            mask_feather: false,
            effect_controls: false,
            keyframes: false,
            motion_paths: false,
            tangents: false,
            gizmo_3d: false,
            cameras: Wireframes::Off,
            lights: Wireframes::Off,
            pixel_aspect: self.pixel_aspect,
        }
    }
}

/// The layer controls the viewer draws: View Options, all off while View ▸
/// Show Layer Controls is off.
pub(crate) fn shown_controls(s: &crate::session::Session) -> LayerControls {
    if s.view_options.layer_controls {
        s.layer_controls
    } else {
        s.layer_controls.hidden()
    }
}

pub(crate) fn layer_controls(resources: &Resources) -> LayerControls {
    common::session(resources).lock().layer_controls
}

pub(crate) fn panel_background(resources: &Resources) -> PanelBackground {
    common::session(resources).lock().panel_background
}

/// Whether the Panel Background Color item for `key` is the current one.
pub(crate) fn background_checked(resources: &Resources, key: &str) -> bool {
    Background::parse(key) == Some(panel_background(resources).choice)
}

/// View ▸ Resolution's check marks: whether the active comp renders every
/// `factor`-th pixel (1 Full … 4 Quarter; `None`: Custom). Nothing is checked
/// while the viewer picks the resolution (Auto).
pub(crate) fn resolution_checked(
    stage: &bae_model::Stage,
    resources: &Resources,
    factor: Option<u32>,
) -> bool {
    let comp = {
        let session = common::session(resources);
        let s = session.lock();
        match (&s.active_comp, s.fixed_resolution) {
            (Some(c), true) => c.clone(),
            _ => return false,
        }
    };
    let steps = super::comp_steps(stage, &comp);
    let custom = steps[0] != steps[1] || steps[0] > 4;
    match factor {
        Some(f) => !custom && steps[0] == f,
        None => custom,
    }
}

/// Runs the view option commands; `false` for other actions.
pub(crate) fn handle(inv: &Invocation, cx: &PanelContext<'_>) -> bool {
    match inv.id.as_str() {
        ids::VIEW_OPTIONS => {
            let current = layer_controls(cx.resources);
            // AE's Layer Controls checkbox is View > Show Layer Controls.
            let shown = common::session(cx.resources)
                .lock()
                .view_options
                .layer_controls;
            dialogs::open(
                cx.resources,
                Dialog::ViewOptions(Box::new((current, shown))),
            );
        }
        ids::PANEL_BACKGROUND => {
            let key = inv.params.get("color").and_then(|v| v.as_str());
            if let Some(b) = key.and_then(Background::parse) {
                common::session(cx.resources).lock().panel_background.choice = b;
            }
        }
        ids::CUSTOM_BACKGROUND => {
            let custom = panel_background(cx.resources).custom;
            dialogs::open(cx.resources, Dialog::BackgroundColor(custom));
        }
        ids::CUSTOM_RESOLUTION => {
            let session = common::session(cx.resources);
            let Some(comp) = session.lock().active_comp.clone() else {
                return true;
            };
            let steps = super::comp_steps(cx.stage, &comp);
            let nested = inv.params.get("nested").and_then(|v| v.as_bool()) == Some(true);
            dialogs::open(cx.resources, Dialog::CustomResolution { steps, nested });
        }
        _ => return false,
    }
    true
}

/// Draw View Options; returns whether it stays open.
pub(crate) fn view_options_ui(
    ctx: &egui::Context,
    cx: &PanelContext<'_>,
    v: &mut (LayerControls, bool),
) -> bool {
    let id = Id::new("bae-ui-motion.view-options");
    let shown = dialog::window(ctx, id, tr("View Options"), |ui| {
        view_options_body(ui, id, &mut v.0, &mut v.1)
    });
    match outcome(ctx, id, shown) {
        Outcome::None => true,
        Outcome::Cancel => false,
        Outcome::Ok => {
            let session = common::session(cx.resources);
            let mut s = session.lock();
            s.layer_controls = v.0;
            s.view_options.layer_controls = v.1;
            false
        }
    }
}

fn outcome(ctx: &egui::Context, id: Id, shown: Option<Outcome>) -> Outcome {
    match shown {
        Some(o) => o,
        None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
        None => Outcome::None,
    }
}

fn view_options_body(ui: &mut Ui, id: Id, v: &mut LayerControls, shown: &mut bool) -> Outcome {
    dialogs::fields::rows(ui);
    let labels = ["Camera Wireframes:", "Spotlight Wireframes:"].map(tr);
    let column = dialog::widest(ui, &labels).max(68.0);
    let right = [
        "Keyframes",
        "Motion Paths",
        "Motion Path Tangents",
        "3D Transform Gizmos",
    ];
    let left = [
        "Handles",
        "Effect Controls",
        "Masks",
        "Mask Feather Boundaries",
    ];
    // The second column starts after the longest of the first (its last one is
    // 22 pt further in).
    let second = (22.0 + 34.0 + dialog::widest(ui, &left.map(tr))).max(134.0);
    let width = second + 26.0 + dialog::widest(ui, &right.map(tr)) + 20.0;
    ui.set_width(width.max(column + 188.0).max(261.0));
    let check = |ui: &mut Ui, x: f32, on: &mut bool, label: &str| {
        dialog::at_x(ui, x);
        bae_ui::widgets::checkbox(ui, on, tr(label));
    };
    // AE 26: the group's title is the Layer Controls checkbox (View > Show
    // Layer Controls); two columns of controls under it, disabled while off.
    let title = dialog::GroupTitle::Check(tr("Layer Controls"), shown);
    dialog::group_box(ui, title, |ui| {
        ui.add_space(1.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let feather = v.masks;
            for ((left, a), (right, b)) in left
                .into_iter()
                .zip([
                    &mut v.handles,
                    &mut v.effect_controls,
                    &mut v.masks,
                    &mut v.mask_feather,
                ])
                .zip(right.into_iter().zip([
                    &mut v.keyframes,
                    &mut v.motion_paths,
                    &mut v.tangents,
                    &mut v.gizmo_3d,
                ]))
            {
                let of_masks = left == "Mask Feather Boundaries";
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    let x = if of_masks { 22.0 } else { 0.0 };
                    dialog::enabled_ui(ui, feather || !of_masks, |ui| check(ui, x, a, left));
                    check(ui, second, b, right);
                });
            }
        });
        for (label, w, key) in [
            (labels[0], &mut v.cameras, "cameras"),
            (labels[1], &mut v.lights, "lights"),
        ] {
            dialog::row(ui, column, label, |ui| {
                let titles = Wireframes::ALL.map(|w| Some(tr(w.title()).to_owned()));
                let shown = tr(w.title());
                let id = id.with(key);
                if let Some(i) =
                    bae_ui::widgets::menu_dropdown(ui, id, shown, &titles, 160.0, label)
                {
                    *w = Wireframes::ALL[i];
                }
            });
        }
    });
    dialog::group(ui, tr("View"), |ui| {
        ui.add_space(1.0);
        let label = tr("Pixel Aspect Ratio Correction");
        bae_ui::widgets::checkbox(ui, &mut v.pixel_aspect, label);
    });
    dialogs::fields::buttons(ui, true)
}

/// Select Custom Background Color…: AE's color picker; OK makes Custom the
/// panel background.
pub(crate) fn background_color_ui(
    ctx: &egui::Context,
    cx: &PanelContext<'_>,
    custom: [u8; 3],
) -> bool {
    let c = custom.map(|x| f64::from(x) / 255.0);
    let id = Id::new("bae-ui-motion.panel-background");
    let title = tr("Select Custom Panel Background Color");
    match bae_ui::color_picker::picker(ctx, id, title, [c[0], c[1], c[2], 1.0]) {
        bae_ui::color_picker::ColorEdit::Commit(rgba) => {
            let rgb = bae_ui::color_picker::to_8bit([rgba[0], rgba[1], rgba[2]]);
            let session = common::session(cx.resources);
            let mut s = session.lock();
            s.panel_background.custom = rgb;
            s.panel_background.choice = Background::Custom;
            false
        }
        bae_ui::color_picker::ColorEdit::Cancel => false,
        _ => true,
    }
}

/// Custom Resolution: render every n-th pixel horizontally and vertically.
pub(crate) fn custom_resolution_ui(
    ctx: &egui::Context,
    cx: &mut PanelContext<'_>,
    steps: &mut [u32; 2],
    nested: bool,
) -> bool {
    let id = Id::new("bae-ui-motion.custom-resolution");
    let mut values = steps.map(f64::from);
    let outcome = dialogs::fields::custom_resolution(ctx, id, &mut values);
    *steps = values.map(|n| n.round().clamp(1.0, 99.0) as u32);
    match outcome {
        Outcome::None => true,
        Outcome::Cancel => false,
        Outcome::Ok => {
            let session = common::session(cx.resources);
            super::set_resolution(cx, &session, *steps, nested);
            false
        }
    }
}

/// Chinese names (AE's zh_CN dictionary: CompViewOptions, BackgroundColor,
/// CustomResolution).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("View Options", "视图选项"),
    ("Layer Controls", "图层控制"),
    ("Handles", "手柄"),
    ("Masks", "蒙版"),
    ("Mask Feather Boundaries", "蒙版羽化边界"),
    ("Effect Controls", "效果控件"),
    ("Keyframes", "关键帧"),
    ("Motion Paths", "运动路径"),
    ("Motion Path Tangents", "运动路径切线"),
    ("3D Transform Gizmos", "3D 变换小工具"),
    ("Camera Wireframes:", "摄像机线框:"),
    ("Spotlight Wireframes:", "点光线框:"),
    ("On", "开"),
    ("Off", "关"),
    ("When Selected", "选定时"),
    ("View", "视图"),
    ("Pixel Aspect Ratio Correction", "像素长宽比校正"),
    (
        "Select Custom Panel Background Color",
        "选择自定义面板背景颜色",
    ),
    ("Custom Resolution", "自定义分辨率"),
    (
        "Set Composition Resolution to Custom",
        "将合成分辨率设为自定义",
    ),
    (
        "Set Composition Resolution to Custom for the Focused and Nested Comps",
        "将“合成分辨率”设置为“自定义”，以便对嵌套在其中的焦点合成和预合成进行处理",
    ),
    ("Render every", "渲染每"),
    ("pixel(s) horizontally.", "个像素（水平）。"),
    ("pixel(s) vertically.", "个像素（垂直）。"),
];
