//! Composition panel (the comp viewer): the active comp at the current time, layer
//! selection and moving with the Selection tool, magnification and panning,
//! title/action-safe guides and a grid. Pixels come from [`crate::render`] until the
//! GPU compositor (04) publishes viewport textures.

use bae_anim::glam::{DMat4, DVec2};
use bae_anim::{EvaluatedComp, Transform};
use bae_model::{LayerKind, PrimPath, Time, Value};
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::theme::{self, color};
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::json;

use crate::common::{self, EvalCache};
use crate::gpu_preview::{GpuPreview, PreviewImage};
use crate::project::{AsLayers as _, DropPlacement, ItemDrag};
use crate::render::{self, Affine, View};
use crate::session::SharedSession;
use crate::tools::cursor::{self, Hover};
use crate::tools::{Tool, ViewRequest};
use crate::why;

mod adaptive;
pub(crate) mod bar;
mod camera_tool;
mod camera_tracks;
pub(crate) use camera_tracks::ZH as TRACKER_ZH;
pub(crate) mod display;
pub(crate) mod effect_points;
pub(crate) mod errors;
mod feather_tool;
mod follow;
pub(crate) mod plugin_handles;
pub(crate) use follow::merged;
mod free_transform;
mod gizmo3d;
mod group_edit;
pub(crate) mod guides;
mod layout;
mod look_at;
mod menu;
mod motion_path;
mod motion_sketch;
mod navigator;
mod outlines;
mod overlay;
mod particle_guides;
mod path_edit;
mod pen_tool;
pub(crate) mod prefs;
pub(crate) mod puppet_tool;
mod scene_icons;
mod select_tool;
mod shape_tool;
pub(crate) mod start;
mod target_drag;
#[cfg(test)]
mod tests;
mod text_convert;
pub(crate) mod transform;
mod type_tool;
pub(crate) mod view3d;
pub(crate) mod view_options;

pub(crate) use overlay::{mask_color, mask_matrix, path_shapes};
pub(crate) use puppet_tool::record_options_ui as puppet_record_options_ui;
pub(crate) use transform::nudge_layers;

/// The magnification popup (AE 26): `(magnification, label)`.
pub(crate) const MAGNIFICATIONS: [(f32, &str); 14] = [
    (0.015625, "1.5%"),
    (0.03125, "3.1%"),
    (0.0625, "6.25%"),
    (0.125, "12.5%"),
    (0.25, "25%"),
    (0.333, "33.3%"),
    (0.5, "50%"),
    (1.0, "100%"),
    (2.0, "200%"),
    (4.0, "400%"),
    (8.0, "800%"),
    (16.0, "1600%"),
    (32.0, "3200%"),
    (64.0, "6400%"),
];
/// Zoom In / Zoom Out (. and ,) and Zoom tool clicks step by powers of two
/// (AE: 100 % → 50 % → 25 %, no 33.3 %).
const ZOOM_STEPS: [f32; 13] = [
    0.015625, 0.03125, 0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0,
];

/// Zoom to 100 % (/ in the Composition panel).
pub(crate) const ZOOM_100: &str = "motion.viewer.zoom_100";
/// Alt/Option+` and Shift+Alt/Option+`: the next or previous mask on the
/// layer, selected whole (AE).
pub(crate) const SELECT_NEXT_MASK: &str = "motion.layer.select_next_mask";
pub(crate) const SELECT_PREVIOUS_MASK: &str = "motion.layer.select_previous_mask";
/// View ▸ Fit up to 100% (Alt/Option+/).
pub(crate) const FIT_UP_TO_100: &str = "motion.viewer.fit_up_to_100";
/// Zoom In / Out and Resize (Alt/Option+. and ,): the zoom steps and a
/// floating viewer's window grows or shrinks to show the whole comp (AE);
/// docked, only the zoom changes.
pub(crate) const ZOOM_IN_RESIZE: &str = "motion.viewer.zoom_in_resize";
pub(crate) const ZOOM_OUT_RESIZE: &str = "motion.viewer.zoom_out_resize";
/// Zoom without Scrolling (Cmd/Ctrl+Alt+/): 100 %, and a floating viewer's
/// window fits the comp.
pub(crate) const ZOOM_100_RESIZE: &str = "motion.viewer.zoom_100_resize";
/// Copy Frame to Clipboard (AE 26 on macOS: Cmd+Opt+Shift+F5): the frame the
/// viewer shows, as an image other applications paste.
pub(crate) const COPY_FRAME: &str = "motion.viewer.copy_frame_to_clipboard";

/// Put a read-back frame (premultiplied RGBA8) on the system clipboard as an
/// image, on a thread of its own: the clipboard encodes it (PNG/TIFF).
fn clipboard_image(image: bae_gpu::transfer::ImageData, actions: Option<bae_ui::Actions>) {
    let failed = move |error: &dyn std::fmt::Display| {
        let error = error.to_string();
        why::tell(actions.as_ref(), COPY_FRAME, why::NOT_ON_CLIPBOARD, &error);
    };
    let not_started = failed.clone();
    let (width, height) = (image.width as usize, image.height as usize);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..image.height {
        for px in image.row(y)[..width * 4].as_chunks::<4>().0 {
            let a = u32::from(px[3]);
            let straight = |c: u8| {
                (u32::from(c) * 255 + a / 2)
                    .checked_div(a)
                    .unwrap_or(0)
                    .min(255) as u8
            };
            pixels.extend_from_slice(&[straight(px[0]), straight(px[1]), straight(px[2]), px[3]]);
        }
    }
    let copied = std::thread::Builder::new()
        .name("bae-copy-frame".into())
        .spawn(move || {
            let image = arboard::ImageData {
                width,
                height,
                bytes: pixels.into(),
            };
            let _alone = bae_platform::clipboard::alone();
            if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_image(image)) {
                failed(&e);
            }
        });
    if let Err(e) = copied {
        not_started(&e);
    }
}

/// The next zoom step above (`up`) or below `mag`.
pub(crate) fn next_step(mag: f32, up: bool) -> Option<f32> {
    if up {
        ZOOM_STEPS.iter().copied().find(|m| *m > mag * 1.01)
    } else {
        ZOOM_STEPS.iter().rev().copied().find(|m| *m < mag * 0.99)
    }
}

/// A touchscreen reports individual contacts, unlike a trackpad's Zoom event.
/// Only the viewer that received the first contact owns this gesture.
pub(crate) fn touch_pinch(resp: &egui::Response) -> Option<egui::MultiTouchInfo> {
    if !resp.is_pointer_button_down_on() {
        return None;
    }
    resp.ctx.input(|i| i.multi_touch())
}

/// What the mouse wheel and trackpad did this frame over a picture (the
/// viewer and the Layer panel share it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wheel {
    /// A trackpad pinch (its zoom factor; 1 = none).
    pub pinch: f32,
    /// Wheel notches up (> 0) or down: zoom by AE's ±12.5 % per notch.
    pub notches: f32,
    /// How fast the notches zoom: Shift twice, Cmd/Ctrl half (AE 26.2).
    pub rate: f32,
    /// Scrolling to pan (macOS trackpads, Shift+wheel), points.
    pub pan: Vec2,
    /// Alt/Option: zoom around the centre instead of the pointer.
    pub alt: bool,
}

/// Preferences ▸ Previews ▸ Magnification (AE 26): how the wheel and the
/// trackpad zoom the Composition and Layer panels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Magnification {
    /// Type: Legacy — each wheel notch steps through the zoom menu's levels
    /// (instead of Smooth's ×9/8).
    pub legacy: bool,
    /// Behavior: Centered — zoom around the view's center instead of
    /// following the pointer (Alt/Option swaps the two).
    pub centered: bool,
    /// Trackpad Scroll: Zoom — two-finger scrolling zooms instead of panning.
    pub trackpad_zooms: bool,
}

impl Magnification {
    pub(crate) fn of(resources: &bae_app::Resources) -> Self {
        let p = crate::prefs::current(resources);
        Magnification {
            legacy: p.str("previews.magnification_type") == "legacy",
            centered: p.str("previews.magnification_behavior") == "centered",
            trackpad_zooms: p.str("previews.magnification_trackpad_scroll") == "zoom",
        }
    }

    /// Whether the wheel zooms around the pointer (`alt`: Alt/Option held).
    pub(crate) fn follows_pointer(self, alt: bool) -> bool {
        self.centered == alt
    }

    /// The magnification after `notches` wheel notches (up > 0) from `mag`,
    /// Smooth's change per notch times `rate`. Legacy steps whole notches;
    /// `rest` carries the fraction between frames (trackpads and
    /// high-resolution wheels).
    pub(crate) fn wheel_zoom(self, mag: f32, notches: f32, rate: f32, rest: &mut f32) -> f32 {
        if !self.legacy {
            *rest = 0.0;
            let step = 1.0 + WHEEL_ZOOM_STEP * rate * notches.signum();
            return mag * step.powf(notches.abs());
        }
        *rest += notches;
        let whole = rest.trunc();
        *rest -= whole;
        let mut m = mag;
        for _ in 0..whole.abs() as usize {
            if let Some(next) = next_step(m, whole > 0.0) {
                m = next;
            }
        }
        m
    }
}

/// How much faster the Hand tool pans with Shift held (AE 26.2: 11 times
/// the pointer's distance).
pub(crate) const SHIFT_PAN: f32 = 11.0;

/// The pan for a Hand tool drag of `delta` (Shift: faster, AE).
pub(crate) fn hand_pan(ui: &Ui, delta: Vec2) -> Vec2 {
    if ui.input(|i| i.modifiers.shift) {
        delta * SHIFT_PAN
    } else {
        delta
    }
}

/// Where the wheel acts on the picture in `area`: at the pointer, also over
/// what is drawn on the picture and takes the pointer itself (track points,
/// the paint and Puppet tools), which leaves the picture's own response
/// unhovered. `None` over another window or while something is dragged.
pub(crate) fn wheel_pos(ui: &Ui, picture: &egui::Response, area: Rect) -> Option<Pos2> {
    picture.hover_pos().or_else(|| {
        let free = ui.input(|i| !i.pointer.any_down()) && ui.rect_contains_pointer(area);
        ui.input(|i| i.pointer.latest_pos()).filter(|_| free)
    })
}

/// How far a middle-button drag that began on the picture in `area` moved this
/// frame. It pans whatever it began on (AE), so it is read from the pointer:
/// a handle under it would get the drag instead of the picture.
pub(crate) fn middle_drag(ui: &Ui, id: egui::Id, area: Rect) -> Vec2 {
    let button = egui::PointerButton::Middle;
    let (pressed, down, delta) = ui.input(|i| {
        let p = &i.pointer;
        (p.button_pressed(button), p.button_down(button), p.delta())
    });
    if pressed {
        let on = ui.rect_contains_pointer(area);
        ui.data_mut(|d| d.insert_temp(id, on));
    }
    let panning = down && ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if panning && !pressed {
        delta
    } else {
        Vec2::ZERO
    }
}

/// Points of pixel-precise scrolling that make one wheel notch (Windows and
/// Linux high-resolution wheels report pixels).
const POINTS_PER_NOTCH: f32 = 50.0;

/// Read this frame's wheel input. A mouse wheel zooms, twice as fast with
/// Shift and half as fast with Cmd/Ctrl (AE 26.2); pixel-precise scrolling
/// pans on macOS (AE 25.3+ trackpads; it zooms with Trackpad Scroll: Zoom;
/// Shift scrolls sideways) and zooms elsewhere, where it comes from
/// high-resolution wheels (#571).
pub(crate) fn wheel(ui: &Ui, m: Magnification) -> Wheel {
    ui.input(|i| {
        let mut w = Wheel {
            pinch: i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Zoom(f) => Some(*f),
                    _ => None,
                })
                .product(),
            rate: 1.0,
            alt: i.modifiers.alt,
            ..Wheel::default()
        };
        for e in &i.events {
            if let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = e
            {
                // A notch: with Shift macOS turns the wheel sideways.
                let notch = if delta.y != 0.0 { delta.y } else { delta.x };
                match unit {
                    egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page
                        if modifiers.shift || modifiers.command =>
                    {
                        w.rate = if modifiers.shift { 2.0 } else { 0.5 };
                        let page = if *unit == egui::MouseWheelUnit::Page {
                            4.0
                        } else {
                            1.0
                        };
                        w.notches += notch * page;
                    }
                    _ if modifiers.command => w.notches += notch / POINTS_PER_NOTCH,
                    _ if modifiers.shift => {
                        let lines = if *unit == egui::MouseWheelUnit::Point {
                            1.0
                        } else {
                            40.0
                        };
                        w.pan.x += (delta.x + delta.y) * lines;
                    }
                    egui::MouseWheelUnit::Point if cfg!(target_os = "macos") => {
                        if m.trackpad_zooms {
                            w.notches += delta.y / POINTS_PER_NOTCH;
                        } else {
                            w.pan += *delta;
                        }
                    }
                    egui::MouseWheelUnit::Point => w.notches += delta.y / POINTS_PER_NOTCH,
                    egui::MouseWheelUnit::Line => w.notches += delta.y,
                    egui::MouseWheelUnit::Page => w.notches += delta.y * 4.0,
                }
            }
        }
        w
    })
}
/// Magnification change per mouse-wheel notch, in and out (AE 26 Smooth Zoom:
/// ×9/8 and ×7/8, R1; Shift doubles it, Cmd/Ctrl halves it).
pub(crate) const WHEEL_ZOOM_STEP: f32 = 1.0 / 8.0;

/// The comp's own time and the project's revision when the render queue's picture of it
/// came up, and whether the user did something with it since.
#[derive(Clone, Copy)]
struct Rendering {
    time: Time,
    revision: u64,
    taken: bool,
}

#[derive(Default)]
pub struct CompositionViewer {
    cycles: crate::blend::Viewport,
    eval: EvalCache,
    /// Whether expressions follow what is dragged here.
    followers: follow::Followers,
    #[cfg(test)]
    pub(crate) last_comp: Option<std::sync::Arc<EvaluatedComp>>,
    outlines: outlines::Outlines,
    /// CC Particle World producer paths (expressions evaluated once per time).
    particle_paths: particle_guides::PathCache,
    preview_3d: Option<(PrimPath, u64, bool)>,
    /// The expression error banner.
    banner: errors::Banner,
    /// Magnification (1 = 100%: one comp pixel per screen pixel); `None` =
    /// fitted to the panel.
    zoom: Option<f32>,
    /// The magnification being typed (AE: click the percentage).
    zoom_edit: Option<String>,
    /// Fitted with AE's Fit (any magnification) rather than Fit up to 100%.
    fit_all: bool,
    /// Legacy magnification: the part of a wheel notch not yet stepped.
    wheel_rest: f32,
    /// A Zoom tool drag: where it started (screen).
    zoom_drag: Option<Pos2>,
    pan: Vec2,
    /// Title/action safe and grid from the saved panel state, given to the
    /// session's view options on the first frame.
    restore: Option<(bool, bool)>,
    checker: bool,
    /// A guide or the rulers' zero point being dragged; the zero point.
    rulers: guides::Rulers,
    /// Show Channel, Exposure, Region of Interest.
    display: display::Display,
    /// The region of interest being drawn: where the drag started (comp).
    roi_draw: Option<DVec2>,
    /// Show Snapshot: the slot shown while its key (or the button) is held.
    snapshot_shown: Option<usize>,
    /// The Show Snapshot button is held.
    snapshot_button: bool,
    /// The view options of the last frame (saved with the panel).
    saved: guides::ViewOptions,
    locked: bool,
    /// The comp a locked viewer keeps showing (AE's viewer lock).
    pinned: Option<PrimPath>,
    /// Zoom step requested by a shortcut, applied in `ui` (needs the panel rect).
    pending_zoom: Option<bool>,
    /// View ▸ Zoom to 100 % (/) waits for the frame's area.
    pending_100: bool,
    /// After the pending zoom, fit a floating viewer's window to the comp.
    pending_resize: bool,
    /// Copy Frame to Clipboard: the frame read back from the GPU.
    copy_frame: Option<bae_gpu::transfer::PendingReadback>,
    gpu: Option<GpuPreview>,
    gpu_tried: bool,
    /// GPU previews of the other views of the layout (by view index).
    extra_gpu: Vec<Option<GpuPreview>>,
    /// The last frame came from the GPU compositor.
    on_gpu: bool,
    /// The picture last drawn, its comp and what keeps a background frame's
    /// texture alive: drawn again while the next picture of the same comp
    /// renders (playback starting or looping back, a seek, a resolution
    /// change, an edit), so the viewer never flashes its background.
    last_picture: LastPicture,
    /// The project ([`crate::session::Session::project`]) and comp it shows.
    pictured: Option<(u64, PrimPath)>,
    /// Space is held over the viewer (temporary Hand tool): whether the comp was
    /// playing and its time when Space went down, so a Space-drag that pans does
    /// not leave the playback Space started behind.
    space_hold: Option<(bool, Time)>,
    /// A Hand-tool (or Space) drag is panning the view.
    panning: bool,
    /// A shape being drawn with a shape tool.
    shape: Option<shape_tool::ShapeDrag>,
    /// Pen tools: the open path being drawn, a Convert Vertex drag.
    pen: pen_tool::PenState,
    feather: feather_tool::FeatherState,
    sketch: motion_sketch::SketchState,
    /// Selection, Rotation and Pan Behind tools: transform drags, marquee,
    /// selected mask vertices.
    select: select_tool::SelectState,
    /// Magnification of the last frame (arrow keys nudge by screen pixels).
    mag: f32,
    /// Layers under the pointer when the context menu opened (topmost first).
    menu_layers: Vec<PrimPath>,
    /// Arrow-key nudges while a key is held (one undo step on release).
    nudge: Option<Nudge>,
    /// The motion path keyframe the context menu opened on (AE: the keyframe
    /// menu instead of the layer menu).
    menu_key: Option<bae_motion::KeyRef>,
    /// Pixel step the last frame rendered at (1 Full, 2 Half …).
    render_factor: [u32; 2],
    /// Fast Previews ▸ Adaptive Resolution's estimate.
    adaptive: adaptive::Adaptive,
    /// When the pointer last moved during a drag.
    moved: Option<std::time::Instant>,
    /// Type tool: text being typed or edited.
    type_tool: type_tool::TypeState,
    /// Settings read at the start of each frame.
    prefs: prefs::ViewerPrefs,
    /// Comp → screen mapping of the last frame.
    last_view: Option<View>,
    /// Others' pointers over the comp, gliding to where they were last seen.
    pointer_trail: bae_ui::pointers::Trail,
    /// The pointers drawn last frame and where (tests).
    #[cfg(test)]
    last_pointers: Vec<(String, Pos2)>,
    /// The picture area of the last frame.
    #[cfg(test)]
    last_area: Option<Rect>,
    /// Motion paths of the selected layers (C).
    motion_path: motion_path::MotionPathState,
    /// Point controls of the selected effects.
    effect_points: effect_points::EffectPoints,
    plugin_handles: plugin_handles::PluginHandles,
    camera_tracks: camera_tracks::Selection,
    /// Puppet tools: the pin being dragged.
    puppet: puppet_tool::PuppetState,
    /// Something in the viewer uses Esc (a drag, text, Free Transform, a
    /// menu): Esc goes to it instead of switching to the last 3D view.
    esc_taken: bool,
    /// Esc to give back to the viewer's widgets this frame.
    escape: bool,
    /// The current time and since when it has not changed (idle prefetch).
    idle: Option<(PrimPath, Time, u64, std::time::Instant)>,
    /// The render queue's picture of the comp is shown.
    rendering: Option<Rendering>,
    /// Pixel at primary press, before the pointer crosses the drag threshold.
    mask_start_color: Option<[u8; 4]>,
    /// A camera tool drag.
    camera_drag: Option<camera_tool::CameraDrag>,
}

#[cfg(test)]
impl CompositionViewer {
    /// The picture in the window, if there is one.
    pub(crate) fn shown_for_test(
        &self,
        registry: &bae_gpu::viewport::ViewportTextureRegistry,
    ) -> Option<bae_gpu::wgpu::Texture> {
        let (_, image, _) = self.last_picture.as_ref().filter(|_| self.on_gpu)?;
        Some(registry.get(image.viewport)?.view.texture().clone())
    }

    /// Show Channel (0: RGB, 1: red) and Exposure.
    pub(crate) fn display_for_test(&mut self, channel: u32, exposure: f32) -> bae_render::Display {
        (self.display.channel, self.display.exposure) = (channel, exposure);
        self.display.render()
    }

    /// Whether the viewer asks for frames of its own.
    pub(crate) fn asks_for_test(&self) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| gpu.playback.asks())
    }

    /// Whether a frame was rendered on the window's thread.
    pub(crate) fn rendered_here_for_test(&self) -> bool {
        self.gpu.as_ref().is_some_and(GpuPreview::rendered_here)
    }
}

impl CompositionViewer {
    /// AE: while the render queue renders this comp, the viewer shows each frame as it
    /// renders and its time (the comp's own `time` stays). AE lets nobody work meanwhile;
    /// here the viewer is the user's again once they move the time or change something,
    /// until the queue is done.
    fn queue_picture(
        &mut self,
        cx: &PanelContext<'_>,
        session: &SharedSession,
        comp: &PrimPath,
        time: Time,
    ) -> Option<crate::render_queue::RenderPreview> {
        let Some(preview) = crate::render_queue::preview_of(cx.resources, comp) else {
            self.rendering = None;
            return None;
        };
        let revision = cx.stage.revision();
        let shown = self.rendering.get_or_insert(Rendering {
            time,
            revision,
            taken: false,
        });
        let works = {
            let s = session.lock();
            s.scrub.is_some() || s.playback.as_ref().is_some_and(|p| p.comp == *comp)
        } || self.nudge.is_some()
            || self.select.drag.is_some()
            || self.type_tool.edited_layer().is_some();
        shown.taken |= works || (shown.time, shown.revision) != (time, revision);
        (!shown.taken).then_some(preview)
    }

    fn has_3d_layers(&mut self, stage: &bae_model::Stage, path: &bae_model::PrimPath) -> bool {
        let revision = stage.revision();
        if let Some((comp, rev, result)) = &mut self.preview_3d
            && comp == path
        {
            // Without one, only the layers that changed can be one.
            let layers = path.child("layers").ok();
            let mut looked = None;
            let mut may_differ = |change: &bae_model::Change| {
                use bae_model::Change;
                if matches!(change, Change::AttrChanged { attr, .. }
                    if !matches!(attr.as_str(), "three_d" | "kind"))
                {
                    return false;
                }
                let at = change.path();
                if *result || layers.as_ref().is_none_or(|l| at.is_prefix_of(l)) {
                    return true;
                }
                let layer = layers.as_ref().and_then(|l| at.child_of_holding(l));
                if layer.is_none() || looked == layer {
                    return false;
                }
                let is = layer.as_ref().is_some_and(|l| common::is_3d(stage, l));
                looked = layer;
                is
            };
            if stage.holds_since(*rev, &mut may_differ) {
                *rev = revision;
                return *result;
            }
        }
        let result = query::comp_layers(stage, path)
            .iter()
            .any(|layer| common::is_3d(stage, layer));
        self.preview_3d = Some((path.clone(), revision, result));
        result
    }

    pub fn new(state: Option<&serde_json::Value>) -> Self {
        let mut v = CompositionViewer::default();
        if let Some(s) = state {
            let b = |k: &str| s.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
            v.restore = Some((b("safe"), b("grid")));
            v.checker = s.get("checker").and_then(|v| v.as_bool()).unwrap_or(false);
            v.pinned = s
                .get("pinned")
                .and_then(|p| p.as_str())
                .and_then(|p| PrimPath::new(p).ok());
            v.locked = v.pinned.is_some();
            // Saved before the mode was: the default.
            v.display.fast = s
                .get("fast")
                .and_then(|v| v.as_str())
                .and_then(display::Fast::parse)
                .unwrap_or_default();
        }
        v
    }

    /// The comp this viewer shows: the one it is locked to, else the active
    /// comp.
    fn shown_comp(&self, stage: &bae_model::Stage, session: &SharedSession) -> Option<CompInfo> {
        self.pinned
            .as_ref()
            .filter(|_| self.locked)
            .and_then(|p| query::comp_info(stage, p))
            .or_else(|| common::active_comp(stage, session))
    }

    fn paint_guides(
        cx: &PanelContext<'_>,
        painter: &egui::Painter,
        clip: &egui::Painter,
        comp_rect: Rect,
        view: &View,
        opts: guides::ViewOptions,
    ) {
        guides::paint_overlays(cx.resources, painter, clip, comp_rect, view.scale, &opts);
    }

    fn view(&self, area: Rect, info: &CompInfo, ppp: f32) -> (View, f32) {
        let (w, h) = (info.width as f32, info.height as f32);
        // AE 26 leaves 4 pt around a fitted comp (47.2 % in its Default
        // workspace at 1920 x 960).
        let fit = ((area.width() - 8.0) / w)
            .min((area.height() - 8.0) / h)
            .max(0.01);
        // AE's Fit, or Fit up to 100% (the default).
        let fit = if self.fit_all {
            fit
        } else {
            fit.min(1.0 / ppp)
        };
        let scale = self.zoom.map_or(fit, |m| m / ppp);
        let origin = area.center() - vec2(w, h) * scale / 2.0 + self.pan;
        // At native size a fractional texture edge blends adjacent texels.
        let origin = if cfg!(target_os = "macos") && scale == 1.0 / ppp {
            use egui::emath::GuiRounding as _;
            origin.round_to_pixels(ppp)
        } else {
            origin
        };
        let point = self.prefs.point_size;
        (
            View {
                origin,
                aspect: 1.0,
                scale,
                point,
                camera: None,
            },
            scale * ppp,
        )
    }

    fn zoom_by(
        &mut self,
        factor: f32,
        around: Option<Pos2>,
        area: Rect,
        info: &CompInfo,
        ppp: f32,
    ) {
        let (view, mag) = self.view(area, info, ppp);
        let new = (mag * factor).clamp(0.02, 32.0);
        let anchor = around.unwrap_or(area.center());
        let comp_pt = view.to_comp(anchor);
        self.zoom = Some(new);
        let (v2, _) = self.view(area, info, ppp);
        let moved = v2.to_screen(comp_pt);
        self.pan += anchor - moved;
    }

    fn step_zoom(&mut self, up: bool, area: Rect, info: &CompInfo, ppp: f32) {
        let (_, mag) = self.view(area, info, ppp);
        if let Some(m) = next_step(mag, up) {
            self.zoom_by(m / mag, None, area, info, ppp);
        }
    }

    /// An arrow-key nudge by `d` comp pixels: the selected vertices, the
    /// anchor point with the Pan Behind tool, or the selected layers. While an
    /// arrow key stays down the nudges add up, previewed live, and become one
    /// undo step when the keys come up ([`Self::finish_nudge`]).
    fn nudge_by(
        &mut self,
        cx: &PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        d: DVec2,
    ) -> bool {
        match &mut self.nudge {
            Some(Nudge::Vertices(drag, total)) => {
                *total += d;
                drag.update(*total, false);
                return true;
            }
            Some(Nudge::Layers(drag, total)) => {
                *total += d;
                drag.update(*total, false, None);
                return true;
            }
            None => {}
        }
        let Some(comp) = self.evaluate(cx, session, info) else {
            return false;
        };
        let selected = session.lock().selected_layers.clone();
        let prefs = prefs::ViewerPrefs::current(cx.resources);
        let paths = select_tool::point_paths(
            cx.stage,
            &comp,
            session,
            &self.select.vertices,
            prefs,
            self.last_view.as_ref(),
        );
        let masks = select_tool::whole_masks(cx.stage, &session.lock(), &paths);
        // Selected vertices, else the masks selected whole, move (AE).
        let moved = if self.select.vertices.is_empty() {
            masks.first()
        } else {
            self.select.vertices.prim.as_ref()
        };
        if let Some(prim) = moved {
            let Some(p) = paths.iter().find(|p| &p.prim == prim) else {
                return false;
            };
            let sel = path_edit::VertexSelection {
                masks: masks.clone(),
                ..self.select.vertices.clone()
            };
            let others = paths
                .iter()
                .filter(|p| masks.contains(&p.prim))
                .cloned()
                .collect();
            let mut drag = path_edit::PathDrag::new(
                p.clone(),
                path_edit::Hit::Vertex { path: 0, index: 0 },
                &sel,
                DVec2::ZERO,
            )
            .with_others(others);
            drag.update(d, false);
            self.nudge = Some(Nudge::Vertices(drag, d));
            return true;
        }
        if selected.is_empty() {
            return false;
        }
        // Pan Behind: the anchor point moves, the layer stays (AE).
        let kind = if crate::tools::shared(cx.resources).lock().current() == Tool::PanBehind {
            transform::Kind::Anchor {
                start: DVec2::ZERO,
                mode: transform::AnchorDrag::Compensate,
            }
        } else {
            transform::Kind::Move { start: DVec2::ZERO }
        };
        let mut drag = transform::TransformDrag::new(cx.stage, &comp, &selected, kind);
        drag.update(d, false, None);
        self.nudge = Some(Nudge::Layers(drag, d));
        true
    }

    /// The arrow keys are up: the nudges so far become one undo step.
    fn finish_nudge(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
    ) {
        match self.nudge.take() {
            Some(Nudge::Vertices(drag, _)) if drag.changed() => drag.commit(cx, session, info),
            Some(Nudge::Layers(drag, _)) => {
                let time = session.lock().time(&info.path);
                let edits = drag.commit(cx.stage, time);
                if !edits.is_empty() {
                    cx.invoke_with("attr.set_many", json!({ "edits": edits }));
                }
            }
            _ => {}
        }
    }

    /// Select All, Deselect All and Alt+` while masks or path points are
    /// selected act on the paths (AE); false: not handled here.
    fn select_paths(&mut self, id: &str, cx: &PanelContext<'_>, session: &SharedSession) -> bool {
        use crate::actions::ids;
        if ![
            ids::SELECT_ALL,
            ids::DESELECT_ALL,
            SELECT_NEXT_MASK,
            SELECT_PREVIOUS_MASK,
        ]
        .contains(&id)
        {
            return false;
        }
        let Some(info) = common::active_comp(cx.stage, session) else {
            return false;
        };
        let Some(comp) = self.evaluate(cx, session, &info) else {
            return false;
        };
        let prefs = prefs::ViewerPrefs::current(cx.resources);
        let sel = &mut self.select.vertices;
        let paths = select_tool::point_paths(
            cx.stage,
            &comp,
            session,
            sel,
            prefs,
            self.last_view.as_ref(),
        );
        match id {
            ids::SELECT_ALL => select_tool::select_all(cx.stage, session, sel, &paths),
            ids::DESELECT_ALL => select_tool::deselect_paths(cx.stage, session, sel, &paths),
            _ => select_tool::step_mask(cx.stage, session, sel, &paths, id == SELECT_NEXT_MASK),
        }
    }

    fn delete_vertices(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
    ) {
        let Some(comp) = self.evaluate(cx, session, info) else {
            return;
        };
        let prefs = prefs::ViewerPrefs::current(cx.resources);
        let paths = select_tool::point_paths(
            cx.stage,
            &comp,
            session,
            &self.select.vertices,
            prefs,
            self.last_view.as_ref(),
        );
        if path_edit::delete(cx, session, info, &paths, &self.select.vertices) {
            self.select.vertices.clear();
        }
    }

    fn evaluate(
        &mut self,
        cx: &PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
    ) -> Option<std::sync::Arc<EvaluatedComp>> {
        let time = {
            let s = session.lock();
            s.held_viewer_time
                .as_ref()
                .filter(|(p, _)| p == &info.path)
                .map_or_else(|| s.time(&info.path), |(_, t)| *t)
        };
        live_evaluator(&mut self.eval, cx, session)
            .evaluate_comp_shared(cx.stage, &info.path, time)
            .ok()
    }

    /// The region of interest being drawn. Returns true while it takes the
    /// pointer.
    fn roi_frame(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        view: &View,
        painter: &egui::Painter,
        info: &CompInfo,
    ) -> bool {
        let waiting = self.display.roi_on && self.display.roi.is_none();
        if !waiting && self.roi_draw.is_none() {
            return false;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            self.roi_draw = Some(view.to_comp(p));
        }
        let Some(a) = self.roi_draw else {
            return true;
        };
        let b = resp
            .interact_pointer_pos()
            .or(resp.hover_pos())
            .map_or(a, |p| view.to_comp(p));
        let (w, h) = (f64::from(info.width), f64::from(info.height));
        let clamp = |p: DVec2| DVec2::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h));
        let (a, b) = (clamp(a), clamp(b));
        let (lo, hi) = (a.min(b), a.max(b));
        let screen = Rect::from_min_max(view.to_screen(lo), view.to_screen(hi));
        painter.rect_stroke(
            screen,
            0.0,
            Stroke::new(1.0, Color32::WHITE),
            egui::StrokeKind::Middle,
        );
        if !ui.input(|i| i.pointer.primary_down()) {
            self.roi_draw = None;
            let r = bae_render::IRect::new(
                lo.x.floor() as i32,
                lo.y.floor() as i32,
                hi.x.ceil() as i32,
                hi.y.ceil() as i32,
            );
            if r.width() > 0 && r.height() > 0 {
                self.display.roi = Some(r);
            }
        }
        true
    }

    /// Zoom tool click: the next magnification step, keeping `at` in place.
    fn step_zoom_at(&mut self, up: bool, at: Pos2, area: Rect, info: &CompInfo, ppp: f32) {
        let (_, mag) = self.view(area, info, ppp);
        if let Some(m) = next_step(mag, up) {
            self.zoom_by(m / mag, Some(at), area, info, ppp);
        }
    }
}

/// The panel's evaluator showing the value drag in progress (timeline, Effect
/// Controls, Properties …): its targets evaluated as the commit will leave
/// them, so children, expressions, masks and effects follow live (#593).
pub(crate) fn live_evaluator<'a>(
    eval: &'a mut crate::common::EvalCache,
    cx: &PanelContext<'_>,
    session: &SharedSession,
) -> &'a mut bae_anim::Evaluator {
    let overrides = session.lock().live_overrides(cx.stage);
    let eval = eval.get(cx.stage);
    eval.set_overrides(overrides);
    eval
}

/// Arrow-key nudges held down: the drag they add up to and its total offset
/// (comp pixels).
enum Nudge {
    Layers(transform::TransformDrag, DVec2),
    Vertices(path_edit::PathDrag, DVec2),
}

/// Apply the viewer's own transform drag to an evaluated comp and recompute
/// world matrices (value drags in panels are evaluated as overrides instead:
/// [`live_evaluator`]).
fn apply_overrides(comp: &mut EvaluatedComp, d: &transform::TransformDrag) {
    let mut changed = false;
    for layer in &mut comp.layers {
        let three_d = layer.switches.three_d;
        let mut t: Transform = layer.transform;
        let mut touched = false;
        if let Some(e) = d.edits.iter().find(|e| e.path == layer.path) {
            touched = true;
            // Pan Behind: the masks stay put while the content slides.
            if let Some(shift) = d.mask_shift(e) {
                for m in &mut layer.masks {
                    for p in &mut m.shape.vertices {
                        *p = [p[0] + shift.x, p[1] + shift.y];
                    }
                }
            }
            t.position = e.now.position;
            t.anchor_point = e.now.anchor_point;
            t.scale = e.now.scale;
            t.rotation = e.now.rotation;
            t.orientation = e.now.orientation;
        }
        if touched {
            layer.transform = t;
            let camera = matches!(layer.kind, LayerKind::Camera | LayerKind::Light);
            layer.local_matrix = if camera {
                t.camera_matrix()
            } else {
                t.matrix(three_d)
            };
            changed = true;
        }
    }
    if changed {
        // Parents come anywhere in the list: resolve recursively.
        let n = comp.layers.len();
        let mut done = vec![false; n];
        fn world(comp: &mut EvaluatedComp, i: usize, done: &mut [bool], depth: usize) -> DMat4 {
            if done[i] || depth > 64 {
                return comp.layers[i].world_matrix;
            }
            let l = &comp.layers[i];
            let camera = matches!(l.kind, LayerKind::Camera | LayerKind::Light);
            let (local, three_d) = (l.local_matrix, l.switches.three_d || camera);
            // As the evaluator: a 2D layer sees its parents as 2D ones.
            let own = if three_d {
                l.transform.matrix(false)
            } else {
                local
            };
            let (w, flat) = match l.parent {
                Some(p) if p != i => {
                    let w = world(comp, p, done, depth + 1);
                    let flat = comp.layers[p].flat_matrix * own;
                    (if three_d { w * local } else { flat }, flat)
                }
                _ => (local, own),
            };
            comp.layers[i].world_matrix = w;
            comp.layers[i].flat_matrix = flat;
            done[i] = true;
            w
        }
        for i in 0..n {
            world(comp, i, &mut done, 0);
        }
    }
}

/// The transparency grid: one rectangle tiled with a cached 2×2 texture
/// (a rectangle per cell was tens of thousands of shapes at the small size).
pub(crate) fn checkerboard(p: &egui::Painter, r: Rect, resources: &bae_app::Resources) {
    let prefs = prefs::ViewerPrefs::current(resources);
    let s = prefs.checker_size.max(1.0);
    let colors = prefs.checker_colors;
    let ctx = p.ctx();
    let id = egui::Id::new("bae.checkerboard");
    let cached = ctx
        .data(|d| d.get_temp::<([egui::Color32; 2], egui::TextureHandle)>(id))
        .filter(|(c, _)| *c == colors)
        .map(|(_, t)| t);
    let texture = cached.unwrap_or_else(|| {
        let image = egui::ColorImage::new([2, 2], vec![colors[0], colors[1], colors[1], colors[0]]);
        let texture = ctx.load_texture(
            "bae.checkerboard",
            image,
            egui::TextureOptions {
                magnification: egui::TextureFilter::Nearest,
                minification: egui::TextureFilter::Nearest,
                wrap_mode: egui::TextureWrapMode::Repeat,
                mipmap_mode: None,
            },
        );
        ctx.data_mut(|d| d.insert_temp(id, (colors, texture.clone())));
        texture
    });
    // Each texel is one cell: 2 cells per texture repeat.
    let uv = Rect::from_min_max(
        pos2(0.0, 0.0),
        pos2(r.width() / (2.0 * s), r.height() / (2.0 * s)),
    );
    p.image(texture.id(), r, uv, egui::Color32::WHITE);
}

impl Panel for CompositionViewer {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        // Read from the session every frame, so New / Open / Close Project
        // update the tab (and its accessible name) at once (issue #215).
        match self.shown_comp(cx.stage, &common::session(cx.resources)) {
            Some(info) => common::related_tab(cx, "Composition", &info.path, &info.name)
                .marks(crate::presence::tab_marks(cx.resources, &info.path)),
            None => TabInfo::new(format!("{} {}", tr("Composition"), tr("(none)"))),
        }
        .viewer()
        .locked(self.locked)
    }

    fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        let (safe, grid) = self.restore.unwrap_or((self.saved.safe, self.saved.grid));
        let pinned = self.pinned.as_ref().filter(|_| self.locked);
        Some(json!({
            "safe": safe,
            "grid": grid,
            "checker": self.checker,
            "pinned": pinned,
            "fast": self.display.fast.mode(),
        }))
    }

    fn key_scope(&self) -> Option<&'static str> {
        self.type_tool.is_editing().then_some("text_editing")
    }

    fn tool_scopes(&self, resources: &bae_app::Resources) -> &'static [&'static str] {
        crate::paint_panels::tool_scopes(resources)
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if type_tool::TEXT_ACTIONS.contains(&action.id.as_str()) {
            let session = crate::common::session(cx.resources);
            return self.type_tool.format(&action.id, cx, &session);
        }
        if action.id == view3d::ids::LAST && self.esc_taken {
            self.escape = true;
            return true;
        }
        if view3d::handle(action, cx) {
            return true;
        }
        // With a camera tool, F is Look at Selected Layers and Cmd/Ctrl+Shift+F
        // Look at All Layers (AE's camera tool shortcuts; elsewhere they reveal
        // Mask Feather and open Mask Feather).
        let camera_tool = || {
            matches!(
                crate::tools::shared(cx.resources).lock().current().group(),
                crate::tools::Group::Orbit | crate::tools::Group::Pan | crate::tools::Group::Dolly
            )
        };
        let look = if action.id == "motion.reveal"
            && action.params.get("what").and_then(|v| v.as_str()) == Some("mask_feather")
        {
            Some(look_at::ids::SELECTED)
        } else if action.id == crate::masks::ids::MASK_FEATHER {
            Some(look_at::ids::ALL)
        } else {
            None
        };
        if let Some(look) = look.filter(|_| camera_tool()) {
            return look_at::handle(&Invocation::new(look), cx);
        }
        // While a shape is being drawn the keys belong to the drag: Space moves
        // the shape (not playback), arrows and Page Up / Down change it.
        if self.shape.is_some() || self.pen.busy() || self.select.busy() {
            return true;
        }
        let session = common::session(cx.resources);
        if self.select_paths(&action.id, cx, &session) {
            return true;
        }
        match action.id.as_str() {
            display::SHOW_CHANNEL => {
                self.display.shortcut(&action.params);
                true
            }
            display::FAST_PREVIEWS => {
                // Draft 3D (Cmd/Ctrl+Alt+4) is the comp's switch.
                if action.params.get("mode").and_then(|m| m.as_str()) == Some("draft_3d") {
                    if let Some(info) = common::active_comp(cx.stage, &session) {
                        display::toggle_draft_3d(cx, &info.path);
                    }
                    return true;
                }
                if let Some(f) = action
                    .params
                    .get("mode")
                    .and_then(|m| m.as_str())
                    .and_then(display::Fast::parse)
                {
                    self.display.fast = f;
                }
                true
            }
            display::TAKE_SNAPSHOT | display::SHOW_SNAPSHOT | display::PURGE_SNAPSHOT => {
                let slot = action
                    .params
                    .get("slot")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                let slot = (slot.clamp(1, 4) - 1) as usize;
                if let Some(g) = self.gpu.as_mut() {
                    match action.id.as_str() {
                        display::TAKE_SNAPSHOT => {
                            g.take_snapshot(slot);
                        }
                        display::PURGE_SNAPSHOT => g.purge_snapshot(slot),
                        _ => self.snapshot_shown = Some(slot),
                    }
                }
                true
            }
            crate::tools::ids::NUDGE => {
                let p = |k: &str| action.params.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let mag = f64::from(if self.mag > 0.0 { self.mag } else { 1.0 });
                let d = DVec2::new(p("dx") / mag, p("dy") / mag);
                match common::active_comp(cx.stage, &session) {
                    Some(info) => self.nudge_by(cx, &session, &info, d),
                    None => false,
                }
            }
            crate::actions::ids::DELETE if self.camera_tracks.has_selection() => {
                self.camera_tracks.delete_selected(cx)
            }
            crate::actions::ids::DELETE if !self.select.vertices.is_empty() => {
                if let Some(info) = common::active_comp(cx.stage, &session) {
                    self.delete_vertices(cx, &session, &info);
                }
                true
            }
            "viewer.zoom_in" | "viewer.zoom_out" => {
                self.pending_zoom = Some(action.id == "viewer.zoom_in");
                true
            }
            "viewer.fit" => {
                self.zoom = None;
                self.fit_all = true;
                self.pan = Vec2::ZERO;
                true
            }
            ZOOM_100 => {
                self.pending_100 = true;
                true
            }
            ZOOM_IN_RESIZE | ZOOM_OUT_RESIZE => {
                self.pending_zoom = Some(action.id == ZOOM_IN_RESIZE);
                self.pending_resize = true;
                true
            }
            ZOOM_100_RESIZE => {
                self.pending_100 = true;
                self.pending_resize = true;
                true
            }
            COPY_FRAME => {
                if let Some(g) = &self.gpu {
                    self.copy_frame = g.read_frame();
                }
                true
            }
            FIT_UP_TO_100 => {
                self.zoom = None;
                self.fit_all = false;
                self.pan = Vec2::ZERO;
                true
            }
            _ => crate::actions::handle(action, cx, &session),
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        if let Some((safe, grid)) = self.restore.take() {
            let mut s = session.lock();
            s.view_options.safe = safe;
            s.view_options.grid = grid;
        }
        let opts = session.lock().view_options;
        self.saved = opts;
        self.prefs = prefs::ViewerPrefs::current(cx.resources);
        crate::import::drop_on_panel(ui, cx);
        // A viewer opened locked takes its comp; locking keeps the comp shown.
        if let Some(p) = session.lock().viewer_pins.remove(cx.panel.as_str()) {
            self.pinned = Some(p);
            self.locked = true;
        }
        if !self.locked {
            self.pinned = None;
        } else if self.pinned.is_none() {
            self.pinned = session.lock().active_comp.clone();
        }
        // Working in a locked viewer makes its comp the active one (the
        // Timeline and the other panels follow, AE).
        if let Some(p) = self.pinned.clone().filter(|_| self.locked)
            && query::comp_info(cx.stage, &p).is_some()
            && session.lock().active_comp.as_ref() != Some(&p)
            && (cx.focused || ui.ui_contains_pointer() && ui.input(|i| i.pointer.any_pressed()))
        {
            session.lock().open_comp(&p);
        }
        let Some(info) = self.shown_comp(cx.stage, &session) else {
            start::ui(ui, cx, &session);
            return;
        };
        // The shell ticks the clock; this keeps the audio mix current.
        session.lock().update_preview(cx, &info);
        let time = {
            let mut s = session.lock();
            if !ui.input(|i| i.pointer.primary_down()) {
                s.held_viewer_time = None;
            }
            s.held_viewer_time
                .as_ref()
                .filter(|(p, _)| p == &info.path)
                .map_or_else(|| s.time(&info.path), |(_, t)| *t)
        };
        let render_preview = self.queue_picture(cx, &session, &info.path, time);
        if render_preview.is_none()
            && let Some(g) = self.gpu.as_mut()
        {
            g.end_render_preview();
        }
        let time = render_preview.as_ref().map_or(time, |p| p.time);
        let ppp = ui.ctx().pixels_per_point();

        let full = ui.available_rect_before_wrap();
        let fullscreen = session.lock().fullscreen_preview();
        let blender = bae_ui::suite::workspace(ui.ctx()).as_deref() == Some("blender");
        if blender {
            crate::blend::note_region(ui.ctx(), "composition", full);
        }
        // AE 26: a 2 pt line over the 24 pt bar, and the panel's 1 pt edge.
        // The Blender viewport fills its editor; the header is drawn on top.
        let bar_h = if fullscreen || blender { 0.0 } else { 27.0 };
        // The Composition Navigator along the top.
        let nav = Rect::from_min_max(
            full.min,
            pos2(
                full.right(),
                full.top()
                    + if fullscreen || blender {
                        0.0
                    } else {
                        navigator::HEIGHT
                    },
            ),
        );
        let area = Rect::from_min_max(
            pos2(full.left(), nav.bottom()),
            pos2(full.right(), full.bottom() - bar_h),
        );
        let bar = Rect::from_min_max(pos2(full.left(), area.bottom()), full.max);
        // View layout: the active view is the viewer, the others are drawn below.
        let (panes, active) = {
            let s = session.lock();
            s.views3d
                .get(&info.path)
                .map_or((vec![view3d::View3d::Active], 0), |v| {
                    let panes = v.panes();
                    let active = layout::preview_pane(
                        &panes,
                        v.active(),
                        s.is_playing() && s.preview.favor_active_camera,
                        || self.has_3d_layers(cx.stage, &info.path),
                    );
                    (panes, active)
                })
        };
        let pane_rects = layout::rects(area, panes.len());
        let area = if fullscreen {
            area
        } else {
            pane_rects[active.min(pane_rects.len() - 1)]
        };
        // View ▸ Show Rulers: along the top and left of the viewer.
        let (rulers, area) = guides::layout(area, opts.rulers && !fullscreen);
        let resp = ui
            .allocate_rect(area, Sense::click_and_drag())
            .labeled(egui::WidgetType::Image, tr("Composition"));
        if !fullscreen && !blender {
            navigator::bar(ui, cx, &session, nav);
        }
        if std::mem::take(&mut self.escape) {
            ui.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            });
        }

        // Zoom to 100 % around the middle of the view (#569).
        if std::mem::take(&mut self.pending_100) {
            let (_, mag) = self.view(area, &info, ppp);
            self.zoom_by(1.0 / mag, None, area, &info, ppp);
        }
        if let Some(up) = self.pending_zoom.take() {
            self.step_zoom(up, area, &info, ppp);
        }
        if std::mem::take(&mut self.pending_resize) {
            // The whole comp with the 4 pt AE leaves around a fitted one.
            let (view, _) = self.view(area, &info, ppp);
            let want = vec2(info.width as f32, info.height as f32) * view.scale + vec2(8.0, 8.0);
            self.pan = Vec2::ZERO;
            cx.grow_window(want - area.size());
        }
        // Double-clicking the Hand / Zoom tool buttons.
        let request = crate::tools::shared(cx.resources)
            .lock()
            .view_request
            .take();
        match request {
            Some(ViewRequest::Center) => self.pan = Vec2::ZERO,
            Some(ViewRequest::Actual) => {
                self.zoom = Some(1.0);
                self.pan = Vec2::ZERO;
            }
            Some(ViewRequest::Step(up)) => self.step_zoom(up, area, &info, ppp),
            Some(ViewRequest::FitUpTo100) => {
                self.zoom = None;
                self.fit_all = false;
                self.pan = Vec2::ZERO;
            }
            None => {}
        }
        // Wheel (AE-UI-011): a mouse wheel zooms around the pointer (Alt/Option:
        // around the view's center; Shift: scrolls sideways); trackpad scrolling
        // pans (AE 25.3+ on macOS); pinch and Cmd/Ctrl+scroll zoom.
        let mut dolly_notches = 0.0;
        let pinch = touch_pinch(&resp);
        if let Some(touch) = pinch {
            if touch.zoom_delta != 1.0 {
                self.zoom_by(touch.zoom_delta, Some(touch.center_pos), area, &info, ppp);
            }
        } else if let Some(pointer) = wheel_pos(ui, &resp, area)
            && self.shape.is_none()
        {
            let m = Magnification::of(cx.resources);
            let w = wheel(ui, m);
            if bae_ui::gestures::smart_zoom(ui.ctx()) {
                if self.zoom.is_some() {
                    self.zoom = None;
                    self.pan = Vec2::ZERO;
                } else {
                    let (_, mag) = self.view(area, &info, ppp);
                    self.zoom_by((1.0 / mag).max(2.0), Some(pointer), area, &info, ppp);
                }
            } else if w.pinch != 1.0 {
                self.zoom_by(w.pinch, Some(pointer), area, &info, ppp);
            } else {
                if blender && w.notches != 0.0 {
                    dolly_notches = w.notches;
                } else if w.notches != 0.0
                    && self.prefs.dolly_wheel != 0.0
                    && self.has_3d_layers(cx.stage, &info.path)
                {
                    dolly_notches = w.notches * self.prefs.dolly_wheel;
                } else if w.notches != 0.0 {
                    let around = m.follows_pointer(w.alt).then_some(pointer);
                    let (_, mag) = self.view(area, &info, ppp);
                    let to = m.wheel_zoom(mag, w.notches, w.rate, &mut self.wheel_rest);
                    if to != mag {
                        self.zoom_by(to / mag, around, area, &info, ppp);
                    }
                }
                if !blender {
                    self.pan += w.pan;
                }
            }
        }
        // With a camera tool these drags pan and dolly the camera.
        let selected_tool = crate::tools::shared(cx.resources).lock().current();
        let alt_drag = self.prefs.alt_camera_navigation
            && resp.dragged()
            && ui.input(|i| i.modifiers.alt && !i.key_down(egui::Key::Space))
            && self.has_3d_layers(cx.stage, &info.path);
        let navigating = alt_drag || self.camera_drag.is_some();
        let blend_middle = blender && resp.dragged_by(egui::PointerButton::Middle);
        let camera_tool = if blend_middle {
            if ui.input(|i| i.modifiers.shift) {
                Tool::PanCursor
            } else {
                Tool::OrbitScene
            }
        } else if alt_drag || (navigating && !selected_tool.is_camera()) {
            Tool::OrbitCursor
        } else {
            selected_tool
        };
        if !blender
            && (resp.dragged_by(egui::PointerButton::Middle)
                || resp.dragged_by(egui::PointerButton::Secondary))
            && !camera_tool.is_camera()
            && !navigating
        {
            self.pan += hand_pan(ui, resp.drag_delta());
        }
        let (mut view, mut mag) = self.view(area, &info, ppp);
        if fullscreen {
            let size = vec2(info.width as f32, info.height as f32);
            view.scale = (area.width() / size.x).min(area.height() / size.y);
            view.origin = area.center() - size * view.scale * 0.5;
            mag = ppp * view.scale;
        }
        self.last_view = Some(view);
        #[cfg(test)]
        {
            self.last_area = Some(area);
        }
        if self.mag != mag {
            self.mag = mag;
            crate::tools::shared(cx.resources).lock().magnification = mag;
        }

        // GPU preview through 04's compositor when the app has a GPU.
        if self
            .gpu
            .as_ref()
            .is_some_and(|g| !g.is_current(cx.resources))
        {
            self.gpu = None;
            self.gpu_tried = false;
            self.last_picture = None;
        }
        // Another comp, or another project's with the same name: none of the last
        // one's pictures.
        let pictured = Some((session.lock().project, info.path.clone()));
        if self.pictured != pictured {
            self.pictured = pictured;
            self.last_picture = None;
            for g in self
                .gpu
                .iter_mut()
                .chain(self.extra_gpu.iter_mut().flatten())
            {
                g.blank();
            }
        }
        if self.gpu.is_none() && !self.gpu_tried {
            self.gpu_tried = true;
            self.gpu = GpuPreview::new(cx.resources, ui.ctx());
        }
        if let Some(pending) = &self.copy_frame {
            if let Some(g) = &self.gpu {
                g.poll();
            }
            match pending.try_finish() {
                Some(result) => {
                    self.copy_frame = None;
                    let actions = cx.resources.get::<bae_ui::Actions>();
                    match result {
                        Ok(image) => clipboard_image(image, actions.cloned()),
                        Err(e) => {
                            let error = e.to_string();
                            why::tell(actions, COPY_FRAME, why::NOT_ON_CLIPBOARD, &error);
                        }
                    }
                }
                None => ui.ctx().request_repaint(),
            }
        }
        let mut resolution = {
            let s = session.lock();
            // Preview ▸ Resolution overrides the viewer's while playing.
            match s.preview_options().resolution.filter(|_| s.is_playing()) {
                Some(r) => [r; 2],
                None if s.fixed_resolution => comp_steps(cx.stage, &info.path),
                None => [render_factor_auto(mag); 2],
            }
        };
        // Fast Previews while something is dragged.
        let interacting = resp.dragged() || self.select.busy() || session.lock().scrub.is_some();
        if let Some(g) = self.gpu.as_ref() {
            self.adaptive.observe(&info.path, g.take_cost());
        }
        // Adaptive Resolution: the finest factor that keeps up while the
        // pointer moves; the viewer's own once it rests.
        let mut reduced = None;
        if interacting && self.display.fast == display::Fast::Adaptive {
            let now = std::time::Instant::now();
            if self.moved.is_none() || ui.input(|i| !i.events.is_empty()) {
                self.moved = Some(now);
            }
            let still = self.moved.map_or(std::time::Duration::ZERO, |t| now - t);
            let keep =
                self.prefs.adaptive_3d_quality_only && display::advanced_3d(cx.stage, &info.path);
            if still < adaptive::REST && !keep {
                let base = resolution[0].max(resolution[1]);
                let n = self.adaptive.factor(base, self.prefs.adaptive_limit);
                if n > base {
                    resolution = resolution.map(|r| r.max(n));
                    reduced = Some(n);
                    // Redraw at the viewer's resolution once the pointer rests.
                    ui.ctx().request_repaint_after(adaptive::REST - still);
                }
            }
        } else {
            self.moved = None;
        }
        let wireframe = interacting && self.display.fast == display::Fast::Wireframe;
        self.render_factor = resolution;
        let audio_only = {
            let s = session.lock();
            s.is_playing() && !s.preview_options().video
        };
        if audio_only {
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.playback.stop();
            }
            ui.painter().rect_filled(area, 0.0, Color32::BLACK);
            bar::bottom_bar(ui, cx, bar, self, &info, time, mag, &session, None);
            return;
        }
        // Paint.
        let painter = ui.painter_at(area);
        let controls = view_options::shown_controls(&session.lock());
        // Region of interest for Crop Comp to Region of Interest (AE turns it
        // off once the comp is cropped to it).
        {
            let mut s = session.lock();
            if std::mem::take(&mut s.roi_cropped) {
                self.display.roi_on = false;
                self.display.roi = None;
            }
            match self.display.roi() {
                Some(r) => {
                    let rect = [r.x0, r.y0, r.x1, r.y1].map(f64::from);
                    s.roi = Some((info.path.clone(), rect));
                }
                None if s.roi.as_ref().is_some_and(|(c, _)| *c == info.path) => s.roi = None,
                None => {}
            }
        }
        let face = bae_ui::suite::workspace(ui.ctx());
        let blend_view = blender || face.as_deref() == Some("blend");
        let rendered = blend_view
            && bae_render::cycles::enabled(cx.stage, &info.path)
            && bae_render::cycles::program().is_some();
        if !rendered {
            self.cycles.clear();
        }
        let pasteboard = session.lock().panel_background.color();
        if blender {
            crate::blend::backdrop(&painter, area);
        } else {
            painter.rect_filled(area, 0.0, pasteboard);
        }
        let comp_rect = render::comp_rect(&view, info.width, info.height);
        // Region of interest: only it shows the comp.
        let comp_rect = match self.display.roi() {
            Some(r) => Rect::from_min_max(
                view.to_screen(DVec2::new(f64::from(r.x0), f64::from(r.y0))),
                view.to_screen(DVec2::new(f64::from(r.x1), f64::from(r.y1))),
            )
            .intersect(comp_rect),
            None => comp_rect,
        };
        let picture_start = bae_ui::suite::mark(ui);
        if blender {
            // The scene view continues through the composition bounds.
        } else if self.checker {
            checkerboard(&painter, comp_rect.intersect(area), cx.resources);
        } else {
            let c = info.bg_color;
            painter.rect_filled(
                comp_rect,
                0.0,
                Color32::from_rgb(
                    (c[0] * 255.0) as u8,
                    (c[1] * 255.0) as u8,
                    (c[2] * 255.0) as u8,
                ),
            );
        }
        let clip = painter.with_clip_rect(comp_rect.intersect(area));
        // A press stops playing, so the tool gets it (the viewer has no tools
        // while playing: the first click with the Type tool did nothing but
        // stop), and so does the Timeline asking to edit a layer's text.
        let pressed = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        if pressed
            || resp.dragged()
            || resp.clicked()
            || crate::tools::shared(cx.resources)
                .lock()
                .edit_text_request
                .is_some()
        {
            session.lock().stop();
        }
        // A value drag that ended without a commit (e.g. cancelled) must not leave
        // its preview behind (a committed one stays until its command has run;
        // text being typed stays while its field has focus).
        if !ui.input(|i| i.pointer.any_down()) && ui.memory(|m| m.focused().is_none()) {
            let mut s = session.lock();
            if s.scrub.as_ref().is_some_and(|s| s.committed.is_none()) {
                s.scrub = None;
            }
        }
        // Nudges end when no arrow key is down (one undo step).
        let arrows = [
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
        ];
        if self.nudge.is_some() && !ui.input(|i| arrows.iter().any(|k| i.key_down(*k))) {
            self.finish_nudge(cx, &session, &info);
        }
        // Ctrl+T and Layer ▸ Mask and Shape Path know which vertices are
        // selected.
        {
            let mut s = session.lock();
            if let Some(indices) = s.vertex_request.take()
                && self.select.vertices.prim.is_some()
            {
                self.select.vertices.indices = indices;
            }
            s.vertex_path = self
                .select
                .vertices
                .prim
                .clone()
                .filter(|_| !self.select.vertices.is_empty());
            s.vertex_indices = if s.vertex_path.is_some() {
                self.select.vertices.indices.clone()
            } else {
                Vec::new()
            };
        }
        let scrub = session.lock().scrub.clone();
        let editing = scrub.is_some()
            || session.lock().remote_editing()
            || self.nudge.is_some()
            || self.select.drag.is_some()
            || self.type_tool.edited_layer().is_some();
        let playback = session
            .lock()
            .playback
            .clone()
            .filter(|pb| pb.comp == info.path);
        if let Some(g) = self.gpu.as_mut() {
            // The comp's AE plug-ins start and warm up their runners in the
            // background, from the moment it is shown: the first frames
            // need not wait for them. Not while editing or playing (each
            // update would walk the comp on this thread): once that ends.
            let busy = editing || interacting || session.lock().is_playing();
            let (input, focused) = ui.input(|i| {
                let input = i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::PointerMoved(_)
                            | egui::Event::PointerButton { .. }
                            | egui::Event::MouseWheel { .. }
                            | egui::Event::Key { .. }
                            | egui::Event::Text(_)
                    )
                });
                (input, i.focused)
            });
            g.prepare_effects(cx.resources, cx.stage, &info.path, busy, input, focused);
        }
        let mut completed = None;
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some((generation, item)) = &session.lock().solid_reload {
                gpu.reload_solid(*generation, item);
            }
            gpu.purge(session.lock().purge);
            gpu.playback.set_raster_root(blend_view);
            gpu.purge_snapshots(session.lock().snapshot_purge);
            if editing {
                self.idle = None;
                gpu.playback.stop();
                if let Some(pass) = playback.as_ref().and_then(|pb| pb.caching.clone()) {
                    session.lock().keep_caching(pass);
                }
            } else if render_preview.is_some() {
                self.idle = None;
                gpu.playback.rest(cx.resources);
            } else {
                let range = playback.as_ref().map_or(
                    bae_model::TimeRange::new(
                        time,
                        info.frame_rate
                            .frame_to_time(info.frame_rate.time_to_frame(time) + 1),
                    ),
                    |pb| pb.range,
                );
                let caching = playback.as_ref().and_then(|pb| pb.caching.as_ref());
                let frame_time = caching.map_or(time, |p| info.frame_rate.frame_to_time(p.first));
                let poll_range = if caching.is_some() {
                    bae_model::TimeRange::new(frame_time, frame_time + info.frame_duration())
                } else {
                    range
                };
                let (skip, repeat) = {
                    let s = session.lock();
                    let options = s.preview_options();
                    (options.skip, options.repeat)
                };
                let looping = playback.is_some() && caching.is_none() && repeat;
                let mut shown_now = false;
                let per_refresh = playback.as_ref().filter(|_| skip == 0);
                let per_refresh = per_refresh.map_or(1, |pb| pb.frames_per_refresh());
                gpu.playback.set_per_refresh(per_refresh);
                if let Some((image, actual, errors)) = gpu.playback.poll(
                    cx.stage,
                    cx.resources,
                    &info.path,
                    frame_time,
                    info.frame_rate,
                    poll_range,
                    looping,
                    if playback.is_some() { skip } else { 0 },
                    resolution,
                    fullscreen && playback.is_some() && caching.is_none() && skip == 0,
                    ui.ctx(),
                ) {
                    completed = Some(image);
                    shown_now = actual == time;
                    if actual == time || playback.is_some() {
                        let mut s = session.lock();
                        if playback.is_some() && caching.is_none() {
                            s.drew_preview(actual);
                        }
                        if s.expr_errors != errors {
                            s.expr_errors = errors.to_vec();
                        }
                    }
                }
                if let Some(pass) = caching {
                    let mut pass = pass.clone();
                    let bytes = u64::from(info.width.div_ceil(resolution[0]))
                        * u64::from(info.height.div_ceil(resolution[1]))
                        * 4;
                    let done = gpu.playback.fill_cache(&mut pass, info.frame_rate, bytes);
                    let mut s = session.lock();
                    s.keep_caching(pass);
                    if let Some(report) = done {
                        // An automatic RAM limit leaves the work area intact:
                        // uncached frames still play in sequence on demand.
                        s.finish_cache(&info, false);
                        if let Some(pb) = s.playback.as_mut() {
                            pb.cache_report = Some(report);
                        }
                    }
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(25));
                } else if playback.is_some() && !shown_now && gpu.playback.failed_at(time) {
                    session.lock().stop();
                } else if playback.is_some() {
                    // A cold start: wait until the first playback frame is ready.
                    session.lock().hold_first_frame(shown_now);
                }
                let prefs = crate::prefs::current(cx.resources);
                let source_focused = cx
                    .focused_panel
                    .is_some_and(|id| matches!(id.kind(), "footage" | "layer"));
                if playback.is_none()
                    && !source_focused
                    && prefs.bool(bae_prefs::keys::CACHE_FRAMES_WHEN_IDLE)
                    && !crate::render_queue::rendering(cx.resources)
                {
                    let now = std::time::Instant::now();
                    let revision = cx.stage.revision();
                    let active = ui.input(|i| !i.raw.events.is_empty());
                    let since = match &self.idle {
                        Some((comp, t, rev, since))
                            if !active && comp == &info.path && *t == time && *rev == revision =>
                        {
                            *since
                        }
                        _ => {
                            self.idle = Some((info.path.clone(), time, revision, now));
                            now
                        }
                    };
                    let delay = std::time::Duration::from_secs(
                        prefs.int("previews.idle_delay_before_caching") as u64,
                    );
                    let elapsed = now.duration_since(since);
                    let plan = if !active && elapsed >= delay {
                        crate::playback::idle::Plan::from_prefs(&prefs, &info, time)
                    } else {
                        ui.ctx()
                            .request_repaint_after(delay.saturating_sub(elapsed));
                        None
                    };
                    gpu.playback.prefetch(plan);
                } else {
                    self.idle = None;
                    gpu.playback.prefetch(None);
                }
                gpu.playback.publish_ranges(&session, info.frame_rate);
            }
        }
        if self.gpu.is_none() && playback.as_ref().is_some_and(|pb| pb.caching.is_some()) {
            session.lock().finish_cache(&info, false);
        }
        if playback.is_some() && self.gpu.is_some() && !editing {
            // (What was drawn here before is older from now on.)
            if completed.is_some()
                && let Some(g) = self.gpu.as_mut()
                && let Some(frame) = g.playback.shown_texture()
            {
                g.show_cached(frame);
            }
            let completed = keep_picture(
                &mut self.last_picture,
                self.gpu.as_ref(),
                cx.resources,
                &info.path,
                completed,
            );
            self.on_gpu = completed.is_some();
            if let Some(image) = completed {
                paint_image(&clip, &view, image, cx.resources, true);
            }
            if face.is_some() {
                bae_ui::suite::canvas(ui, picture_start, clip.clip_rect(), self.on_gpu);
            }
            if fullscreen {
                return;
            }
            Self::paint_guides(cx, &painter, &clip, comp_rect, &view, opts);
            let (fps, dropped) = {
                let s = session.lock();
                (s.playback_stats.fps, s.playback_stats.dropped)
            };
            let label = if let Some(pass) = playback.as_ref().and_then(|p| p.caching.as_ref()) {
                format!(
                    "{}  {} / {}",
                    tr("Caching frames"),
                    (pass.next - pass.first).div_euclid(pass.step),
                    pass.frames.div_euclid(pass.step)
                )
            } else {
                let mut label = format!("{fps:.1} fps   {} {dropped}", tr("Dropped frames"));
                if let Some(report) = playback.as_ref().and_then(|p| p.cache_report) {
                    use crate::session::CacheEnd;
                    let result = match report.reason {
                        CacheEnd::Complete => tr("Range cached"),
                        CacheEnd::Capacity => tr("RAM cache full"),
                        CacheEnd::Unavailable => tr("Frame unavailable"),
                    };
                    label.push_str(&format!(
                        "   {result}  {} / {}",
                        report.retained, report.requested
                    ));
                }
                label
            };
            painter.text(
                area.right_top() + vec2(-8., 8.),
                Align2::RIGHT_TOP,
                label,
                theme::body(),
                color::TEXT_STRONG,
            );
            self.banner.ui(ui, cx, &session, area);
            crate::tracker::camera::banner(ui, cx, area);
            crate::presence::follow_bar(ui, cx, area);
            bar::bottom_bar(ui, cx, bar, self, &info, time, mag, &session, None);
            return;
        }

        // Evaluate, with the value a panel drag has reached (live, uncommitted);
        // sampleImage reads the pixels the GPU preview reads back.
        // What is dragged here is among those values where expressions follow it.
        let nudged = match &self.nudge {
            Some(Nudge::Layers(d, _)) => Some(d),
            _ => None,
        };
        let drag = self
            .select
            .drag
            .as_ref()
            .or(nudged)
            .or(self.type_tool.move_drag())
            .filter(|drag| !drag.edits.is_empty());
        let mut previews = self.select.path_previews();
        if previews.is_empty() {
            previews.extend(self.pen.path_preview().or(self.feather.path_preview()));
        }
        if previews.is_empty()
            && let Some(Nudge::Vertices(d, _)) = &self.nudge
        {
            previews = d.previews();
        }
        let edits = {
            let mut commits: Vec<_> = drag.map_or_else(Vec::new, |d| d.commit(cx.stage, time));
            // (An Alt-drag leaves the groups and moves copies of them.)
            if !self.select.group_copy {
                let groups = &self.select.group_drags;
                commits.extend(groups.iter().flat_map(|d| d.commit(cx.stage, time)));
            }
            let auto_key = session.lock().auto_key;
            follow::overrides(cx.stage, time, auto_key, commits, previews.clone())
        };
        if edits.is_empty() {
            self.followers.clear();
        }
        let live = session.lock().live_overrides(cx.stage);
        let with_edits = follow::merged(&live, &edits);
        let mut follow = self.followers.follow();
        let eval = self.eval.get(cx.stage);
        eval.set_overrides(match follow {
            true => with_edits.clone(),
            false => live,
        });
        if let Some(g) = &self.gpu
            && !eval
                .image_samples()
                .is_some_and(|s| std::sync::Arc::ptr_eq(s, g.samples()))
        {
            eval.set_image_samples(Some(g.samples().clone()));
        }
        // The evaluation of the last frame when nothing changed since, and
        // after an edit only the layers it touched evaluated again; shared
        // with the live renderer, copied only when drags change it here.
        let mut comp = match eval.evaluate_comp_shared(cx.stage, &info.path, time) {
            Ok(c) => c,
            Err(e) => {
                ui.painter().text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    e.to_string(),
                    theme::body(),
                    color::TEXT_DIM,
                );
                return;
            }
        };
        // Expression errors at this time: the banner and the timeline's icons.
        {
            let mut s = session.lock();
            if s.expr_errors != comp.errors {
                s.expr_errors = comp.errors.clone();
            }
        }
        if !follow {
            if let Some(drag) = drag {
                apply_overrides(std::sync::Arc::make_mut(&mut comp), drag);
            }
            // A mask or shape path being edited shows in the picture, not only
            // as its outline (#593).
            for (prim, path) in &previews {
                overlay::apply_path_preview(std::sync::Arc::make_mut(&mut comp), prim, path);
            }
        }
        // Shape groups being dragged.
        if !self.select.group_drags.is_empty() && (!follow || self.select.group_copy) {
            let comp = std::sync::Arc::make_mut(&mut comp);
            for d in &self.select.group_drags {
                if let Some(l) = comp.layers.iter_mut().find(|l| l.path == d.layer) {
                    d.preview(l, self.select.group_copy);
                }
            }
        }
        let now = std::time::Instant::now();
        if !edits.is_empty() && self.followers.due(now) {
            eval.set_overrides(with_edits);
            if let Ok(evaluated) = eval.evaluate_comp_shared(cx.stage, &info.path, time) {
                follow::look(&mut self.followers, evaluated, &mut comp, now);
                follow = self.followers.follow();
            }
        }
        #[cfg(test)]
        {
            self.last_comp = Some(comp.clone());
        }
        // The 3D view: 3D layers are seen through its camera.
        let size = DVec2::new(f64::from(info.width), f64::from(info.height));
        if camera_tool.is_camera() || self.camera_drag.is_some() || dolly_notches != 0.0 {
            camera_tool::frame(
                &mut self.camera_drag,
                &resp,
                ui,
                cx,
                &session,
                &info.path,
                &comp,
                size,
                &view,
                camera_tool,
                time,
                dolly_notches,
                self.prefs.reverse_dolly_drag,
            );
        }
        let layer_camera = self.camera_drag.as_ref().and_then(|d| d.layer_camera());
        let view_camera = layer_camera.or_else(|| {
            session
                .lock()
                .views3d
                .get(&info.path)
                .and_then(|v| v.camera_of(panes[active], size, info.pixel_aspect))
        });
        let view = View {
            camera: Some((
                view_camera.unwrap_or_else(|| view3d::active_camera(&comp, size)),
                size,
            )),
            ..view
        };
        if !blender && face.as_deref() == Some("blend") && !rendered {
            crate::blend::grid(&clip, &view, false);
        }
        self.last_view = Some(view);
        // Double-clicking a shape tool button: a layer- or comp-sized shape.
        let tools = crate::tools::shared(cx.resources);
        let fill = tools.lock().fill_request.take();
        if let Some(request) = fill {
            shape_tool::fill_target(cx, &session, &info, &comp, request, &tools, &view);
        }
        // Cmd/Ctrl double-click on the Pan Behind tool button.
        let center = std::mem::take(&mut tools.lock().center_anchor_request);
        if center {
            select_tool::center_anchors(cx, &session, &info, &comp);
        }

        if let Some(g) = self.gpu.as_mut() {
            g.display = self.display.render();
            g.roi = self.display.roi();
            // Footage that is not decoded yet: the picture stays until the live
            // thread has made the next one.
            g.never_waits = true;
            // Edits render on the live thread, never on this one.
            g.live_edit = editing.then(|| ui.input(|i| !i.raw.events.is_empty()));
            g.edit_overrides = if follow { edits } else { Vec::new() };
        }
        // Display colour management for every preview (stills, playback,
        // value drags).
        let options = session.lock().view_options;
        crate::display_color::update(
            cx.stage,
            options.display_color_management,
            options.simulate_output,
        );
        let frame_nr = ui.ctx().cumulative_frame_nr();
        let measure = session
            .lock()
            .timing_column_frame
            .is_some_and(|shown| frame_nr.saturating_sub(shown) <= 1);
        // Live edits, other 3D views than the active camera, the Render Time
        // column (it times this render), Show Channel / Exposure and a region
        // of interest render here; otherwise the frame comes from the
        // background renderer and its cache. Wireframe draws no picture.
        let (histogram_wanted, histogram_stamp) = {
            let s = session.lock();
            (
                s.histogram_wanted
                    .clone()
                    .filter(|(_, shown)| frame_nr.saturating_sub(*shown) <= 1)
                    .map(|(effect, _)| effect),
                s.histogram_stamp.clone(),
            )
        };
        let histogram_now = histogram_wanted.map(|effect| (effect, comp.time, cx.stage.revision()));
        let direct = editing
            || view_camera.is_some()
            || measure
            || self.display.render() != bae_render::Display::default()
            || self.display.roi().is_some();
        // Frames that stopped following one another (playback through this
        // renderer ended, or the viewer went back to the background renderer):
        // the working textures kept for the next frame go back to the budgets.
        if let Some(g) = self.gpu.as_mut() {
            g.end_continuous_if_idle();
        }
        // AE: Caps Lock stops the viewer refreshing; the last picture stays.
        let frozen = bae_ui::keylocks::caps_lock(cx.resources);
        // Effect Controls shows an effect's input histogram (AE's Levels): the
        // live thread takes it while it is not of this time and edit.
        if let Some(now) = histogram_now.filter(|now| Some(now) != histogram_stamp.as_ref())
            && !(editing || wireframe || frozen || render_preview.is_some())
            && let Some(g) = self.gpu.as_mut()
        {
            g.ask_histogram(cx.resources, cx.stage, &comp, now, resolution, view_camera);
        }
        let image = if wireframe || frozen {
            None
        } else if let Some(preview) = &render_preview {
            self.gpu
                .as_mut()
                .and_then(|g| g.show_render_preview(preview))
        } else if direct {
            self.gpu.as_mut().and_then(|g| {
                g.frame_shared(
                    cx.resources,
                    cx.stage,
                    &comp,
                    resolution,
                    view_camera,
                    measure,
                )
            })
        } else {
            if completed.is_some()
                && let Some(g) = self.gpu.as_mut()
                && let Some(frame) = g.playback.shown_texture()
            {
                session.lock().channel_frame = g.playback.shown_channels();
                g.show_cached(frame);
            }
            // Once the comp is on screen: the warm-up never delays the first
            // picture.
            let shown = completed.is_some()
                || self
                    .last_picture
                    .as_ref()
                    .is_some_and(|(comp, ..)| *comp == info.path);
            if let Some(g) = self.gpu.as_mut()
                && shown
            {
                g.warm_live(cx.resources, cx.stage, &comp, resolution);
            }
            completed
        };
        let image = if wireframe {
            None
        } else if render_preview.is_some() {
            // (Not kept: it goes with the export, and what was there before comes back.)
            image
        } else {
            keep_picture(
                &mut self.last_picture,
                self.gpu.as_ref(),
                cx.resources,
                &info.path,
                image,
            )
        };
        // Show Snapshot while F5–F8 (or the bar button) is held.
        let keys = [egui::Key::F5, egui::Key::F6, egui::Key::F7, egui::Key::F8];
        if let Some(s) = self.snapshot_shown
            && !ui.input(|i| i.key_down(keys[s]))
            && !self.snapshot_button
        {
            self.snapshot_shown = None;
        }
        let image = match (self.snapshot_shown, self.gpu.as_mut()) {
            (Some(s), Some(g)) => g.show_snapshot(s).or(image),
            _ => image,
        };
        self.on_gpu = image.is_some();
        if let Some((of, histogram)) = self.gpu.as_mut().and_then(GpuPreview::take_histogram) {
            let mut s = session.lock();
            s.histogram_stamp = Some(of);
            if histogram.is_some() {
                s.histogram = histogram;
            }
        }
        if self
            .gpu
            .as_ref()
            .is_some_and(GpuPreview::waiting_for_samples)
        {
            ui.ctx().request_repaint();
        }
        if let Some(gpu) = self.gpu.as_ref() {
            let mut s = session.lock();
            if let Some(texture) = self
                .snapshot_shown
                .and_then(|slot| gpu.snapshot_texture(slot))
            {
                use std::hash::{Hash, Hasher};
                let mut key = std::collections::hash_map::DefaultHasher::new();
                texture.hash(&mut key);
                s.scope_frame = Some((texture, key.finish()));
                s.scope_source = None;
            } else if let Some(frame) = gpu.output() {
                s.scope_frame = Some(frame);
                s.scope_source = crate::scopes::needs_working_frame(ui.ctx())
                    .then(|| gpu.scope_source())
                    .flatten();
            } else if !self.on_gpu {
                s.scope_frame = None;
                s.scope_source = None;
            }
        }
        // The Info panel: the pointer in comp pixels and, while the panel shows
        // it, the color under it (one texel read back from the GPU frame).
        let tool = tools.lock().current();
        if let Some(h) = resp.interact_pointer_pos().or(resp.hover_pos()) {
            let p = view.to_comp(h);
            let mut s = session.lock();
            s.info.pos = Some([p.x, p.y]);
            let shown = ui
                .ctx()
                .cumulative_frame_nr()
                .saturating_sub(s.info.shown_at)
                < 3;
            let mask = self.prefs.contrasting_masks
                && (tool.is_shape() || tool == Tool::Pen)
                && self.shape.is_none()
                && !self.pen.busy()
                && !s.selected_layers.is_empty();
            if shown || mask {
                let origin = ui.input(|i| i.pointer.press_origin());
                let pressed = ui.input(|i| i.pointer.primary_pressed());
                let down = ui.input(|i| i.pointer.primary_down());
                if pressed {
                    self.mask_start_color = None;
                }
                if mask
                    && down
                    && self.mask_start_color.is_none()
                    && let Some(origin) = origin
                {
                    let p = view.to_comp(origin);
                    self.mask_start_color = self
                        .gpu
                        .as_mut()
                        .and_then(|g| g.pixel([p.x, p.y], ui.ctx()));
                }
                if shown || !down || pressed {
                    s.info.color = self
                        .gpu
                        .as_mut()
                        .and_then(|g| g.pixel([p.x, p.y], ui.ctx()));
                }
            }
        }
        let mut vector = std::borrow::Cow::Borrowed(&*comp);
        // Whether `vector` has layers to draw on the CPU (no copy of the
        // comp is made when it has none: every frame, a big comp's worth).
        let mut draw_vector = true;
        if let Some(img) = image {
            paint_image(&clip, &view, img, cx.resources, false);
            // Until 05's text source is registered, text layers are drawn here.
            let has_text = cx
                .resources
                .get::<crate::PreviewSources>()
                .is_some_and(|sources| {
                    sources
                        .0
                        .snapshot()
                        .iter()
                        .any(|p| p.item().id() == bae_render::anim::TEXT_PROVIDER)
                });
            if has_text {
                // Text renders on the GPU too: nothing is drawn over the image.
                draw_vector = false;
            } else {
                let mut text_only = (*comp).clone();
                for l in &mut text_only.layers {
                    if l.kind != LayerKind::Text {
                        l.visible = false;
                    }
                }
                vector = std::borrow::Cow::Owned(text_only);
            }
        }
        if wireframe {
            // Wireframe: the layers' outlines only.
            let outer = Affine::new(DMat4::IDENTITY);
            for l in comp.layers.iter().filter(|l| l.visible) {
                if let Some(q) = render::bounds_quad(l, &view, &outer) {
                    clip.add(egui::Shape::closed_line(
                        q.to_vec(),
                        Stroke::new(1.0, Color32::WHITE),
                    ));
                }
            }
            draw_vector = false;
        }
        // Something is still warming up (an effect pipeline, the text
        // renderer): the last complete frame stays (none yet: nothing, not the
        // simplified drawing) with a small hint, like AE's render progress.
        // The project being prepared for the viewer (seconds when a large one
        // opens) shows the same.
        let preparing = self
            .gpu
            .as_ref()
            .is_some_and(|g| g.preparing || g.playback.preparing());
        let awaited = self.gpu.as_ref().is_some_and(GpuPreview::awaits_picture);
        if !(preparing || awaited) {
            session.lock().artwork.picture_is_whole();
        }
        if self.on_gpu || !(preparing || awaited) {
            let mut shapes = Vec::new();
            let to_screen = |p: DVec2| view.to_screen(p);
            if draw_vector {
                render::paint_comp(
                    &vector,
                    &clip,
                    &to_screen,
                    Affine::new(DMat4::IDENTITY),
                    1.0,
                    f64::from(view.scale),
                    &mut shapes,
                );
            }
            clip.extend(shapes);
            if self.gpu.is_none() && playback.is_some() {
                session.lock().drew_preview(time);
            }
        }
        if rendered && let Some((camera, _)) = view.camera {
            self.cycles
                .paint(ui, cx, &comp, camera, &clip, comp_rect, editing);
        }
        if fullscreen {
            return;
        }
        if face.is_some() {
            bae_ui::suite::canvas(
                ui,
                picture_start,
                clip.clip_rect(),
                self.on_gpu || !(preparing || awaited),
            );
        }
        crate::tracker::stabilizer::points(cx, ui, &clip, &comp, &view);
        crate::tracker::stabilizer::banner(cx, &info.path, &painter, comp_rect.intersect(area));
        if preparing && !self.on_gpu {
            // Nothing to show yet: in the middle, with a spinner.
            paint_preparing(ui, &painter, comp_rect.intersect(area));
        } else if preparing {
            painter.text(
                area.right_bottom() + vec2(-8.0, -8.0),
                Align2::RIGHT_BOTTOM,
                tr("Preparing…"),
                theme::small(),
                color::TEXT_DIM,
            );
        }
        // AE names the reduced resolution in the viewer's corner.
        if let Some(n) = reduced {
            painter.text(
                area.right_top() + vec2(-8.0, 8.0),
                Align2::RIGHT_TOP,
                format!("{} (1/{n})", tr("Adaptive Resolution")),
                theme::small(),
                color::TEXT,
            );
        }

        Self::paint_guides(cx, &painter, &clip, comp_rect, &view, opts);

        // A shared project: the layers others selected, in their colors with
        // their names (also with Show Layer Controls off).
        for c in crate::presence::others(cx.resources).iter() {
            for l in comp.layers.iter().filter(|l| c.selects(&l.path)) {
                if let Some(q) = render::bounds_quad(l, &view, &Affine::new(DMat4::IDENTITY)) {
                    crate::presence::mark_quad(&painter, q, c);
                }
            }
        }

        let _drawn = pointers(
            &mut self.pointer_trail,
            ui,
            cx,
            &session,
            &info.path,
            &view,
            area,
        );
        #[cfg(test)]
        {
            self.last_pointers = _drawn;
        }

        // Selection: bounding boxes, handles, anchor points (AE draws them in the
        // layer's label color).
        let selected = session.lock().selected_layers.clone();
        let outer = Affine::new(DMat4::IDENTITY);
        // Editing the points of a path: AE hides the layer's box and anchor.
        let points_edited = tool == Tool::Selection
            && (!self.select.vertices.is_empty()
                || !select_tool::targeted_paths(cx.stage, &session.lock(), &self.select.vertices)
                    .is_empty());
        // View ▸ Show Layer Controls off: the tools still work, unseen.
        let hidden = painter.with_clip_rect(Rect::NOTHING);
        let painter = if blender || !opts.layer_controls {
            hidden
        } else {
            painter
        };
        // AE: nulls and the parts of layers on the pasteboard, dotted (not in
        // the other 3D views, which show no comp frame).
        if !rendered && view_camera.is_none() && opts.layer_controls {
            let prefs = self.prefs;
            let frame = render::comp_rect(&view, info.width, info.height);
            (self.outlines).paint(&painter, cx.stage, &comp, &view, frame, &prefs);
            outlines::paint_selected_outside(&painter, &comp, &view, frame, &selected, |l| {
                prefs.handle_color(layer_label_color(cx.stage, l))
            });
            // AE 26: the layer whose Timeline row the pointer is on shows its
            // corners, as under the pointer here, unless it is selected,
            // locked or hidden (Alt does not hide them there).
            let hovered = session.lock().timeline_hover.clone();
            if let Some(l) = hovered
                && !selected.contains(&l)
                && !query::is_locked(cx.stage, &l)
                && let Some(el) = comp.layer(&l)
                && el.visible
            {
                let c = prefs.handle_color(layer_label_color(cx.stage, &l));
                outlines::paint_layer_marks(&painter, el, &view, c);
            }
        }
        // Text being edited shows its caret alone (AE: no box, no anchor).
        let text_edited = self.type_tool.edited_layer().cloned();
        for l in
            common::layers_in(&comp, &selected).filter(|l| text_edited.as_ref() != Some(&l.path))
        {
            let c = self
                .prefs
                .handle_color(layer_label_color(cx.stage, &l.path));
            if self.prefs.show_precomp_bounds {
                overlay::precomp_bounds(&painter, l, &view, &outer, &outer, c);
            }
            // A selected shape group shows its own box and anchor instead.
            let group_shown = self
                .select
                .groups
                .iter()
                .any(|g| g.as_str().starts_with(&format!("{}/", l.path)));
            // AE 26: no box line, eight solid 8 pt handles with a 1 pt
            // shadow to the lower right; none while points are edited.
            if let Some(q) = render::bounds_quad(l, &view, &outer)
                && !points_edited
                && !group_shown
            {
                for i in (0..4).filter(|_| controls.handles) {
                    let mid = q[i] + (q[(i + 1) % 4] - q[i]) / 2.0;
                    for p in [q[i], mid] {
                        let r = Rect::from_center_size(
                            egui::pos2(p.x.round(), p.y.round()),
                            vec2(view.point + 3.0, view.point + 3.0),
                        );
                        painter.rect_filled(
                            r.translate(vec2(1.0, 1.0)),
                            0.0,
                            egui::Color32::from_black_alpha(128),
                        );
                        painter.rect_filled(r, 0.0, c);
                    }
                }
            }
            // A camera's or light's anchor point is its point of interest,
            // not a mark AE draws (its gizmo sits on its position).
            if points_edited
                || group_shown
                || matches!(
                    l.kind,
                    bae_model::LayerKind::Camera | bae_model::LayerKind::Light
                )
            {
                continue;
            }
            let a = l.world_matrix.transform_point3(l.transform.anchor_point);
            let Some(ap) = view.project(a, render::is_3d(l)) else {
                continue;
            };
            paint_anchor_point(&painter, ap, c);
        }
        // A text layer's box was estimated (the fonts were busy): again
        // shortly, with its laid out characters.
        if render::take_estimated_text() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(25));
        }

        // View Options' masks and the bar's Toggle Mask and Shape Path Visibility.
        if controls.masks && opts.paths {
            overlay::masks(&painter, cx.stage, &comp, &view, &selected);
        }
        particle_guides::paint(
            &clip,
            cx.stage,
            eval,
            &comp,
            &view,
            &selected,
            view_camera,
            &mut self.particle_paths,
        );
        // Cameras and lights in the 3D views (not the camera looked through).
        let through = match session.lock().views3d.get(&info.path).map(|v| v.current) {
            None | Some(view3d::View3d::Active) => comp.camera.map(|i| comp.layers[i].path.clone()),
            Some(_) => None,
        };
        if !rendered {
            scene_icons::paint(
                &painter,
                cx.stage,
                &comp,
                &view,
                &selected,
                through.as_ref(),
            );
        }
        if let Some(drag) = &self.camera_drag {
            drag.paint_point(
                &painter,
                &view,
                self.prefs.camera_point,
                resp.interact_pointer_pos(),
            );
        }

        // Interaction by tool. Space held over the viewer is the Hand tool until
        // released (AE-UI-307), except while drawing a shape (Space moves it).
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let space = ui.input(|i| i.key_down(egui::Key::Space)) && !ui.ctx().text_edit_focused();
        if !space {
            self.space_hold = None;
        } else if self.space_hold.is_none()
            && resp.hovered()
            && self.shape.is_none()
            && !self.pen.busy()
            && !self.select.busy()
        {
            let s = session.lock();
            self.space_hold = Some((s.is_playing(), s.time(&info.path)));
        }
        // Region of interest on without a region: a drag draws it, with any
        // tool (the tools wait).
        let roi_busy = self.roi_frame(ui, &resp, &view, &painter, &info);
        // A project that may only be read: the tools that change layers
        // pan the view instead, so nothing is dragged (`bae_ui::read_only`).
        let read_only =
            bae_ui::ProjectReadOnly::of(cx.resources) && tool != Tool::Zoom && !tool.is_camera();
        let hand = pinch.is_none()
            && !roi_busy
            && !navigating
            && (tool == Tool::Hand || self.space_hold.is_some() || self.panning || read_only);
        // What would have edited says why it did not.
        if read_only
            && match tool {
                Tool::Hand => false,
                Tool::Selection => bae_ui::clicks::double_clicked(&resp),
                _ => resp.clicked(),
            }
        {
            bae_ui::read_only::refused(ui);
        }
        // Cmd/Ctrl makes the pen tools the Selection tool while held (AE-SHP-044).
        let (command, alt) = ui.input(|i| (i.modifiers.command, i.modifiers.alt));
        // Cmd/Ctrl+Alt/Option makes the Selection tool the Pen over a path:
        // Add Vertex on a segment, Convert Vertex on a vertex (AE).
        let over_path = || {
            let (selected, shown) = {
                let s = session.lock();
                (s.selected_layers.clone(), s.view_options.paths)
            };
            if !shown {
                return false;
            }
            let paths =
                overlay::editable_paths(cx.stage, &comp, &selected, Some(self.prefs), Some(&view));
            resp.hover_pos()
                .and_then(|pos| overlay::hit(&paths, &view, pos))
                .is_some()
        };
        let effective = if navigating {
            camera_tool
        } else if roi_busy || hand || pinch.is_some() {
            // egui-winit also reports the first finger as a mouse drag.
            // Keep it out of the editing tools during a pinch.
            Tool::Hand
        } else if tool.is_pen() && command && !self.pen.busy() {
            Tool::Selection
        } else if tool == Tool::Selection
            && (self.pen.busy() || command && alt && !self.select.busy() && over_path())
        {
            Tool::Pen
        } else {
            tool
        };
        // AE: paint and Roto Brush work in the Layer panel. Here a click
        // selects the layer under the pointer (or nothing) and a drag warns
        // (once a session); a double-click opens the layer (below).
        if effective.is_layer_paint() {
            if resp.clicked_by(egui::PointerButton::Primary) {
                let hit =
                    pointer.and_then(|pos| select_tool::hit_layer(cx.stage, &comp, &view, pos));
                session.lock().selected_layers = hit.into_iter().collect();
            } else if resp.drag_started_by(egui::PointerButton::Primary) {
                crate::dialogs::warn_layer_panel_tools(cx.resources);
            }
        }
        if bae_ui::clicks::double_clicked(&resp)
            && effective.is_layer_paint()
            && crate::prefs::current(cx.resources)
                .bool("composition.double_click_paint_roto_opens_layer")
            && let Some(layer) =
                pointer.and_then(|pos| select_tool::hit_layer(cx.stage, &comp, &view, pos))
        {
            session.lock().selected_layers = vec![layer.clone()];
            crate::layer_panel::open_clicked(
                cx,
                &session,
                &layer,
                ui.input(|i| i.modifiers.alt),
                effective,
                &mut self.eval,
            );
        }
        if hand && resp.drag_started_by(egui::PointerButton::Primary) {
            self.panning = true;
            // Space started playback when pressed; a Space-drag only pans:
            // back to the time before Space (the drag may already have
            // stopped playback above, after it advanced).
            if let Some((false, t0)) = self.space_hold {
                let mut s = session.lock();
                s.stop();
                s.set_time(&info, t0);
            }
        }
        if self.panning {
            if resp.dragged_by(egui::PointerButton::Primary) {
                self.pan += hand_pan(ui, resp.drag_delta());
            }
            if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                self.panning = false;
            }
        }
        if effective == Tool::Zoom
            && resp.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = pointer
        {
            let out = ui.input(|i| i.modifiers.alt);
            self.step_zoom_at(!out, pos, area, &info, ppp);
        }
        // AE: a Zoom tool drag zooms to the area dragged around.
        if effective != Tool::Zoom {
            self.zoom_drag = None;
        } else if resp.drag_started_by(egui::PointerButton::Primary) {
            self.zoom_drag = ui.input(|i| i.pointer.press_origin());
        }
        if let Some(o) = self.zoom_drag {
            let r = Rect::from_two_pos(o, pointer.unwrap_or(o));
            transform::paint_marquee(&painter, r);
            if !ui.input(|i| i.pointer.primary_down()) {
                self.zoom_drag = None;
                if r.width() > 3.0 && r.height() > 3.0 {
                    let factor =
                        ((area.width() - 8.0) / r.width()).min((area.height() - 8.0) / r.height());
                    self.zoom_by(factor, Some(r.center()), area, &info, ppp);
                    self.pan += area.center() - r.center();
                }
            }
        }
        shape_tool::frame(
            &mut self.shape,
            ui,
            &resp,
            cx,
            &session,
            &info,
            &comp,
            &view,
            effective,
            self.mask_start_color,
        );
        if let Some(d) = &self.shape {
            d.paint(&painter, &view);
        }
        // AE: the Pen or Add Vertex tool on a motion path adds a Position
        // keyframe at the frame clicked.
        self.pen.press_taken = matches!(effective, Tool::Pen | Tool::AddVertex)
            && self.pen.drawing.is_none()
            && resp.hovered()
            && ui.input(|i| i.pointer.primary_pressed())
            && pointer.is_some_and(|pos| motion_path::add_key(&self.motion_path, cx, pos));
        let pen = pen_tool::frame(
            &mut self.pen,
            ui,
            &resp,
            cx,
            &session,
            &info,
            &comp,
            &view,
            effective,
            &painter,
        );
        feather_tool::frame(
            &mut self.feather,
            ui,
            &resp,
            cx,
            &session,
            &info,
            &comp,
            &view,
            effective,
            &painter,
        );
        let type_cursor = type_tool::frame(
            &mut self.type_tool,
            ui,
            &resp,
            area,
            cx,
            &session,
            &info,
            &comp,
            &view,
            effective,
            &painter,
        );
        // Effect point controls: a press on a crosshair is theirs.
        let tracks = self.camera_tracks.frame(
            ui, &resp, cx, &session, &comp, &view, time, &painter, effective,
        );
        let shown = effect_points::Shown::selected(&session);
        let points = effect_points::frame(
            &mut self.effect_points,
            ui,
            &resp,
            cx,
            &session,
            &shown,
            &comp,
            &view,
            effective,
            &painter,
            &self.prefs,
            time,
        );
        // What AE plug-ins draw over the picture.
        let handles = plugin_handles::frame(
            &mut self.plugin_handles,
            ui,
            &resp,
            area,
            cx,
            &session,
            (&shown, plugin_handles::Panel::Comp),
            &comp,
            &view,
            effective,
            &painter,
            time,
            points.owns || points.cursor.is_some(),
        );
        let points = effect_points::PointsFrame {
            owns: points.owns || handles.owns,
            cursor: points.cursor.or(handles.cursor),
        };
        // Puppet tools: pins added and dragged.
        let selected_layers = session.lock().selected_layers.clone();
        let puppet = puppet_tool::frame(
            &mut self.puppet,
            ui,
            &resp,
            cx,
            &session,
            &comp,
            &view,
            effective,
            &painter,
            time,
            &selected_layers,
        );
        // Motion paths (C): drawn for the selected layers; a press on a keyframe
        // square or handle is theirs, not the Selection tool's.
        // Motion Sketch: an armed capture owns the next drag.
        let sketching = motion_sketch::frame(
            &mut self.sketch,
            ui,
            &resp,
            cx,
            &session,
            &info,
            &view,
            &painter,
        );
        let path = motion_path::frame(
            &mut self.motion_path,
            ui,
            &resp,
            cx,
            &session,
            &info,
            &comp,
            &view,
            effective,
            &painter,
            &self.prefs,
        );
        let guide_busy = guides::frame(
            &mut self.rulers,
            ui,
            cx,
            Some(&info.path),
            &view,
            area,
            rulers,
            &opts,
            effective == Tool::Selection && !path.owns && !points.owns && !tracks,
        );
        let select_cursor = if puppet.owns {
            puppet.cursor
        } else if tracks {
            Some(egui::CursorIcon::Crosshair)
        } else if points.owns {
            points.cursor
        } else if path.owns || sketching || guide_busy {
            path.cursor
        } else {
            points.cursor.or(path.cursor).or(select_tool::frame(
                &mut self.select,
                ui,
                &resp,
                cx,
                &session,
                &info,
                &comp,
                &view,
                effective,
                &painter,
                &mut self.eval,
            ))
        };
        // `BAE_LOG=bae::viewer::input=debug`: what a press or release in the
        // viewer reached (clicks that select nothing on some systems).
        if tracing::enabled!(target: "bae::viewer::input", tracing::Level::DEBUG) {
            let (pressed, released, at) = ui.input(|i| {
                (
                    i.pointer.any_pressed(),
                    i.pointer.any_released(),
                    i.pointer.interact_pos(),
                )
            });
            if (pressed || released) && at.is_some_and(|p| area.contains(p)) {
                tracing::debug!(
                    target: "bae::viewer::input",
                    "viewer {} at {at:?} (area {area:?}, ppp {ppp}, {:?}): hovered {} contains {} \
                     clicked {} double {} drag_started {} dragged {} layer {:?} viewer {:?}; \
                     tool {tool:?} effective {effective:?}; puppet {} tracks {tracks} points {} \
                     path {} sketch {sketching} guides {guide_busy} navigating {navigating}; \
                     under {:?}; selected {:?}",
                    if pressed { "press" } else { "release" },
                    ui.input(|i| i.modifiers),
                    resp.hovered(),
                    resp.contains_pointer(),
                    resp.clicked(),
                    bae_ui::clicks::double_clicked(&resp),
                    resp.drag_started(),
                    resp.dragged(),
                    at.and_then(|p| ui.ctx().layer_id_at(p)),
                    ui.layer_id(),
                    puppet.owns,
                    points.owns,
                    path.owns,
                    at.and_then(|p| select_tool::hit_layer(cx.stage, &comp, &view, p)),
                    session.lock().selected_layers,
                );
            }
        }
        if resp.hovered()
            && let Some(pos) = resp.hover_pos()
        {
            let hover = Hover {
                alt: ui.input(|i| i.modifiers.alt),
                dragging: self.panning,
            };
            let shown = pen.as_ref().map_or(effective, |p| p.tool);
            match select_cursor.or(type_cursor) {
                Some(icon) => ui.ctx().set_cursor_icon(icon),
                None => cursor::show(ui, &painter, pos, cursor::for_tool(shown, hover)),
            }
            if pen.as_ref().is_some_and(|p| p.close) {
                cursor::close_mark(&painter, pos);
            }
            // A small star by the crosshair: the drag makes a shape, not a mask.
            if effective.is_shape() {
                let makes_shape = match &self.shape {
                    Some(d) => d.target.makes_shape(),
                    None => {
                        let selected = session.lock().selected_layers.clone();
                        let mask = tools.lock().options.creates_mask;
                        shape_tool::Target::of(cx.stage, &info.path, &selected, mask).makes_shape()
                    }
                };
                if makes_shape {
                    cursor::shape_star(&painter, pos);
                }
            }
        }
        if resp.secondary_clicked() {
            self.menu_key = resp
                .interact_pointer_pos()
                .and_then(|p| self.motion_path.key_at(p));
            if let Some(k) = &self.menu_key {
                let mut s = session.lock();
                if !s.selected_keys.contains(k) {
                    s.selected_keys = vec![k.clone()];
                }
            }
        }
        if !tracks {
            menu::frame(
                &mut self.menu_layers,
                self.menu_key.as_ref(),
                &resp,
                cx,
                &session,
                &comp,
                &view,
                self.type_tool.editing.is_some(),
            );
        }

        // While something is dragged in from another panel the viewer is not
        // "hovered" (egui), so drops read the pointer from the context.
        let dnd_pointer = ui.ctx().pointer_latest_pos();
        if let Some(p) = dnd_pointer.filter(|p| area.contains(*p))
            && bae_ui::suite::file_target(ui.ctx())
        {
            let at = view.to_comp(p);
            bae_ui::suite::target_details(ui.ctx(), json!({"position":[at.x,at.y]}));
        }
        // Items dragged from the project panel: their box where they land
        // (centred on the pointer, AE); a drop makes them layers.
        if let Some(item) = resp.dnd_hover_payload::<ItemDrag>()
            && let Some(p) = dnd_pointer
        {
            let items = item.layer_items(cx.stage, &info.path);
            if !items.is_empty() {
                crate::drag_feedback::accept(ui.ctx());
                let replace = ui
                    .input(|i| i.modifiers.alt)
                    .then(|| select_tool::hit_layer(cx.stage, &comp, &view, p))
                    .flatten()
                    .filter(|layer| {
                        !bae_motion::replace_source::replaceable(
                            cx.stage,
                            std::slice::from_ref(layer),
                        )
                        .is_empty()
                    });
                let mut at = view.to_comp(p);
                // AE: with Shift the box snaps to the comp's center or edges.
                if ui.input(|i| i.modifiers.shift)
                    && let Some(size) = items
                        .first()
                        .and_then(|i| crate::project::item_size(cx.stage, i))
                {
                    let reach = f64::from(transform::SNAP_DISTANCE / view.scale);
                    let comp = [f64::from(info.width), f64::from(info.height)];
                    let half = [size.0 / 2.0, size.1 / 2.0];
                    for axis in 0..2 {
                        let v = if axis == 0 { &mut at.x } else { &mut at.y };
                        let options = [comp[axis] / 2.0, half[axis], comp[axis] - half[axis]];
                        if let Some(best) = options
                            .into_iter()
                            .filter(|o| (o - *v).abs() <= reach)
                            .min_by(|a, b| (a - *v).abs().total_cmp(&(b - *v).abs()))
                        {
                            *v = best;
                        }
                    }
                }
                let clip = ui.painter_at(area);
                if let Some(path) = &replace
                    && let Some(l) = comp.layer(path)
                    && let Some(q) =
                        render::bounds_quad(l, &view, &render::Affine::new(DMat4::IDENTITY))
                {
                    clip.add(egui::Shape::closed_line(
                        q.to_vec(),
                        Stroke::new(2., color::ACCENT),
                    ));
                    clip.text(
                        p + vec2(12., 18.),
                        egui::Align2::LEFT_TOP,
                        bae_ui::tr("Replace layer source"),
                        bae_ui::theme::small(),
                        color::TEXT_STRONG,
                    );
                }
                for size in items
                    .iter()
                    .filter(|_| replace.is_none())
                    .filter_map(|i| crate::project::item_size(cx.stage, i))
                {
                    let half = DVec2::new(size.0, size.1) / 2.0;
                    let r =
                        Rect::from_two_pos(view.to_screen(at - half), view.to_screen(at + half));
                    clip.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.5, color::ACCENT),
                        egui::StrokeKind::Middle,
                    );
                }
                if resp.dnd_release_payload::<ItemDrag>().is_some() {
                    if let Some(layer) = replace {
                        crate::actions::replace_layer_sources(cx, &[layer], &items);
                    } else {
                        item.add_as_layer(cx, &session, DropPlacement::Viewer(Some(at)));
                    }
                }
            }
        }
        // An effect or preset dragged onto a layer (Effects & Presets): the
        // layer is outlined in its label color (AE 26: its box, two lines
        // from the bottom corners to the middle of the top edge, its anchor
        // point); a drop applies it.
        let dragged = resp.dnd_hover_payload::<crate::effects::EffectDrag>();
        let target = dragged
            .as_ref()
            .and(dnd_pointer)
            .and_then(|p| select_tool::hit_layer(cx.stage, &comp, &view, p));
        // AE: the Info panel names the layer under the pointer.
        if session.lock().info.drop_target != target {
            session.lock().info.drop_target = target.clone();
        }
        if let (Some(fx), Some(layer)) = (dragged, target) {
            crate::drag_feedback::accept(ui.ctx());
            if let Some(l) = comp.layer(&layer) {
                let c = self.prefs.handle_color(layer_label_color(cx.stage, &layer));
                let painter = ui.painter_at(area);
                if let Some(q) =
                    render::bounds_quad(l, &view, &render::Affine::new(DMat4::IDENTITY))
                {
                    let stroke = Stroke::new(2.0, c);
                    painter.add(egui::Shape::closed_line(q.to_vec(), stroke));
                    let top = q[0] + (q[1] - q[0]) / 2.0;
                    painter.add(egui::Shape::line(vec![q[3], top, q[2]], stroke));
                }
                let a = l.world_matrix.transform_point3(l.transform.anchor_point);
                if let Some(ap) = view.project(a, render::is_3d(l)) {
                    paint_anchor_point(&painter, ap, c);
                }
            }
            if resp
                .dnd_release_payload::<crate::effects::EffectDrag>()
                .is_some()
            {
                crate::effects::drop_on(cx, &[layer], &fx);
            }
        }

        // 3D Reference Axes: the world axes as the view's camera sees them.
        let opts = session.lock().view_options;
        if !rendered
            && !blender
            && opts.axes
            && opts.layer_controls
            && comp.layers.iter().any(render::is_3d)
            && let Some((camera, _)) = view.camera.as_ref()
        {
            reference_axes(&ui.painter_at(area), area, &camera.world);
        }
        if blender {
            let selected = session.lock().selected_layers.clone();
            let over = ui.painter_at(area);
            if !rendered {
                crate::blend::grid(&over, &view, true);
            }
            crate::blend::outline(&over, &view, &comp.layers, &selected);
            crate::blend::overlay(ui, cx, full);
        } else {
            self.banner.ui(ui, cx, &session, area);
            crate::tracker::camera::banner(ui, cx, area);
            caps_lock_bar(ui, cx, area);
            crate::presence::follow_bar(ui, cx, area);
        }
        if blend_view {
            self.cycles.controls(ui, cx, area, blender, rendered);
        }
        if (blend_view
            && (!rendered || bae_render::cycles::notice().is_some())
            && bae_render::cycles::enabled(cx.stage, &info.path))
            || self
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.playback.cycles_missing())
        {
            bae_ui_panels::cycles::notice(&painter, area);
        }

        self.other_views(ui, cx, &session, &info, &comp, &pane_rects, &panes, active);
        let camera = comp.camera.and_then(|i| comp.layers.get(i));
        let camera = camera.map(|l| (l.name.clone(), l.path.clone()));
        if !blender {
            bar::bottom_bar(
                ui,
                cx,
                bar,
                self,
                &info,
                time,
                mag,
                &session,
                camera.as_ref().map(|(name, layer)| (&name[..], layer)),
            );
        }
        self.esc_taken = self.shape.is_some()
            || self.pen.busy()
            || self.select.busy()
            || self.select.free.is_some()
            || ui.ctx().text_edit_focused()
            || egui::Popup::is_any_open(ui.ctx());
    }
}

/// The 3D Reference Axes in `area`'s lower-left corner: world X (red), Y
/// (green) and Z (blue) as seen by a camera with `world` (camera → comp).
fn reference_axes(painter: &egui::Painter, area: Rect, world: &DMat4) {
    let origin = pos2(area.left() + 28.0, area.bottom() - 28.0);
    let to_camera = world.inverse();
    let axes = [
        (
            bae_anim::glam::DVec3::X,
            "X",
            Color32::from_rgb(230, 70, 70),
        ),
        (
            bae_anim::glam::DVec3::Y,
            "Y",
            Color32::from_rgb(90, 200, 90),
        ),
        (
            bae_anim::glam::DVec3::Z,
            "Z",
            Color32::from_rgb(80, 140, 240),
        ),
    ];
    for (axis, name, color) in axes {
        // Camera space: +x right, +y down (screen), +z away.
        let d = to_camera.transform_vector3(axis).normalize_or_zero();
        let tip = origin + vec2(d.x as f32, d.y as f32) * 18.0;
        painter.line_segment([origin, tip], Stroke::new(1.5, color));
        let label = origin + vec2(d.x as f32, d.y as f32) * 25.0;
        painter.text(label, Align2::CENTER_CENTER, name, theme::small(), color);
    }
}

/// View ▸ Look at Selected / All Layers (see [`look_at`]).
pub(crate) fn look_at(inv: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
    look_at::handle(inv, cx)
}

pub(crate) fn look_at_actions() -> impl Iterator<Item = (&'static str, &'static str)> {
    look_at::ACTIONS.iter().copied()
}

pub(crate) fn look_at_enabled(resources: &bae_app::Resources, all: bool) -> bool {
    look_at::enabled(resources, all)
}

/// A turning arc over "Preparing…" in the middle of `rect`.
fn paint_preparing(ui: &Ui, painter: &egui::Painter, rect: Rect) {
    let center = rect.center();
    let radius = 10.0;
    let start = ui.input(|i| i.time) as f32 * 6.0;
    let arc: Vec<Pos2> = (0..=24)
        .map(|i| {
            let a = start + i as f32 / 24.0 * std::f32::consts::TAU * 0.75;
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(egui::Shape::line(arc, Stroke::new(2.0, color::TEXT_STRONG)));
    painter.text(
        center + vec2(0.0, radius + 8.0),
        Align2::CENTER_TOP,
        tr("Preparing…"),
        theme::body(),
        color::TEXT_STRONG,
    );
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}

/// The picture last drawn, its comp and what keeps a background frame alive.
type LastPicture = Option<(
    PrimPath,
    PreviewImage,
    Option<std::sync::Arc<dyn Send + Sync>>,
)>;

/// `image` (remembered as the last picture of `comp`), or while there is none
/// yet, the last picture of `comp`.
/// AE's red bar while Caps Lock keeps the viewer from refreshing.
/// A shared project's pointers ([`bae_ui::pointers`]): this user's over
/// `comp` (comp pixels, for the others; cleared once it leaves this viewer),
/// and the others' over `comp`, each where its comp pixels show in this
/// viewer, whatever their own zoom and pan. Returns where they were drawn.
fn pointers(
    trail: &mut bae_ui::pointers::Trail,
    ui: &Ui,
    cx: &PanelContext<'_>,
    session: &SharedSession,
    comp: &PrimPath,
    view: &View,
    area: Rect,
) -> Vec<(String, Pos2)> {
    let hover = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| area.contains(*p) && ui.rect_contains_pointer(area));
    {
        let mut s = session.lock();
        match hover {
            Some(p) => {
                let at = view.to_comp(p);
                s.my_pointer = Some((
                    cx.panel.clone(),
                    bae_ui::pointers::PointerAt::Viewer {
                        comp: comp.clone(),
                        pos: [at.x, at.y],
                    },
                ));
            }
            None => {
                if s.my_pointer.as_ref().is_some_and(|(id, _)| id == cx.panel) {
                    s.my_pointer = None;
                }
            }
        }
    }
    let all = bae_ui::pointers::Pointers::of(cx.resources);
    // Glided in comp pixels, drawn where they show now.
    let targets: Vec<(Pos2, &bae_ui::pointers::Pointer)> = all
        .iter()
        .filter_map(|p| match &p.at {
            bae_ui::pointers::PointerAt::Viewer { comp: c, pos } if c == comp => {
                Some((pos2(pos[0] as f32, pos[1] as f32), p))
            }
            _ => None,
        })
        .collect();
    let (mut drawn, busy) = trail.update(std::time::Instant::now(), &targets);
    let painter = ui.painter().with_clip_rect(area);
    for d in &mut drawn {
        d.pos = view.to_screen(DVec2::new(f64::from(d.pos.x), f64::from(d.pos.y)));
        bae_ui::pointers::paint(&painter, d);
    }
    if busy {
        ui.ctx().request_repaint();
    }
    drawn.into_iter().map(|d| (d.id, d.pos)).collect()
}

fn caps_lock_bar(ui: &Ui, cx: &PanelContext<'_>, area: Rect) {
    if !bae_ui::keylocks::caps_lock(cx.resources) {
        return;
    }
    let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - 20.0), area.max);
    ui.painter()
        .rect_filled(bar, 0.0, Color32::from_rgb(0xc8, 0x1e, 0x1e));
    ui.painter().text(
        bar.center(),
        Align2::CENTER_CENTER,
        tr("Refresh Disabled (release Caps Lock to refresh view)"),
        theme::body(),
        Color32::WHITE,
    );
}

fn keep_picture(
    last: &mut LastPicture,
    gpu: Option<&GpuPreview>,
    resources: &bae_app::Resources,
    comp: &PrimPath,
    image: Option<PreviewImage>,
) -> Option<PreviewImage> {
    if let Some(image) = image {
        // A background frame lives as long as something holds it.
        let hold = gpu
            .filter(|g| !g.owns(&image))
            .and_then(|g| g.playback.shown_texture())
            .map(|frame| frame.hold);
        *last = Some((comp.clone(), image, hold));
        return Some(image);
    }
    let (shown, image, _) = last.as_ref()?;
    if shown != comp {
        return None;
    }
    // The handle of a texture published again may have changed.
    let registry = resources.get::<std::sync::Arc<bae_gpu::viewport::ViewportTextureRegistry>>()?;
    Some(PreviewImage {
        handle: registry.display_handle(image.viewport)?,
        ..*image
    })
}

fn paint_image(
    clip: &egui::Painter,
    view: &View,
    img: PreviewImage,
    resources: &bae_app::Resources,
    playing: bool,
) {
    let prefs = crate::prefs::current(resources);
    let fast = match prefs.str("previews.zoom_quality") {
        "faster" => true,
        "more_accurate_except_ram_preview" => playing,
        _ => false,
    };
    if let Some(registry) =
        resources.get::<std::sync::Arc<bae_gpu::viewport::ViewportTextureRegistry>>()
    {
        registry.set_filter(
            img.viewport,
            if fast {
                bae_gpu::wgpu::FilterMode::Nearest
            } else {
                bae_gpu::wgpu::FilterMode::Linear
            },
        );
    }
    let r = img.rect;
    let rect = Rect::from_min_max(
        view.to_screen(DVec2::new(f64::from(r.x0), f64::from(r.y0))),
        view.to_screen(DVec2::new(f64::from(r.x1), f64::from(r.y1))),
    );
    clip.image(
        egui::TextureId::User(img.handle),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// The comp's resolution as a pixel step (Composition Settings > Resolution:
/// 1 Full, 2 Half, 3 Third, 4 Quarter, more Custom).
pub(crate) fn comp_resolution(stage: &bae_model::Stage, comp: &PrimPath) -> u32 {
    comp_steps(stage, comp)[0]
}

/// The pixel step the viewer renders at: the comp's resolution, or on Auto the
/// coarsest step the magnification hides (50 % → Half, 25 % → Quarter).
pub(crate) fn render_factor_auto(mag: f32) -> u32 {
    (1.0 / mag.max(0.01) + 0.01).floor().max(1.0) as u32
}

/// The comp's resolution as pixel steps (horizontal, vertical).
pub(crate) fn comp_steps(stage: &bae_model::Stage, comp: &PrimPath) -> [u32; 2] {
    match stage
        .prim(comp)
        .and_then(|v| query::static_value(&v, "resolution"))
    {
        Some(Value::Vec2([h, v])) => [(h as u32).max(1), (v as u32).max(1)],
        _ => [1, 1],
    }
}

/// Set the active comp's resolution as pixel steps (View > Resolution, the
/// viewer's menu, Custom Resolution) and,
/// with `nested`, of the comps nested in it (AE's "… Recurse" shortcuts); turns
/// Auto off. One `comp.set_settings` per comp, like Composition Settings.
pub(crate) fn set_resolution(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    steps: [u32; 2],
    nested: bool,
) {
    let Some(comp) = session.lock().active_comp.clone() else {
        return;
    };
    session.lock().fixed_resolution = true;
    let mut comps = vec![comp];
    let mut i = 0;
    while nested && i < comps.len() {
        for l in query::comp_layers(cx.stage, &comps[i]) {
            if let Some(Value::PrimRef(src)) = cx
                .stage
                .prim(&l)
                .and_then(|v| query::static_value(&v, "source"))
                && query::comp_info(cx.stage, &src).is_some()
                && !comps.contains(&src)
            {
                comps.push(src);
            }
        }
        i += 1;
    }
    for c in comps {
        if comp_steps(cx.stage, &c) != steps {
            cx.invoke_with("comp.set_settings", json!({"comp": c, "resolution": steps}));
        }
    }
}

/// A layer's anchor point as AE draws it on a selected layer: a 4 pt ring
/// and a cross.
pub(super) fn paint_anchor_point(painter: &egui::Painter, ap: Pos2, c: egui::Color32) {
    painter.circle_stroke(ap, 4.0, Stroke::new(1.0, c));
    painter.line_segment(
        [ap - vec2(7.0, 0.0), ap + vec2(7.0, 0.0)],
        Stroke::new(1.0, c),
    );
    painter.line_segment(
        [ap - vec2(0.0, 7.0), ap + vec2(0.0, 7.0)],
        Stroke::new(1.0, c),
    );
}

/// A layer's label color (Label 8 when it has none).
pub(crate) fn layer_label_color(stage: &bae_model::Stage, layer: &PrimPath) -> egui::Color32 {
    theme::label_color(layer_label(stage, layer))
}

fn layer_label(stage: &bae_model::Stage, layer: &PrimPath) -> usize {
    stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "label"))
        .and_then(|v| v.as_f64())
        .map_or(8, |v| v as usize)
}

mod zh;
pub(crate) use zh::ZH;

/// Registers this module's Chinese strings and panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    bae_ui::i18n::register(view_options::ZH);
    bae_ui::i18n::register(start::ZH);
    bae_ui::i18n::register(display::ZH);
    bae_ui::i18n::register(navigator::ZH);
    crate::register_panel(
        app,
        "composition",
        bae_ui::PanelKind::new("Composition", |spawn| {
            Box::new(CompositionViewer::new(spawn.state))
        })
        .multi_instance(),
    );
}
