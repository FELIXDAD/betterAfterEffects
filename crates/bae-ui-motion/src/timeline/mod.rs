//! Timeline panel: AE's layer outline (A/V switches, label, #, name, switches,
//! Parent & Link with pick whip), property rows with stopwatches, keyframe
//! navigators, values and expressions, and the time graph (current time, ruler,
//! work area, CTI, layer duration bars, keyframes). Each open comp is a tab in
//! the dock (`Panel::document_tabs`).
//!
//! Every edit is a command: switches → `layer.set_attr`, values → `attr.set_at`, stopwatch
//! → `attr.set_animated`, dragging bars → `layer.shift_time` / `layer.trim`, dragging
//! keyframes → `key.move`, work area → `comp.set_work_area`, reordering →
//! `layer.reorder`, parenting → `layer.set_parent`. Drags preview locally and run
//! one command when released.

mod columns;
mod dialogs;
mod drags;
mod header;
mod keys;
mod layer_bar;
mod markers;
mod mask_row;
pub(crate) mod menus;
mod modes;
pub(crate) mod navigation;
mod panel_menu;
mod rows;
pub(crate) use rows::frame_blending_switch;
mod search;
mod stroke_row;
mod switches;
#[cfg(test)]
mod tests;
mod waveform;
mod wheel;
mod work_area;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bae_model::{Interpolation, Keyframe, PrimPath, Stage, Time};
use bae_motion::KeyRef;
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::dock::{DocumentTab, DocumentTabAction};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::widgets::{self, KeyNav};
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::{Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use serde_json::json;

use crate::actions::{self, ids};
use crate::common::{self, EvalCache};
use crate::graph::GraphEditor;
use crate::project::{AsLayers as _, DropPlacement, ItemDrag};
use crate::props::{self, Node};
use crate::session::{Reveal, Session, SharedSession};

pub(crate) use columns::Column;
use columns::{Cols, Columns};
pub(crate) use dialogs::{InterpolationDialog, KeyDialog, SequenceDialog, VelocityDialog};
pub(crate) use keys::{click_conversion, clicked_set};
pub(crate) use markers::MarkerDialog;
pub(crate) use menus::keys_with_labels;
#[cfg(test)]
pub(crate) use menus::{Related, catalog_entry, rove_state, select_label_group, select_related};
pub(crate) use menus::{
    catalog_node, catalog_nodes, invert_layer_selection, key_menu, layer_menu, select_children,
};
#[cfg(test)]
pub(crate) use modes::flip_matte;
pub(crate) use switches::has_switch;

// Registration contract of the footage optical-flow backend.
const FRAME_INTERPOLATOR_ID: &str = "bae.render/frame-interpolator";

/// Row height and switch cell width: AE 26's (17 and about 15 points).
const ROW_H: f32 = 17.0;
/// AE 26: a 31 pt header over a 1 pt line, 18 pt column titles over a line.
const HEAD_H: f32 = 32.0;
const COLS_H: f32 = 19.0;
/// The line that goes along with a preview (AE 26.2.1: one pixel, below the ruler).
const PREVIEW_LINE: Color32 = Color32::from_rgb(252, 0, 0);
const FOOT_H: f32 = 19.0;
/// The shortest the Timeline lays out: header, column titles, footer and
/// three rows; a shorter panel scrolls.
const MIN_PANEL_H: f32 = HEAD_H + COLS_H + FOOT_H + 3.0 * ROW_H;
const SW: f32 = 15.0;
/// Rows an expression field grows to.
const MAX_EXPR_LINES: usize = 30;
/// Left inset of the Parent & Link title and pick whip.
const PARENT_PAD: f32 = 6.0;
/// Left padding of the time graph so frame 0 is not on the edge.
const PAD: f32 = 8.0;
/// AE draws a waveform four rows high.
const WAVEFORM_ROWS: usize = 4;

#[derive(Clone, Debug)]
enum RowKind {
    Layer,
    /// One of the [`WAVEFORM_ROWS`] rows a waveform is drawn over (by the last
    /// one that is visible).
    Waveform {
        line: usize,
    },
    Group {
        id: String,
        label: String,
        open: bool,
    },
    Prop {
        path: PrimPath,
        attr: String,
        label: String,
    },
    /// One row per line of the expression (`line` of `lines`): the first has the
    /// name and switches, the last draws the field over all of them.
    Expression {
        path: PrimPath,
        attr: String,
        line: usize,
        lines: usize,
    },
}

#[derive(Clone, Debug)]
struct Row {
    kind: RowKind,
    layer_index: usize,
    depth: usize,
}

/// The outline's rows and what they were built from. Building them walks
/// every layer's property tree, so they are rebuilt only when the project,
/// the comp, the revealed or twirled-open properties or the search change,
/// not on every frame.
struct RowsCache {
    revision: u64,
    comp: PrimPath,
    reveal: HashMap<PrimPath, Reveal>,
    expanded: HashSet<String>,
    folded: HashMap<PrimPath, Reveal>,
    search: String,
    /// The selected layers while searching (only they are searched).
    searched: Vec<PrimPath>,
    hidden: HashMap<PrimPath, HashSet<String>>,
    /// Shared with each frame that shows them (thousands of rows with every
    /// layer's effects revealed were copied each frame).
    rows: Arc<[Row]>,
}

#[derive(Clone, Debug)]
enum Drag {
    Cti,
    /// The Time Navigator: its middle scrolls, an end zooms (`start` / `end`
    /// say which edges move); the shown span when the drag began.
    Navigator {
        origin: f32,
        from: (Time, Time),
        start: bool,
        end: bool,
    },
    /// Selected keyframes; `grabbed` is the one under the pointer; `scale`: Alt was
    /// held at the start (scale the timing instead of moving).
    Keys {
        origin: f32,
        keys: Vec<KeyRef>,
        grabbed: KeyRef,
        scale: bool,
    },
    Move {
        origin: f32,
        layers: Vec<PrimPath>,
    },
    TrimIn {
        origin: f32,
        layer: PrimPath,
    },
    TrimOut {
        origin: f32,
        layer: PrimPath,
    },
    WorkArea {
        origin: f32,
        start: bool,
        end: bool,
    },
    /// A box from empty time-graph space: the keyframes in it, else the
    /// layers whose bars it touches (BAE; AE selects nothing there).
    Marquee {
        origin: Pos2,
        mode: MarqueeMode,
        base: MarqueeBase,
    },
    /// Layers and properties, from the empty outline below them.
    LayerMarquee {
        origin: Pos2,
        mode: MarqueeMode,
        base: MarqueeBase,
    },
    PickWhip {
        layers: Vec<PrimPath>,
        origin: Pos2,
    },
    /// Expression pick whip: drop on a property or a layer.
    ExprWhip {
        whip: crate::expr::Whip,
        origin: Pos2,
    },
    Reorder {
        layers: Vec<PrimPath>,
    },
    /// The Track Matte pick whip of a layer.
    MatteWhip {
        layer: PrimPath,
        origin: Pos2,
    },
    /// A comp or layer marker.
    Marker {
        origin: f32,
        marker: PrimPath,
    },
    /// A new comp marker dragged out of the marker bin.
    MarkerFromBin,
    /// Slip edit of a layer with a time-based source.
    Slip {
        origin: f32,
        layer: PrimPath,
    },
}

/// [`TimelinePanel::closed_group_keys`] by layer and group.
type GroupKeys = HashMap<(PrimPath, String), Arc<[Time]>>;

/// The layer order and parent-menu labels only change when the project changes.
struct TimelineLayers {
    comp: PrimPath,
    paths: Vec<PrimPath>,
    /// Each layer's display name and the prim its `parent` names.
    read: Vec<(Arc<str>, Option<PrimPath>)>,
    parent_numbers: Vec<usize>,
    parent_labels: Vec<String>,
}

impl TimelineLayers {
    /// The layers of `comp`, of which `before` are as they were unless they
    /// are, or are below, one of `changed`: they are not read again.
    fn new(stage: &Stage, comp: &PrimPath, before: Option<(&Self, &HashSet<PrimPath>)>) -> Self {
        let paths = query::comp_layers(stage, comp);
        let known: HashMap<&PrimPath, usize> = match before {
            Some((before, changed)) => {
                let all = before.paths.iter().zip(0..);
                all.filter(|(path, _)| !changed.contains(*path)).collect()
            }
            None => HashMap::new(),
        };
        let read = |path: &PrimPath| {
            if let (Some(i), Some((before, _))) = (known.get(path), before) {
                return before.read[*i].clone();
            }
            let prim = stage.prim(path);
            let parent = prim.and_then(|p| p.value("parent")?.as_prim_ref().cloned());
            (query::display_name_of(stage, path).into(), parent)
        };
        let read: Vec<(Arc<str>, Option<PrimPath>)> = paths.iter().map(read).collect();
        let numbers: HashMap<_, _> = match read.iter().any(|(_, parent)| parent.is_some()) {
            true => paths.iter().zip(1..).collect(),
            false => HashMap::new(),
        };
        let number = |parent: &PrimPath| numbers.get(parent).copied();
        let parents = read.iter().map(|(_, parent)| parent.as_ref());
        Self {
            comp: comp.clone(),
            parent_numbers: parents.map(|p| p.and_then(number).unwrap_or(0)).collect(),
            parent_labels: (read.iter().zip(1..))
                .map(|((name, _), n)| format!("{n}. {name}"))
                .collect(),
            paths,
            read,
        }
    }
}

/// How a marquee changes the selection it started from (AE): replace it,
/// add to it (Shift), or toggle what it covers (Cmd/Ctrl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarqueeMode {
    Replace,
    Add,
    Toggle,
}

impl MarqueeMode {
    pub(crate) fn of(m: egui::Modifiers) -> Self {
        if m.command {
            MarqueeMode::Toggle
        } else if m.shift {
            MarqueeMode::Add
        } else {
            MarqueeMode::Replace
        }
    }

    /// `base` with `inside` applied.
    pub(crate) fn apply<T: Clone + PartialEq>(self, base: &[T], inside: Vec<T>) -> Vec<T> {
        match self {
            MarqueeMode::Replace => inside,
            MarqueeMode::Add => {
                let mut out = base.to_vec();
                out.extend(inside.into_iter().filter(|x| !base.contains(x)));
                out
            }
            MarqueeMode::Toggle => {
                let mut out: Vec<T> = base
                    .iter()
                    .filter(|x| !inside.contains(x))
                    .cloned()
                    .collect();
                out.extend(inside.into_iter().filter(|x| !base.contains(x)));
                out
            }
        }
    }
}

/// The selection a marquee started from: every frame applies the box to it
/// afresh, so the selection follows the box while dragging.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MarqueeBase {
    keys: Vec<KeyRef>,
    layers: Vec<PrimPath>,
    props: Vec<(PrimPath, String)>,
    groups: Vec<String>,
    effects: Vec<PrimPath>,
}

impl MarqueeBase {
    fn of(s: &Session) -> Self {
        Self {
            keys: s.selected_keys.clone(),
            layers: s.selected_layers.clone(),
            props: s.selected_props.clone(),
            groups: s.selected_groups.clone(),
            effects: s.selected_effects.clone(),
        }
    }

    /// The layer contents selected when the marquee started stay with Shift
    /// and Cmd/Ctrl; a plain marquee drops them.
    fn contents(&self, s: &mut Session, mode: MarqueeMode) {
        if mode == MarqueeMode::Replace {
            s.selected_groups.clear();
            s.selected_effects.clear();
        } else {
            s.selected_groups = self.groups.clone();
            s.selected_effects = self.effects.clone();
        }
    }

    /// A box in the time graph over `keys` (unlocked, drawn), or with none,
    /// over the bars of `bars` (unlocked layers).
    ///
    /// AE 26.2.1: the keyframes, with their properties and layers selected
    /// too; Shift toggles keyframes, and Shift or Cmd/Ctrl keep the layers
    /// and properties that were selected. Without keyframes AE selects
    /// nothing (a plain box clears the selection); BAE selects the layers whose
    /// bars the box touches, Shift adding and Cmd/Ctrl toggling them.
    fn apply_graph(
        &self,
        s: &mut Session,
        stage: &Stage,
        mode: MarqueeMode,
        keys: Vec<KeyRef>,
        bars: Vec<PrimPath>,
    ) {
        if keys.is_empty() {
            s.selected_layers = mode.apply(&self.layers, bars);
            if mode == MarqueeMode::Replace {
                s.selected_keys.clear();
                s.selected_props.clear();
            } else {
                s.selected_keys = self.keys.clone();
                s.selected_props = self.props.clone();
            }
        } else {
            let mut owners: Vec<PrimPath> = Vec::new();
            let mut props: Vec<(PrimPath, String)> = Vec::new();
            for k in &keys {
                if let Some(l) = query::owning_layer(stage, &k.path)
                    && !owners.contains(&l)
                {
                    owners.push(l);
                }
                let prop = (k.path.clone(), k.attr.clone());
                if !props.contains(&prop) {
                    props.push(prop);
                }
            }
            let key_mode = match mode {
                MarqueeMode::Add => MarqueeMode::Toggle,
                m => m,
            };
            s.selected_keys = key_mode.apply(&self.keys, keys);
            let (layers, base_props) = if mode == MarqueeMode::Replace {
                (&[][..], &[][..])
            } else {
                (&self.layers[..], &self.props[..])
            };
            s.selected_layers = MarqueeMode::Add.apply(layers, owners);
            s.selected_props = MarqueeMode::Add.apply(base_props, props);
        }
        self.contents(s, mode);
    }

    /// A box from the empty outline over the rows of `layers`, the property
    /// rows `props` and other rows of the layers `owners` whose own rows it
    /// misses (all unlocked).
    ///
    /// AE 26.2.1: the layers whose rows it covers; a property row selects the
    /// property with all its keyframes (as clicking its name) and its layer.
    fn apply_outline(
        &self,
        s: &mut Session,
        stage: &Stage,
        mode: MarqueeMode,
        layers: Vec<PrimPath>,
        owners: Vec<PrimPath>,
        props: Vec<(PrimPath, String)>,
    ) {
        s.selected_layers = MarqueeMode::Add.apply(&mode.apply(&self.layers, layers), owners);
        let props = mode.apply(&self.props, props);
        let keys_of = |(path, attr): &(PrimPath, String)| -> Vec<KeyRef> {
            query::attr_spec(stage, path, attr)
                .map(|a| {
                    a.keyframes
                        .keys()
                        .map(|t| KeyRef::new(path.clone(), attr, *t))
                        .collect()
                })
                .unwrap_or_default()
        };
        // Shift and Cmd/Ctrl keep the selected keyframes, except those of a
        // property the box deselects.
        let mut keys: Vec<KeyRef> = if mode == MarqueeMode::Replace {
            Vec::new()
        } else {
            self.keys
                .iter()
                .filter(|k| {
                    let p = (k.path.clone(), k.attr.clone());
                    props.contains(&p) || !self.props.contains(&p)
                })
                .cloned()
                .collect()
        };
        for p in props
            .iter()
            .filter(|p| !self.props.contains(p) || mode == MarqueeMode::Replace)
        {
            for k in keys_of(p) {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        s.selected_keys = keys;
        s.selected_props = props;
        self.contents(s, mode);
    }
}

#[derive(Default)]
pub struct TimelinePanel {
    eval: EvalCache,
    pub(crate) expanded: HashSet<String>,
    /// Layers Shift+` twirled closed with their revealed properties kept:
    /// the reveal they keep (a new P, S … shows the layer again).
    folded: HashMap<PrimPath, Reveal>,
    waveforms: waveform::Waveforms,
    /// 0 = whole comp, 1 = a few frames.
    zoom: f32,
    /// Start of the visible range when zoomed (comp time).
    scroll: Time,
    /// The zoom and scroll Shift+; goes back to from the whole comp.
    zoom_back: Option<(f32, Time)>,
    /// X: scroll the rows so the selected layer is at the top (next frame).
    scroll_to_selected: bool,
    /// A middle-button drag that started over the timeline pans it.
    middle_pan: bool,
    /// The rows' scroll offset last frame, and the one a pan asks for.
    rows_offset: f32,
    pan_rows: Option<f32>,
    drag: Option<Drag>,
    switch_drag: Option<switches::SwitchDrag>,
    around: switches::Around,
    rename: Option<(PrimPath, String)>,
    /// The outline group being renamed (an effect, mask, shape item or text
    /// animator: its row id and the text).
    rename_group: Option<(String, String)>,
    /// The current-time display being typed into (AE: click it).
    time_edit: Option<String>,
    /// The search field's text: filters the outline (search.rs).
    pub(crate) search: String,
    /// Edit ▸ Find: focus the search field next frame.
    focus_search: bool,
    comment_edit: Option<(PrimPath, String)>,
    /// Expression sources being edited, by `path.attr`.
    /// The expression field being edited: its text, and the stored source it
    /// started from (a pick whip or the language menu changing the stored
    /// expression meanwhile replaces the text).
    expr_edit: Option<(PrimPath, String, String, String)>,
    /// The field being edited: its text and selection (chars), for the pick whip
    /// and the language menu, which take its focus.
    expr_caret: Option<(PrimPath, String, String, std::ops::Range<usize>)>,
    /// [`Self::expr_caret`] as it was when the pick whip was pressed.
    expr_press: Option<crate::expr::Selection>,
    /// The property whose language menu is open and its field's selection then.
    lang_press: Option<(PrimPath, String, Option<crate::expr::Selection>)>,
    /// With the project version it holds for.
    layers: Option<(u64, Arc<TimelineLayers>)>,
    rows: Option<RowsCache>,
    /// Where the keyframes in each closed group row are
    /// ([`TimelinePanel::closed_group_keys`]), for one project version.
    group_keys: (u64, GroupKeys),
    /// Graph Editor mode state (shown when the session's `graph_editor` is on).
    graph: GraphEditor,
    /// This frame shows the Graph Editor.
    graph_mode: bool,
    /// Switches / Modes / Parent & Link columns shown (F4, Shift+F4).
    columns: Columns,
    display: panel_menu::Display,
    /// Where a keyframe drag puts the keyframes this frame.
    key_plan: Option<keys::KeyPlan>,
    /// Modifiers held when the primary button last went down (AE decides drag
    /// modes such as Alt time-scaling at mouse-down).
    press_mods: egui::Modifiers,
    /// The keyframe last Alt/Option-clicked (comp time): the next one's
    /// distance goes to the Info panel (AE).
    alt_clicked_key: Option<Time>,
    /// The marker being dragged and its comp-time offset this frame.
    marker_plan: Option<(PrimPath, Time)>,
    /// The bar drag's offset this frame.
    bar_plan: Option<layer_bar::BarPlan>,
    /// The layer bars drawn this frame (a time-graph marquee selects them).
    bars: Vec<(Rect, PrimPath)>,
    /// Last frame's time axis, for tests.
    #[cfg(test)]
    pub(crate) last_axis: Option<TimeAxis>,
    /// Where the last frame drew the layer-bar keyframes, for tests.
    #[cfg(test)]
    pub(crate) last_keys: Vec<(KeyRef, Pos2)>,
    /// Each layer row's T box and Track Matte pick whip, for tests.
    #[cfg(test)]
    /// Per layer: T switch, pick whip, Alpha / Luma toggle (Invert is 17 px right).
    pub(crate) last_modes: Vec<(PrimPath, Rect, Pos2, Pos2)>,
    /// Each layer row's In and Out cells, for tests.
    #[cfg(test)]
    pub(crate) last_in_out: Vec<(PrimPath, Rect, Rect)>,
    /// Each layer row's label swatch, for tests.
    #[cfg(test)]
    pub(crate) last_label: Vec<(PrimPath, Rect)>,
    /// The work area bar, for tests.
    #[cfg(test)]
    pub(crate) last_work_area: Option<Rect>,
    /// The Time Navigator bar, for tests.
    #[cfg(test)]
    pub(crate) last_navigator: Option<Rect>,
    /// Each Scale / Size chain drawn (property, attribute, rect), for tests.
    #[cfg(test)]
    pub(crate) last_chains: Vec<(PrimPath, String, Rect)>,
    /// Closed groups' keyframe summaries (group id, comp times), for tests.
    #[cfg(test)]
    pub(crate) last_summary: Vec<(String, Vec<Time>)>,
    /// Where the last frame drew the markers (glyph centres), for tests.
    #[cfg(test)]
    pub(crate) last_markers: Vec<(PrimPath, Pos2)>,
    /// Expression rows: property, Enable switch, pick whip.
    #[cfg(test)]
    pub(crate) last_expr: Vec<(PrimPath, String, Pos2, Pos2)>,
    /// Expression rows: property, language menu button.
    #[cfg(test)]
    pub(crate) last_lang: Vec<(PrimPath, String, Pos2)>,
    /// The comp marker bin, for tests.
    #[cfg(test)]
    pub(crate) last_marker_bin: Option<Rect>,
    /// Where the last frame drew the layer bars, for tests.
    #[cfg(test)]
    pub(crate) last_bars: Vec<(PrimPath, Rect)>,
    /// The marquee box the last frame painted, for tests.
    #[cfg(test)]
    pub(crate) last_marquee: Option<Rect>,
    /// The pointers drawn on the rows last frame and where.
    #[cfg(test)]
    pub(crate) last_pointers: Vec<(String, Pos2)>,
    /// The bottom-left pane buttons (Layer Switches, Transfer Controls,
    /// In/Out/Duration/Stretch, Render Time), for tests.
    #[cfg(test)]
    pub(crate) last_panes: [Option<Rect>; 4],
    /// Group rows: id, twirl arrow, name.
    #[cfg(test)]
    pub(crate) last_groups: Vec<(String, Pos2, Pos2)>,
    /// The masks' rows drawn: their mode menus and Inverted boxes.
    #[cfg(test)]
    pub(crate) last_mask_controls: Vec<(PrimPath, Pos2, Pos2)>,
}

/// Comp time ↔ x in the graph.
/// Time zoom per Alt + wheel notch.
const ALT_WHEEL_ZOOM: f32 = 1.25;

#[derive(Clone, Copy)]
pub(crate) struct TimeAxis {
    pub(crate) left: f32,
    pub(crate) width: f32,
    pub(crate) start: Time,
    pub(crate) span: Time,
}

impl TimeAxis {
    pub(crate) fn x(&self, t: Time) -> f32 {
        self.left
            + PAD
            + (t - self.start).0 as f32 / self.span.0.max(1) as f32 * (self.width - 2.0 * PAD)
    }

    pub(crate) fn t(&self, x: f32) -> Time {
        let f = (x - self.left - PAD) / (self.width - 2.0 * PAD).max(1.0);
        self.start + Time((f64::from(f) * self.span.0 as f64).round() as i64)
    }

    /// Time per point.
    pub(crate) fn per_point(&self) -> f64 {
        self.span.0 as f64 / f64::from((self.width - 2.0 * PAD).max(1.0))
    }
}

/// The Timeline's Rename on empty space: the comp's name in the Project panel,
/// selected for typing (AE 26).
fn rename_comp(cx: &mut PanelContext<'_>, session: &SharedSession, comp: &PrimPath) {
    {
        let mut s = session.lock();
        s.selected_items = vec![comp.clone()];
        s.rename_item = Some(comp.clone());
    }
    cx.open_panel("project");
}

/// What the outline group `id` holds.
fn group_children<'n>(nodes: &'n [Node], id: &str) -> Option<&'n [Node]> {
    nodes.iter().find_map(|n| match n {
        Node::Group {
            id: g, children, ..
        } if g == id => Some(&children[..]),
        Node::Group { children, .. } => group_children(children, id),
        Node::Prop { .. } => None,
    })
}

/// Comp times of the keyframes of every property in `nodes`.
impl TimelinePanel {
    /// The comp times of the keyframes inside group `id` of `layer` (AE shows
    /// them on the group's row while it is closed), kept per project
    /// version: not the layer's whole property tree built for every such
    /// row each frame (a row per effect with every layer's effects shown).
    fn closed_group_keys(&mut self, stage: &Stage, layer: &PrimPath, id: &str) -> Arc<[Time]> {
        if self.group_keys.0 != stage.revision() {
            self.group_keys = (stage.revision(), HashMap::new());
        }
        self.group_keys
            .1
            .entry((layer.clone(), id.to_owned()))
            .or_insert_with(|| {
                let tree = props::layer_tree(stage, layer);
                let mut times = std::collections::BTreeSet::new();
                if let Some(children) = group_children(&tree, id) {
                    key_times(stage, children, &mut times);
                }
                times.into_iter().collect()
            })
            .clone()
    }
}

fn key_times(stage: &Stage, nodes: &[Node], out: &mut std::collections::BTreeSet<Time>) {
    for n in nodes {
        match n {
            Node::Group { children, .. } => key_times(stage, children, out),
            Node::Prop { path, attr, .. } => {
                if let Some(spec) = query::attr_spec(stage, path, attr) {
                    out.extend(
                        spec.keyframes
                            .keys()
                            .map(|t| query::to_comp_time(stage, path, *t)),
                    );
                }
            }
        }
    }
}

/// The group Audio > Waveform and, if it is open, the rows it is drawn over.
fn push_waveform(
    layer: &PrimPath,
    open: bool,
    layer_index: usize,
    depth: usize,
    out: &mut Vec<Row>,
) {
    if let Node::Group { id, label, .. } = props::waveform(layer) {
        out.push(Row {
            kind: RowKind::Group { id, label, open },
            layer_index,
            depth,
        });
    }
    if open {
        push_waveform_lines(layer_index, depth + 1, out);
    }
}

fn push_waveform_lines(layer_index: usize, depth: usize, out: &mut Vec<Row>) {
    out.extend((0..WAVEFORM_ROWS).map(|line| Row {
        kind: RowKind::Waveform { line },
        layer_index,
        depth,
    }));
}

fn flatten_tree(
    nodes: &[Node],
    layer_index: usize,
    depth: usize,
    expanded: &HashSet<String>,
    stage: &Stage,
    out: &mut Vec<Row>,
) {
    for n in nodes {
        match n {
            Node::Group {
                id,
                label,
                children,
            } => {
                let open = expanded.contains(id);
                out.push(Row {
                    kind: RowKind::Group {
                        id: id.clone(),
                        label: label.clone(),
                        open,
                    },
                    layer_index,
                    depth,
                });
                if open && props::is_waveform(id) {
                    push_waveform_lines(layer_index, depth + 1, out);
                } else if open {
                    flatten_tree(children, layer_index, depth + 1, expanded, stage, out);
                }
            }
            Node::Prop { path, attr, label } => {
                push_prop(path, attr, label, layer_index, depth, stage, out);
            }
        }
    }
}

fn push_prop(
    path: &PrimPath,
    attr: &str,
    label: &str,
    layer_index: usize,
    depth: usize,
    stage: &Stage,
    out: &mut Vec<Row>,
) {
    out.push(Row {
        kind: RowKind::Prop {
            path: path.clone(),
            attr: attr.to_owned(),
            label: label.to_owned(),
        },
        layer_index,
        depth,
    });
    if query::attr_spec(stage, path, attr).is_some_and(|s| s.expression.is_some()) {
        out.push(Row {
            kind: RowKind::Expression {
                path: path.clone(),
                attr: attr.to_owned(),
                line: 0,
                lines: 1,
            },
            layer_index,
            depth: depth + 1,
        });
    }
}

fn bool_attr(stage: &Stage, path: &PrimPath, attr: &str) -> bool {
    stage
        .prim(path)
        .and_then(|v| query::static_value(&v, attr))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn label_of(stage: &Stage, path: &PrimPath) -> usize {
    stage
        .prim(path)
        .and_then(|v| query::static_value(&v, "label"))
        .and_then(|v| v.as_f64())
        .map_or(0, |v| v as usize)
}

impl TimelinePanel {
    /// F4 (Switches / Modes columns) or Shift+F4 (Parent & Link column).
    fn toggle_columns(&mut self, id: &str) {
        match id {
            actions::ids::TOGGLE_SWITCHES_MODES => self.columns.toggle_switches_modes(),
            actions::ids::TOGGLE_PARENT_COLUMN => self.columns.toggle(Column::Parent),
            _ => {}
        }
    }

    /// The view and outline actions the Timeline runs itself (queued when
    /// another panel has focus).
    fn run_queued(&mut self, id: &str, stage: &Stage, session: &SharedSession) {
        let Some(info) = common::active_comp(stage, session) else {
            return;
        };
        let now = session.lock().indicator(&info.path);
        match id {
            actions::ids::SELECT_VISIBLE_KEYS => self.select_visible_keys(stage, session),
            // ; — frames around the CTI, or back to the whole comp.
            actions::ids::ZOOM_FRAMES => {
                if self.zoom < 1.0 {
                    self.zoom = 1.0;
                    self.zoom_step(0.0, &info, now);
                } else {
                    self.zoom = 0.0;
                    self.scroll = Time::ZERO;
                }
            }
            // Shift+; — the whole comp, then back to the zoom before.
            actions::ids::ZOOM_TOGGLE => match self.zoom_back.take() {
                Some((zoom, scroll)) if self.zoom == 0.0 => {
                    self.zoom = zoom;
                    self.scroll = scroll;
                }
                _ => {
                    self.zoom_back = Some((self.zoom, self.scroll));
                    self.zoom = 0.0;
                    self.scroll = Time::ZERO;
                }
            },
            actions::ids::ZOOM_IN_TIME => self.zoom_step(0.1, &info, now),
            actions::ids::ZOOM_OUT_TIME => self.zoom_step(-0.1, &info, now),
            actions::ids::SCROLL_TO_NOW => self.zoom_step(0.0, &info, now),
            actions::ids::ZOOM_WORK_AREA => {
                self.fit_span(&info, info.work_area.start, info.work_area.end, 1.0);
            }
            actions::ids::SCROLL_LAYER_TOP => self.scroll_to_selected = true,
            _ => match TWIRLS.iter().find(|(k, ..)| *k == id) {
                Some(&(_, explode, preserve)) => {
                    self.twirl_selected(stage, session, explode, preserve)
                }
                None => self.toggle_columns(id),
            },
        }
    }

    /// The Twirl commands on the selected layers. Ctrl+` (`explode`): every
    /// property group opened, or all of them closed when they are all open
    /// already (AE: Show / Hide All Properties of Selected Layers); plain
    /// Twirl: just the layers. Both forget revealed properties. Shift+` and
    /// Ctrl+Shift+` (`preserve`, AE: Twirl and Preserve Visibility / Expand
    /// Groups) fold and unfold layers with revealed properties keeping them,
    /// and twirl the others as Twirl / Ctrl+` do.
    fn twirl_selected(
        &mut self,
        stage: &Stage,
        session: &SharedSession,
        explode: bool,
        preserve: bool,
    ) {
        let mut layers = session.lock().selected_layers.clone();
        if preserve {
            let s = session.lock();
            let revealed: Vec<PrimPath> = layers
                .iter()
                .filter(|l| s.reveal.contains_key(*l))
                .cloned()
                .collect();
            // All folded: unfold them; otherwise fold them all.
            let unfold = revealed.iter().all(|l| self.is_folded(l, &s));
            for l in &revealed {
                if unfold {
                    self.folded.remove(l);
                } else if let Some(r) = s.reveal.get(l) {
                    self.folded.insert(l.clone(), r.clone());
                }
            }
            layers.retain(|l| !revealed.contains(l));
            if layers.is_empty() {
                return;
            }
        }
        let mut ids: HashSet<String> = HashSet::new();
        for l in &layers {
            ids.insert(l.to_string());
            if explode {
                search::group_ids(&props::layer_tree(stage, l), &mut ids);
            }
        }
        if ids.iter().all(|id| self.expanded.contains(id)) {
            self.expanded.retain(|id| !ids.contains(id));
        } else {
            self.expanded.extend(ids);
        }
        let mut s = session.lock();
        for l in &layers {
            s.reveal.remove(l);
            self.folded.remove(l);
        }
    }

    /// `layer` is twirled closed keeping its revealed properties (Shift+`).
    fn is_folded(&self, layer: &PrimPath, s: &Session) -> bool {
        s.reveal
            .get(layer)
            .is_some_and(|r| self.folded.get(layer) == Some(r))
    }

    /// Ctrl+Alt+A: every keyframe and property shown in the Timeline.
    fn select_visible_keys(&mut self, stage: &Stage, session: &SharedSession) {
        let Some(info) = common::active_comp(stage, session) else {
            return;
        };
        let layers = self.layer_list(stage, &info.path);
        let mut s = session.lock();
        let mut keys = Vec::new();
        let mut props = Vec::new();
        for row in self.rows(stage, &layers, &s).iter() {
            if let RowKind::Prop { path, attr, .. } = &row.kind {
                props.push((path.clone(), attr.clone()));
                if let Some(spec) = query::attr_spec(stage, path, attr) {
                    keys.extend(
                        spec.keyframes
                            .keys()
                            .map(|t| KeyRef::new(path.clone(), attr.clone(), *t)),
                    );
                }
            }
        }
        s.selected_keys = keys;
        s.selected_props = props;
    }
}

impl TimelinePanel {
    /// The field selection the language menu will replace (tests).
    #[cfg(test)]
    pub(crate) fn lang_insert(&self) -> Option<crate::expr::Selection> {
        self.lang_press.as_ref().and_then(|(.., i)| i.clone())
    }

    fn axis(&self, info: &CompInfo, left: f32, width: f32) -> TimeAxis {
        let full = info.duration;
        let min = Time(info.frame_duration().0 * 10).min(full);
        let f = (1.0 - self.zoom).clamp(0.0, 1.0) as f64;
        let span = Time((min.0 as f64 + (full.0 - min.0) as f64 * f * f * f) as i64).max(Time(1));
        let start = self.scroll.clamp(Time::ZERO, (full - span).max(Time::ZERO));
        TimeAxis {
            left,
            width,
            start,
            span,
        }
    }

    /// The group rows (ids) the outline shows for `comp`, for tests.
    #[cfg(test)]
    pub(crate) fn group_rows(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        s: &Session,
    ) -> Vec<String> {
        let layers = self.layer_list(stage, comp);
        self.rows(stage, &layers, s)
            .iter()
            .filter_map(|r| match &r.kind {
                RowKind::Group { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// The property rows shown (tests).
    #[cfg(test)]
    pub(crate) fn prop_rows(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        s: &Session,
    ) -> Vec<(PrimPath, String)> {
        let layers = self.layer_list(stage, comp);
        self.rows(stage, &layers, s)
            .iter()
            .filter_map(|r| match &r.kind {
                RowKind::Prop { path, attr, .. } => Some((path.clone(), attr.clone())),
                _ => None,
            })
            .collect()
    }

    fn layer_list(&mut self, stage: &Stage, comp: &PrimPath) -> Arc<TimelineLayers> {
        // Edits that change no layer's name or parent nor the layer list
        // (a layer moved, a value changed) keep it: no walk over every layer.
        let _ = stage.changes_since(stage.revision());
        let read = |attr: &str| matches!(attr, "name" | "parent");
        let before = match &mut self.layers {
            Some((revision, layers)) if &layers.comp == comp => {
                let changed = common::changed_layers(stage, comp, *revision, read);
                if changed.as_ref().is_some_and(HashSet::is_empty) {
                    *revision = stage.revision();
                    return layers.clone();
                }
                changed.map(|changed| (layers.clone(), changed))
            }
            _ => None,
        };
        let before = before.as_ref().map(|(layers, c)| (&**layers, c));
        let layers = Arc::new(TimelineLayers::new(stage, comp, before));
        self.layers = Some((stage.revision(), layers.clone()));
        layers
    }

    fn rows(&mut self, stage: &Stage, layers: &TimelineLayers, s: &Session) -> Arc<[Row]> {
        let searched = if self.search.trim().is_empty() {
            Vec::new()
        } else {
            s.selected_layers.clone()
        };
        let fresh = self.rows.as_ref().is_some_and(|c| {
            c.revision == stage.revision()
                && c.comp == layers.comp
                && c.reveal == s.reveal
                && c.expanded == self.expanded
                && c.folded == self.folded
                && c.search == self.search
                && c.searched == searched
                && c.hidden == s.hidden_rows
        });
        if !fresh {
            self.rows = Some(RowsCache {
                revision: stage.revision(),
                comp: layers.comp.clone(),
                reveal: s.reveal.clone(),
                expanded: self.expanded.clone(),
                folded: self.folded.clone(),
                search: self.search.clone(),
                searched,
                hidden: s.hidden_rows.clone(),
                rows: self.build_rows(stage, layers, s).into(),
            });
        }
        self.rows
            .as_ref()
            .map(|c| c.rows.clone())
            .unwrap_or_default()
    }

    fn build_rows(&self, stage: &Stage, layers: &TimelineLayers, s: &Session) -> Vec<Row> {
        let mut out = Vec::new();
        let hide_shy = bool_attr(stage, &layers.comp, "hide_shy_layers");
        let needle = self.search.trim().to_lowercase();
        for (layer_index, layer) in layers.paths.iter().enumerate() {
            if hide_shy && bool_attr(stage, layer, "shy") {
                continue;
            }
            // Searching: matching layers, and the matching properties opened.
            // With layers selected only they are searched; the others stay
            // as they are (AE).
            let searched = || s.selected_layers.is_empty() || s.selected_layers.contains(layer);
            let found = (!needle.is_empty() && searched()).then(|| {
                let name = query::display_name_of(stage, layer).to_lowercase();
                let props = search::matching(&props::layer_tree(stage, layer), &needle);
                (name.contains(&needle), props)
            });
            if found
                .as_ref()
                .is_some_and(|(name, props)| !name && props.is_empty())
            {
                continue;
            }
            out.push(Row {
                kind: RowKind::Layer,
                layer_index,
                depth: 0,
            });
            if let Some((_, nodes)) = found.filter(|(_, props)| !props.is_empty()) {
                let mut open = HashSet::new();
                search::group_ids(&nodes, &mut open);
                flatten_tree(&nodes, layer_index, 1, &open, stage, &mut out);
                continue;
            }
            if self.is_folded(layer, s) {
                continue;
            }
            if let Some(r) = s.reveal.get(layer) {
                // M, F, MM: the Masks group and each mask, open, with the asked
                // properties (above the effects and transform, AE's order).
                if let Reveal::Attrs(v) = r
                    && let wanted = props::revealed_mask_attrs(v)
                    && !wanted.is_empty()
                    && let Some(Node::Group {
                        id,
                        label,
                        children,
                    }) = props::layer_tree(stage, layer)
                        .into_iter()
                        .find(|n| matches!(n, Node::Group { id, .. } if id.ends_with("#masks")))
                {
                    out.push(Row {
                        kind: RowKind::Group {
                            id,
                            label,
                            open: true,
                        },
                        layer_index,
                        depth: 1,
                    });
                    for mask in children {
                        let Node::Group {
                            id,
                            label,
                            children,
                        } = mask
                        else {
                            continue;
                        };
                        out.push(Row {
                            kind: RowKind::Group {
                                id,
                                label,
                                open: true,
                            },
                            layer_index,
                            depth: 2,
                        });
                        for p in children {
                            if let Node::Prop { path, attr, label } = p
                                && (wanted.contains(&"*") || wanted.contains(&attr.as_str()))
                            {
                                push_prop(&path, &attr, &label, layer_index, 3, stage, &mut out);
                            }
                        }
                    }
                }
                // E: the Effects group, open, its effects as twirled (AE shows
                // them above the revealed transform properties). FF: only
                // the effects whose plug-in is missing, in the layers that
                // have one.
                let missing =
                    matches!(r, Reveal::Attrs(v) if v.iter().any(|a| a == "missing_effects"));
                let group = match r {
                    Reveal::Attrs(v)
                        if v.iter().any(|a| a == "effects" || a == "missing_effects") =>
                    {
                        props::layer_tree(stage, layer).into_iter().find(
                            |n| matches!(n, Node::Group { id, .. } if id.ends_with("#effects")),
                        )
                    }
                    _ => None,
                };
                if let Some(Node::Group {
                    id,
                    label,
                    mut children,
                }) = group
                {
                    if missing {
                        children.retain(|n| {
                            matches!(n, Node::Group { id, .. }
                                if id.split_once('#').and_then(|(_, e)| PrimPath::new(e).ok())
                                    .is_some_and(|e| crate::effects::is_missing(stage, &e)))
                        });
                    }
                    if !children.is_empty() {
                        out.push(Row {
                            kind: RowKind::Group {
                                id,
                                label,
                                open: true,
                            },
                            layer_index,
                            depth: 1,
                        });
                        flatten_tree(&children, layer_index, 2, &self.expanded, stage, &mut out);
                    }
                }
                // L: Audio Levels and, closed, Waveform; LL: Waveform, open.
                let asked = |attr: &str| {
                    matches!(r, Reveal::Attrs(attrs) if attrs.iter().any(|a| a == attr))
                        && bae_media::audio::layer_footage(stage, layer).is_some()
                };
                let (levels, waveform) = (asked("audio:levels"), asked("audio:waveform"));
                let open = waveform || self.expanded.contains(&format!("{layer}#waveform"));
                if waveform && !levels {
                    push_waveform(layer, open, layer_index, 1, &mut out);
                }
                for n in props::revealed(stage, layer, r) {
                    if let Node::Prop { path, attr, label } = n {
                        push_prop(&path, &attr, &label, layer_index, 1, stage, &mut out);
                        if levels && attr == "audio:levels" {
                            push_waveform(layer, open, layer_index, 1, &mut out);
                        }
                    }
                }
            } else if self.expanded.contains(layer.as_str()) {
                flatten_tree(
                    &props::layer_tree(stage, layer),
                    layer_index,
                    1,
                    &self.expanded,
                    stage,
                    &mut out,
                );
            }
        }
        if !s.hidden_rows.is_empty() {
            // Alt/Opt+Shift-click: the hidden rows and what is inside them.
            let mut inside: Option<(usize, usize)> = None;
            out.retain(|row| {
                if inside.is_some_and(|(l, d)| row.layer_index == l && row.depth > d) {
                    return false;
                }
                inside = None;
                let Some(hidden) = s.hidden_rows.get(&layers.paths[row.layer_index]) else {
                    return true;
                };
                let hide = match &row.kind {
                    RowKind::Group { id, .. } => hidden.contains(id),
                    RowKind::Prop { path, attr, .. } => {
                        hidden.contains(&crate::session::hidden_prop_key(path, attr))
                    }
                    _ => false,
                };
                if hide {
                    inside = Some((row.layer_index, row.depth));
                }
                !hide
            });
        }
        out
    }

    /// Multi-line expressions take one row per line (the text being edited, else
    /// the expression; at most [`MAX_EXPR_LINES`]).
    fn expression_lines(
        &self,
        stage: &Stage,
        rows: Arc<[Row]>,
        ui: &Ui,
        resources: &bae_app::Resources,
        width: f32,
    ) -> Arc<[Row]> {
        if !rows
            .iter()
            .any(|r| matches!(r.kind, RowKind::Expression { .. }))
        {
            return rows;
        }
        let mut out = Vec::with_capacity(rows.len());
        for row in rows.iter() {
            let RowKind::Expression { path, attr, .. } = &row.kind else {
                out.push(row.clone());
                continue;
            };
            let stored = query::attr_spec(stage, path, attr).and_then(|s| s.expression.as_ref());
            let source = match &self.expr_edit {
                Some((p, a, buf, base))
                    if p == path && a == attr && stored.is_some_and(|e| e.source == *base) =>
                {
                    buf.as_str()
                }
                _ => stored.map_or("", |e| e.source.as_str()),
            };
            let height = crate::expr_menu::field_height(ui, resources, source, width);
            let hard_lines = source.bytes().filter(|c| *c == b'\n').count() + 1;
            let lines = ((height / ROW_H).ceil() as usize)
                .max(hard_lines)
                .min(MAX_EXPR_LINES);
            let error_line = stored.is_some_and(|e| {
                e.enabled
                    && crate::expr_menu::inline_error(ui, resources, path, attr, source, &e.source)
                        .is_some()
            });
            let lines = lines + usize::from(error_line);
            for line in 0..lines {
                out.push(Row {
                    kind: RowKind::Expression {
                        path: path.clone(),
                        attr: attr.clone(),
                        line,
                        lines,
                    },
                    layer_index: row.layer_index,
                    depth: row.depth,
                });
            }
        }
        out.into()
    }

    fn toggle(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
    }

    /// Cmd/Ctrl-click on a twirl (AE): `id` (a layer or a group of `layer`)
    /// and every group under it open, or all close when `id` was open.
    fn toggle_all(&mut self, stage: &Stage, layer: &PrimPath, id: &str) {
        let tree = props::layer_tree(stage, layer);
        let children = if id == layer.as_str() {
            Some(&tree[..])
        } else {
            group_children(&tree, id)
        };
        let mut ids: HashSet<String> = HashSet::from([id.to_owned()]);
        if let Some(children) = children {
            search::group_ids(children, &mut ids);
        }
        if self.expanded.contains(id) {
            self.expanded.retain(|e| !ids.contains(e));
        } else {
            self.expanded.extend(ids);
        }
    }

    /// Zoom keeping the current time in view.
    fn zoom_step(&mut self, by: f32, info: &CompInfo, now: Time) {
        self.zoom = (self.zoom + by).clamp(0.0, 1.0);
        let axis = self.axis(info, 0.0, 1000.0);
        self.scroll = now - Time(axis.span.0 / 2);
    }

    /// Zoom and scroll so `[a, b]` (comp time) fills the time graph with a margin.
    fn fit_time(&mut self, info: &CompInfo, a: Time, b: Time) {
        self.fit_span(info, a, b, 1.2);
    }

    /// Zoom and scroll so `[a, b]` times `margin` fills the time graph.
    fn fit_span(&mut self, info: &CompInfo, a: Time, b: Time, margin: f64) {
        let full = info.duration;
        let min = Time(info.frame_duration().0 * 10).min(full);
        let want = Time((((b - a).0 as f64) * margin) as i64)
            .max(min)
            .min(full);
        let f = if full.0 > min.0 {
            ((want.0 - min.0) as f64 / (full.0 - min.0) as f64).cbrt()
        } else {
            1.0
        };
        self.zoom = (1.0 - f as f32).clamp(0.0, 1.0);
        let span = self.axis(info, 0.0, 1000.0).span;
        self.scroll = Time((a.0 + b.0) / 2 - span.0 / 2);
    }
}

impl TimelinePanel {
    #[cfg(test)]
    pub(crate) fn expanded_layer(&self, layer: &PrimPath) -> bool {
        self.expanded.contains(layer.as_str())
    }

    #[cfg(test)]
    pub(crate) fn start_rename(&mut self, layer: PrimPath, text: &str) {
        self.rename = Some((layer, text.to_owned()));
    }

    /// The layer being renamed.
    #[cfg(test)]
    pub(crate) fn renaming(&self) -> Option<&PrimPath> {
        self.rename.as_ref().map(|(l, _)| l)
    }

    /// The comp time span the time graph shows (start, length).
    #[cfg(test)]
    pub(crate) fn shown_span(&self, info: &CompInfo) -> (Time, Time) {
        let a = self.axis(info, 0.0, 1000.0);
        (a.start, a.span)
    }

    #[cfg(test)]
    pub(crate) fn graph_editor(&mut self) -> &mut GraphEditor {
        &mut self.graph
    }

    pub(crate) fn from_state(state: Option<&serde_json::Value>) -> Self {
        let mut panel = Self::default();
        if let Some(state) = state {
            panel.columns = Columns::load(state);
            panel.display = serde_json::from_value(state["display"].clone()).unwrap_or_default();
            panel.zoom = state["zoom"].as_f64().unwrap_or_default().clamp(0.0, 1.0) as f32;
        }
        panel
    }
    #[cfg(test)]
    pub(crate) fn column_visible(&self, c: Column) -> bool {
        self.columns.visible(c)
    }
}

#[derive(Clone, Copy)]
enum OtherTimelines {
    All,
    Left,
    Right,
}
impl OtherTimelines {
    fn matches(self, index: usize, active: usize) -> bool {
        match self {
            Self::All => index != active,
            Self::Left => index < active,
            Self::Right => index > active,
        }
    }

    /// The Timeline tabs (open comps) this closes.
    fn targets(self, session: &crate::session::Session) -> Vec<PrimPath> {
        let active = session
            .active_comp
            .as_ref()
            .and_then(|c| session.open_comps.iter().position(|p| p == c));
        session
            .open_comps
            .iter()
            .enumerate()
            .filter(|(i, _)| active.is_some_and(|at| self.matches(*i, at)))
            .map(|(_, c)| c.clone())
            .collect()
    }
}

/// Close Timeline Panels to the Left / Right (AE 26's tab menu, also as
/// commands for a shortcut): the tabs on that side of the active one.
pub(crate) fn close_timelines(session: &mut crate::session::Session, left: bool) {
    let side = if left {
        OtherTimelines::Left
    } else {
        OtherTimelines::Right
    };
    for target in side.targets(session) {
        session.close_comp(&target);
    }
}
/// Timeline actions another panel queues for the Timeline
/// ([`crate::session::Session::timeline_toggles`]).
/// The Twirl variants the Timeline's queue carries: `(key, explode,
/// preserve visibility)`. The action without parameters is Ctrl+`.
const TWIRLS: [(&str, bool, bool); 4] = [
    (actions::ids::TWIRL, true, false),
    ("motion.timeline.twirl#plain", false, false),
    ("motion.timeline.twirl#preserve", false, true),
    ("motion.timeline.twirl#preserve_explode", true, true),
];

/// The queue key of a Twirl invocation's parameters.
pub(crate) fn twirl_key(params: &serde_json::Value) -> &'static str {
    let flag = |k: &str, default: bool| params.get(k).and_then(|v| v.as_bool()).unwrap_or(default);
    let (explode, preserve) = (flag("explode", true), flag("preserve_solo", false));
    TWIRLS
        .iter()
        .find(|(_, e, p)| *e == explode && *p == preserve)
        .map_or(actions::ids::TWIRL, |(k, ..)| k)
}

pub(crate) const QUEUED: [&str; 11] = [
    actions::ids::TOGGLE_SWITCHES_MODES,
    actions::ids::TOGGLE_PARENT_COLUMN,
    actions::ids::SELECT_VISIBLE_KEYS,
    actions::ids::ZOOM_FRAMES,
    actions::ids::ZOOM_TOGGLE,
    actions::ids::ZOOM_IN_TIME,
    actions::ids::ZOOM_OUT_TIME,
    actions::ids::ZOOM_WORK_AREA,
    actions::ids::SCROLL_TO_NOW,
    actions::ids::SCROLL_LAYER_TOP,
    actions::ids::TWIRL,
];
const OTHER_TIMELINES: [(OtherTimelines, &str); 3] = [
    (OtherTimelines::All, "Close Other Timeline Panels"),
    (OtherTimelines::Right, "Close Timeline Panels to the Right"),
    (OtherTimelines::Left, "Close Timeline Panels to the Left"),
];

impl Panel for TimelinePanel {
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.panel_menu(ui, cx);
    }

    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        // From the session every frame (issue #215), like the viewer's.
        match common::active_comp(cx.stage, &common::session(cx.resources)) {
            // AE's tab shows only the comp; the name keeps "Timeline".
            Some(info) => {
                common::related_tab(cx, "Timeline", &info.path, &info.name)
                    .shown_as(&info.name)
                    .marks(crate::presence::tab_marks(cx.resources, &info.path))
            }
            // AE: "(none)" without a composition.
            None => TabInfo::new(format!("{} {}", tr("Timeline"), tr("(none)")))
                .shown_as(tr("(none)")),
        }
        // A viewer: the close button always shows and it scales with the window.
        .viewer()
        .close_submenu()
    }

    fn document_tabs(&self, cx: &PanelContext<'_>) -> Vec<DocumentTab> {
        let session = common::session(cx.resources);
        let session = session.lock();
        session
            .open_comps
            .iter()
            .map(|comp| {
                let name = query::display_name_of(cx.stage, comp);
                DocumentTab {
                    key: comp.to_string(),
                    info: common::related_tab(cx, "Timeline", comp, &name)
                        .shown_as(name)
                        .viewer()
                        .close_submenu(),
                    selected: session.active_comp.as_ref() == Some(comp),
                }
            })
            .collect()
    }

    fn document_tab_action(
        &mut self,
        key: &str,
        action: DocumentTabAction,
        cx: &mut PanelContext<'_>,
    ) {
        let session = common::session(cx.resources);
        let mut session = session.lock();
        if let Some(comp) = session
            .open_comps
            .iter()
            .find(|comp| comp.as_str() == key)
            .cloned()
        {
            match action {
                DocumentTabAction::Select => session.open_comp(&comp),
                DocumentTabAction::Close => session.close_comp(&comp),
            }
        }
    }

    fn related_tabs_menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        let mut session = session.lock();
        for (action, label) in OTHER_TIMELINES {
            if matches!(action, OtherTimelines::Right) {
                ui.separator();
            }
            let targets = action.targets(&session);
            if ui
                .add_enabled(!targets.is_empty(), egui::Button::new(tr(label)))
                .clicked()
            {
                for target in targets {
                    session.close_comp(&target);
                }
                ui.close();
            }
        }
        true
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!({"zoom": self.zoom, "columns":self.columns, "display": self.display}))
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        match action.id.as_str() {
            id @ (actions::ids::TOGGLE_SWITCHES_MODES | actions::ids::TOGGLE_PARENT_COLUMN) => {
                self.toggle_columns(id);
                true
            }
            // Return: rename the selected layer (the topmost of several). The
            // numpad Enter's Open Layer Source goes on to the shared handler.
            actions::ids::RENAME_LAYER => {
                if let Some(info) = common::active_comp(cx.stage, &session) {
                    self.rename_selected(
                        cx.stage,
                        &session,
                        &query::comp_layers(cx.stage, &info.path),
                    );
                }
                true
            }
            id @ (actions::ids::SELECT_VISIBLE_KEYS
            | actions::ids::ZOOM_FRAMES
            | actions::ids::ZOOM_WORK_AREA
            | actions::ids::ZOOM_TOGGLE
            | actions::ids::ZOOM_IN_TIME
            | actions::ids::ZOOM_OUT_TIME
            | actions::ids::SCROLL_TO_NOW
            | actions::ids::SCROLL_LAYER_TOP) => {
                self.run_queued(id, cx.stage, &session);
                true
            }
            actions::ids::TWIRL => {
                self.run_queued(twirl_key(&action.params), cx.stage, &session);
                true
            }
            // Edit ▸ Find (Ctrl+F): the search field.
            "motion.file.find" => {
                self.focus_search = true;
                true
            }
            _ => actions::handle(action, cx, &session),
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.waveforms.cache = cx
            .resources
            .get::<std::sync::Arc<bae_media::conform::ConformedAudio>>()
            .cloned();
        let front = std::mem::take(&mut common::session(cx.resources).lock().timeline_front);
        let before = cx.focused_panel.map(|p| p.kind());
        if front && before.is_some_and(|p| crate::item_keys::WITHOUT_LAYERS.contains(&p)) {
            cx.open_panel("timeline");
        }
        // F4 / Shift+F4 pressed with another panel in front.
        let toggles = std::mem::take(&mut common::session(cx.resources).lock().timeline_toggles);
        for id in toggles {
            self.run_queued(id, cx.stage, &common::session(cx.resources));
        }
        let full = ui.available_rect_before_wrap();
        crate::import::drop_on_panel(ui, cx);
        // Too short for the header and a few rows (a small window, #750): the
        // whole panel scrolls, so the rows and their scroll bar stay reachable.
        if full.height() < MIN_PANEL_H {
            egui::ScrollArea::vertical()
                .id_salt("timeline_short")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(full.width(), MIN_PANEL_H), Sense::hover());
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    let cols = self.columns.layout(&child, rect);
                    self.contents(&mut child, cx, &cols);
                });
            return;
        }
        let cols = self.columns.layout(ui, full);
        self.contents(ui, cx, &cols);
    }
}
impl TimelinePanel {
    fn contents(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, cols: &Cols) {
        let session = common::session(cx.resources);
        self.expanded
            .extend(session.lock().reveal_style_groups.drain(..));
        session.lock().sync(cx.stage);
        let stage = cx.stage;
        if let Some(track) = session.lock().reveal_tracker.take()
            && let Some(layer) = query::owning_layer(stage, &track)
        {
            self.expanded.extend([
                layer.to_string(),
                format!("{layer}#trackers"),
                track.to_string(),
            ]);
        }
        let renaming_before = self.rename.is_some() || self.rename_group.is_some();
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, color::PANEL);

        // Without a composition AE 26 leaves the panel blank.
        let Some(info) = common::active_comp(stage, &session) else {
            return;
        };
        session.lock().update_preview(cx, &info);
        // While a preview runs the indicator stays, and `now` is the picture shown.
        let (now, indicator, preview) = {
            let s = session.lock();
            let comp = &info.path;
            (s.time(comp), s.indicator(comp), s.preview_time(comp))
        };
        self.graph_mode = session.lock().graph_editor;
        let graph_left = full.left() + cols.viewport + 2.0;
        let graph_w = (full.right() - graph_left).max(40.0);
        let mut axis = self.axis(&info, graph_left, graph_w);
        // Zoom time: Alt + mouse wheel anywhere over the timeline (AE, every
        // platform; the rows do not scroll), and on macOS a pinch or smart
        // zoom over the time graph. Around the pointer over the graph, else
        // around the current time.
        let graph_area = Rect::from_min_max(pos2(graph_left, full.top()), full.max);
        let notches = wheel::zoom_notches(ui, full);
        let pinch = cfg!(target_os = "macos") && ui.rect_contains_pointer(graph_area);
        let smart = pinch && bae_ui::gestures::smart_zoom(ui.ctx());
        let factor = if pinch {
            ui.input(|i| i.zoom_delta())
        } else {
            1.0
        } * ALT_WHEEL_ZOOM.powf(notches);
        if smart || factor != 1.0 {
            let anchor = ui
                .input(|i| i.pointer.hover_pos())
                .filter(|p| graph_area.contains(*p))
                .map_or_else(|| axis.x(session.lock().time(&info.path)), |p| p.x);
            let time = axis.t(anchor);
            let full_span = info.duration.0 as f64;
            let min_span = (info.frame_duration().0 * 10).min(info.duration.0) as f64;
            let span = if smart {
                if self.zoom > 0.0 {
                    full_span
                } else {
                    full_span / 2.0
                }
            } else {
                axis.span.0 as f64 / f64::from(factor)
            };
            if full_span > min_span {
                self.zoom = 1.0
                    - ((span - min_span) / (full_span - min_span))
                        .clamp(0.0, 1.0)
                        .cbrt() as f32;
                let new_axis = self.axis(&info, graph_left, graph_w);
                self.scroll = time - (new_axis.t(anchor) - new_axis.start);
                axis = self.axis(&info, graph_left, graph_w);
                ui.ctx().request_repaint();
            }
        }
        // Middle-button drag (AE): pans the time graph sideways when zoomed in,
        // and the rows up and down.
        let (middle_pressed, middle_down, delta) = ui.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Middle),
                i.pointer.middle_down(),
                i.pointer.delta(),
            )
        });
        if middle_pressed && ui.rect_contains_pointer(full) {
            self.middle_pan = true;
        }
        if !middle_down {
            self.middle_pan = false;
        }
        if self.middle_pan {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if delta.x != 0.0 && self.zoom > 0.0 {
                self.scroll = axis.start - Time((f64::from(delta.x) * axis.per_point()) as i64);
                axis = self.axis(&info, graph_left, graph_w);
            }
            if delta.y != 0.0 {
                self.pan_rows = Some((self.rows_offset - delta.y).max(0.0));
            }
        }
        #[cfg(test)]
        {
            self.last_axis = Some(axis);
            self.last_keys.clear();
            self.last_modes.clear();
            self.last_in_out.clear();
            self.last_label.clear();
            self.last_chains.clear();
            self.last_summary.clear();
            self.last_markers.clear();
            self.last_expr.clear();
            self.last_lang.clear();
            self.last_bars.clear();
            self.last_groups.clear();
            self.last_mask_controls.clear();
            self.last_marquee = None;
        }

        let head = full.with_max_y(full.top() + HEAD_H);
        let colrow = Rect::from_min_max(
            pos2(full.left(), head.bottom()),
            pos2(full.right(), head.bottom() + COLS_H),
        );
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOT_H), full.max);
        let body = Rect::from_min_max(
            pos2(full.left(), colrow.bottom()),
            pos2(full.right(), foot.top()),
        );
        // The ruler, column titles and footer are outside the row ScrollArea.
        // In a short dock the outer ScrollArea needs these surfaces to reach the footer.
        if full.height() > MIN_PANEL_H
            && ui.rect_contains_pointer(full)
            && !ui.rect_contains_pointer(body)
            && ui.ctx().dragged_id().is_none()
        {
            let dy = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if dy != 0.0 {
                self.pan_rows = Some((self.rows_offset - dy).max(0.0));
            }
        }
        let graph_body = Rect::from_min_max(
            pos2(graph_left, body.top()),
            pos2(full.right(), body.bottom()),
        );

        let (pointer_x, shift) =
            ui.input(|i| (i.pointer.interact_pos().map(|p| p.x), i.modifiers.shift));
        self.marker_plan = self.plan_marker_drag(stage, &info, &axis, indicator, pointer_x, shift);
        self.bar_plan = self.plan_bar_drag(stage, &info, &axis, indicator, pointer_x, shift);
        self.header(
            ui, cx, &session, &info, head, colrow, cols, &axis, indicator,
        );

        // Share one parent menu across the visible rows.
        let layers = self.layer_list(stage, &info.path);
        let comp_layers = &layers.paths;
        let parent_items: Vec<_> = std::iter::once(tr("None"))
            .chain(layers.parent_labels.iter().map(String::as_str))
            .collect();
        let rows = {
            let frame = ui.ctx().cumulative_frame_nr();
            let mut s = session.lock();
            if self.columns.visible(Column::RenderTime) && cols.on_screen(Column::RenderTime) {
                s.timing_column_frame = Some(frame);
            } else if s.timing_column_frame != Some(frame) {
                s.timing_column_frame = None;
            }
            self.rows(stage, &layers, &s)
        };
        let rows = self.expression_lines(stage, rows, ui, cx.resources, graph_body.width() - 8.0);
        if let Some(m) = ui.input(|i| i.pointer.primary_pressed().then_some(i.modifiers)) {
            self.press_mods = m;
        }
        self.key_plan = self.plan_key_drag(
            stage,
            &info,
            &axis,
            &rows,
            &layers.paths,
            now,
            pointer_x,
            shift,
        );
        // The comp follows a keyframe drag (#593).
        {
            let preview = self
                .key_plan
                .as_ref()
                .map(|p| p.preview(stage))
                .unwrap_or_default();
            let mut s = session.lock();
            let mine = |s: &crate::session::Session| {
                s.key_preview
                    .as_ref()
                    .is_some_and(|k| k.owner == "bars" && k.committed.is_none())
            };
            if !preview.is_empty() {
                s.key_preview = Some(crate::session::KeyPreview {
                    owner: "bars",
                    specs: preview,
                    committed: None,
                });
            } else if mine(&s) {
                s.key_preview = None;
            }
        }
        // Background of the graph body: marquee selection and deselect (the Graph
        // Editor has its own).
        if !self.graph_mode {
            let bg = ui
                .interact(
                    graph_body,
                    ui.id().with("graph_bg"),
                    Sense::click_and_drag(),
                )
                .labeled(egui::WidgetType::Other, tr("Time Graph"));
            // From where the button went down, not where the drag was recognised
            // (a few points later), or a tight marquee misses keys there (#551).
            if bg.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui
                    .input(|i| i.pointer.press_origin())
                    .or_else(|| bg.interact_pointer_pos())
            {
                self.drag = Some(Drag::Marquee {
                    origin: p,
                    mode: MarqueeMode::of(ui.input(|i| i.modifiers)),
                    base: MarqueeBase::of(&session.lock()),
                });
            }
            if bg.clicked() {
                let mut s = session.lock();
                s.selected_keys.clear();
                s.selected_layers.clear();
                s.selected_props.clear();
                s.selected_groups.clear();
                s.selected_effects.clear();
            }
            // Right-click on empty space: AE 26's comp menu (New ▸, Composition
            // Settings, Preview ▸ …).
            let mut chosen = None;
            crate::common::context_menu(&bg, &mut |ui| {
                chosen = crate::context_menu::show(ui, cx, crate::context_menu::TIMELINE_BLANK);
            });
            if chosen == Some("Rename") {
                rename_comp(cx, &session, &info.path);
            }
        }

        // Row widgets accept other drag types. Capture the project item before a
        // row consumes the released payload; the stack position comes from row layout.
        let project_drop = ui
            .ctx()
            .pointer_interact_pos()
            .filter(|_| ui.rect_contains_pointer(body))
            .and_then(|pos| {
                egui::DragAndDrop::payload::<ItemDrag>(ui.ctx()).map(|item| (item, pos))
            });
        let mut drop_slot = None;
        let mut last_row_bottom = body.top();
        let mut key_rects: Vec<(Rect, KeyRef)> = Vec::new();
        self.bars.clear();
        let mut layer_rows: Vec<(Rect, PrimPath)> = Vec::new();
        // The other rows (properties, groups …) and their layers.
        let mut content_rows: Vec<(Rect, PrimPath)> = Vec::new();
        let mut prop_rows: Vec<(Rect, PrimPath, String)> = Vec::new();
        self.around.update(cx.stage, &info.path);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        // show_rows measures the stride on its parent before allocating the visible rows.
        child.spacing_mut().item_spacing.y = 0.0;
        let pixel_motion = cx
            .resources
            .get::<crate::gpu_preview::PreviewEffects>()
            .is_some_and(|effects| effects.0.contains(FRAME_INTERPOLATOR_ID));
        let switch_input = ui.input(|input| switches::SwitchInput::read(input, pixel_motion));
        let mut area = egui::ScrollArea::vertical()
            .id_salt("timeline_rows")
            .auto_shrink([false, false]);
        if let Some(y) = self.pan_rows.take() {
            area = area.vertical_scroll_offset(y);
        }
        // X: the first selected layer's row at the top.
        if std::mem::take(&mut self.scroll_to_selected) {
            let selected = session.lock().selected_layers.clone();
            if let Some(i) = rows.iter().position(|r| {
                matches!(r.kind, RowKind::Layer) && selected.contains(&layers.paths[r.layer_index])
            }) {
                area = area.vertical_scroll_offset(i as f32 * ROW_H);
            }
        }
        let mut hovered_layer = None;
        let unavailable = crate::footage_status::FootageStatus::shared(ui.ctx()).items(
            cx.stage,
            cx.resources,
            ui.ctx(),
        );
        let scrolled = area.show_rows(&mut child, ROW_H, rows.len(), |ui, range| {
            let mut outline = ui.new_child(egui::UiBuilder::new().id_salt("outline_rows"));
            let mut clip = ui.clip_rect();
            clip.max.x = clip.max.x.min(graph_left - 2.0);
            outline.set_clip_rect(clip);
            let visible_end = range.end;
            for i in range {
                let row = &rows[i];
                let (rect, _) = ui.allocate_exact_size(vec2(full.width(), ROW_H), Sense::hover());
                if outline.rect_contains_pointer(rect.with_max_x(graph_left)) {
                    hovered_layer = Some(layers.paths[row.layer_index].clone());
                }
                if let Some((_, pointer)) = &project_drop {
                    last_row_bottom = rect.bottom();
                    if drop_slot.is_none() && pointer.y <= rect.bottom() {
                        let number = row.layer_index + 1;
                        let before =
                            matches!(row.kind, RowKind::Layer) && pointer.y < rect.center().y;
                        drop_slot = Some(if before {
                            (number - 1, rect.top())
                        } else {
                            (number, rect.bottom())
                        });
                    }
                }
                self.row_ui(
                    &mut outline,
                    ui,
                    cx,
                    &session,
                    &info,
                    cols,
                    &axis,
                    row,
                    rect,
                    i + 1 == visible_end,
                    switch_input,
                    &layers,
                    &unavailable,
                    &parent_items,
                    &mut key_rects,
                );
                if !matches!(row.kind, RowKind::Layer) {
                    content_rows.push((rect, layers.paths[row.layer_index].clone()));
                }
                match &row.kind {
                    RowKind::Layer => {
                        layer_rows.push((rect, layers.paths[row.layer_index].clone()))
                    }
                    RowKind::Prop { path, attr, .. } => {
                        prop_rows.push((rect, path.clone(), attr.clone()))
                    }
                    // An effect or a mask: the expression pick whip refers to
                    // it as a whole (empty attribute).
                    RowKind::Group { id, .. } => {
                        if let Some(prim) = id
                            .split_once('#')
                            .and_then(|(_, p)| PrimPath::new(p).ok())
                            .filter(|p| {
                                stage.prim(p).is_some_and(|v| {
                                    v.is_a(&bae_model::PrimType::EFFECT)
                                        || v.is_a(&bae_model::PrimType::MASK)
                                })
                            })
                        {
                            prop_rows.push((rect, prim, String::new()));
                        }
                    }
                    _ => {}
                }
            }
        });
        session.lock().timeline_hover = hovered_layer;
        // Empty outline space below the layers (both modes): a click deselects
        // everything, a right-click is AE's New menu, as on the empty graph.
        let rows_bottom =
            scrolled.inner_rect.top() + rows.len() as f32 * ROW_H - scrolled.state.offset.y;
        let outline_bg = Rect::from_min_max(
            pos2(body.left(), rows_bottom.max(body.top())),
            // The outline only, kept clear of egui's pointer slop (about 5 points)
            // around the time graph, whose background owns presses near its edge.
            pos2(body.left() + cols.end - 8.0, body.bottom()),
        );
        self.rows_offset = scrolled.state.offset.y;
        if outline_bg.height() > 0.0 {
            let bg = ui
                .interact(
                    outline_bg,
                    ui.id().with("outline_bg"),
                    Sense::click_and_drag(),
                )
                .labeled(egui::WidgetType::Other, tr("Timeline Layer List"));
            // A drag here selects the layers it covers (AE).
            if bg.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui
                    .input(|i| i.pointer.press_origin())
                    .or_else(|| bg.interact_pointer_pos())
            {
                self.drag = Some(Drag::LayerMarquee {
                    origin: p,
                    mode: MarqueeMode::of(ui.input(|i| i.modifiers)),
                    base: MarqueeBase::of(&session.lock()),
                });
            }
            if bg.clicked() {
                let mut s = session.lock();
                s.selected_keys.clear();
                s.selected_layers.clear();
                s.selected_props.clear();
                s.selected_groups.clear();
                s.selected_effects.clear();
            }
            let mut chosen = None;
            crate::common::context_menu(&bg, &mut |ui| {
                chosen = crate::context_menu::show(ui, cx, crate::context_menu::TIMELINE_BLANK);
            });
            if chosen == Some("Rename") {
                rename_comp(cx, &session, &info.path);
            }
        }

        // A shared project: the layers others selected and the properties
        // they edit, outlined in their colors with their names.
        let people = crate::presence::others(cx.resources);
        if !people.is_empty() {
            let p = ui.painter().with_clip_rect(body);
            for (rect, layer) in &layer_rows {
                let who: Vec<_> = people.iter().filter(|c| c.selects(layer)).collect();
                crate::presence::mark_row(&p, *rect, &who);
            }
            for (rect, path, attr) in &prop_rows {
                let who: Vec<_> = people.iter().filter(|c| c.edits(path, attr)).collect();
                crate::presence::mark_row(&p, *rect, &who);
            }
        }

        // Project items dragged into the Timeline: the insertion line between
        // layers and, over the time graph, where in time they start (AE).
        // With Alt/Option held over a layer with a source, the item replaces
        // that layer's source instead (AE); over a media Essential Property,
        // it is shown there.
        let media = project_drop.as_ref().and_then(|(items, pointer)| {
            let (rect, layer, attr) = prop_rows.iter().find(|(r, ..)| r.contains(*pointer))?;
            bae_model::essential::media_property(cx.stage, layer, attr)?;
            let accepts = |i: &&PrimPath| bae_motion::essential_media::accepts(cx.stage, layer, i);
            let item = items.0.iter().find(accepts)?;
            Some((*rect, layer.clone(), attr.clone(), item.clone()))
        });
        let replace = project_drop
            .as_ref()
            .filter(|_| media.is_none() && ui.input(|i| i.modifiers.alt))
            .and_then(|(item, pointer)| {
                let (rect, layer) = layer_rows.iter().find(|(r, _)| r.contains(*pointer))?;
                let layers =
                    bae_motion::replace_source::replaceable(cx.stage, std::slice::from_ref(layer));
                let items = item.layer_items(cx.stage, &info.path);
                (!layers.is_empty() && !items.is_empty()).then_some((*rect, layers, items))
            });
        let target = media
            .as_ref()
            .map(|(rect, ..)| *rect)
            .or_else(|| replace.as_ref().map(|(rect, ..)| *rect));
        if let Some(rect) = target {
            crate::drag_feedback::accept(ui.ctx());
            ui.painter().with_clip_rect(body).rect_stroke(
                rect,
                0.0,
                Stroke::new(2.0, color::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        if let Some((_, layer, attr, item)) = media {
            if ui.input(|i| i.pointer.primary_released()) {
                crate::common::replace_media(cx, &layer, &attr, &item);
            }
        } else if let Some((_, layers, items)) = replace {
            if ui.input(|i| i.pointer.primary_released()) {
                crate::actions::replace_layer_sources(cx, &layers, &items);
            }
        } else if let Some((item, pointer)) = project_drop
            && !item.layer_items(cx.stage, &info.path).is_empty()
        {
            crate::drag_feedback::accept(ui.ctx());
            let (index, y) = drop_slot.unwrap_or((comp_layers.len(), last_row_bottom));
            let painter = ui.painter().with_clip_rect(body);
            painter.hline(body.x_range(), y, Stroke::new(2.0, color::ACCENT));
            let start = graph_body
                .contains(pointer)
                .then(|| info.snap_visible_time(axis.t(pointer.x)));
            if let Some(t) = start {
                let x = axis.x(t);
                painter.vline(x, graph_body.y_range(), Stroke::new(1.0, color::ACCENT));
                let text = crate::common::timecode(&info, t);
                let galley = painter.layout_no_wrap(text, theme::small(), color::TEXT_STRONG);
                let r = egui::Rect::from_min_size(
                    egui::pos2(x + 4.0, y - galley.size().y - 4.0),
                    galley.size() + vec2(6.0, 2.0),
                );
                painter.rect_filled(r, 2.0, color::PANEL);
                painter.galley(r.min + vec2(3.0, 1.0), galley, color::TEXT_STRONG);
            }
            if ui.input(|i| i.pointer.primary_released()) {
                item.add_as_layer(cx, &session, DropPlacement::Timeline { index, start });
            }
        }

        self.finish_switch_drag(switch_input, cx);

        // Drags that span rows.
        let bars = std::mem::take(&mut self.bars);
        self.finish_drags(
            ui,
            cx,
            &session,
            &info,
            graph_body,
            drags::Hits {
                keys: &key_rects,
                bars: &bars,
                layer_rows: &layer_rows,
                content_rows: &content_rows,
                prop_rows: &prop_rows,
            },
            comp_layers,
        );

        // Pointers (others', agents') on the rows at a time, and this user's
        // for them: the row under it and the time there.
        {
            use bae_ui::pointers::PointerAt;
            let stage = cx.stage;
            let comp = info.path.clone();
            let mut over = ui.new_child(egui::UiBuilder::new().max_rect(graph_body));
            over.set_clip_rect(graph_body.intersect(ui.clip_rect()));
            let mine = |p: Pos2| -> Option<PointerAt> {
                let time = if p.x >= axis.left { axis.t(p.x) } else { now };
                if let Some((_, path, attr)) = prop_rows.iter().find(|(r, _, _)| r.contains(p)) {
                    return Some(PointerAt::Timeline {
                        comp: comp.clone(),
                        layer: query::owning_layer(stage, path),
                        prop: Some((path.clone(), attr.clone())),
                        time,
                    });
                }
                layer_rows
                    .iter()
                    .find(|(r, _)| r.contains(p))
                    .map(|(_, layer)| PointerAt::Timeline {
                        comp: comp.clone(),
                        layer: Some(layer.clone()),
                        prop: None,
                        time,
                    })
            };
            let prop_y = |path: &PrimPath, attr: &str| {
                prop_rows
                    .iter()
                    .find(|(_, p, a)| p == path && a == attr)
                    .map(|(r, _, _)| r.center().y)
            };
            let place = |at: &PointerAt| -> Option<Pos2> {
                match at {
                    PointerAt::Timeline {
                        comp: c,
                        layer,
                        prop,
                        time,
                    } if *c == comp => {
                        let y = prop.as_ref().and_then(|(p, a)| prop_y(p, a)).or_else(|| {
                            let layer = layer.as_ref()?;
                            layer_rows
                                .iter()
                                .find(|(_, l)| l == layer)
                                .map(|(r, _)| r.center().y)
                        })?;
                        Some(pos2(axis.x(*time), y))
                    }
                    // An agent changing a property: its row at the current time.
                    PointerAt::Property { path, attr } => {
                        prop_y(path, attr).map(|y| pos2(axis.x(now), y))
                    }
                    _ => None,
                }
            };
            let _drawn = crate::presence::row_pointers(&over, cx, Some(&mine), Some(&place));
            #[cfg(test)]
            {
                self.last_pointers = _drawn;
            }
        }

        let mut cti_body = graph_body;
        if self.graph_mode {
            let waveforms = &mut self.waveforms;
            let stage = cx.stage;
            let out = self.graph.ui(
                ui,
                cx,
                &session,
                &info,
                &axis,
                graph_body,
                now,
                &mut |ui, layer, area| {
                    waveforms.draw(
                        ui,
                        stage,
                        layer,
                        &axis,
                        area,
                        color::TEXT_DIM.gamma_multiply(0.5),
                        self.display.rectified,
                    );
                },
            );
            if let Some((a, b)) = out.fit_time {
                self.fit_time(&info, a, b);
            }
            if out.zoom_by != 0.0 {
                self.zoom_step(out.zoom_by, &info, indicator);
            }
            cti_body.max.y -= crate::graph::BAR_H;
        }

        // CTI through the body; others' playheads in this comp as thin lines
        // in their colors.
        let p = ui.painter().with_clip_rect(cti_body);
        for c in people.iter() {
            if let Some((comp, t)) = &c.playhead
                && *comp == info.path
            {
                p.vline(axis.x(*t), cti_body.y_range(), Stroke::new(1.0, c.color));
            }
        }
        let line = |t, color| {
            p.vline(axis.x(t), cti_body.y_range(), Stroke::new(1.0, color));
        };
        line(indicator, color::PLAYHEAD);
        if let Some(at) = preview {
            line(at, PREVIEW_LINE);
        }

        let switches_x = [Column::Switches, Column::Modes]
            .into_iter()
            .find(|c| self.columns.visible(*c) && cols.on_screen(*c))
            .map(|c| full.left() + cols.x(c));
        let render_time = session.lock().frame_render_time;
        self.footer(
            ui,
            foot,
            &info,
            &axis,
            indicator,
            graph_left,
            switches_x,
            render_time,
        );
        self.columns.scrollbar(ui, foot, cols);

        // Keyframe dialogs (modal; Enter and Esc are theirs).
        let dialog_open = session.lock().key_dialog.is_some();
        dialogs::show(ui.ctx(), cx, &session);

        // AE: Enter (Return) renames the selected layer (the topmost one when
        // several are selected); not the Enter that just committed a rename.
        if cx.focused
            && !dialog_open
            && !renaming_before
            && self.rename.is_none()
            && self.rename_group.is_none()
            && bae_ui::panel_key_pressed(ui, egui::Key::Enter)
        {
            self.rename_selected(stage, &session, comp_layers);
        }
    }

    /// Return: rename the selected effect, mask or shape item (AE), else the
    /// selected layer (the topmost of several).
    fn rename_selected(
        &mut self,
        stage: &Stage,
        session: &SharedSession,
        comp_layers: &[PrimPath],
    ) {
        let s = session.lock();
        let group = s.selected_groups.iter().find_map(|g| {
            let prim = crate::session::group_prim(g)?;
            (stage.has_prim(&prim) && query::locked_layer_of(stage, &prim).is_none())
                .then(|| (g.clone(), query::display_name_of(stage, &prim)))
        });
        if let Some(group) = group {
            self.rename_group = Some(group);
        } else if let Some(layer) = comp_layers
            .iter()
            .find(|l| s.selected_layers.contains(l) && !query::is_locked(stage, l))
        {
            self.rename = Some((layer.clone(), query::display_name_of(stage, layer)));
        }
    }
}

fn row_key(row: &Row) -> String {
    match &row.kind {
        RowKind::Layer => "layer".into(),
        RowKind::Waveform { line } => format!("waveform{line}"),
        RowKind::Group { id, .. } => id.clone(),
        RowKind::Prop { path, attr, .. } => format!("{path}.{attr}"),
        RowKind::Expression {
            path, attr, line, ..
        } => format!("{path}.{attr}=expr{line}"),
    }
}

/// Click selection (AE): a click selects the layer; Cmd+click adds or removes
/// it; Shift+click selects the contiguous range from the anchor (the layer
/// clicked last without Shift) to it, in timeline order.
fn select_layer(session: &SharedSession, stage: &Stage, layer: &PrimPath, mods: egui::Modifiers) {
    // AE: a locked layer cannot be selected (unlock it first).
    if query::is_locked(stage, layer) {
        return;
    }
    let mut s = session.lock();
    if mods.shift {
        let order = query::owning_comp(stage, layer)
            .map(|c| query::comp_layers(stage, &c))
            .unwrap_or_default();
        let anchor = s
            .selected_layers
            .first()
            .filter(|a| order.contains(a))
            .cloned()
            .unwrap_or_else(|| layer.clone());
        let (Some(a), Some(b)) = (
            order.iter().position(|l| *l == anchor),
            order.iter().position(|l| l == layer),
        ) else {
            s.selected_layers = vec![layer.clone()];
            return;
        };
        let (lo, hi) = (a.min(b), a.max(b));
        // The anchor stays first so the next Shift+click extends from it.
        let mut range = vec![anchor.clone()];
        range.extend(
            order[lo..=hi]
                .iter()
                .filter(|l| **l != anchor && !query::is_locked(stage, l))
                .cloned(),
        );
        s.selected_layers = range;
    } else if mods.command {
        if let Some(i) = s.selected_layers.iter().position(|p| p == layer) {
            s.selected_layers.remove(i);
        } else {
            s.selected_layers.push(layer.clone());
        }
    } else {
        s.selected_layers = vec![layer.clone()];
        s.selected_keys.clear();
        s.selected_props.clear();
        s.selected_groups.clear();
        s.selected_effects.clear();
    }
}

#[cfg(test)]
mod layer_list_tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Value};
    use serde_json::json;

    #[test]
    fn parent_choices_follow_edits_and_project_replacement() {
        let mut registry = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut registry);
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id, params| {
            registry.execute(stage, &author, id, params).unwrap().output
        };
        let create_comp = |stage: &mut Stage| {
            let result = run(stage, "comp.create", json!({"name":"Playback"}));
            PrimPath::new(result["path"].as_str().unwrap()).unwrap()
        };
        let mut stage = Stage::new();
        let comp = create_comp(&mut stage);
        let mut panel = TimelinePanel::default();
        for name in ["A", "B"] {
            run(
                &mut stage,
                "layer.create",
                json!({"comp":comp, "kind":"solid", "name":name}),
            );
        }
        let initial = panel.layer_list(&stage, &comp);
        assert_eq!(initial.parent_labels, ["1. B", "2. A"]);
        let mut session = Session::default();
        let info = query::comp_info(&stage, &comp).unwrap();
        session.play(&info);
        session.set_time(&info, info.frame_rate.frame_to_time(3));
        assert!(Arc::ptr_eq(&initial, &panel.layer_list(&stage, &comp)));

        let a = &initial.paths[1];
        let b = &initial.paths[0];
        run(
            &mut stage,
            "layer.set_parent",
            json!({"layers":[b], "parent":a, "time":Time::ZERO}),
        );
        assert_eq!(panel.layer_list(&stage, &comp).parent_numbers, [2, 0]);
        run(
            &mut stage,
            "attr.set",
            json!({"path":a, "attr":"name", "value":Value::String("Renamed".into())}),
        );
        assert_eq!(
            panel.layer_list(&stage, &comp).parent_labels,
            ["1. B", "2. Renamed"]
        );
        run(
            &mut stage,
            "layer.reorder",
            json!({"layers":[a], "index":0}),
        );
        let reordered = panel.layer_list(&stage, &comp);
        let rows = panel.rows(&stage, &reordered, &session);
        assert_eq!(rows[0].layer_index, 0);
        assert_eq!(&reordered.paths[rows[0].layer_index], a);
        assert_eq!(reordered.parent_labels, ["1. Renamed", "2. B"]);
        assert_eq!(reordered.parent_numbers, [0, 1]);
        stage.undo(&author).unwrap();
        assert_eq!(
            panel.layer_list(&stage, &comp).parent_labels,
            ["1. B", "2. Renamed"]
        );

        let mut other = Stage::new();
        assert_eq!(create_comp(&mut other), comp);
        assert!(panel.layer_list(&other, &comp).paths.is_empty());
    }
}

mod zh;
pub(crate) use zh::ZH;

/// Registers this module's Chinese strings and panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "timeline",
        bae_ui::PanelKind::new("Timeline", |spawn| {
            Box::new(TimelinePanel::from_state(spawn.state))
        })
        .edits_project(),
    );
}

#[cfg(test)]
mod close_menu_tests {
    use super::*;
    #[test]
    fn close_other_timeline_choices_keep_the_active_comp() {
        let zh = [
            "关闭其他时间轴面板",
            "关闭右侧的时间轴面板",
            "关闭左侧的时间轴面板",
        ];
        for ((which, name), label) in OTHER_TIMELINES.into_iter().zip(zh) {
            assert!(ZH.contains(&(name, label)));
            assert!(!which.matches(0, 0));
        }
        assert!(!OtherTimelines::Left.matches(1, 0));
        assert!(!OtherTimelines::Right.matches(0, 1));
        assert!(OtherTimelines::Left.matches(0, 1));
        assert!(OtherTimelines::Right.matches(1, 0));
    }
}
