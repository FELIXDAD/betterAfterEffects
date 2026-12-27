//! The Composition viewer's bottom control bar, with AE 26's popups and
//! tooltips: magnification (Fit, Fit up to 100%, the steps; the fitted value
//! shows in parentheses), resolution (Full … Quarter, Custom…, Auto), grid
//! and guide options (Alt/Option-click: Title/Action Safe), mask and shape
//! path visibility, region of interest (Alt/Option-click: reset),
//! transparency grid, fast previews, show channel (Alt/Option-click: Alpha),
//! snapshots, exposure, the 3D view and view layout popups, and the preview
//! time (click: Go to Time).

use bae_model::{PrimPath, Time};
use bae_motion::query::CompInfo;
use bae_ui::Accessible as _;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{PanelContext, tr};
use egui::{Align2, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::view3d::View3d;
use super::{CompositionViewer, MAGNIFICATIONS};
use crate::common;
use crate::session::SharedSession;

/// An AE tooltip: the control's name and, on a second line, what an
/// Alt-click (Option-click on the Mac) does.
fn tip(name: &str, mac: &str, other: &str) -> String {
    let alt = if cfg!(target_os = "macos") {
        mac
    } else {
        other
    };
    format!("{}\n{}", tr(name), tr(alt))
}

/// A popup field as AE draws it (the value and a chevron); the caller adds
/// the menu.
fn field(ui: &mut Ui, text: &str, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 17.0), Sense::click());
    let resp = resp.labeled_value(egui::WidgetType::ComboBox, text, text);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let ink = bae_ui::widgets::field_frame(p, rect, resp.hovered(), ui.is_enabled());
        p.with_clip_rect(rect.shrink2(vec2(2.0, 0.0))).text(
            pos2(rect.left() + 7.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            theme::body(),
            ink,
        );
        let chev = Rect::from_center_size(
            pos2(rect.right() - 11.0, rect.center().y),
            Vec2::splat(14.0),
        );
        icons::paint(p, chev, Icon::ChevronDown, ink);
    }
    resp
}

/// A magnification as AE writes it: a step's own label (6.25%), else one
/// decimal when it has one (33.3%).
fn percent(m: f32) -> String {
    if let Some((_, label)) = MAGNIFICATIONS.iter().find(|(s, _)| (s - m).abs() < 1e-3) {
        return (*label).to_owned();
    }
    let p = m * 100.0;
    if (p - p.round()).abs() < 0.05 {
        format!("{p:.0}%")
    } else {
        format!("{p:.1}%")
    }
}

/// The 3D View popup's line for Active Camera: `Active Camera (Camera 1)`,
/// or `Active Camera (Default)` without a camera layer.
fn active_title(camera: Option<&str>) -> String {
    camera.map_or_else(
        || tr("Active Camera (Default)").to_owned(),
        |name| tr("Active Camera (@0)").replace("@0", name),
    )
}

/// The popup's reset line: AE's `Reset Camera 1` for the active camera layer
/// (`Reset Hero Camera` when its name lacks "Camera"), else `Reset 3D View`.
fn reset_title(current: View3d, camera: Option<&str>) -> String {
    match (current, camera) {
        (View3d::Active, Some(name)) if name.contains(tr("Camera")) || name.contains("Camera") => {
            tr("Reset @0").replace("@0", name)
        }
        (View3d::Active, Some(name)) => tr("Reset @0 Camera").replace("@0", name),
        _ => tr("Reset 3D View").to_owned(),
    }
}

/// The popup's settings line for the active camera layer: AE's
/// `Camera 1 Settings...` (`Hero Camera Settings...` when its name lacks
/// "Camera").
fn settings_title(camera: &str) -> String {
    if camera.contains(tr("Camera")) || camera.contains("Camera") {
        tr("@0 Settings...").replace("@0", camera)
    } else {
        tr("@0 Camera Settings...").replace("@0", camera)
    }
}

/// What was chosen in [`magnification`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Zoom {
    /// The whole picture, enlarged too.
    Fit,
    FitUpTo100,
    To(f32),
}

impl Zoom {
    /// The magnification; `None` = fitted.
    pub(crate) fn value(self) -> Option<f32> {
        match self {
            Zoom::To(m) => Some(m),
            Zoom::Fit | Zoom::FitUpTo100 => None,
        }
    }
}

/// AE 26's magnification of a viewer: the percentage in blue ("47.2 %", fitted
/// or not), typed over with a click, and the button with its menu. `zoom`: the
/// chosen one, `None` while fitted, then to `mag`; `fit_all`: whether that
/// enlarges, `None` for a viewer that fits up to 100 % only; `edit`: the text
/// being typed.
pub(crate) fn magnification(
    ui: &mut Ui,
    zoom: Option<f32>,
    fit_all: Option<bool>,
    mag: f32,
    edit: &mut Option<String>,
) -> Option<Zoom> {
    let mut out = None;
    let number = |m: f32| percent(m).trim_end_matches('%').to_owned();
    let (zr, _) = ui.allocate_exact_size(vec2(92.0, 19.0), Sense::hover());
    // Screen readers hear a fitted view as "(47.2%)", a chosen one "50%".
    let spoken = match zoom {
        None => format!("({})", percent(mag)),
        Some(z) => percent(z),
    };
    let chev = Rect::from_min_size(pos2(zr.right() - 18.0, zr.top()), vec2(18.0, 19.0));
    // AE: a click on the percentage lets you type any magnification.
    let text = Rect::from_min_max(
        pos2(zr.left() + 19.0, zr.top()),
        pos2(chev.left() - 2.0, zr.bottom()),
    );
    if let Some(buf) = edit {
        let id = ui.id().with("zoom_edit");
        if let Some(done) = common::rename_field(ui, text, buf, id) {
            if let Some(z) =
                done.and_then(|s| s.trim().trim_end_matches('%').trim().parse::<f32>().ok())
                && z > 0.0
            {
                out = Some(Zoom::To((z / 100.0).clamp(
                    MAGNIFICATIONS[0].0,
                    MAGNIFICATIONS[MAGNIFICATIONS.len() - 1].0,
                )));
            }
            *edit = None;
        }
    } else {
        let tresp = ui
            .interact(text, ui.id().with("zoom_text"), Sense::click())
            .labeled_value(egui::WidgetType::TextEdit, tr("Magnification"), &spoken);
        // A click or an accessibility focus opens it for typing.
        if tresp.clicked() || bae_ui::a11y::focus_requested(&tresp) {
            *edit = Some(number(zoom.unwrap_or(mag)));
            ui.data_mut(|d| d.remove::<bool>(ui.id().with("zoom_edit")));
        }
        ui.painter().text(
            pos2(zr.left() + 21.0, zr.center().y),
            Align2::LEFT_CENTER,
            format!("{} %", number(zoom.unwrap_or(mag))),
            theme::body(),
            color::ACCENT,
        );
    }
    let resp = ui
        .interact(chev, ui.id().with("zoom_menu"), Sense::click())
        .labeled_value(egui::WidgetType::ComboBox, &spoken, &spoken)
        .on_hover_text(tr("Magnification percentage popup"));
    bae_ui::widgets::field_frame(ui.painter(), chev, resp.hovered(), true);
    icons::paint(
        ui.painter(),
        chev.shrink(2.0),
        Icon::ChevronDown,
        color::TEXT_STRONG,
    );
    common::popup_menu(&resp, &mut |ui| {
        let fits: &[(Zoom, &str)] = match fit_all {
            Some(_) => &[(Zoom::Fit, "Fit"), (Zoom::FitUpTo100, "Fit up to 100%")],
            None => &[(Zoom::FitUpTo100, "Fit up to 100%")],
        };
        for (fit, label) in fits {
            let on = zoom.is_none() && fit_all.is_none_or(|all| all == (*fit == Zoom::Fit));
            if ui.radio(on, tr(label)).clicked() {
                out = Some(*fit);
                ui.close();
            }
        }
        ui.separator();
        for (m, label) in MAGNIFICATIONS {
            if ui
                .radio(zoom.is_some_and(|z| (z - m).abs() < 1e-3), label)
                .clicked()
            {
                out = Some(Zoom::To(m));
                ui.close();
            }
        }
    });
    out
}

/// The preview time in a field. Whether it was clicked, which opens Go to Time.
pub(crate) fn preview_time(ui: &mut Ui, info: &CompInfo, time: Time) -> bool {
    let tc = common::timecode(info, time);
    let (rect, resp) = ui.allocate_exact_size(vec2(70.0, 19.0), Sense::click());
    bae_ui::widgets::field_frame(ui.painter(), rect, resp.hovered(), true);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        &tc,
        theme::small(),
        color::TEXT_STRONG,
    );
    let tip = tr("Preview Time (Click to change Current Time)");
    resp.labeled_value(egui::WidgetType::Button, tip, &tc)
        .on_hover_text(tip)
        .clicked()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bottom_bar(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    bar: Rect,
    v: &mut CompositionViewer,
    info: &CompInfo,
    time: Time,
    mag: f32,
    session: &SharedSession,
    // The active camera layer: its name and path.
    camera: Option<(&str, &PrimPath)>,
) {
    let camera_name = camera.map(|(name, _)| name);
    ui.painter().rect_filled(bar, 0.0, color::PANEL);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bar.shrink2(vec2(6.0, 4.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.x = 6.0;
    let alt = ui.input(|i| i.modifiers.alt);

    // AE 26: the magnification in blue ("47.2 %", fitted or not) and its
    // menu button, the resolution, groups of buttons with dividers, the time
    // in a field; the 3D controls at the right only in a comp with 3D layers.
    let fit_all = Some(v.fit_all);
    if let Some(zoom) = magnification(ui, v.zoom, fit_all, mag, &mut v.zoom_edit) {
        v.zoom = zoom.value();
        v.fit_all = matches!(zoom, Zoom::Fit);
        v.pan = Vec2::ZERO;
    }

    // Resolution: the comp's (as in Composition Settings), or Auto.
    let factor = super::comp_resolution(cx.stage, &info.path);
    let auto = !session.lock().fixed_resolution;
    // AE lists Custom… last; a custom resolution shows as Custom.
    let steps = super::comp_steps(cx.stage, &info.path);
    let custom = steps[0] != steps[1] || factor > 4;
    let names = ["Full", "Half", "Third", "Quarter"];
    // Auto shows the resolution it picks in parentheses: "(Half)" (AE).
    let shown_auto;
    let shown = if auto {
        let f = super::render_factor_auto(mag);
        shown_auto = format!(
            "({})",
            names
                .get(f as usize - 1)
                .map_or_else(|| tr("Custom"), |n| tr(n))
        );
        shown_auto.as_str()
    } else if custom {
        tr("Custom")
    } else {
        names
            .get(factor as usize - 1)
            .map_or_else(|| tr("Custom"), |n| tr(n))
    };
    let resp = field(ui, shown, 92.0).on_hover_text(tr("Resolution/Down Sample Factor Popup"));
    common::popup_menu(&resp, &mut |ui| {
        for (i, name) in names.iter().enumerate() {
            let step = i as u32 + 1;
            if ui
                .radio(!auto && !custom && factor == step, tr(name))
                .clicked()
            {
                super::set_resolution(cx, session, [step; 2], false);
                ui.close();
            }
        }
        ui.separator();
        if ui.radio(!auto && custom, tr("Custom...")).clicked() {
            crate::dialogs::open(
                cx.resources,
                crate::dialogs::Dialog::CustomResolution {
                    steps,
                    nested: false,
                },
            );
            ui.close();
        }
        if ui.radio(auto, tr("Auto")).clicked() {
            session.lock().fixed_resolution = false;
            ui.close();
        }
    });

    divider(ui);
    let reserve = if v.on_gpu { 120.0 } else { 220.0 };
    let room = |ui: &Ui, w: f32| ui.available_width() >= w + reserve;
    ui.spacing_mut().item_spacing.x = 4.0;
    let mut opts = session.lock().view_options;
    if room(ui, 130.0) {
        // Fast Previews.
        let d = &mut v.display;
        let resp = icons::button(
            ui,
            Icon::FastPreview,
            20.0,
            d.fast != super::display::Fast::Off,
        )
        .labeled(egui::WidgetType::Button, tr("Fast Previews"))
        .on_hover_text(tr("Fast Previews"));
        let mut draft = super::display::draft_3d(cx.stage, &info.path);
        let was = draft;
        common::popup_menu(&resp, &mut |ui| {
            for (f, name) in super::display::Fast::ALL {
                if ui.radio(d.fast == f, tr(name)).clicked() {
                    d.fast = f;
                    ui.close();
                }
                // AE's order: Off, Adaptive Resolution, Draft 3D, Wireframe.
                if f == super::display::Fast::Adaptive
                    && ui.checkbox(&mut draft, tr("Draft 3D")).clicked()
                {
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .button(tr("Adaptive Resolution Preferences..."))
                .clicked()
            {
                cx.invoke_with(
                    bae_ui::settings::ACTION,
                    serde_json::json!({"page": "previews"}),
                );
                ui.close();
            }
        });
        if draft != was {
            super::display::toggle_draft_3d(cx, &info.path);
        }
        if icons::button(ui, Icon::TransparencyGrid, 20.0, v.checker)
            .labeled_toggle(
                egui::WidgetType::Checkbox,
                tr("Toggle Transparency Grid"),
                v.checker,
            )
            .on_hover_text(tr("Toggle Transparency Grid"))
            .clicked()
        {
            v.checker = !v.checker;
        }
        // Toggle Mask and Shape Path Visibility.
        if room(ui, 24.0)
            && icons::button(ui, Icon::MaskVisibility, 20.0, opts.paths)
                .labeled_toggle(
                    egui::WidgetType::Checkbox,
                    tr("Toggle Mask and Shape Path Visibility"),
                    opts.paths,
                )
                .on_hover_text(tr("Toggle Mask and Shape Path Visibility"))
                .clicked()
        {
            opts.paths = !opts.paths;
        }
        // Region of Interest (Alt/Option-click: reset, draw a new one).
        let d = &mut v.display;
        let resp = icons::button(ui, Icon::RegionOfInterest, 20.0, d.roi_on)
            .labeled_toggle(
                egui::WidgetType::Checkbox,
                tr("Region of Interest"),
                d.roi_on,
            )
            .on_hover_text(tip(
                "Region of Interest",
                "Option-click to reset",
                "Alt-click to reset",
            ));
        if resp.clicked() {
            if alt {
                d.roi = None;
                d.roi_on = true;
            } else {
                d.roi_on = !d.roi_on;
            }
        }
        // Choose grid and guide options (Alt/Option-click: Title/Action Safe).
        super::guides::options_button(ui, &mut opts, true);
    }
    session.lock().view_options = opts;
    if room(ui, 90.0) {
        divider(ui);
        // Show Channel and Color Management Settings (Alt/Option-click:
        // Alpha).
        let d = &mut v.display;
        let resp = icons::button(ui, Icon::Channels, 20.0, d.channel != 0)
            .labeled(
                egui::WidgetType::Button,
                tr("Show Channel and Color Management Settings"),
            )
            .on_hover_text(tip(
                "Show Channel and Color Management Settings",
                "Option-click to show Alpha",
                "Alt-click to show Alpha",
            ));
        if alt {
            if resp.clicked() {
                d.channel = if d.channel == ALPHA { 0 } else { ALPHA };
            }
        } else {
            common::popup_menu(&resp, &mut |ui| {
                for (i, name) in super::display::CHANNELS.iter().enumerate() {
                    if ui.radio(d.channel == i as u32, tr(name)).clicked() {
                        d.channel = i as u32;
                        ui.close();
                    }
                }
                ui.separator();
                if ui.checkbox(&mut d.colorize, tr("Colorize")).clicked() {
                    ui.close();
                }
                ui.separator();
                if ui.button(tr("Set Project Working Space...")).clicked() {
                    crate::dialogs::project_settings(cx);
                    ui.close();
                }
            });
        }
    }
    // Exposure: the button resets it, and a second click brings it back.
    if room(ui, 80.0) {
        let d = &mut v.display;
        if icons::button(ui, Icon::Exposure, 20.0, d.exposure != 0.0)
            .labeled(egui::WidgetType::Button, tr("Reset Exposure"))
            .on_hover_text(tr("Reset Exposure"))
            .clicked()
        {
            d.toggle_exposure();
        }
        // AE: blue hot text, signed ("+0.0").
        let display = |x: f64| format!("{x:+.1}");
        let parse = |t: &str| t.trim().parse::<f64>().ok();
        let mut exposure = f64::from(d.exposure);
        if ui
            .add(
                bae_ui::widgets::HotNumber::new(&mut exposure)
                    .speed(0.05)
                    .range(-40.0..=40.0)
                    .decimals(1)
                    .text(&display, &parse)
                    .label(tr("Adjust Exposure")),
            )
            .on_hover_text(tr("Adjust Exposure"))
            .changed()
        {
            d.exposure = exposure as f32;
        }
    }
    // With OCIO: the display and view the comp is seen through.
    if room(ui, 170.0) {
        crate::dialogs::display_color_space(ui, cx, 150.0);
    }
    if room(ui, 56.0) {
        divider(ui);
        // Take Snapshot / Show Snapshot (held).
        if icons::button(ui, Icon::Snapshot, 20.0, false)
            .labeled(egui::WidgetType::Button, tr("Take Snapshot"))
            .on_hover_text(tr("Take Snapshot"))
            .clicked()
            && let Some(g) = v.gpu.as_mut()
        {
            g.take_snapshot(0);
        }
        let held = icons::button(ui, Icon::ShowSnapshot, 20.0, false)
            .labeled(egui::WidgetType::Button, tr("Show Snapshot"))
            .on_hover_text(tr("Show Snapshot"))
            .is_pointer_button_down_on();
        v.snapshot_button = held;
        if held {
            v.snapshot_shown = Some(0);
        }
    }
    divider(ui);
    if preview_time(ui, info, time) {
        crate::dialogs::go_to_time(cx, session);
    }
    divider(ui);
    // The 3D controls at the right, only in a comp with 3D layers (AE 26).
    if v.has_3d_layers(cx.stage, &info.path) {
        let rest = ui.available_rect_before_wrap();
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rest)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let ui = &mut right;
        ui.spacing_mut().item_spacing.x = 6.0;
        // Select view layout (AE hides bar controls that do not fit).
        if ui.available_width() > 170.0 {
            let n = session
                .lock()
                .views3d
                .get(&info.path)
                .map_or(1, super::view3d::Views::layout);
            let layouts = [(1, "1 View"), (2, "2 Views"), (4, "4 Views")];
            let shown = layouts
                .iter()
                .find(|(k, _)| *k == n)
                .map_or("1 View", |(_, t)| t);
            let resp = field(ui, tr(shown), 70.0).on_hover_text(tr("Select view layout"));
            common::popup_menu(&resp, &mut |ui| {
                for (k, title) in layouts {
                    if ui.radio(n == k, tr(title)).clicked() {
                        cx.invoke_with(
                            super::view3d::ids::LAYOUT,
                            serde_json::json!({ "views": k }),
                        );
                        ui.close();
                    }
                }
                ui.separator();
                let mut shared = super::view3d::shares_options(cx.resources);
                if ui.checkbox(&mut shared, tr("Share View Options")).clicked() {
                    cx.invoke(super::view3d::ids::SHARE);
                    ui.close();
                }
            });
        }
        // 3D View popup: Active Camera, Default, the six orthographic views, the
        // custom views, then the reset line (AE's View ▸ Switch 3D View).
        let current = session
            .lock()
            .views3d
            .get(&info.path)
            .map_or(View3d::Active, |v| v.current);
        let resp = field(ui, tr(current.title()), 100.0).on_hover_text(tr("3D View Popup"));
        common::popup_menu(&resp, &mut |ui| {
            for (i, view) in View3d::ALL.into_iter().enumerate() {
                // Separators after Active Camera, Default and Bottom.
                if matches!(i, 1 | 2 | 8) {
                    ui.separator();
                }
                let title = match view {
                    View3d::Active => active_title(camera_name),
                    other => tr(other.title()).to_owned(),
                };
                if ui.radio(current == view, title).clicked() {
                    cx.invoke_with(
                        super::view3d::ids::SWITCH,
                        serde_json::json!({ "view": view.key() }),
                    );
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(reset_title(current, camera_name)).clicked() {
                cx.invoke(super::view3d::ids::RESET);
                ui.close();
            }
            // AE: the active camera layer's settings ("Camera 1 Settings...").
            if current == View3d::Active
                && let Some((name, layer)) = camera
                && ui.button(settings_title(name)).clicked()
            {
                crate::dialogs::layer_settings(cx, session, layer);
                ui.close();
            }
        });
    }
    // BAE's own hint (no GPU): only when it fits.
    if !v.on_gpu && ui.available_width() > 120.0 {
        ui.label(
            egui::RichText::new(tr("Preview (simplified)"))
                .font(theme::small())
                .color(color::TEXT_DIM),
        );
    }
}

/// A divider between groups of bar controls.
pub(crate) fn divider(ui: &mut Ui) {
    ui.add_space(3.0);
    let x = ui.cursor().left();
    ui.painter().vline(
        x.round() + 0.5,
        ui.max_rect().shrink2(vec2(0.0, 2.0)).y_range(),
        egui::Stroke::new(1.0, color::FIELD_BORDER),
    );
    ui.add_space(4.0);
}

/// Index of Alpha in [`super::display::CHANNELS`].
const ALPHA: u32 = 4;
