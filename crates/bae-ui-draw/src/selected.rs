//! The panels about what is selected: Properties, Transform, Align, Pathfinder, Stroke,
//! Transparency. The
//! tables say what is in them (`windows/`), here is what it does.
//!
//! A number that is dragged and a color that is picked only show (`live_preview`) until they are
//! let go of: that is one command.
// Covers in part: `ai:panel/AdobeTransformObjects1`, `ai:menu/AdobeTransformObjects1`: size without strokes, corners of a kind are one for all four
// Covers in part: `ai:panel/AdobeAlignObjects2`, `ai:menu/AdobeAlignObjects2`: to the selection and to the first artboard, no key object, not by what texts cover
// Covers in part: `ai:panel/Adobe Stroke Palette`, `ai:menu/Adobe Stroke Palette`: weight, cap, corner, limit, side, dashes, arrowheads and profiles of our own; dashes are not fitted to corners
// Covers in part: `ai:panel/AdobePathfinderPalette1`, `ai:menu/AdobePathfinderPalette1`: no Outline, no compound shapes, no options and trap
// Covers in part: `ai:panel/Adobe Transparency Palette Menu Item`, `ai:menu/Adobe Transparency Palette Menu Item`: opacity, blending, isolation and masks; masks go along with what they mask, no knockout groups, not compared with Illustrator in a window yet
// Covers in part: `ai:panel/Adobe Property Palette`, `ai:menu/Adobe Property Palette`: place, color, weight, opacity and aligning of the selection, units and rulers of the document

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bae_draw::widths::{self, Widths};
use bae_draw::{look, query};
use bae_model::{PREVIEW, PrimPath, PrimType, Stage, Value};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::form;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use serde_json::{Value as Json, json};

use crate::canvas::select::Frame;
use crate::i18n::tr;
use crate::live::Live;
use crate::paint::{self, Paint, Painted, Popover, Shows};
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
    ("arrow_start_scale", "stroke:arrow_start_scale"),
    ("arrow_end_scale", "stroke:arrow_end_scale"),
    // Covers in part: `ai:panel/internal palettes posing as plug-in menus-attributes`, `ai:menu/internal palettes posing as plug-in menus-attributes`: no center point, image map, web address and note, not compared with Illustrator in a window yet
    ("overprint_fill", "fill:overprint"),
    ("overprint_stroke", "stroke:overprint"),
    ("rule", "fill:fill_rule"),
];
/// Those that are one of the selected objects themselves.
const OBJECT: &[(&str, &str)] = &[
    ("opacity", "transform:opacity"),
    ("blend", "blend_mode"),
    ("isolate", "isolated"),
];
const DASHES: &str = "stroke:dashes";
/// The arrowheads: the control, the attribute, and what the command calls that end.
const ARROWS: [(&str, &str, &str); 2] = [
    ("arrow_start", "stroke:arrow_start", "start"),
    ("arrow_end", "stroke:arrow_end", "end"),
];
const BEYOND: &str = "stroke:arrow_beyond";
const PROFILE: &str = "stroke:profile";
/// A profile that is none of those to choose from.
const CUSTOM: &str = "Custom";

/// What the menu calls it.
fn profile_of(widths: Option<Widths>) -> String {
    let Some(widths) = widths else {
        return "uniform".to_owned();
    };
    let same = |(_, places): &&(&str, &[widths::Place])| *places == widths.places();
    let known = widths::KNOWN.iter().find(same);
    known.map_or(CUSTOM, |(name, _)| name).to_owned()
}

/// The buttons of the Align panel, as the command calls them.
pub const ALIGN: &[(&str, &str)] = &[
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

/// Those of the Pathfinder panel, which the command calls the same.
const PATHFINDER: &[&str] = &[
    "unite",
    "minus_front",
    "intersect",
    "exclude",
    "minus_back",
    "divide",
    "trim",
    "merge",
    "crop",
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
#[derive(Debug, Default)]
pub struct Seen {
    at: Option<u64>,
    selection: Vec<PrimPath>,
    /// The paths and texts in it.
    painted: Vec<PrimPath>,
    frame: Option<Frame>,
    /// The active artboard, and where the rulers begin: at its corner.
    board: Option<PrimPath>,
    zero: [f64; 2],
    /// By attribute; none: not all have the same.
    values: HashMap<String, Option<Value>>,
    name: String,
}

/// Of more objects than this only so many are asked what they have.
const MOST: usize = 5000;

impl Seen {
    pub fn is_of(&self, stage: &Stage, board: Option<&PrimPath>, selection: &[PrimPath]) -> bool {
        let known = self.at == Some(stage.revision()) && self.board.as_ref() == board;
        known && self.selection == selection
    }

    pub fn of(stage: &Stage, board: Option<PrimPath>, selection: Vec<PrimPath>) -> Self {
        let mut out = Seen {
            at: Some(stage.revision()),
            frame: Frame::of(stage, &selection),
            name: match selection.as_slice() {
                [] => tr("No Selection").to_owned(),
                all => crate::layers::kind_of(stage, all).to_owned(),
            },
            ..Seen::default()
        };
        let info = board.as_ref().and_then(|b| query::artboard_info(stage, b));
        out.zero = info.map_or([0.0; 2], |b| b.origin);
        out.board = board;
        for object in &selection {
            painted(stage, object, &mut out.painted);
        }
        let paint = ["fill:kind", "fill:color", "stroke:kind", "stroke:color"];
        let of_paint = PAINT.iter().map(|(_, a)| *a).chain([DASHES]).chain(paint);
        let arrows = ARROWS.iter().map(|(_, a, _)| *a).chain([BEYOND, PROFILE]);
        let of_paint = of_paint.chain(arrows);
        for attr in of_paint {
            let value = same(stage, &out.painted, attr);
            out.values.insert(attr.to_owned(), value);
        }
        for (_, attr) in OBJECT {
            let value = same(stage, &selection, attr);
            out.values.insert((*attr).to_owned(), value);
        }
        out.selection = selection;
        out
    }

    /// The paths and texts in it.
    pub fn painted(&self) -> &[PrimPath] {
        &self.painted
    }

    /// The box around it.
    pub fn frame(&self) -> Option<Frame> {
        self.frame
    }

    /// Where the rulers begin.
    pub fn zero(&self) -> [f64; 2] {
        self.zero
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
        let value = match view.is_a(&PrimType::ART_TEXT) {
            true => paint::of_text(&view, attr).or(value),
            false => value,
        };
        // (No dashes at all are none of them, and no arrowhead is one without a name.)
        value.or_else(|| match attr {
            DASHES | PROFILE => Some(Value::FloatList(Vec::new())),
            _ if ARROWS.iter().any(|(_, a, _)| *a == attr) => Some(Value::String(String::new())),
            _ => None,
        })
    });
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)?
}

pub struct Selected {
    state: SharedDraw,
    seen: Arc<Seen>,
    frame: Option<Frame>,
    /// The command that is being shown.
    shown: Option<Json>,
    live: Live,
    painted: Painted,
    shows: Shows,
    /// Of the squares of fill and stroke, once they were opened.
    popovers: [Option<Box<Popover>>; 2],
    /// Where all was before a number began to be dragged.
    before: Option<Frame>,
    /// Width and height go together.
    linked: bool,
    /// Align To: the artboard.
    to_artboard: bool,
    /// Both arrowheads get one scale.
    linked_arrows: bool,
}

impl Selected {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Self::of(state::of(spawn.resources))
    }

    pub fn of(state: SharedDraw) -> Self {
        Selected {
            state,
            seen: Arc::default(),
            frame: None,
            shown: None,
            live: Live::default(),
            painted: Painted::default(),
            shows: Shows::default(),
            popovers: [None, None],
            before: None,
            linked: false,
            to_artboard: false,
            linked_arrows: false,
        }
    }

    /// Reads what is selected, before anything asks for it.
    pub fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.state.lock();
        self.seen = state.seen(cx.stage);
        self.frame = state.frame(cx.stage);
    }

    /// What is selected, in a word.
    pub fn what(&self) -> &str {
        &self.seen.name
    }

    pub fn selection(&self) -> &[PrimPath] {
        &self.seen.selection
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
        let set: BTreeMap<String, Value> = serde_json::from_value(set).unwrap_or_default();
        let mut names = set.keys();
        let is_paint = names.all(|n| n.starts_with("fill") || n.starts_with("stroke"));
        let all = match is_paint {
            true => paint::commands(cx.stage, objects, &set),
            // (Of the objects themselves: of a text as of all others.)
            false => vec![("art.set_look", json!({"objects": objects, "set": set}))],
        };
        self.shows.run(cx, all, step);
    }

    /// How wide the strokes are along their paths. `None`: not all in one way; `Some(None)`: each is
    /// equally wide.
    fn widths(&self) -> Option<Option<Widths>> {
        let value = self.seen.values.get(PROFILE)?.as_ref()?;
        Some(Widths::of(Some(value)))
    }

    fn set_profile(&mut self, cx: &mut PanelContext<'_>, places: Vec<f64>, step: Step) {
        let set = json!({PROFILE: {"type": "float_list", "value": places}});
        self.set_look(cx, &self.seen.painted.clone(), set, step);
    }

    /// The point of the frame that the numbers are about.
    fn reference(&self) -> [f64; 2] {
        self.state.lock().reference
    }

    /// `x`, `y`, `w`, `h`, `rotate`, `shear`: how it is.
    fn place(&self, id: &str) -> Option<f64> {
        let frame = self.frame.as_ref()?;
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
        let Some(frame) = self.before.or(self.frame) else {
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
        if step == Step::Done {
            self.state.lock().did(&params);
        }
        self.run(cx, "art.transform", params, step);
    }

    fn dashes(&self) -> Option<&[f64]> {
        match self.seen.values.get(DASHES)?.as_ref()? {
            Value::FloatList(dashes) => Some(dashes),
            _ => None,
        }
    }

    /// What the arrowhead at an end is called; empty: there is none. `None`: they have several.
    fn arrow(&self, attr: &str) -> Option<&str> {
        self.seen.token(attr)
    }

    /// Gives the paths of the selection arrowheads: `ends` are the command's.
    fn set_arrows(&mut self, cx: &mut PanelContext<'_>, mut ends: Json, step: Step) {
        let is_path = |p: &&PrimPath| {
            let view = cx.stage.prim(p);
            view.is_some_and(|v| v.is_a(&PrimType::ART_PATH))
        };
        let paths: Vec<&PrimPath> = self.seen.painted.iter().filter(is_path).collect();
        if paths.is_empty() {
            return;
        }
        ends["objects"] = json!(paths);
        self.run(cx, "art.set_arrows", ends, step);
    }

    fn set_dashes(&mut self, cx: &mut PanelContext<'_>, dashes: Vec<f64>, step: Step) {
        let set = json!({DASHES: {"type": "float_list", "value": dashes}});
        self.set_look(cx, &self.seen.painted.clone(), set, step);
    }

    /// The nine points a number can be about.
    fn nine_points(&self, ui: &mut Ui) {
        if let Some(chosen) = nine_points(ui, self.reference()) {
            self.state.lock().reference = chosen;
        }
    }

    /// The color of the fill or the stroke; of what is drawn next while nothing is selected.
    pub fn paint(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, item: &str, name: &str) {
        self.painted.look(&self.state, cx.stage);
        let stroke = item == "stroke";
        let paint = self.painted.front(stroke).cloned();
        let is = match &paint {
            None => tr("Mixed"),
            Some(Paint::None) => tr("None"),
            Some(Paint::Gradient(_)) => tr("Gradient"),
            Some(Paint::Pattern) => tr("Pattern"),
            Some(Paint::Color(_, Some(_))) => tr("Swatch"),
            Some(Paint::Color(_, None)) => "",
        };
        let says = match is {
            "" => name.to_owned(),
            is => format!("{name} · {is}"),
        };
        let (rect, square) = ui.allocate_exact_size(vec2(26.0, 18.0), Sense::click());
        let square = square.labeled(egui::WidgetType::Button, &says);
        paint::square(ui, rect, stroke, paint.as_ref());
        ui.painter().rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, color::DIVIDER),
            StrokeKind::Outside,
        );
        if square.clicked() {
            self.state.lock().stroke_in_front = stroke;
        }
        let popover = &mut self.popovers[usize::from(stroke)];
        let popover = popover.get_or_insert_with(|| Box::new(Popover::new(&self.state)));
        popover.show(&square, cx);
    }
}

/// A button of the quick actions: its name, and the action it is. Without one it is still to be made.
type Quick = (&'static str, Option<&'static str>);

const OFFSET: Quick = ("Offset Path", Some("ai.offset_path"));
const GROUP: Quick = ("Group", Some("draw.group"));
const UNGROUP: Quick = ("Ungroup", Some("draw.ungroup"));
const MASK: Quick = ("Make Clipping Mask", Some("draw.make_mask"));
const ARRANGE: Quick = ("Arrange", Some(""));
const RECOLOR: Quick = ("Recolor", None);
const PIXELS: Quick = ("Align to Pixel Grid", None);
const GLOBAL: Quick = ("Start Global Edit", None);
const EXPAND: Quick = ("Expand Shape", None);
const OUTLINES: Quick = ("Create Outlines", Some("draw.create_outlines"));
const RETYPE: Quick = ("Retype", None);

/// The menu of [`ARRANGE`].
const ORDERS: &[(&str, &str)] = &[
    ("Bring to Front", "draw.to_front"),
    ("Bring Forward", "draw.forward"),
    ("Send Backward", "draw.backward"),
    ("Send to Back", "draw.to_back"),
];

/// The rows of quick actions, as in Illustrator 30.1 (docs/reference/ai/interaction,
/// properties.md); what Adobe's servers make is not there.
fn quick(stage: &Stage, selection: &[PrimPath]) -> &'static [&'static [Quick]] {
    let is = |path: &PrimPath, t: &PrimType| stage.prim(path).is_some_and(|v| v.is_a(t));
    let texts = selection
        .iter()
        .take(1000)
        .filter(|p| is(p, &PrimType::ART_TEXT));
    let texts = texts.count();
    let live = |path: &PrimPath| {
        let kind = stage.prim(path)?.value("shape:kind")?.as_str()?.to_owned();
        Some(kind != "none")
    };
    match selection {
        [] => &[],
        all if texts == all.len().min(1000) => &[&[OUTLINES, ARRANGE]],
        _ if texts > 0 => &[&[GROUP, RECOLOR], &[PIXELS, MASK], &[RETYPE]],
        [one] if is(one, &PrimType::ART_GROUP) => &[&[OFFSET, UNGROUP], &[RECOLOR], &[GLOBAL]],
        [one] if live(one) == Some(true) => {
            &[&[OFFSET, EXPAND], &[ARRANGE, PIXELS], &[RECOLOR], &[GLOBAL]]
        }
        [_] => &[&[OFFSET, RECOLOR], &[PIXELS, ARRANGE], &[GLOBAL]],
        _ => &[&[OFFSET, GROUP], &[RECOLOR]],
    }
}

impl Selected {
    fn quick_actions(&self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let wide = ((ui.available_width() - 10.0) / 2.0).clamp(80.0, 109.0);
        for row in quick(cx.stage, &self.seen.selection) {
            ui.horizontal(|ui| {
                for (name, does) in *row {
                    let wide = if row.len() == 1 {
                        2.0 * wide + 10.0
                    } else {
                        wide
                    };
                    let button = form::button_enabled(ui, does.is_some(), tr(name), wide);
                    match does {
                        None => _ = button.on_disabled_hover_text(tr("Not done yet")),
                        Some("") => {
                            _ = egui::Popup::menu(&button).show(|ui| {
                                for (name, action) in ORDERS {
                                    if ui.button(tr(name)).clicked() {
                                        cx.invoke(action);
                                        ui.close();
                                    }
                                }
                            })
                        }
                        Some(action) if button.clicked() => cx.invoke(action),
                        Some(_) => {}
                    }
                }
            });
        }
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

/// Nine points of a box, 0 to 1 across and down; the one that was clicked.
pub fn nine_points(ui: &mut Ui, now: [f64; 2]) -> Option<[f64; 2]> {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(25.0), Sense::click());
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
        return Some([near(by.x), near(by.y)]);
    }
    None
}

impl Side for Selected {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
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
        if let Some(is) = crate::masks::is(cx, &mut self.state.lock(), id) {
            return is;
        }
        if let Some(attr) = attr_of(id) {
            let of_paint = PAINT.iter().any(|(_, a)| *a == attr);
            // (There is no stroke that could be wider.)
            let kind = match attr.starts_with("fill:") {
                true => "fill:kind",
                false => "stroke:kind",
            };
            let none = self.seen.token(kind) == Some("none");
            if of_paint && (self.seen.painted.is_empty() || none) {
                return Is::Idle(None);
            }
            let value = self.seen.values.get(attr).and_then(Option::as_ref);
            return known(value.and_then(shown));
        }
        let has_stroke = self.seen.token("stroke:kind") != Some("none");
        let has_stroke = has_stroke && !self.seen.painted.is_empty();
        if let Some((_, attr, _)) = ARROWS.iter().find(|(control, ..)| *control == id) {
            return match self.arrow(attr) {
                _ if !has_stroke => Is::Idle(None),
                Some("") => Is::Now(Shown::Text("none".into())),
                Some(name) => Is::Now(Shown::Text(name.to_owned())),
                None => Is::Mixed,
            };
        }
        if let Some(at) = dash_of(id) {
            let dash = self.dashes().and_then(|d| d.get(at));
            return known(dash.map(|d| Shown::Number(*d)));
        }
        if ALIGN.iter().any(|(button, _)| *button == id) {
            return match self.seen.selection.len() {
                0 => Is::Idle(None),
                _ => Is::Now(Shown::On(false)),
            };
        }
        if PATHFINDER.contains(&id) {
            return match self.seen.selection.len() {
                0 | 1 => Is::Idle(None),
                _ => Is::Now(Shown::On(false)),
            };
        }
        match id {
            // (Its group is there only for texts.)
            "open_character" | "open_paragraph" => {
                let text = self
                    .seen
                    .painted
                    .iter()
                    .any(|p| paint::is_text(cx.stage, p));
                Is::Now(Shown::On(text))
            }
            "x" | "y" | "w" | "h" | "rotate" | "shear" => match self.place(id) {
                Some(v) => Is::Now(Shown::Number(v)),
                None => Is::Idle(None),
            },
            "dashed" => known(self.dashes().map(|d| Shown::On(!d.is_empty()))),
            "link_scales" => Is::Now(Shown::On(self.linked_arrows)),
            "arrow_align" if has_stroke => {
                let beyond = self.seen.values.get(BEYOND).and_then(Option::as_ref);
                known(beyond.map(|on| {
                    let beyond = *on == Value::Bool(true);
                    Shown::Text(if beyond { "extend" } else { "place" }.into())
                }))
            }
            "arrow_align" => Is::Idle(None),
            "swap_arrows" => match (self.arrow(ARROWS[0].1), self.arrow(ARROWS[1].1)) {
                (Some(a), Some(b)) if has_stroke && a != b => Is::Now(Shown::On(false)),
                _ => Is::Idle(None),
            },
            "profile" if has_stroke => {
                let name = self.widths().map(|widths| Shown::Text(profile_of(widths)));
                known(name)
            }
            "profile" => Is::Idle(None),
            "flip_along" | "flip_across" => match self.widths() {
                Some(Some(_)) if has_stroke => Is::Now(Shown::On(false)),
                _ => Is::Idle(None),
            },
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
            // (Of several paths no one says which way each goes.)
            "direction_off" | "direction_on" => {
                let path = |p: &PrimPath| {
                    let view = cx.stage.prim(p);
                    view.is_some_and(|v| v.is_a(&PrimType::ART_PATH))
                };
                known(Some(Shown::On(false)).filter(|_| self.seen.painted.iter().any(path)))
            }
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
            // (Both arrowheads, while they are linked.)
            let other = match attr {
                "stroke:arrow_start_scale" => Some("stroke:arrow_end_scale"),
                "stroke:arrow_end_scale" => Some("stroke:arrow_start_scale"),
                _ => None,
            };
            if let Some(other) = other.filter(|_| self.linked_arrows) {
                let set = json!({attr: value, other: value});
                return self.set_look(cx, &self.seen.painted.clone(), set, step);
            }
            let objects = match OBJECT.iter().any(|(_, a)| *a == attr) {
                true => self.seen.selection.clone(),
                false => self.seen.painted.clone(),
            };
            return self.set_look(cx, &objects, json!({attr: value}), step);
        }
        if let Some((.., end)) = ARROWS.iter().find(|(control, ..)| *control == id) {
            if let Shown::Text(name) = value {
                let named = match name.as_str() {
                    "none" => json!("none"),
                    name => json!({ "named": name }),
                };
                self.set_arrows(cx, json!({*end: named}), step);
            }
            return;
        }
        if let Shown::On(on) = value
            && crate::masks::set(cx, &mut self.state.lock(), id, on)
        {
            return;
        }
        match (id, value) {
            ("link_scales", Shown::On(on)) => self.linked_arrows = on,
            ("arrow_align", Shown::Text(at)) => {
                self.set_arrows(cx, json!({"beyond": at == "extend"}), step);
            }
            ("profile", Shown::Text(name)) if name != CUSTOM => {
                let known = widths::KNOWN.iter().find(|(known, _)| *known == name);
                let places = known.map_or_else(Vec::new, |(_, places)| places.concat());
                self.set_profile(cx, places, step);
            }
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
        if crate::masks::press(cx, &mut self.state.lock(), id) {
            return;
        }
        let selection = json!(self.seen.selection);
        if let Some((_, how)) = ALIGN.iter().find(|(button, _)| *button == id) {
            let mut params = json!({"objects": selection, "how": how});
            // (One alone goes to the artboard: AI-ALIGN-062 to 067.)
            if self.to_artboard || self.seen.selection.len() == 1 {
                params["to"] = json!(self.state.lock().board(cx.stage));
            }
            return cx.invoke_with("art.align", params);
        }
        if PATHFINDER.contains(&id) {
            let name = bae_draw::commands::new_name("path");
            let mut state = self.state.lock();
            state.select_after(cx.stage, vec![name.clone()]);
            let params = json!({"objects": selection, "how": id, "prim": name});
            return cx.invoke_with("art.pathfinder", params);
        }
        if matches!(id, "direction_off" | "direction_on") {
            return cx.invoke_with("art.reverse", json!({"objects": selection}));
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
                self.state.lock().did(&params);
                cx.invoke_with("art.transform", params);
            }
            "fill_none" | "stroke_none" => {
                let set = none(id.trim_end_matches("_none"));
                self.set_look(cx, &self.seen.painted.clone(), set, Step::Done);
            }
            "flip_along" | "flip_across" => {
                if let Some(Some(widths)) = self.widths() {
                    let places = widths.flipped(id == "flip_along").places().concat();
                    self.set_profile(cx, places, Step::Done);
                }
            }
            "more_appearance" => cx.open_panel("ai.appearance"),
            "swap_arrows" => {
                let named = |attr: &str| match self.arrow(attr) {
                    None | Some("") => json!("none"),
                    Some(name) => json!({ "named": name }),
                };
                let ends = json!({"start": named(ARROWS[1].1), "end": named(ARROWS[0].1)});
                self.set_arrows(cx, ends, Step::Done);
            }
            _ => {}
        }
    }

    fn choices(&self, cx: &PanelContext<'_>, control: &Part) -> Option<Vec<(String, String)>> {
        if control.id == "profile" {
            let named = |name: &str| (name.to_owned(), tr(name).to_owned());
            let mut out = vec![("uniform".to_owned(), tr("Uniform").to_owned())];
            out.extend(widths::KNOWN.iter().map(|(name, _)| named(name)));
            // (One that was made with the width tool.)
            if matches!(self.widths(), Some(Some(w)) if profile_of(Some(w.clone())) == CUSTOM) {
                out.push(named(CUSTOM));
            }
            return Some(out);
        }
        ARROWS.iter().find(|(id, ..)| *id == control.id)?;
        let mut out = vec![("none".to_owned(), tr("None").to_owned())];
        let known = bae_draw::arrow::KNOWN.into_iter();
        out.extend(known.map(|name| (name.to_owned(), tr(name).to_owned())));
        // Those of the document it was opened from.
        let drawing = self.state.lock().drawing(cx.stage);
        let own = drawing.map(|d| bae_draw::arrow::all(cx.stage, &d));
        for path in own.unwrap_or_default() {
            let view = cx.stage.prim(&path);
            let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
            if let Some(name) = name.filter(|name| out.iter().all(|(own, _)| own != name)) {
                out.push((name.to_owned(), name.to_owned()));
            }
        }
        Some(out)
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        match part.id {
            "origin" => self.nine_points(ui),
            "shape" => {
                let paths = self.seen.painted.clone();
                let units = crate::windows::unit(cx, "length");
                let unit = |name: &str| match name {
                    "length" => units,
                    name => Unit::of(name),
                };
                self.live.ui(ui, cx, &paths, unit);
            }
            "fill" | "stroke" => self.paint(ui, cx, part.id, part.name.get()),
            "thumbnails" => crate::masks::thumbnails(ui, cx, &mut self.state.lock()),
            "actions" => self.quick_actions(ui, cx),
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

impl Document {
    fn boards(&self, cx: &PanelContext<'_>) -> Vec<query::ArtboardInfo> {
        let drawing = self.0.lock().drawing(cx.stage);
        let all = drawing.map(|d| query::artboards(cx.stage, &d));
        let all = all.unwrap_or_default();
        all.iter()
            .filter_map(|b| query::artboard_info(cx.stage, b))
            .collect()
    }

    /// That artboard is the active one, and is to be seen.
    fn go_to(&self, cx: &mut PanelContext<'_>, board: PrimPath) {
        self.0.lock().choose_board(board);
        cx.invoke(crate::canvas::ids::FIT_ARTBOARD);
    }
}

impl Side for Document {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let mut state = self.0.lock();
        let Some(drawing) = state.drawing(cx.stage) else {
            return Is::NotDone;
        };
        match control.id {
            "units" => Is::Now(Shown::Text(query::units(cx.stage, &drawing))),
            "rulers" => Is::Now(Shown::On(state.rulers)),
            "smart_guides" => Is::Now(Shown::On(state.guides.lines)),
            "snap_point" => Is::Now(Shown::On(state.guides.points)),
            "document_setup" | "preferences" | "guide_preferences" | "edit_artboards" => {
                Is::Now(Shown::On(false))
            }
            "artboard" => match state.board(cx.stage) {
                Some(board) => Is::Now(Shown::Text(board.to_string())),
                None => Is::Idle(None),
            },
            // (There is only one.)
            "previous" | "next" => match query::artboards(cx.stage, &drawing).len() {
                0 | 1 => Is::Idle(None),
                _ => Is::Now(Shown::On(false)),
            },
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
            ("smart_guides", ..) => cx.invoke(crate::canvas::ids::SMART_GUIDES),
            ("snap_point", ..) => cx.invoke(crate::canvas::ids::SNAP_TO_POINT),
            ("artboard", Shown::Text(board), _) => {
                if let Ok(board) = PrimPath::new(&board) {
                    self.go_to(cx, board);
                }
            }
            _ => {}
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "previous" | "next" => {
                let boards = self.boards(cx);
                let now = self.0.lock().board(cx.stage);
                let Some(at) = boards.iter().position(|b| Some(&b.path) == now.as_ref()) else {
                    return;
                };
                let by = if control.id == "next" {
                    1
                } else {
                    boards.len() - 1
                };
                self.go_to(cx, boards[(at + by) % boards.len()].path.clone());
            }
            "edit_artboards" => {
                cx.invoke_with(crate::tools::CHOOSE, json!({"id": "artboard"}));
            }
            "document_setup" => cx.invoke("ai.document_setup"),
            _ => cx.invoke("ai.preferences"),
        }
    }

    fn choices(&self, cx: &PanelContext<'_>, control: &Part) -> Option<Vec<(String, String)>> {
        (control.id == "artboard").then(|| {
            let all = self.boards(cx).into_iter().enumerate();
            all.map(|(i, b)| (b.path.to_string(), format!("{}: {}", i + 1, b.name)))
                .collect()
        })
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
            side: Selected::new(spawn),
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
    ("Fill", "填色"),
    ("Stroke", "描边"),
    ("BAI Triangle", "三角"),
    ("BAI Long Triangle", "长三角"),
    ("BAI Barbed", "燕尾"),
    ("BAI Open", "开口"),
    ("BAI Open Round", "开口（圆头）"),
    ("BAI Half", "半边"),
    ("BAI Double", "双三角"),
    ("BAI Dot", "圆点"),
    ("BAI Ring", "圆环"),
    ("BAI Square", "方块"),
    ("BAI Diamond", "菱形"),
    ("BAI Bar", "竖线"),
    ("Arrowheads", "箭头"),
    ("None", "无"),
    ("Uniform", "等比"),
    (CUSTOM, "自定"),
    ("Pointed Ends", "两头尖"),
    ("Pointed End", "终点尖"),
    ("Pointed Start", "起点尖"),
    ("Narrow Middle", "中间细"),
    ("Drop", "水滴"),
    ("One Side", "单侧"),
    ("Mixed", "不一样"),
    ("Gradient", "渐变"),
    ("Pattern", "图案"),
    ("Swatch", "色板"),
    ("No Selection", "未选择对象"),
    ("Offset Path", "偏移路径"),
    ("Group", "编组"),
    ("Ungroup", "取消编组"),
    ("Make Clipping Mask", "建立剪切蒙版"),
    ("Arrange", "排列"),
    ("Recolor", "重新着色"),
    ("Align to Pixel Grid", "对齐像素网格"),
    ("Start Global Edit", "启动全局编辑"),
    ("Expand Shape", "扩展形状"),
    ("Create Outlines", "创建轮廓"),
    ("Bring to Front", "置于顶层"),
    ("Bring Forward", "前移一层"),
    ("Send Backward", "后移一层"),
    ("Send to Back", "置于底层"),
    ("{n} objects", "{n} 个对象"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, rectangle};

    struct Desk {
        desk: testing::Desk,
        side: Selected,
    }

    /// Two squares of 10 points with a stroke, both selected.
    fn desk() -> Desk {
        let stroke = [("stroke:kind", Value::Enum("color".into()))];
        let one = |x: f64| rectangle([x, 15.0, 10.0, 10.0], &stroke);
        let desk = testing::Desk::new(vec![one(0.0), one(40.0)]);
        desk.state.lock().select(desk.objects.clone());
        let side = Selected::of(desk.state.clone());
        Desk { desk, side }
    }

    impl Desk {
        fn go<T>(&mut self, work: impl FnOnce(&mut Selected, &mut PanelContext<'_>) -> T) -> T {
            let side = &mut self.side;
            self.desk.go(|cx| {
                side.look(cx);
                work(side, cx)
            })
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
    fn attributes_are_those_of_all_that_is_painted() {
        const PANEL: &str = "ai.attributes";
        let mut desk = desk();
        let fill = json!({"fill:kind": {"type": "enum", "value": "color"}});
        let first = desk.desk.objects[0].clone();
        let one = json!({"objects": [first], "set": fill});
        desk.desk.go(|cx| cx.invoke_with("art.set_look", one));
        let on = |on: bool| Is::Now(Shown::On(on));
        assert_eq!(desk.is(PANEL, "overprint_stroke"), on(false));
        desk.set(PANEL, "overprint_stroke", Shown::On(true), Step::Done);
        assert_eq!(desk.is(PANEL, "overprint_stroke"), on(true));
        desk.set(PANEL, "rule", Shown::Text("even_odd".into()), Step::Done);
        let is = desk.is(PANEL, "rule");
        assert_eq!(is, Is::Now(Shown::Text("even_odd".into())));
        assert_eq!(desk.is(PANEL, "direction_on"), on(false));
        assert_eq!(desk.is(PANEL, "url"), Is::NotDone);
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
        desk.desk.undo();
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
        desk.side
            .state
            .lock()
            .select(vec![desk.desk.objects[0].clone()]);
        assert_eq!(desk.number("rotate"), 30.0);
    }

    #[test]
    fn a_stroke_is_as_all_of_them_have_it() {
        let mut desk = desk();
        let stroke = "ai.stroke";
        assert_eq!(desk.is(stroke, "weight"), Is::Now(Shown::Number(1.0)));
        let first = desk.desk.objects[0].clone();
        desk.side.state.lock().select(vec![first]);
        desk.set(stroke, "weight", Shown::Number(4.0), Step::Done);
        desk.set(stroke, "cap", Shown::Text("round".into()), Step::Done);
        desk.set(stroke, "dashed", Shown::On(true), Step::Done);
        desk.set(stroke, "gap_1", Shown::Number(3.0), Step::Done);
        let dashes = ["dash_1", "gap_1", "dash_2"].map(|d| desk.is(stroke, d));
        let number = |v| Is::Now(Shown::Number(v));
        assert_eq!(dashes, [number(12.0), number(3.0), Is::Mixed]);
        let all = desk.desk.objects.clone();
        desk.side.state.lock().select(all);
        assert_eq!(desk.is(stroke, "weight"), Is::Mixed);
        assert_eq!(
            desk.is(stroke, "join"),
            Is::Now(Shown::Text("miter".into()))
        );
        let text = |v: &str| Is::Now(Shown::Text(v.into()));
        assert_eq!(desk.is(stroke, "profile"), text("uniform"));
        let pointed = widths::KNOWN[1].0;
        desk.set(stroke, "profile", Shown::Text(pointed.into()), Step::Done);
        assert_eq!(desk.is(stroke, "profile"), text(pointed));
        let window = crate::windows::tables().get(stroke).unwrap();
        let flip = window.part("flip_along").unwrap();
        desk.go(|side, cx| side.press(cx, flip));
        assert_eq!(desk.is(stroke, "profile"), text(widths::KNOWN[2].0));
        desk.set(stroke, "profile", Shown::Text("uniform".into()), Step::Done);
        assert_eq!(desk.is(stroke, "profile"), text("uniform"));
        // Without a stroke there is nothing to be wider.
        let window = crate::windows::tables().get(crate::PROPERTIES).unwrap();
        let none = window.part("stroke_none").unwrap();
        desk.go(|side, cx| side.press(cx, none));
        assert_eq!(desk.is(stroke, "weight"), Is::Idle(None));
        desk.side.state.lock().select(Vec::new());
        assert_eq!(desk.is(crate::PROPERTIES, "opacity"), Is::Idle(None));
    }

    #[test]
    fn arrowheads_are_chosen_swapped_and_scaled() {
        let mut desk = desk();
        let stroke = "ai.stroke";
        let text = |v: &str| Is::Now(Shown::Text(v.into()));
        assert_eq!(desk.is(stroke, "arrow_end"), text("none"));
        let open = Shown::Text("BAI Open".into());
        desk.set(stroke, "arrow_end", open, Step::Done);
        assert_eq!(desk.is(stroke, "arrow_end"), text("BAI Open"));
        assert_eq!(desk.is(stroke, "arrow_start"), text("none"));
        let window = crate::windows::tables().get(stroke).unwrap();
        let swap = window.part("swap_arrows").unwrap();
        desk.go(|side, cx| side.press(cx, swap));
        assert_eq!(desk.is(stroke, "arrow_start"), text("BAI Open"));
        assert_eq!(desk.is(stroke, "arrow_end"), text("none"));
        desk.set(stroke, "link_scales", Shown::On(true), Step::Done);
        desk.set(stroke, "arrow_start_scale", Shown::Number(50.0), Step::Done);
        let half = Is::Now(Shown::Number(50.0));
        assert_eq!(desk.is(stroke, "arrow_end_scale"), half);
        assert_eq!(desk.is(stroke, "arrow_align"), text("place"));
        desk.set(
            stroke,
            "arrow_align",
            Shown::Text("extend".into()),
            Step::Done,
        );
        assert_eq!(desk.is(stroke, "arrow_align"), text("extend"));
        desk.set(
            stroke,
            "arrow_start",
            Shown::Text("none".into()),
            Step::Done,
        );
        assert_eq!(desk.is(stroke, "arrow_start"), text("none"));
    }

    #[test]
    fn they_line_up() {
        let mut desk = desk();
        let window = crate::windows::tables().get("ai.align").unwrap();
        let left = window.part("left").unwrap();
        desk.go(|side, cx| side.press(cx, left));
        assert_eq!([desk.number("x"), desk.number("w")], [5.0, 10.0]);
    }

    /// The first line and the last buttons go by what is selected.
    #[test]
    fn what_is_selected_has_its_actions() {
        let mut desk = desk();
        let of = |desk: &Desk| {
            let stage = &desk.desk.stage;
            let selection = desk.side.state.lock().selection(stage);
            let rows = quick(stage, &selection);
            let first: Vec<&str> = rows[0].iter().map(|(name, _)| *name).collect();
            (crate::layers::kind_of(stage, &selection), first.join(" "))
        };
        assert_eq!(of(&desk), ("Rectangle", "Offset Path Group".into()));
        let one = desk.desk.objects[..1].to_vec();
        desk.side.state.lock().select(one);
        assert_eq!(of(&desk), ("Rectangle", "Offset Path Expand Shape".into()));
        // Every one of them is something somebody does.
        let tables = crate::windows::tables();
        for (_, action) in [OFFSET, GROUP, UNGROUP, MASK, OUTLINES] {
            let action = action.unwrap();
            let known = crate::objects::all_items().any(|i| i.id == action);
            assert!(known || tables.get(action).is_some(), "{action}");
        }
        for (_, action) in ORDERS {
            assert!(
                crate::objects::ITEMS.iter().any(|i| i.id == *action),
                "{action}"
            );
        }
        // One alone can be aligned, to the artboard.
        assert_eq!(desk.is("ai.align", "left"), Is::Now(Shown::On(false)));
    }
}
