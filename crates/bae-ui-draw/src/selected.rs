//! The panels about what is selected: Properties, Transform, Align, Stroke, Transparency. The
//! tables say what is in them (`windows/`), here is what it does.
//!
//! A number that is dragged and a color that is picked only show (`live_preview`) until they are
//! let go of: that is one command.
// Covers in part: `ai:panel/AdobeTransformObjects1`: size without strokes, no options of live shapes
// Covers in part: `ai:panel/AdobeAlignObjects2`: to the selection and to the first artboard, no key object, not by what texts cover
// Covers in part: `ai:panel/Adobe Stroke Palette`: weight, cap, corner, limit, side and dashes; no arrowheads and profiles
// Covers in part: `ai:panel/AI Transparency`: opacity, blending and isolation; no masks and knockout groups
// Covers in part: `ai:panel/Adobe Properties Palette`: place, color, weight, opacity and aligning of the selection, units and rulers of the document

use std::collections::HashMap;

use bae_draw::{look, query};
use bae_model::{PREVIEW, PrimPath, PrimType, Stage, Value};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::color;
use bae_ui::{Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use serde_json::{Value as Json, json};

use crate::canvas::select::Frame;
use crate::i18n::tr;
use crate::state::{self, SharedDraw};
use crate::windows::unit;

/// The controls that are an attribute of paths and texts, wherever these are in the selection.
const PAINT: &[(&str, &str)] = &[
    ("weight", "stroke:width"),
    ("stroke_weight", "stroke:width"),
    ("cap", "stroke:line_cap"),
    ("join", "stroke:line_join"),
    ("miter_limit", "stroke:miter_limit"),
    ("align", "stroke:align"),
];
/// Those that are one of the selected objects themselves.
const OBJECT: &[(&str, &str)] = &[
    ("opacity", "transform:opacity"),
    ("blend", "blend_mode"),
    ("isolate", "isolated"),
];
const DASHES: &str = "stroke:dashes";
/// The buttons of the Align panel, as the command calls them.
const ALIGN: &[(&str, &str)] = &[
    ("left", "left"),
    ("center", "center"),
    ("right", "right"),
    ("top", "top"),
    ("middle", "middle"),
    ("bottom", "bottom"),
    ("dist_left", "distribute_left"),
    ("dist_center", "distribute_center"),
    ("dist_right", "distribute_right"),
    ("dist_top", "distribute_top"),
    ("dist_middle", "distribute_middle"),
    ("dist_bottom", "distribute_bottom"),
    ("space_h", "space_across"),
    ("space_v", "space_down"),
];

fn attr_of(id: &str) -> Option<&'static str> {
    let mut all = PAINT.iter().chain(OBJECT);
    all.find(|(control, _)| *control == id).map(|(_, a)| *a)
}

fn dash_of(id: &str) -> Option<usize> {
    let all = ["dash_1", "gap_1", "dash_2", "gap_2", "dash_3", "gap_3"];
    all.iter().position(|d| *d == id)
}

/// What the panels show of the selection: read again when the project or the selection is another.
#[derive(Default)]
struct Seen {
    at: Option<u64>,
    selection: Vec<PrimPath>,
    /// The paths and texts in it.
    painted: Vec<PrimPath>,
    frame: Option<Frame>,
    /// Where the rulers begin.
    zero: [f64; 2],
    /// By attribute; none: not all have the same.
    values: HashMap<String, Option<Value>>,
    name: String,
}

/// Of more objects than this only so many are asked what they have.
const MOST: usize = 5000;

impl Seen {
    fn follow(&mut self, stage: &Stage, drawing: Option<&PrimPath>, selection: Vec<PrimPath>) {
        if self.at == Some(stage.revision()) && self.selection == selection {
            return;
        }
        *self = Seen {
            at: Some(stage.revision()),
            frame: Frame::of(stage, &selection),
            name: match selection.as_slice() {
                [] => tr("No Selection").to_owned(),
                [one] => crate::layers::name_of(stage, one),
                all => tr("{n} objects").replace("{n}", &all.len().to_string()),
            },
            ..Seen::default()
        };
        let boards = drawing.map(|d| query::artboards(stage, d));
        let first = boards.as_ref().and_then(|b| b.first());
        let first = first.and_then(|b| query::artboard_info(stage, b));
        self.zero = first.map_or([0.0; 2], |b| b.origin);
        for object in &selection {
            painted(stage, object, &mut self.painted);
        }
        let paint = ["fill:kind", "fill:color", "stroke:kind", "stroke:color"];
        let of_paint = PAINT.iter().map(|(_, a)| *a).chain([DASHES]).chain(paint);
        for attr in of_paint {
            let value = same(stage, &self.painted, attr);
            self.values.insert(attr.to_owned(), value);
        }
        for (_, attr) in OBJECT {
            let value = same(stage, &selection, attr);
            self.values.insert((*attr).to_owned(), value);
        }
        self.selection = selection;
    }

    fn token(&self, attr: &str) -> Option<&str> {
        self.values.get(attr)?.as_ref()?.as_str()
    }
}

fn painted(stage: &Stage, art: &PrimPath, out: &mut Vec<PrimPath>) {
    let Some(view) = stage.prim(art) else { return };
    if view.is_a(&PrimType::ART_PATH) || view.is_a(&PrimType::ART_TEXT) {
        out.push(art.clone());
        return;
    }
    for inside in query::artwork(stage, art) {
        painted(stage, &inside, out);
    }
}

/// What all of `objects` have there. `None`: not the same.
fn same(stage: &Stage, objects: &[PrimPath], attr: &str) -> Option<Value> {
    let mut all = objects.iter().take(MOST).map(|o| {
        let view = stage.prim(o)?;
        let value = view.static_value(attr);
        // (No dashes at all are none of them.)
        value.or_else(|| (attr == DASHES).then(|| Value::FloatList(Vec::new())))
    });
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)?
}

struct Selected {
    state: SharedDraw,
    seen: Seen,
    /// The command that is being shown.
    shown: Option<Json>,
    /// Where all was before a number began to be dragged.
    before: Option<Frame>,
    /// Width and height go together.
    linked: bool,
    /// Align To: the artboard.
    to_artboard: bool,
}

impl Selected {
    fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.state.lock();
        let selection = state.selection(cx.stage);
        let drawing = state.drawing(cx.stage);
        drop(state);
        self.seen.follow(cx.stage, drawing.as_ref(), selection);
    }

    /// Runs `command`, or shows what it would do.
    fn run(&mut self, cx: &mut PanelContext<'_>, command: &str, params: Json, step: Step) {
        let shows = step == Step::Going;
        if shows && self.shown.as_ref() == Some(&params) {
            return;
        }
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        match step {
            Step::Going => {
                let mut shown = params.clone();
                shown[PREVIEW] = true.into();
                cx.invoke_with(command, shown);
                self.shown = Some(params);
            }
            Step::Done => {
                self.before = None;
                cx.invoke_with(command, params);
            }
            Step::Back => self.before = None,
        }
    }

    fn set_look(&mut self, cx: &mut PanelContext<'_>, objects: &[PrimPath], set: Json, step: Step) {
        let params = json!({"objects": objects, "set": set});
        self.run(cx, "art.set_look", params, step);
    }

    /// The point of the frame that the numbers are about.
    fn reference(&self) -> [f64; 2] {
        self.state.lock().reference
    }

    /// `x`, `y`, `w`, `h`, `rotate`, `shear`: how it is.
    fn place(&self, id: &str) -> Option<f64> {
        let frame = self.seen.frame.as_ref()?;
        let at = frame.at(self.reference());
        Some(match id {
            "x" => at.x - self.seen.zero[0],
            "y" => at.y - self.seen.zero[1],
            "w" => frame.area.width(),
            "h" => frame.area.height(),
            // (There angles go the other way round.)
            "rotate" => 0.0 - frame.turned,
            "shear" => 0.0,
            _ => return None,
        })
    }

    fn set_place(&mut self, cx: &mut PanelContext<'_>, id: &str, now: f64, step: Step) {
        // While it is dragged the project shows the new place: it goes on from the old one.
        let Some(frame) = self.before.or(self.seen.frame) else {
            return;
        };
        self.before = Some(frame);
        let about = frame.at(self.reference());
        let does = match id {
            "x" => json!({"move": [now + self.seen.zero[0] - about.x, 0.0]}),
            "y" => json!({"move": [0.0, now + self.seen.zero[1] - about.y]}),
            "w" | "h" => {
                let k = usize::from(id == "h");
                let was = [frame.area.width(), frame.area.height()][k];
                if was <= 0.0 || now <= 0.0 {
                    return;
                }
                let larger = now / was * 100.0;
                let mut scale = if self.linked { [larger; 2] } else { [100.0; 2] };
                scale[k] = larger;
                json!({"scale": scale, "scale_axis": frame.turned})
            }
            "rotate" => json!({"rotate": 0.0 - now - frame.turned}),
            _ => json!({"shear": now}),
        };
        let mut params = does;
        params["objects"] = json!(self.seen.selection);
        params["about"] = json!([about.x, about.y]);
        self.run(cx, "art.transform", params, step);
    }

    fn dashes(&self) -> Option<&[f64]> {
        match self.seen.values.get(DASHES)?.as_ref()? {
            Value::FloatList(dashes) => Some(dashes),
            _ => None,
        }
    }

    fn set_dashes(&mut self, cx: &mut PanelContext<'_>, dashes: Vec<f64>, step: Step) {
        let set = json!({DASHES: {"type": "float_list", "value": dashes}});
        self.set_look(cx, &self.seen.painted.clone(), set, step);
    }

    /// The nine points a number can be about.
    fn nine_points(&self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(25.0), Sense::click());
        let now = self.reference();
        let at = |v: f64| 3.0 + v as f32 * 18.0;
        let place = |p: [f64; 2]| {
            let middle = rect.min + vec2(at(p[0]), at(p[1]));
            Rect::from_center_size(middle, Vec2::splat(5.0))
        };
        let edge = Stroke::new(1.0, color::ICON_DIM);
        let around = Rect::from_min_max(place([0.0; 2]).center(), place([1.0; 2]).center());
        ui.painter()
            .rect_stroke(around, 0.0, edge, StrokeKind::Middle);
        for p in (0..9).map(|i| [f64::from(i % 3) / 2.0, f64::from(i / 3) / 2.0]) {
            ui.painter().rect_filled(place(p), 0.0, color::PANEL);
            match p == now {
                true => _ = ui.painter().rect_filled(place(p), 0.0, color::TEXT_STRONG),
                false => {
                    ui.painter()
                        .rect_stroke(place(p), 0.0, edge, StrokeKind::Inside);
                }
            }
        }
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            let by = p - rect.min;
            let near = |v: f32| f64::from(((v - 3.0) / 9.0).round().clamp(0.0, 2.0)) / 2.0;
            self.state.lock().reference = [near(by.x), near(by.y)];
        }
    }

    /// The color of the fill or the stroke.
    fn paint(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) {
        let item = part.id;
        let name = part.name.get();
        let mut rgba = match self.seen.values.get(&look::attr(item, "color")) {
            Some(Some(Value::Color(c))) => *c,
            _ => [0.0, 0.0, 0.0, 1.0],
        };
        let kind = self.seen.token(&look::attr(item, "kind"));
        let is = match kind {
            None => tr("Mixed"),
            Some("none") => tr("None"),
            Some("gradient") => tr("Gradient"),
            Some("pattern") => tr("Pattern"),
            Some("swatch") => tr("Swatch"),
            Some(_) => "",
        };
        let says = match is {
            "" => name.to_owned(),
            is => format!("{name} · {is}"),
        };
        let can = !self.seen.painted.is_empty();
        let edit = ui.scope(|ui| {
            if !can {
                ui.disable();
            }
            color_picker::color_button(ui, item, &mut rgba, vec2(26.0, 18.0), name, &says)
        });
        let (rgba, step) = match edit.inner {
            ColorEdit::None => return,
            ColorEdit::Live(c) => (c, Step::Going),
            ColorEdit::Commit(c) => (c, Step::Done),
            ColorEdit::Cancel => (rgba, Step::Back),
        };
        let set = json!({
            look::attr(item, "kind"): {"type": "enum", "value": "color"},
            look::attr(item, "color"): {"type": "color", "value": rgba},
        });
        self.set_look(cx, &self.seen.painted.clone(), set, step);
    }
}

fn shown(value: &Value) -> Option<Shown> {
    Some(match value {
        Value::Bool(on) => Shown::On(*on),
        value => match (value.as_f64(), value.as_str()) {
            (Some(v), _) => Shown::Number(v),
            (_, Some(text)) => Shown::Text(text.to_owned()),
            _ => return None,
        },
    })
}

impl Side for Selected {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let id = control.id;
        let nothing = self.seen.selection.is_empty();
        let known = |value: Option<Shown>| match value {
            _ if nothing => Is::Idle(None),
            Some(value) => Is::Now(value),
            None => Is::Mixed,
        };
        if id == "what" {
            return Is::Now(Shown::Text(self.seen.name.clone()));
        }
        if let Some(attr) = attr_of(id) {
            let of_paint = PAINT.iter().any(|(_, a)| *a == attr);
            // (There is no stroke that could be wider.)
            let none = self.seen.token("stroke:kind") == Some("none");
            if of_paint && (self.seen.painted.is_empty() || none) {
                return Is::Idle(None);
            }
            let value = self.seen.values.get(attr).and_then(Option::as_ref);
            return known(value.and_then(shown));
        }
        if let Some(at) = dash_of(id) {
            let dash = self.dashes().and_then(|d| d.get(at));
            return known(dash.map(|d| Shown::Number(*d)));
        }
        if ALIGN.iter().any(|(button, _)| *button == id) {
            return match self.seen.selection.len() {
                0 => Is::Idle(None),
                1 if !self.to_artboard => Is::Idle(None),
                _ => Is::Now(Shown::On(false)),
            };
        }
        match id {
            "x" | "y" | "w" | "h" | "rotate" | "shear" => match self.place(id) {
                Some(v) => Is::Now(Shown::Number(v)),
                None => Is::Idle(None),
            },
            "dashed" => known(self.dashes().map(|d| Shown::On(!d.is_empty()))),
            "link" => Is::Now(Shown::On(self.linked)),
            "to" => Is::Now(Shown::Text(
                if self.to_artboard {
                    "artboard"
                } else {
                    "selection"
                }
                .into(),
            )),
            "flip_h" | "flip_v" | "fill_none" | "stroke_none" => known(Some(Shown::On(false))),
            "more_appearance" => Is::Now(Shown::On(false)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, step: Step) {
        let id = control.id;
        if let Some(attr) = attr_of(id) {
            let value = match value {
                Shown::Number(v) => json!({"type": "float", "value": v}),
                Shown::On(v) => json!({"type": "bool", "value": v}),
                Shown::Text(v) => json!({"type": "enum", "value": v}),
                Shown::Color(_) => return,
            };
            let objects = match OBJECT.iter().any(|(_, a)| *a == attr) {
                true => self.seen.selection.clone(),
                false => self.seen.painted.clone(),
            };
            return self.set_look(cx, &objects, json!({attr: value}), step);
        }
        match (id, value) {
            ("link", Shown::On(on)) => self.linked = on,
            ("to", Shown::Text(to)) => self.to_artboard = to == "artboard",
            ("dashed", Shown::On(on)) => {
                self.set_dashes(cx, if on { vec![12.0] } else { Vec::new() }, step);
            }
            (_, Shown::Number(now)) => match dash_of(id) {
                Some(at) => {
                    let mut dashes = self.dashes().unwrap_or_default().to_vec();
                    // (What is empty before it is as what is there.)
                    let was = if dashes.is_empty() {
                        vec![now]
                    } else {
                        dashes.clone()
                    };
                    while dashes.len() <= at {
                        dashes.push(was[dashes.len() % was.len()]);
                    }
                    dashes[at] = now;
                    self.set_dashes(cx, dashes, step);
                }
                None => self.set_place(cx, id, now, step),
            },
            _ => {}
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        let id = control.id;
        let selection = json!(self.seen.selection);
        if let Some((_, how)) = ALIGN.iter().find(|(button, _)| *button == id) {
            let mut params = json!({"objects": selection, "how": how});
            if self.to_artboard {
                let drawing = self.state.lock().drawing(cx.stage);
                let boards = drawing.map(|d| query::artboards(cx.stage, &d));
                params["to"] = json!(boards.unwrap_or_default().first());
            }
            return cx.invoke_with("art.align", params);
        }
        let none = |item: &str| {
            let none = json!({"type": "enum", "value": "none"});
            json!({look::attr(item, "kind"): none})
        };
        match id {
            "flip_h" | "flip_v" => {
                let Some(frame) = &self.seen.frame else {
                    return;
                };
                let about = frame.at(self.reference());
                let scale = match id {
                    "flip_h" => [-100.0, 100.0],
                    _ => [100.0, -100.0],
                };
                let about = [about.x, about.y];
                let params = json!({"objects": selection, "about": about, "scale": scale});
                cx.invoke_with("art.transform", params);
            }
            "fill_none" | "stroke_none" => {
                let set = none(id.trim_end_matches("_none"));
                self.set_look(cx, &self.seen.painted.clone(), set, Step::Done);
            }
            "more_appearance" => cx.open_panel("ai.appearance"),
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        match part.id {
            "origin" => self.nine_points(ui),
            "fill" | "stroke" => self.paint(ui, cx, part),
            _ => return false,
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        unit(cx, name)
    }
}

/// What the Properties panel shows while nothing is selected.
struct Document(SharedDraw);

impl Side for Document {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let mut state = self.0.lock();
        let Some(drawing) = state.drawing(cx.stage) else {
            return Is::NotDone;
        };
        match control.id {
            "units" => Is::Now(Shown::Text(query::units(cx.stage, &drawing))),
            "rulers" => Is::Now(Shown::On(state.rulers)),
            "document_setup" | "preferences" | "guide_preferences" => Is::Now(Shown::On(false)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, _: Step) {
        let drawing = self.0.lock().drawing(cx.stage);
        match (control.id, value, drawing) {
            ("units", Shown::Text(units), Some(drawing)) => {
                cx.invoke_with(
                    "drawing.update",
                    json!({"drawing": drawing, "units": units}),
                );
            }
            ("rulers", ..) => cx.invoke(crate::canvas::ids::RULERS),
            _ => {}
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        cx.invoke(match control.id {
            "document_setup" => "ai.document_setup",
            _ => "ai.preferences",
        });
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        unit(cx, name)
    }
}

pub struct SelectedPanel {
    window: &'static Window,
    /// In its place while nothing is selected.
    without: Option<&'static Window>,
    side: Selected,
}

impl SelectedPanel {
    pub fn new(
        spawn: &PanelSpawn<'_>,
        window: &'static Window,
        without: Option<&'static Window>,
    ) -> Self {
        SelectedPanel {
            window,
            without,
            side: Selected {
                state: state::of(spawn.resources),
                seen: Seen::default(),
                shown: None,
                before: None,
                linked: false,
                to_artboard: false,
            },
        }
    }
}

impl Panel for SelectedPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        match self.without {
            Some(window) if self.side.seen.selection.is_empty() => {
                let mut side = Document(self.side.state.clone());
                table::show(ui, cx, window, &mut side);
            }
            _ => table::show(ui, cx, self.window, &mut self.side),
        }
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("None", "无"),
    ("Mixed", "不一样"),
    ("Gradient", "渐变"),
    ("Pattern", "图案"),
    ("Swatch", "色板"),
    ("No Selection", "未选择对象"),
    ("{n} objects", "{n} 个对象"),
];

#[cfg(test)]
mod tests {
    use bae_draw::{NewArt, NewKind, build};
    use bae_model::{AuthorId, CommandRegistry};
    use bae_ui::{PanelId, PanelRequests};

    use super::*;

    struct Desk {
        stage: Stage,
        commands: CommandRegistry,
        resources: bae_app::Resources,
        side: Selected,
        objects: Vec<PrimPath>,
    }

    fn me() -> AuthorId {
        AuthorId::new("user:me").unwrap()
    }

    /// Two squares of 10 points, one of them with a stroke, and both selected.
    fn desk() -> Desk {
        let one = |x: f64, stroke: &str| NewArt {
            kind: NewKind::Shape {
                shape: "rectangle".into(),
                at: [x, 20.0],
                size: [10.0; 2],
            },
            name: None,
            set: [("stroke:kind".to_owned(), Value::Enum(stroke.into()))].into(),
            mask: None,
        };
        let mut stage = Stage::new();
        let make = |tx: &mut bae_model::Transaction<'_>| {
            let made = build::drawing(tx, build::NewDrawing::default())?;
            build::artwork(tx, &made.layer, vec![one(5.0, "color"), one(45.0, "color")])
        };
        let (objects, _) = stage.transact(&me(), "New", make).unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let state = SharedDraw::default();
        state.lock().select(objects.clone());
        let mut resources = bae_app::Resources::new();
        resources.insert(state.clone());
        Desk {
            stage,
            commands,
            resources,
            side: Selected {
                state,
                seen: Seen::default(),
                shown: None,
                before: None,
                linked: false,
                to_artboard: false,
            },
            objects,
        }
    }

    impl Desk {
        /// Does `work` in a panel, and then what it asked for.
        fn go<T>(&mut self, work: impl FnOnce(&mut Selected, &mut PanelContext<'_>) -> T) -> T {
            let mut requests = PanelRequests::default();
            let id = PanelId::new("test");
            let author = me();
            let mut cx = PanelContext::new(
                &id,
                "Test",
                &self.stage,
                &author,
                &self.resources,
                &mut requests,
            );
            self.side.look(&cx);
            let out = work(&mut self.side, &mut cx);
            // (As the shell does.)
            for mut does in requests.invocations {
                if does.id == REVERT_PREVIEW {
                    self.stage.end_preview();
                } else if bae_model::take_preview(&mut does.params) {
                    let command = self.commands.get(&does.id).unwrap().clone();
                    let run = |tx: &mut _| command.run_json(tx, does.params);
                    self.stage.preview(&author, &|_| true, run).unwrap();
                } else {
                    let stage = &mut self.stage;
                    let run = self.commands.execute(stage, &author, &does.id, does.params);
                    run.unwrap_or_else(|e| panic!("{}: {e}", does.id));
                }
            }
            out
        }

        fn is(&mut self, window: &str, id: &str) -> Is {
            let window = crate::windows::tables().get(window).unwrap();
            let part = window.part(id).unwrap_or_else(|| panic!("no {id}"));
            self.go(|side, cx| side.is(cx, part))
        }

        fn set(&mut self, window: &str, id: &str, value: Shown, step: Step) {
            let window = crate::windows::tables().get(window).unwrap();
            let part = window.part(id).unwrap();
            self.go(|side, cx| side.set(cx, part, value, step));
        }

        fn number(&mut self, id: &str) -> f64 {
            match self.is(crate::PROPERTIES, id) {
                Is::Now(Shown::Number(v)) => (v * 1e6).round() / 1e6,
                other => panic!("{id}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_dragged_place_goes_on_from_where_it_was() {
        let mut desk = desk();
        assert_eq!([desk.number("x"), desk.number("w")], [25.0, 50.0]);
        for to in [30.0, 41.0, 35.0] {
            let step = if to == 35.0 { Step::Done } else { Step::Going };
            desk.set(crate::PROPERTIES, "x", Shown::Number(to), step);
            assert_eq!(desk.number("x"), to);
        }
        // All of it is one step.
        desk.stage.undo(&me()).unwrap();
        assert_eq!(desk.number("x"), 25.0);
        desk.set(crate::PROPERTIES, "x", Shown::Number(35.0), Step::Done);
        // Twice as wide, both about the middle.
        desk.set(crate::PROPERTIES, "w", Shown::Number(100.0), Step::Done);
        assert_eq!([desk.number("w"), desk.number("h")], [100.0, 10.0]);
        assert_eq!(desk.number("x"), 35.0);
        // About the left edge, and height with it.
        desk.side.state.lock().reference = [0.0, 0.5];
        desk.side.linked = true;
        assert_eq!(desk.number("x"), -15.0);
        desk.set("ai.transform", "w", Shown::Number(50.0), Step::Done);
        assert_eq!([desk.number("x"), desk.number("h")], [-15.0, 5.0]);
        desk.set("ai.transform", "rotate", Shown::Number(30.0), Step::Done);
        desk.side.state.lock().select(vec![desk.objects[0].clone()]);
        assert_eq!(desk.number("rotate"), 30.0);
    }

    #[test]
    fn a_stroke_is_as_all_of_them_have_it() {
        let mut desk = desk();
        let stroke = "ai.stroke";
        assert_eq!(desk.is(stroke, "weight"), Is::Now(Shown::Number(1.0)));
        let first = desk.objects[0].clone();
        desk.side.state.lock().select(vec![first]);
        desk.set(stroke, "weight", Shown::Number(4.0), Step::Done);
        desk.set(stroke, "cap", Shown::Text("round".into()), Step::Done);
        desk.set(stroke, "dashed", Shown::On(true), Step::Done);
        desk.set(stroke, "gap_1", Shown::Number(3.0), Step::Done);
        let dashes = ["dash_1", "gap_1", "dash_2"].map(|d| desk.is(stroke, d));
        let number = |v| Is::Now(Shown::Number(v));
        assert_eq!(dashes, [number(12.0), number(3.0), Is::Mixed]);
        let all = desk.objects.clone();
        desk.side.state.lock().select(all);
        assert_eq!(desk.is(stroke, "weight"), Is::Mixed);
        assert_eq!(
            desk.is(stroke, "join"),
            Is::Now(Shown::Text("miter".into()))
        );
        assert_eq!(desk.is(stroke, "arrow_start"), Is::NotDone);
        // Without a stroke there is nothing to be wider.
        let window = crate::windows::tables().get(crate::PROPERTIES).unwrap();
        let none = window.part("stroke_none").unwrap();
        desk.go(|side, cx| side.press(cx, none));
        assert_eq!(desk.is(stroke, "weight"), Is::Idle(None));
        desk.side.state.lock().select(Vec::new());
        assert_eq!(desk.is(crate::PROPERTIES, "opacity"), Is::Idle(None));
    }

    #[test]
    fn they_line_up() {
        let mut desk = desk();
        let window = crate::windows::tables().get("ai.align").unwrap();
        let left = window.part("left").unwrap();
        desk.go(|side, cx| side.press(cx, left));
        assert_eq!([desk.number("x"), desk.number("w")], [5.0, 10.0]);
    }
}
