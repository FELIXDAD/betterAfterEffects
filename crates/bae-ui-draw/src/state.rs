//! What BAI has open and selected: the panels share it. Not in the project; commands are told
//! what they are about.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use bae_app::Resources;
use bae_draw::query;
use bae_draw::units::Carried;
use bae_model::{PrimPath, Stage, TextDocument, Value};
use bae_ui_panels::colors::Mixed;
use bae_ui_panels::view::Look;
use bae_vector::kurbo::Point;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::canvas::guides::On;
use crate::canvas::ruled::{Lines, Shown};
use crate::canvas::select::Frame;
use crate::layers::name_of;
use crate::selected::Seen;
use crate::tools::Tool;

/// An app resource.
pub type SharedDraw = Arc<Mutex<DrawState>>;

/// A text while it is typed.
#[derive(Clone, Debug)]
pub struct Typed {
    /// As it is now.
    pub doc: TextDocument,
    /// The characters that are selected.
    pub range: Option<std::ops::Range<usize>>,
    pub caret: usize,
}

/// What a project keeps of it.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    active: Option<PrimPath>,
    /// (Not those that are open: a drawing somebody else makes is to be seen.)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    closed: Vec<PrimPath>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    looks: BTreeMap<PrimPath, Look>,
}

/// What a command that is about to run has selected.
#[derive(Debug)]
enum Later {
    /// The names of prims, which are theirs wherever they go.
    Names(Vec<String>),
    /// Whatever is not one of these, and what is selected and still there.
    New(HashSet<String>),
}

/// What is worked on alone, while nothing else can be selected: Illustrator's isolation mode.
#[derive(Clone, Debug, PartialEq)]
pub struct Isolated {
    /// A group, a layer, an object; or a symbol, which is shown about its registration point.
    pub path: PrimPath,
    /// Where the origin of its coordinates is shown, in the drawing: of a symbol where the
    /// instance is that was gone into.
    pub at: [f64; 2],
}

#[derive(Debug)]
pub struct DrawState {
    /// What the pointer does on the canvas.
    pub tool: Tool,
    pub rulers: bool,
    /// What a drag lines up with.
    pub guides: On,
    pub viewing: crate::canvas::viewing::Viewing,
    /// The guides of the drawing, if they are seen, and how the menu has them.
    pub lines: Lines,
    pub guide_lines: Shown,
    /// The point of what is selected that its place is about: 0 to 1 across and down.
    pub reference: [f64; 2],
    /// Of something that is selected only anchors or pieces are.
    pub partly: bool,
    /// These anchors: of which contour, which.
    pub anchors: Vec<(PrimPath, usize, usize)>,
    /// Fill and stroke of what is drawn next: attributes and their values.
    pub paint: BTreeMap<String, Value>,
    /// The object it is of.
    pub paint_of: Option<PrimPath>,
    /// What is typed next: its styles.
    pub text_style: TextDocument,
    /// The text that is being typed.
    pub typed: Option<Typed>,
    /// What the panels change about it ([`bae_text::TextStyleChange`]), and whether that is of
    /// its paragraphs.
    pub restyle: Vec<(serde_json::Value, bool)>,
    /// The families of fonts that were used last.
    pub recent_fonts: Vec<String>,
    /// The last item of Select ▸ Same and Object, for Reselect.
    pub last_choice: Option<&'static str>,
    /// What was done to objects last, for Transform Again: `art.transform`'s parameters without
    /// them.
    pub transformed: Option<serde_json::Value>,
    /// What is put where the caret is in the text that is typed.
    pub inserted: Vec<char>,
    /// The effect that was applied last, with its numbers.
    pub last_effect: Option<bae_draw::effects::Set>,
    /// What the magic wand looks for, and where it was pressed.
    pub wand: crate::canvas::wand::Likeness,
    pub tool_options: crate::tool_options::ToolOptions,
    pub wand_from: Option<egui::Pos2>,
    /// The blend tool was used: its next click goes with what is selected.
    pub blending: bool,
    /// What is seen of a pattern while it is worked on.
    pub pattern_view: crate::pattern_options::PatternView,
    /// What the dialog of Recolor Artwork works on.
    pub recolor: crate::recolor::Recolor,
    /// What the measure tool said last.
    pub measured: Option<crate::canvas::measure::Measured>,
    /// What the arc, spiral and grid tools draw next.
    pub figures: crate::canvas::figures::Figures,
    /// The colors a dialog changes, as they were when it opened.
    pub colors_before: crate::adjust::Before,
    pub finding: crate::find::Finding,
    /// The canvas is to show this one in its middle.
    pub go_to: Option<PrimPath>,
    /// The place of a stroke's width that was clicked last with the width tool: whose, and which
    /// part of the length.
    pub width_at: Option<(PrimPath, f64)>,
    /// The point that the curvature tool clicked last: of which path, its contour and anchor.
    pub curve_at: Option<(PrimPath, [usize; 2])>,
    /// Edit ▸ Preferences.
    pub prefs: crate::prefs::Prefs,
    /// The page of its dialog a line of the menu asked for, and how often it was opened.
    pub page: (usize, usize),
    /// The fill or stroke that is chosen in the Appearance panel, and of what: a new effect is done
    /// to that alone.
    pub item: Option<(Vec<PrimPath>, String)>,
    /// What a line of the menu asked its dialog for: a choice of it, and which.
    pub asked_effect: Option<(&'static str, &'static str)>,
    /// The effect a dialog is asked for, and whether it is open with it.
    pub edited: Option<(PrimPath, bool)>,
    /// What was selected when a dialog last asked: what it shows may be without them.
    pub asked_about: Vec<PrimPath>,
    /// Pictures the pointer has, until they are put somewhere: the first one next.
    pub placing: Vec<crate::canvas::placing::Loaded>,
    /// Of the two squares: what colors and swatches go to.
    pub stroke_in_front: bool,
    /// What was chosen last, the newest first.
    pub recent: Vec<Mixed>,
    /// The swatches that are selected in their panel, and color groups.
    pub swatches: Vec<PrimPath>,
    /// The brushes that are selected in their panel, the one a dialog is asked for, and the one the
    /// paintbrush draws with.
    pub brushes: Vec<PrimPath>,
    pub asked_brush: Option<PrimPath>,
    pub brush: Option<PrimPath>,
    /// The graphic styles that are selected in their panel, and the one a dialog is asked for.
    pub styles: Vec<PrimPath>,
    pub asked_style: Option<PrimPath>,
    /// The symbols that are selected in their panel, and the one a dialog is asked for.
    pub symbols: Vec<PrimPath>,
    pub symbol: Option<PrimPath>,
    /// Where a tool was clicked that asks for a size.
    pub clicked: Point,
    /// The point a dialog is about that a tool opened with a click there.
    pub about: Option<[f64; 2]>,
    drawing: Option<PrimPath>,
    /// Those whose tabs were closed.
    closed: Vec<PrimPath>,
    /// Those with a tab, when it was last looked for them.
    tabs: Vec<PrimPath>,
    /// What of each is seen.
    pub looks: HashMap<PrimPath, Look>,
    pub clipboard: crate::clip::Clipboard,
    /// What other programs copied, and which copy is the last one: only in the program's window.
    pub outside: bae_ui_artwork::Clipboard,
    /// Where the pointer is over the drawing.
    pub pointer: Option<Point>,
    /// Where new artwork goes.
    layer: Option<PrimPath>,
    /// The last one is what is worked on; the others are symbols, and what in these was gone
    /// through.
    isolated: Vec<Isolated>,
    /// The artboard that was chosen last.
    board: Option<PrimPath>,
    /// What is dragged and only the canvas shows where.
    pub carried: Option<Carried>,
    /// Objects, in no order.
    selection: Vec<PrimPath>,
    /// Hidden and locked objects that are selected with these: the Layers panel shows them so.
    /// (Illustrator changes them with the others; here nothing does until they are free.)
    held: Vec<PrimPath>,
    /// The revision at which all of them were there.
    there: Option<u64>,
    /// What the panels show of them.
    seen: Arc<Seen>,
    /// What is to be selected once the project is another than at this revision: the names of
    /// prims, which are theirs wherever they go.
    later: Option<(u64, Later)>,
    /// What menus and keys asked of the canvas, until it is drawn.
    asked: Vec<String>,
}

/// White, with a black line of a point.
fn first_paint() -> BTreeMap<String, Value> {
    let color = |v: f64| Value::Color([v, v, v, 1.0]);
    let paint = [
        ("fill:kind", Value::Enum("color".into())),
        ("fill:color", color(1.0)),
        ("stroke:kind", Value::Enum("color".into())),
        ("stroke:color", color(0.0)),
        ("stroke:width", Value::Float(1.0)),
    ];
    paint.map(|(attr, value)| (attr.to_owned(), value)).into()
}

impl Default for DrawState {
    fn default() -> Self {
        DrawState {
            tool: Tool::default(),
            rulers: false,
            guides: On {
                lines: true,
                points: true,
                grid: false,
                pixels: false,
            },
            viewing: Default::default(),
            lines: Lines::default(),
            guide_lines: Shown::default(),
            reference: [0.5; 2],
            partly: false,
            anchors: Vec::new(),
            paint: first_paint(),
            paint_of: None,
            text_style: crate::canvas::letters::first_style(),
            typed: None,
            restyle: Vec::new(),
            recent_fonts: Vec::new(),
            last_choice: None,
            transformed: None,
            inserted: Vec::new(),
            placing: Vec::new(),
            asked_about: Vec::new(),
            last_effect: None,
            wand: Default::default(),
            tool_options: Default::default(),
            wand_from: None,
            blending: false,
            pattern_view: Default::default(),
            recolor: Default::default(),
            measured: None,
            figures: Default::default(),
            colors_before: Default::default(),
            finding: Default::default(),
            go_to: None,
            edited: None,
            asked_effect: None,
            item: None,
            prefs: Default::default(),
            width_at: None,
            curve_at: None,
            page: (0, 0),
            stroke_in_front: false,
            recent: Vec::new(),
            swatches: Vec::new(),
            brushes: Vec::new(),
            asked_brush: None,
            brush: None,
            styles: Vec::new(),
            asked_style: None,
            symbols: Vec::new(),
            symbol: None,
            clicked: Point::ZERO,
            about: None,
            drawing: None,
            closed: Vec::new(),
            tabs: Vec::new(),
            looks: HashMap::new(),
            clipboard: Default::default(),
            outside: Default::default(),
            pointer: None,
            layer: None,
            isolated: Vec::new(),
            board: None,
            carried: None,
            selection: Vec::new(),
            held: Vec::new(),
            there: None,
            seen: Arc::default(),
            later: None,
            asked: Vec::new(),
        }
    }
}

pub fn of(resources: &Resources) -> SharedDraw {
    resources.get::<SharedDraw>().cloned().unwrap_or_default()
}

impl DrawState {
    /// The drawings with a tab, in the order of the project.
    pub fn open(&self, stage: &Stage) -> Vec<PrimPath> {
        let mut all = query::drawings(stage);
        all.retain(|d| !self.closed.contains(d));
        all
    }

    /// The one that is worked on.
    pub fn drawing(&mut self, stage: &Stage) -> Option<PrimPath> {
        let open = self.open(stage);
        let there = |d: &PrimPath| open.contains(d);
        if !self.drawing.as_ref().is_some_and(there) {
            // (Of the one that is gone. Without any, something may have been selected before.)
            if self.drawing.take().is_some() {
                self.layer = None;
                self.isolated.clear();
                self.selection.clear();
                self.held.clear();
            }
            self.drawing = open.first().cloned();
        }
        self.tabs = open;
        self.drawing.clone()
    }

    /// What the drawing in front counts in.
    pub fn units(&mut self, stage: &Stage) -> String {
        let drawing = self.drawing(stage);
        drawing.map_or_else(|| "pt".to_owned(), |d| query::units(stage, &d))
    }

    pub fn show(&mut self, drawing: PrimPath) {
        self.closed.retain(|d| *d != drawing);
        if self.drawing.as_ref() != Some(&drawing) {
            self.layer = None;
            self.isolated.clear();
            self.selection.clear();
            self.held.clear();
            self.drawing = Some(drawing);
        }
    }

    pub fn close(&mut self, drawing: PrimPath) {
        if self.drawing.as_ref() == Some(&drawing) {
            self.drawing = None;
        }
        self.closed.push(drawing);
    }

    /// Whether one was closed that is still in the project.
    pub fn can_reopen(&self, stage: &Stage) -> bool {
        self.closed.iter().any(|d| stage.has_prim(d))
    }

    /// The one that was closed last has a tab again.
    pub fn reopen(&mut self, stage: &Stage) {
        self.closed.retain(|d| stage.has_prim(d));
        if let Some(last) = self.closed.last().cloned() {
            self.show(last);
        }
    }

    /// What is worked on alone now.
    pub fn isolated(&mut self, stage: &Stage) -> Option<Isolated> {
        if self.isolated.is_empty() {
            return None;
        }
        let drawing = self.drawing(stage)?;
        let is_there = |i: &Isolated| drawing.is_prefix_of(&i.path) && stage.has_prim(&i.path);
        // (Somebody took it away, or it is a symbol of which nothing is there.)
        if let Some(gone) = self.isolated.iter().position(|i| !is_there(i)) {
            self.isolated.truncate(gone);
        }
        self.isolated.last().cloned()
    }

    /// Where artwork is looked for: the drawing, or what is worked on alone.
    pub fn within(&mut self, stage: &Stage) -> Option<PrimPath> {
        let isolated = self.isolated(stage).map(|i| i.path);
        isolated.or_else(|| self.drawing(stage))
    }

    /// Works on `path` alone: a group, a layer, an object, or a symbol whose registration point is
    /// shown at `at`. Nothing is selected then.
    pub fn isolate(&mut self, stage: &Stage, path: PrimPath, at: Option<[f64; 2]>) {
        let now = self.isolated(stage);
        if now.as_ref().is_some_and(|i| i.path == path) {
            return;
        }
        let at = match at {
            Some(at) => at,
            // (What is in the same coordinates takes the place of what it is in.)
            None => {
                let at = now.map_or([0.0; 2], |i| i.at);
                if self
                    .isolated
                    .last()
                    .is_some_and(|i| !query::is_apart(stage, &i.path))
                {
                    self.isolated.pop();
                }
                at
            }
        };
        self.isolated.push(Isolated { path, at });
        self.select(Vec::new());
    }

    /// Goes into `art`, what two clicks are on: a symbol by its instance, else itself.
    pub fn go_into(&mut self, stage: &Stage, art: &PrimPath) {
        let view = stage.prim(art);
        let is_instance = |v: &bae_model::PrimView<'_>| v.is_a(&bae_model::PrimType::ART_INSTANCE);
        let source = view.filter(is_instance);
        let source = source.and_then(|v| v.value("source")?.as_prim_ref().cloned());
        let symbol = source.filter(|s| query::is_symbol(stage, s));
        let Some(symbol) = symbol else {
            return self.isolate(stage, art.clone(), None);
        };
        // (A symbol that shows itself, in a broken file.)
        if self.isolated.iter().any(|i| i.path == symbol) {
            return;
        }
        let from = self.isolated(stage).map_or([0.0; 2], |i| i.at);
        let own = bae_draw::place::in_drawing(stage, art) * Point::ZERO;
        self.isolate(stage, symbol, Some([from[0] + own.x, from[1] + own.y]));
    }

    /// A step out of what is worked on alone, or all of them.
    pub fn leave(&mut self, stage: &Stage, all: bool) {
        let Some(now) = self.isolated(stage) else {
            return;
        };
        self.isolated.pop();
        if all {
            self.isolated.clear();
        } else if let Some((path, _)) = above(stage, &now.path).pop() {
            let is_layer = |path: &PrimPath| {
                let view = stage.prim(path);
                view.is_some_and(|v| v.is_a(&bae_model::PrimType::ART_LAYER))
            };
            // (The layer a group is in is where all work is.)
            if !is_layer(&path) || is_layer(&now.path) {
                let at = now.at;
                self.isolated.push(Isolated { path, at });
            }
        }
        self.select(Vec::new());
    }

    /// The way to what is worked on alone: what there is on it, and its names. The last one is
    /// itself.
    pub fn way(&mut self, stage: &Stage) -> Vec<(Isolated, String)> {
        if self.isolated(stage).is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for one in &self.isolated {
            let steps = above(stage, &one.path).into_iter();
            let own = std::iter::once((one.path.clone(), name_of(stage, &one.path)));
            out.extend(steps.chain(own).map(|(path, name)| {
                let at = one.at;
                (Isolated { path, at }, name)
            }));
        }
        out
    }

    /// Back to `one`, which is on the way.
    pub fn back_to(&mut self, stage: &Stage, one: &Isolated) {
        let is_in = |i: &Isolated| one.path.is_prefix_of(&i.path);
        if let Some(at) = self.isolated.iter().position(is_in) {
            self.isolated.truncate(at + 1);
            if let Some(last) = self.isolated.last_mut() {
                last.path = one.path.clone();
            }
        }
        self.select(Vec::new());
        self.isolated(stage);
    }

    /// Where new artwork goes: what is worked on alone, else [`DrawState::own_layer`].
    pub fn layer(&mut self, stage: &Stage) -> Option<PrimPath> {
        let Some(isolated) = self.isolated(stage) else {
            return self.own_layer(stage);
        };
        let holds = |path: &PrimPath| {
            let view = stage.prim(path);
            let is = view.is_some_and(|v| {
                v.is_a(&bae_model::PrimType::ART_LAYER) || v.is_a(&bae_model::PrimType::ART_GROUP)
            });
            is || query::is_apart(stage, path) || query::is_mask(stage, path)
        };
        match holds(&isolated.path) {
            true => Some(isolated.path),
            // (Beside a path that is worked on alone.)
            false => isolated.path.parent(),
        }
    }

    /// The layer new artwork goes into: the one chosen, else the topmost.
    pub fn own_layer(&mut self, stage: &Stage) -> Option<PrimPath> {
        let drawing = self.drawing(stage)?;
        let there = |l: &PrimPath| {
            let layer = stage.prim(l);
            layer.is_some_and(|v| v.is_a(&bae_model::PrimType::ART_LAYER))
                && drawing.is_prefix_of(l)
        };
        if !self.layer.as_ref().is_some_and(there) {
            self.layer = query::layers(stage, &drawing).first().cloned();
        }
        self.layer.clone()
    }

    /// The active artboard: the one chosen, else the first.
    pub fn board(&mut self, stage: &Stage) -> Option<PrimPath> {
        let drawing = self.drawing(stage)?;
        let all = query::artboards(stage, &drawing);
        let chosen = self.board.as_ref().filter(|b| all.contains(b));
        chosen.or(all.first()).cloned()
    }

    pub fn choose_board(&mut self, board: PrimPath) {
        self.board = Some(board);
    }

    /// What is selected and still there, wherever it went.
    pub fn selection(&mut self, stage: &Stage) -> Vec<PrimPath> {
        let names = match self
            .later
            .take_if(|(revision, _)| *revision != stage.revision())
        {
            Some((_, Later::Names(names))) => Some(names),
            Some((_, Later::New(before))) => {
                let mut names = Vec::new();
                if let Some(within) = self.within(stage) {
                    for layer in query::roots(stage, &within) {
                        new_ones(stage, &layer, &before, &mut names);
                    }
                }
                names.extend(self.selection.iter().map(|s| s.name().to_owned()));
                Some(names)
            }
            None if self.there == Some(stage.revision()) => None,
            None if self.selection.iter().all(|s| stage.has_prim(s)) => None,
            // (They come back when what is only shown goes.)
            None if stage.has_preview() => {
                let there = self.selection.iter().filter(|s| stage.has_prim(s));
                return there.cloned().collect();
            }
            None => Some(self.selection.iter().map(|s| s.name().to_owned()).collect()),
        };
        if let Some(names) = names {
            let names: HashSet<String> = names.into_iter().collect();
            self.selection.clear();
            if let Some(within) = self.within(stage) {
                let roots = query::roots(stage, &within);
                find(stage, &roots, &names, &mut self.selection);
            }
        }
        self.there = Some(stage.revision());
        self.selection.clone()
    }

    /// What the panels show of what is selected: read once for all of them.
    pub fn seen(&mut self, stage: &Stage) -> Arc<Seen> {
        let selection = self.selection(stage);
        let board = self.board(stage);
        if !self.seen.is_of(stage, board.as_ref(), &selection) {
            self.seen = Arc::new(Seen::of(stage, board, selection));
        }
        self.seen.clone()
    }

    /// The box around what is selected, wherever it is dragged to.
    pub fn frame(&mut self, stage: &Stage) -> Option<Frame> {
        let frame = self.seen(stage).frame()?;
        let by = self.carried.as_ref().filter(|c| !c.copies).map(|c| c.by);
        Some(by.map_or(frame, |by| frame.moved(by)))
    }

    /// The drawing in front and what is selected in it, as they were when a panel last looked.
    pub fn now(&self) -> (Option<&PrimPath>, &[PrimPath]) {
        (self.drawing.as_ref(), &self.selection)
    }

    pub fn tabs(&self) -> &[PrimPath] {
        &self.tabs
    }

    /// Another project: nothing of the old one stays but the tools.
    pub fn begin(&mut self, stage: &Stage, kept: serde_json::Value) {
        let kept: Kept = serde_json::from_value(kept).unwrap_or_default();
        *self = DrawState {
            tool: self.tool,
            rulers: self.rulers,
            guides: self.guides,
            viewing: self.viewing,
            guide_lines: self.guide_lines,
            prefs: std::mem::take(&mut self.prefs),
            page: self.page,
            reference: self.reference,
            paint: std::mem::take(&mut self.paint),
            text_style: self.text_style.clone(),
            recent_fonts: std::mem::take(&mut self.recent_fonts),
            // (What was copied here is gone with the project.)
            outside: std::mem::take(&mut self.outside).for_another_project(false),
            drawing: kept.active,
            closed: kept.closed,
            looks: kept.looks.into_iter().collect(),
            ..DrawState::default()
        };
        self.drawing(stage);
    }

    /// What [`DrawState::begin`] takes.
    pub fn kept(&self) -> serde_json::Value {
        let there = |(path, look): (&PrimPath, &Look)| (path.clone(), *look);
        let kept = Kept {
            active: self.drawing.clone(),
            closed: self.closed.clone(),
            looks: self.looks.iter().map(there).collect(),
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    pub fn select(&mut self, objects: Vec<PrimPath>) {
        self.later = None;
        self.there = None;
        self.selection = objects;
        self.held.clear();
    }

    /// Selects those that are free; the others are only shown so.
    pub fn select_with_held(
        &mut self,
        objects: Vec<PrimPath>,
        is_free: impl Fn(&PrimPath) -> bool,
    ) {
        let (free, held) = objects.into_iter().partition(|o| is_free(o));
        self.select(free);
        self.held = held;
    }

    /// All that is shown as selected.
    pub fn marked(&mut self, stage: &Stage) -> Vec<PrimPath> {
        let mut all = self.selection(stage);
        all.extend(self.held.iter().filter(|h| stage.has_prim(h)).cloned());
        all
    }

    /// `path` and what is in it is not selected any more.
    pub fn deselect_in(&mut self, stage: &Stage, path: &PrimPath) {
        let mut all = self.marked(stage);
        let held = std::mem::take(&mut self.held);
        let before = all.len();
        all.retain(|o| !path.is_prefix_of(o));
        match all.len() == before {
            true => self.held = held,
            false => self.select_with_held(all, |o| !held.contains(o)),
        }
    }

    /// Selects those with these names of prims after the command that is about to run.
    pub fn select_after(&mut self, stage: &Stage, names: Vec<String>) {
        self.later = Some((stage.revision(), Later::Names(names)));
    }

    /// Selects what is new after the command that is about to run, and keeps what is selected.
    pub fn select_new_after(&mut self, stage: &Stage) {
        let mut before = HashSet::new();
        let mut open = Vec::new();
        if let Some(within) = self.within(stage) {
            open = query::roots(stage, &within);
        }
        while let Some(path) = open.pop() {
            open.extend(query::artwork(stage, &path));
            before.insert(path.name().to_owned());
        }
        self.later = Some((stage.revision(), Later::New(before)));
    }

    /// `command`, parameters of `art.transform`, was let go of: it can be done again.
    pub fn did(&mut self, command: &serde_json::Value) {
        let mut does = command.clone();
        if let Some(all) = does.as_object_mut() {
            for of_these in ["objects", "prims"] {
                all.remove(of_these);
            }
        }
        self.transformed = Some(does);
    }

    pub fn ask(&mut self, action: &str) {
        self.asked.push(action.to_owned());
    }

    pub fn asked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.asked)
    }

    pub fn choose_layer(&mut self, layer: PrimPath) {
        self.layer = Some(layer);
    }

    /// The layer new artwork goes into, as it was when a panel last looked.
    pub fn chosen_layer(&self) -> Option<&PrimPath> {
        self.layer.as_ref()
    }
}

/// The groups and layers around `path`, the outermost first, with their names.
fn above(stage: &Stage, path: &PrimPath) -> Vec<(PrimPath, String)> {
    let mut out = Vec::new();
    for path in path.ancestors() {
        let Some(view) = stage.prim(&path) else { break };
        if !view.prim_type().is_some_and(query::is_artwork) {
            break;
        }
        if view.value("dissolved") != Some(&Value::Bool(true)) {
            out.push((path.clone(), name_of(stage, &path)));
        }
    }
    out.reverse();
    out
}

/// The names of the outermost objects in `within` that are not among `before`.
fn new_ones(stage: &Stage, within: &PrimPath, before: &HashSet<String>, out: &mut Vec<String>) {
    for path in query::artwork(stage, within) {
        match before.contains(path.name()) {
            true => new_ones(stage, &path, before, out),
            false => out.push(path.name().to_owned()),
        }
    }
}

fn find(stage: &Stage, within: &[PrimPath], names: &HashSet<String>, out: &mut Vec<PrimPath>) {
    for path in within {
        match names.contains(path.name()) {
            true => out.push(path.clone()),
            false => find(stage, &query::artwork(stage, path), names, out),
        }
    }
}
