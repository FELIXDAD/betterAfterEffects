//! The viewer's rulers, guides, grids and safe areas (AE's View menu and the
//! Choose Grid and Guide Options popup): Show Rulers (Cmd/Ctrl+R), Show / Snap
//! to / Lock / Clear Guides (Cmd/Ctrl+; and variants), Show Grid / Snap to Grid
//! (Cmd/Ctrl+'), Proportional Grid (Alt+'), Title/Action Safe (').
//!
//! Guides belong to the comp (saved with it, `guides`): drag one out of a
//! ruler, drag it to move it, drag it back onto a ruler to remove it; each is
//! one undo step. The toggles are view options, shared by the viewers. The
//! rulers' zero point is dragged out of the corner where they meet;
//! double-clicking the corner puts it back on the comp's top-left.
//!
//! The Layer and Footage viewers have the same options (each its own, AE's
//! per-view toggles) and guides of the item they show (the layer's source, the
//! footage item); the View menu acts on the viewer that has focus.

use bae_anim::glam::DVec2;
use bae_model::{PrimPath, Stage};
use bae_motion::query::{self, CompInfo};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::guides;
pub(crate) use bae_ui_panels::guides::{
    Guide, Rulers, guides_json, guides_of, layout, parse_guides,
};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Ui, pos2, vec2};

use crate::common;
use crate::dialogs::simulate_output;
use crate::display_color::SimulateOutput;
use crate::render::View;
use crate::why;

/// The View menu's toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ViewOptions {
    pub rulers: bool,
    pub guides: bool,
    pub snap_guides: bool,
    pub lock_guides: bool,
    pub grid: bool,
    pub snap_grid: bool,
    pub proportional: bool,
    pub safe: bool,
    /// View ▸ Show Layer Controls (Cmd/Ctrl+Shift+H): off hides every layer
    /// control View Options shows (handles, masks, motion paths …).
    pub layer_controls: bool,
    /// The bar's Toggle Mask and Shape Path Visibility: mask and shape paths
    /// are drawn (and their vertices can be picked).
    pub paths: bool,
    /// Choose grid and guide options ▸ 3D Reference Axes: the world axes'
    /// directions in the viewer's lower-left corner when the comp has 3D
    /// layers.
    pub axes: bool,
    /// View ▸ Use Display Color Management (AE's default: on).
    pub display_color_management: bool,
    /// View ▸ Simulate Output.
    pub simulate_output: SimulateOutput,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions {
            rulers: false,
            guides: true,
            snap_guides: false,
            lock_guides: false,
            grid: false,
            snap_grid: false,
            proportional: false,
            safe: false,
            layer_controls: true,
            paths: true,
            axes: true,
            display_color_management: true,
            simulate_output: Default::default(),
        }
    }
}

impl ViewOptions {
    /// The user's, whichever project is open, but for the output that is simulated: that
    /// changes the picture, for what the project is made for.
    pub(crate) fn for_another_project(self) -> Self {
        Self {
            simulate_output: Default::default(),
            ..self
        }
    }
}

/// A Layer or Footage viewer's options and the item whose guides it shows
/// (`None`: a layer without a source, no guides).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SourceViewOptions {
    pub options: ViewOptions,
    pub item: Option<PrimPath>,
}

/// The options of the Layer or Footage viewer `panel`, which shows `item`.
pub(crate) fn source_view(
    resources: &bae_app::Resources,
    panel: &str,
    item: Option<&PrimPath>,
) -> ViewOptions {
    let session = common::session(resources);
    let mut s = session.lock();
    let v = s.source_views.entry(panel.to_owned()).or_default();
    v.item = item.cloned();
    v.options
}

/// Store the options a Layer or Footage viewer's bar changed.
pub(crate) fn set_source_view(resources: &bae_app::Resources, panel: &str, options: ViewOptions) {
    let session = common::session(resources);
    session
        .lock()
        .source_views
        .entry(panel.to_owned())
        .or_default()
        .options = options;
}

/// The focused Layer or Footage viewer the View menu acts on.
fn focused_source(cx: &PanelContext<'_>) -> Option<String> {
    cx.focused_panel
        .filter(|p| matches!(p.kind(), "layer" | "footage"))
        .map(|p| p.as_str().to_owned())
}

/// A viewer item's name and size (comp or footage item), for guide files.
fn item_info(stage: &Stage, item: &PrimPath) -> (String, [u32; 2]) {
    let size = |attr: &str| {
        stage
            .prim(item)
            .and_then(|v| query::static_value(&v, attr))
            .and_then(|v| v.as_f64())
            .map_or(0, |v| v.max(0.0) as u32)
    };
    (
        query::display_name_of(stage, item),
        [size("width"), size("height")],
    )
}

/// `(action id, English title)`; catalog ids, handled here.
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    ("motion.view.show_rulers", "Show Rulers"),
    ("motion.view.show_guides", "Show Guides"),
    ("motion.view.snap_to_guides", "Snap to Guides"),
    ("motion.view.lock_guides", "Lock Guides"),
    ("motion.view.clear_guides", "Clear Guides"),
    ("motion.view.show_grid", "Show Grid"),
    ("motion.view.snap_to_grid", "Snap to Grid"),
    ("motion.view.proportional_grid", "Proportional Grid"),
    ("motion.view.title_action_safe", "Title/Action Safe"),
    ("motion.view.show_layer_controls", "Show Layer Controls"),
    ("motion.view.import_guides", "Import Guides..."),
    ("motion.view.export_guides", "Export Guides..."),
    (
        "motion.view.use_display_color_management",
        "Use Display Color Management",
    ),
    (SIMULATE_OUTPUT, "Simulate Output"),
    (CUSTOM_OUTPUT, "Custom Output Simulation"),
];

/// View ▸ Simulate Output (`{"profile": …}`).
pub(crate) const SIMULATE_OUTPUT: &str = "motion.view.simulate_output";
/// View ▸ Simulate Output ▸ Custom….
pub(crate) const CUSTOM_OUTPUT: &str = "motion.view.simulate_output_custom";
/// The profile of View ▸ Simulate Output ▸ My Custom RGB.
pub(crate) const CUSTOM_RGB: &str = "custom_rgb";

/// Whether Simulate Output is set to `profile` (menu check marks).
pub(crate) fn simulate_checked(resources: &bae_app::Resources, profile: &str) -> bool {
    let session = common::session(resources);
    let current = session.lock().view_options.simulate_output;
    match current {
        SimulateOutput::Custom(_) => profile == CUSTOM_RGB,
        current => SimulateOutput::from_param(profile) == Some(current),
    }
}

/// AE's guide files: JSON in a `.guides` file (older exports may be `.json`).
const GUIDES_EXT: &str = "guides";

/// View ▸ Export Guides…: the viewed item's guides to a `.guides` file.
fn export_guides(cx: &PanelContext<'_>, item: &PrimPath) {
    let (name, _) = item_info(cx.stage, item);
    let request = bae_ui::files::SaveRequest {
        title: bae_ui::tr("Export Guides").to_owned(),
        filters: vec![(bae_ui::tr("Guides").to_owned(), vec![GUIDES_EXT.to_owned()])],
        directory: None,
        file_name: format!("{name}.{GUIDES_EXT}"),
    };
    let Some(path) = bae_ui::files::SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    let text =
        serde_json::to_string_pretty(&guides_json(&guides_of(cx.stage, item))).unwrap_or_default();
    if let Err(error) = std::fs::write(&path, text) {
        let (actions, id) = (cx.resources.get(), "motion.view.export_guides");
        why::tell(actions, id, why::NOT_WRITTEN, &error.to_string());
    }
}

/// View ▸ Import Guides…: guides from a guide file are added to the viewed item's.
fn import_guides(cx: &mut PanelContext<'_>, item: &PrimPath) {
    let (_, size) = item_info(cx.stage, item);
    let request = bae_ui::files::OpenRequest {
        title: bae_ui::tr("Import Guides").to_owned(),
        filters: vec![(
            bae_ui::tr("Guides").to_owned(),
            vec![GUIDES_EXT.to_owned(), "json".to_owned()],
        )],
        multiple: false,
        folders: false,
    };
    let Some(path) = bae_ui::files::SharedFilePicker::open(cx.resources, &request)
        .into_iter()
        .next()
    else {
        return;
    };
    let Some(read) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| parse_guides(&t, size))
    else {
        why::say(cx, "motion.view.import_guides", why::NO_GUIDES);
        return;
    };
    let mut guides = guides_of(cx.stage, item);
    for g in read {
        if !guides.contains(&g) {
            guides.push(g);
        }
    }
    set_guides(cx, item, &guides);
}

/// Toggles the option of `id`; `None` for an action that is not a toggle.
fn option<'a>(o: &'a mut ViewOptions, id: &str) -> Option<&'a mut bool> {
    Some(match id {
        "motion.view.show_rulers" => &mut o.rulers,
        "motion.view.show_guides" => &mut o.guides,
        "motion.view.snap_to_guides" => &mut o.snap_guides,
        "motion.view.lock_guides" => &mut o.lock_guides,
        "motion.view.show_grid" => &mut o.grid,
        "motion.view.snap_to_grid" => &mut o.snap_grid,
        "motion.view.proportional_grid" => &mut o.proportional,
        "motion.view.title_action_safe" => &mut o.safe,
        "motion.view.show_layer_controls" => &mut o.layer_controls,
        "motion.view.use_display_color_management" => &mut o.display_color_management,
        _ => return None,
    })
}

/// Whether the toggle of `id` is on (menu check marks).
pub(crate) fn checked(resources: &bae_app::Resources, id: &str) -> bool {
    let session = common::session(resources);
    let mut o = session.lock().view_options;
    option(&mut o, id).is_some_and(|v| *v)
}

pub(crate) fn handle(inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
    if !ACTIONS.iter().any(|(id, _)| *id == inv.id) {
        return false;
    }
    let session = common::session(cx.resources);
    // A Layer or Footage viewer with focus: its own options and item.
    let source = focused_source(cx);
    let item = match &source {
        Some(panel) => session
            .lock()
            .source_views
            .get(panel)
            .and_then(|v| v.item.clone()),
        None => common::active_comp(cx.stage, &session).map(|i| i.path),
    };
    match inv.id.as_str() {
        "motion.view.import_guides" | "motion.view.export_guides" => {
            if item.is_none() {
                why::say(cx, &inv.id, why::NO_COMP);
            }
            if let Some(item) = item {
                if inv.id == "motion.view.export_guides" {
                    export_guides(cx, &item);
                } else {
                    import_guides(cx, &item);
                }
            }
            return true;
        }
        "motion.view.clear_guides" => {
            if let Some(item) = item {
                set_guides(cx, &item, &[]);
            }
            return true;
        }
        SIMULATE_OUTPUT => {
            let simulate = match inv.params["profile"].as_str() {
                Some(CUSTOM_RGB) => Some(simulate_output::custom(cx.resources)),
                profile => profile.and_then(SimulateOutput::from_param),
            };
            if let Some(simulate) = simulate {
                session.lock().view_options.simulate_output = simulate;
            }
            return true;
        }
        CUSTOM_OUTPUT => {
            simulate_output::open(cx);
            return true;
        }
        _ => {}
    }
    let mut s = session.lock();
    let options = match &source {
        Some(panel) => &mut s.source_views.entry(panel.clone()).or_default().options,
        None => &mut s.view_options,
    };
    if let Some(v) = option(options, &inv.id) {
        *v = !*v;
    }
    true
}

fn set_guides(cx: &mut PanelContext<'_>, item: &PrimPath, guides: &[Guide]) {
    let (id, params) = guides::written(item, guides);
    cx.invoke_with(id, params);
}

impl guides::Spot for View {
    fn to_screen(&self, p: DVec2) -> Pos2 {
        View::to_screen(*self, p)
    }

    fn to_comp(&self, p: Pos2) -> DVec2 {
        View::to_comp(*self, p)
    }

    fn scale(&self) -> f32 {
        self.scale
    }
}

/// Lines dragged layers snap to: `(vertical, at)` in comp pixels.
pub(crate) fn snap_lines(
    stage: &Stage,
    info: &CompInfo,
    o: &ViewOptions,
    grid: &bae_ui::settings::GridGuides,
) -> Vec<(bool, f64)> {
    let mut out = Vec::new();
    if o.snap_guides {
        out.extend(
            guides_of(stage, &info.path)
                .iter()
                .map(|g| (g.vertical, g.at)),
        );
    }
    if o.snap_grid && grid.spacing > 0.0 {
        // Gridlines and their subdivisions (Preferences > Grids & Guides).
        let step = f64::from(grid.spacing) / f64::from(grid.subdivisions.max(1));
        for (vertical, len) in [
            (true, f64::from(info.width)),
            (false, f64::from(info.height)),
        ] {
            let mut at = 0.0;
            while at <= len {
                out.push((vertical, at));
                at += step;
            }
        }
    }
    out
}

/// Rulers, guides and guide drags. Returns true while a guide is dragged (the
/// tools leave the pointer alone).
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame(
    state: &mut Rulers,
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    item: Option<&PrimPath>,
    view: &View,
    area: Rect,
    rulers: Option<(Rect, Rect)>,
    o: &ViewOptions,
    grab: bool,
) -> bool {
    let look = guides::Look {
        shown: o.guides,
        locked: o.lock_guides,
        grab,
    };
    let done = guides::frame(state, ui, cx, item, (view, area, rulers), look);
    if let (Some(list), Some(item)) = (done.guides, item) {
        // A guide dragged out while guides are hidden shows them again.
        if list.len() > guides_of(cx.stage, item).len() {
            let session = common::session(cx.resources);
            let mut s = session.lock();
            match s.source_views.get_mut(cx.panel.as_str()) {
                Some(v) => v.options.guides = true,
                None => s.view_options.guides = true,
            }
        }
        set_guides(cx, item, &list);
    }
    done.busy
}

/// The grid, proportional grid and title/action safe zones over `frame` (the
/// item's screen rect, `scale` points per item pixel), as the options ask.
pub(crate) fn paint_overlays(
    resources: &bae_app::Resources,
    painter: &Painter,
    clip: &Painter,
    frame: Rect,
    scale: f32,
    opts: &ViewOptions,
) {
    // Preferences > Grids & Guides.
    let guides = bae_ui::settings::GridGuides::current(resources);
    if opts.grid {
        guides.paint_grid(clip, frame, scale);
    }
    if opts.proportional {
        paint_proportional(clip, frame, guides.proportional, guides.grid_color);
    }
    if opts.safe {
        let stroke = Stroke::new(1.0, Color32::from_gray(150));
        guides.paint_safe(painter, frame, stroke);
        let c = frame.center();
        painter.line_segment([c - vec2(8.0, 0.0), c + vec2(8.0, 0.0)], stroke);
        painter.line_segment([c - vec2(0.0, 8.0), c + vec2(0.0, 8.0)], stroke);
    }
}

/// The viewer bar's Choose Grid and Guide Options button and its menu
/// (Alt/Option-click: Title/Action Safe); `axes`: the Composition viewer's
/// 3D Reference Axes entry.
pub(crate) fn options_button(ui: &mut Ui, opts: &mut ViewOptions, axes: bool) {
    use bae_ui::a11y::Accessible as _;
    use bae_ui::icons::{self, Icon};
    let alt = ui.input(|i| i.modifiers.alt);
    let on = opts.safe || opts.grid || opts.proportional || opts.rulers;
    let alt_tip = if cfg!(target_os = "macos") {
        "Option-click to toggle Title/Action Safe"
    } else {
        "Alt-click to toggle Title/Action Safe"
    };
    let resp = icons::button(ui, Icon::Guides, 20.0, on)
        .labeled(
            egui::WidgetType::Button,
            bae_ui::tr("Choose grid and guide options"),
        )
        .on_hover_text(format!(
            "{}\n{}",
            bae_ui::tr("Choose grid and guide options"),
            bae_ui::tr(alt_tip)
        ));
    if alt {
        if resp.clicked() {
            opts.safe = !opts.safe;
        }
        return;
    }
    common::popup_menu(&resp, &mut |ui| {
        let mut items = vec![
            (&mut opts.safe, "Title/Action Safe"),
            (&mut opts.proportional, "Proportional Grid"),
            (&mut opts.grid, "Grid"),
            (&mut opts.guides, "Guides"),
            (&mut opts.rulers, "Rulers"),
        ];
        if axes {
            items.push((&mut opts.axes, "3D Reference Axes"));
        }
        for (flag, label) in items {
            if ui.checkbox(flag, bae_ui::tr(label)).clicked() {
                ui.close();
            }
        }
    });
}

/// The proportional grid (Preferences > Grids & Guides: columns × rows).
pub(super) fn paint_proportional(painter: &Painter, comp: Rect, cells: [u32; 2], color: Color32) {
    let stroke = Stroke::new(1.0, color);
    let [h, v] = cells.map(|n| n.max(1));
    for i in 1..h {
        let x = comp.left() + comp.width() * i as f32 / h as f32;
        painter.line_segment([pos2(x, comp.top()), pos2(x, comp.bottom())], stroke);
    }
    for j in 1..v {
        let y = comp.top() + comp.height() * j as f32 / v as f32;
        painter.line_segment([pos2(comp.left(), y), pos2(comp.right(), y)], stroke);
    }
}
