//! Docking: a tree of splitters and panel frames, shaped like AE's workspace files.
//!
//! A [`Node::Split`] lays its children out in a row or a column with a 4pt
//! black gap; the gaps are the drag handles. A [`Frame`] holds a group of
//! panels shown either as tabs or, when `stacked`, as a column of headers with
//! one panel expanded (AE's stacked panel groups). Panels are identified by a
//! [`PanelId`]; their titles and contents come from a [`PanelHost`].
//!
//! Dragging a tab moves one panel, dragging the empty part of a tab row (the
//! group gripper) moves the whole group, as in AE. While dragging, the group
//! under the pointer shows AE's drop zones ([`zones`]): its center and tab
//! row group the panel with it, its sides dock the panel beside it, and the
//! edges of a window dock it along the whole edge. Command (macOS) / Ctrl
//! held, or a release outside the app window, makes a floating window. A
//! floating window holds panel groups like the main window and is a drop
//! target too; dragging all it holds moves the window itself, translucent,
//! with the pointer. The serializable part of the dock is [`Layout`], which
//! is what workspaces save and restore.

mod native_drag;
mod zones;

use bae_model::ColdSort as _;
pub use native_drag::{ScreenPointer, dragging, set_pointer, translucent_window};

use egui::{
    Color32, CursorIcon, Id, Key, LayerId, Order, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, ViewportBuilder, ViewportClass, ViewportId, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use self::zones::{FrameZones, Hit, ae};
use crate::a11y::Accessible as _;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, color, metrics};

/// How long a drag rests on a tab in the back before its panel comes forward.
const SPRING_LOAD_SECS: f64 = 0.5;

/// Stable panel identifier, e.g. `"project"` or `"timeline:main"`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PanelId(pub String);

impl PanelId {
    pub fn new(id: impl Into<String>) -> Self {
        PanelId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The panel kind: the part before the first `:` (`"timeline:comp-1"` →
    /// `"timeline"`). This is the `Registry<PanelKind>` id.
    pub fn kind(&self) -> &str {
        self.0.split_once(':').map_or(&self.0, |(kind, _)| kind)
    }

    /// The instance part after the first `:`, if any.
    pub fn instance(&self) -> Option<&str> {
        self.0.split_once(':').map(|(_, instance)| instance)
    }
}

impl From<String> for PanelId {
    fn from(s: String) -> Self {
        PanelId(s)
    }
}

impl From<&str> for PanelId {
    fn from(s: &str) -> Self {
        PanelId(s.to_owned())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct FrameId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    /// Children side by side, left to right.
    Row,
    /// Children stacked, top to bottom.
    Column,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node {
    Split {
        axis: Axis,
        children: Vec<Node>,
        /// Relative sizes (any unit; usually the points they were designed at).
        sizes: Vec<f32>,
    },
    Frame(Frame),
}

/// A panel group.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame {
    pub id: FrameId,
    pub tabs: Vec<PanelId>,
    pub active: usize,
    /// Show panels as a stack of headers instead of tabs.
    #[serde(default)]
    pub stacked: bool,
    /// Stacked: whether every panel is collapsed.
    #[serde(default)]
    pub collapsed: bool,
    /// Stacked: content height of the expanded panel; `None` fills the frame.
    #[serde(default)]
    pub stack_height: Option<f32>,
    #[serde(default)]
    pub small_tabs: bool,
    /// Expanded panels when Solo Panels in Stack is off.
    #[serde(default)]
    pub expanded_panels: Option<Vec<PanelId>>,
}

impl Frame {
    fn close_others_button(&self, ui: &mut Ui) -> Response {
        ui.add_enabled(
            self.tabs.len() > 1,
            egui::Button::new(tr("Close Other Panels in Group")),
        )
    }

    pub fn new(tabs: &[&str]) -> Self {
        Frame {
            id: FrameId(0),
            tabs: tabs.iter().map(|t| PanelId::from(*t)).collect(),
            active: 0,
            stacked: false,
            collapsed: false,
            stack_height: None,
            small_tabs: false,
            expanded_panels: None,
        }
    }

    pub fn active(mut self, i: usize) -> Self {
        self.activate(i);
        self
    }

    /// Show the panels as a stack of headers (AE 26: full-height 28 pt
    /// header for an expanded panel, 24 pt for a collapsed one).
    pub fn stacked(mut self, expanded_height: Option<f32>) -> Self {
        self.stacked = true;
        self.stack_height = expanded_height;
        self
    }

    /// Solo Panels in Stack off: these panels start expanded and opening one
    /// keeps the others open (AE's Default workspace).
    pub fn multi(mut self, open: &[&str]) -> Self {
        self.expanded_panels = Some(open.iter().map(|p| PanelId::from(*p)).collect());
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| open.iter().any(|o| t.as_str() == *o))
        {
            self.active = i;
        }
        self
    }

    fn expanded(&self, index: usize) -> bool {
        self.expanded_panels
            .as_ref()
            .map_or(!self.collapsed && self.active == index, |open| {
                self.tabs.get(index).is_some_and(|p| open.contains(p))
            })
    }

    fn activate(&mut self, index: usize) {
        self.active = index.min(self.tabs.len().saturating_sub(1));
        self.collapsed = false;
        if let (Some(open), Some(panel)) = (&mut self.expanded_panels, self.tabs.get(self.active))
            && !open.contains(panel)
        {
            open.push(panel.clone());
        }
    }

    fn toggle_solo(&mut self) {
        if let Some(open) = self.expanded_panels.take() {
            if !self.active_panel().is_some_and(|p| open.contains(p))
                && let Some(i) = self.tabs.iter().position(|p| open.contains(p))
            {
                self.active = i;
            }
            self.collapsed = open.is_empty();
        } else {
            self.expanded_panels = Some(
                self.active_panel()
                    .filter(|_| !self.collapsed)
                    .cloned()
                    .into_iter()
                    .collect(),
            );
        }
    }

    fn collapse(&mut self, index: usize) {
        if let Some(open) = &mut self.expanded_panels {
            open.retain(|p| self.tabs.get(index) != Some(p));
            self.collapsed = open.is_empty();
            if self.active == index
                && let Some(i) = self.tabs.iter().position(|p| open.contains(p))
            {
                self.activate(i);
            }
        } else {
            self.collapsed = true;
        }
    }

    fn remove_tab(&mut self, i: usize) {
        let removed = self.tabs.remove(i);
        if let Some(open) = &mut self.expanded_panels {
            open.retain(|p| p != &removed);
            self.collapsed = open.is_empty();
        }
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    pub fn active_panel(&self) -> Option<&PanelId> {
        self.tabs.get(self.active)
    }
}

impl Node {
    pub fn row(children: Vec<(f32, Node)>) -> Node {
        Node::split(Axis::Row, children)
    }

    pub fn column(children: Vec<(f32, Node)>) -> Node {
        Node::split(Axis::Column, children)
    }

    fn split(axis: Axis, children: Vec<(f32, Node)>) -> Node {
        let (sizes, children) = children.into_iter().unzip();
        Node::Split {
            axis,
            children,
            sizes,
        }
    }

    pub fn frame(frame: Frame) -> Node {
        Node::Frame(frame)
    }

    pub fn tabs(tabs: &[&str]) -> Node {
        Node::Frame(Frame::new(tabs))
    }

    /// Every frame of the tree, in order.
    pub(crate) fn collect_frames<'a>(&'a self, out: &mut Vec<&'a Frame>) {
        match self {
            Node::Frame(f) => out.push(f),
            Node::Split { children, .. } => children.iter().for_each(|c| c.collect_frames(out)),
        }
    }

    fn frames(&self, out: &mut Vec<FrameId>) {
        match self {
            Node::Frame(f) => out.push(f.id),
            Node::Split { children, .. } => children.iter().for_each(|c| c.frames(out)),
        }
    }

    fn find(&self, id: FrameId) -> Option<&Frame> {
        match self {
            Node::Frame(f) => (f.id == id).then_some(f),
            Node::Split { children, .. } => children.iter().find_map(|c| c.find(id)),
        }
    }

    fn find_mut(&mut self, id: FrameId) -> Option<&mut Frame> {
        match self {
            Node::Frame(f) => (f.id == id).then_some(f),
            Node::Split { children, .. } => children.iter_mut().find_map(|c| c.find_mut(id)),
        }
    }

    fn find_node_mut(&mut self, id: FrameId) -> Option<&mut Node> {
        if matches!(self, Node::Frame(f) if f.id == id) {
            return Some(self);
        }
        match self {
            Node::Split { children, .. } => children.iter_mut().find_map(|c| c.find_node_mut(id)),
            Node::Frame(_) => None,
        }
    }

    fn at_path_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        match path.split_first() {
            None => Some(self),
            Some((&i, rest)) => match self {
                Node::Split { children, .. } => children.get_mut(i)?.at_path_mut(rest),
                Node::Frame(_) => None,
            },
        }
    }

    fn max_id(&self) -> u32 {
        match self {
            Node::Frame(f) => f.id.0,
            Node::Split { children, .. } => children.iter().map(Node::max_id).max().unwrap_or(0),
        }
    }

    fn assign_ids(&mut self, next: &mut u32) {
        match self {
            Node::Frame(f) => {
                if f.id.0 == 0 {
                    *next += 1;
                    f.id = FrameId(*next);
                }
            }
            Node::Split { children, .. } => children.iter_mut().for_each(|c| c.assign_ids(next)),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Node::Frame(f) => f.tabs.is_empty(),
            Node::Split { children, .. } => children.is_empty(),
        }
    }

    /// Drop empty frames, unwrap single-child splits and merge nested splits
    /// that share the parent's axis.
    fn normalize(&mut self) {
        if let Node::Frame(f) = self {
            f.active = f.active.min(f.tabs.len().saturating_sub(1));
            return;
        }
        let Node::Split {
            axis,
            children,
            sizes,
        } = self
        else {
            return;
        };
        let mut new_children = Vec::with_capacity(children.len());
        let mut new_sizes = Vec::with_capacity(sizes.len());
        for (mut child, size) in children.drain(..).zip(sizes.drain(..)) {
            child.normalize();
            if child.is_empty() {
                continue;
            }
            match child {
                Node::Split {
                    axis: a,
                    children: gc,
                    sizes: gs,
                } if a == *axis => {
                    let total: f32 = gs.iter().sum::<f32>().max(1e-6);
                    new_sizes.extend(gs.iter().map(|s| size * s / total));
                    new_children.extend(gc);
                }
                other => {
                    new_children.push(other);
                    new_sizes.push(size);
                }
            }
        }
        *children = new_children;
        *sizes = new_sizes;
        if children.len() == 1 {
            *self = children.pop().unwrap_or_else(|| Node::tabs(&[]));
        }
    }

    /// Remove `panel` wherever it is; returns the frame it was in.
    fn take_panel(&mut self, panel: &PanelId) -> Option<FrameId> {
        match self {
            Node::Frame(f) => {
                let i = f.tabs.iter().position(|t| t == panel)?;
                f.remove_tab(i);
                Some(f.id)
            }
            Node::Split { children, .. } => children.iter_mut().find_map(|c| c.take_panel(panel)),
        }
    }

    fn frame_of(&self, panel: &PanelId) -> Option<FrameId> {
        match self {
            Node::Frame(f) => f.tabs.contains(panel).then_some(f.id),
            Node::Split { children, .. } => children.iter().find_map(|c| c.frame_of(panel)),
        }
    }
}

/// A floating window. Like AE's, it holds panel groups split like the main
/// window's: panels dock and group in it the same way.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "FloatingRepr")]
pub struct FloatingFrame {
    pub root: Node,
    /// The window's top left corner: in points of the app window when the
    /// floating windows are drawn inside it, else on the screen. `None`:
    /// placed when it opens.
    pub pos: Option<[f32; 2]>,
    /// The size of the window's panel area (below its title bar).
    pub size: [f32; 2],
    /// Identifies the open window (its egui area or viewport).
    #[serde(skip)]
    window: u32,
}

impl FloatingFrame {
    /// A floating window holding one panel group.
    pub fn new(frame: Frame, pos: Option<[f32; 2]>, size: [f32; 2]) -> Self {
        FloatingFrame {
            root: Node::Frame(frame),
            pos,
            size,
            window: 0,
        }
    }
}

/// What layouts store for a floating window; layouts saved before floating
/// windows could be split hold one `frame`.
#[derive(Deserialize)]
struct FloatingRepr {
    #[serde(default)]
    root: Option<Node>,
    #[serde(default)]
    frame: Option<Frame>,
    #[serde(default)]
    pos: Option<[f32; 2]>,
    size: [f32; 2],
}

impl From<FloatingRepr> for FloatingFrame {
    fn from(r: FloatingRepr) -> Self {
        FloatingFrame {
            root: r
                .root
                .or(r.frame.map(Node::Frame))
                .unwrap_or_else(|| Node::tabs(&[])),
            pos: r.pos,
            size: r.size,
            window: 0,
        }
    }
}

/// Where a closed panel was ([`Dock::close`]), for opening it there again.
#[derive(Clone, Debug)]
struct ClosedAt {
    frame: FrameId,
    /// Its place among the group's tabs.
    index: usize,
    /// The tabs beside it then: their group takes it if its own has gone.
    beside: Vec<PanelId>,
    /// The floating window it was in (top left corner, size), if any.
    window: Option<(Option<[f32; 2]>, [f32; 2])>,
}

/// The saved form of a dock: what a workspace stores.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    pub root: Node,
    #[serde(default)]
    pub floating: Vec<FloatingFrame>,
}

// Compared through JSON (the tree holds floats); used for change detection.
impl PartialEq for Layout {
    fn eq(&self, other: &Self) -> bool {
        serde_json::to_value(self).unwrap() == serde_json::to_value(other).unwrap()
    }
}

impl Layout {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap()
    }

    pub fn from_json(s: &str) -> Result<Layout, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// Every panel id in the layout, docked first, then floating.
    pub fn panel_ids(&self) -> Vec<PanelId> {
        fn walk(node: &Node, out: &mut Vec<PanelId>) {
            match node {
                Node::Frame(f) => out.extend(f.tabs.iter().cloned()),
                Node::Split { children, .. } => children.iter().for_each(|c| walk(c, out)),
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        for f in &self.floating {
            walk(&f.root, &mut out);
        }
        out
    }

    /// Every panel group: the main window's, then the floating windows'.
    pub fn frames(&self) -> Vec<&Frame> {
        let mut out = Vec::new();
        self.root.collect_frames(&mut out);
        for f in &self.floating {
            f.root.collect_frames(&mut out);
        }
        out
    }
}

/// Where a dragged tab will land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropZone {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

/// What a frame shows on a tab, supplied by the host every frame.
#[derive(Clone, Debug, Default)]
pub struct TabInfo {
    pub title: String,
    /// What screen readers and menus call the tab when the title alone is
    /// short (AE's Timeline tab shows only the comp name: "Comp 1" is
    /// "Timeline Comp 1"); `None`: the title.
    pub name: Option<String>,
    /// Label color swatch before the title (Effect Controls, comps, timelines).
    pub label: Option<Color32>,
    /// Lock toggle on viewer tabs; `None` hides it.
    pub locked: Option<bool>,
    /// Viewers (Composition, Layer, Footage, Timeline) always show the close button.
    pub viewer: bool,
    /// The close button always shows, as a viewer's; the panel does not take what the window
    /// becomes larger by.
    pub closes: bool,
    /// The hamburger offers a Close Other Panels submenu; tab context menus keep the group command.
    pub close_submenu: bool,
    /// The smallest content area (below the tabs) that shows the panel
    /// completely; the dock gives the panel at least this much when it fits.
    pub min_size: Vec2,
    /// In a stack, the panel is as tall as its contents (AE's Properties);
    /// the other expanded panels share what is left.
    pub fit_height: bool,
    /// Alone in its frame it has no tab: only an empty strip above it (Premiere's Tools and Audio
    /// Meters).
    pub bare: bool,
    /// Colors of the collaborators who have this panel's comp open (a
    /// shared project): dots in the tab's upper right corner.
    pub marks: Vec<Color32>,
}

impl TabInfo {
    pub fn new(title: impl Into<String>) -> Self {
        TabInfo {
            title: title.into(),
            ..Default::default()
        }
    }

    pub fn label(mut self, c: Color32) -> Self {
        self.label = Some(c);
        self
    }

    /// Shows `title` on the tab and keeps the current title as its name.
    pub fn shown_as(mut self, title: impl Into<String>) -> Self {
        let full = std::mem::replace(&mut self.title, title.into());
        self.name = Some(full);
        self
    }

    /// The tab's name for screen readers and menus.
    pub fn spoken(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.title)
    }

    pub fn close_submenu(mut self) -> Self {
        self.close_submenu = true;
        self
    }

    pub fn viewer(mut self) -> Self {
        self.viewer = true;
        self
    }

    pub fn closes(mut self) -> Self {
        self.closes = true;
        self
    }

    /// Whether there is always room for the close button.
    fn close_slot(&self) -> bool {
        self.viewer || self.closes || self.locked.is_some()
    }

    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = Some(locked);
        self
    }

    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }

    pub fn marks(mut self, colors: Vec<Color32>) -> Self {
        self.marks = colors;
        self
    }

    pub fn fit_height(mut self) -> Self {
        self.fit_height = true;
        self
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
}

/// An open document sharing its panel's contents and docking position.
pub struct DocumentTab {
    pub key: String,
    pub info: TabInfo,
    pub selected: bool,
}

#[derive(Clone, Copy)]
pub enum DocumentTabAction {
    Select,
    Close,
    /// Dragged along its row: it goes before the document that is at this place now
    /// (behind the last one: their number).
    Move(usize),
}

/// One entry in the visible strip. All documents of a panel share its frame index.
struct FrameTab {
    panel_index: usize,
    document: Option<String>,
    info: TabInfo,
    selected: bool,
}

impl FrameTab {
    fn append_panel(
        tabs: &mut Vec<Self>,
        index: usize,
        panel: &PanelId,
        host: &mut impl PanelHost,
    ) {
        let documents = host.document_tabs(panel);
        if documents.is_empty() {
            tabs.push(Self {
                panel_index: index,
                document: None,
                info: host.tab(panel),
                selected: true,
            });
        } else {
            tabs.extend(documents.into_iter().map(|doc| Self::document(index, doc)));
        }
    }

    fn document(index: usize, doc: DocumentTab) -> Self {
        Self {
            panel_index: index,
            document: Some(doc.key),
            selected: doc.selected,
            info: doc.info,
        }
    }

    fn title(&self) -> &str {
        if self.document.is_some() {
            &self.info.title
        } else {
            tr(&self.info.title)
        }
    }

    fn close_label(&self) -> &'static str {
        if self.document.is_some() {
            tr("Close")
        } else {
            tr("Close Panel")
        }
    }
}

/// Supplies panel titles and contents to the dock.
pub trait PanelHost {
    fn tab(&mut self, panel: &PanelId) -> TabInfo;

    fn document_tabs(&mut self, _panel: &PanelId) -> Vec<DocumentTab> {
        Vec::new()
    }

    fn document_tab_action(&mut self, _panel: &PanelId, _key: &str, _action: DocumentTabAction) {}

    /// Draw the panel contents. The `ui` is clipped to the panel.
    fn ui(&mut self, ui: &mut Ui, panel: &PanelId);

    /// Panel-specific items appended to the ☰ menu.
    fn menu(&mut self, ui: &mut Ui, panel: &PanelId) {
        let _ = (ui, panel);
    }

    /// Allows a panel with internal document tabs to supply its own related-tab commands.
    fn related_tabs_menu(&mut self, _ui: &mut Ui, _panel: &PanelId) -> bool {
        false
    }

    fn on_close(&mut self, panel: &PanelId) {
        let _ = panel;
    }

    fn set_locked(&mut self, panel: &PanelId, locked: bool) {
        let _ = (panel, locked);
    }
}

/// What is being dragged: a panel (its tab) or a whole group (its gripper).
#[derive(Clone, Debug, PartialEq)]
enum Dragged {
    Panel(PanelId),
    Group(FrameId),
}

#[derive(Clone, Debug)]
struct TabDrag {
    what: Dragged,
    from: FrameId,
    title: String,
    /// The document whose tab was taken hold of, with others of its panel beside it: along
    /// its row it changes its place among them, elsewhere its panel goes.
    document: Option<String>,
    /// The floating window that moves with the pointer: what is dragged is
    /// all it holds.
    window: Option<WindowDrag>,
    /// The window the drag started in (its pointer and keys).
    source: ViewportId,
}

#[derive(Clone, Copy, Debug)]
struct WindowDrag {
    window: u32,
    /// The pointer's offset from the window's corner.
    grab: Vec2,
    /// Where the window was (a cancelled drag puts it back).
    start: Option<[f32; 2]>,
}

/// A panel tree: the main window's or a floating window's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tree {
    Main,
    Floating(u32),
}

/// Where a dragged panel or group lands.
#[derive(Clone, Debug, PartialEq)]
enum Landing {
    /// Into a group (the center or the tab row; `index`: where among its
    /// tabs) or beside it (a side).
    Frame(FrameId, DropZone, Option<usize>),
    /// Along a whole edge of a window.
    Edge(Tree, DropZone),
    /// Into a new floating window with its corner here.
    Float(Pos2),
    /// A document of a panel to another place among those of the panel
    /// ([`DocumentTabAction::Move`]).
    Document(PanelId, String, usize),
}

/// A panel group drawn this frame, as a drop target.
#[derive(Clone, Copy, Debug)]
struct Target {
    frame: FrameId,
    tree: Tree,
    zones: FrameZones,
}

/// A floating window drawn this frame: its panel area and its layer.
#[derive(Clone, Copy, Debug)]
struct DrawnWindow {
    window: u32,
    area: Rect,
    layer: LayerId,
    /// Drawn inside the app window (else in its own OS window, with its own
    /// coordinates and layers).
    embedded: bool,
}

#[derive(Clone, Debug)]
enum Action {
    Focus(FrameId),
    Activate(FrameId, usize),
    Close(PanelId),
    CloseOthers(FrameId, usize),
    CloseFrame(FrameId),
    Undock(PanelId, Option<Pos2>),
    UndockFrame(FrameId),
    ToggleMaximize(FrameId),
    ToggleStacked(FrameId),
    ToggleSmallTabs(FrameId),
    ToggleSolo(FrameId),
    Collapse(FrameId, usize),
    StackHeight(FrameId, f32),
    Drop(Dragged, Landing),
    CloseWindow(u32),
}

/// Geometry constants measured from AE 2026.
mod geom {
    /// Above a panel without a tab.
    pub const BARE_TOP: f32 = 8.0;
    /// Left padding before the first tab element.
    pub const TAB_PAD: f32 = 12.0;
    /// Gap between two tabs (right pad of one + left pad of the next).
    pub const TAB_SPACING: f32 = 24.0;
    /// Element widths and the gap that follows each one.
    pub const CLOSE_W: f32 = 4.0;
    pub const CLOSE_GAP: f32 = 8.5;
    pub const SWATCH: f32 = 10.0;
    pub const SWATCH_GAP: f32 = 11.5;
    pub const LOCK_W: f32 = 7.5;
    pub const LOCK_GAP: f32 = 10.5;
    /// Gap between the title and the ☰ button.
    pub const MENU_GAP: f32 = 11.0;
    pub const MENU_W: f32 = 8.0;
    /// Text baseline below the frame top.
    pub const BASELINE: f32 = 16.5;
    /// Active-tab underline: top edge below the frame top.
    pub const UNDERLINE_Y: f32 = 23.0;
    /// Overflow chevron area at the right of the tab bar.
    pub const OVERFLOW_W: f32 = 24.0;
    /// Free room at the right of the tabs below which the » menu appears
    /// (AE 26: "Effect Controls Hello" in a 320 pt frame has none,
    /// "Effect Controls Red Solid 1" has it).
    pub const OVERFLOW_ROOM: f32 = 72.0;
    pub const STACK_SEP: f32 = 2.0;
    /// Right margin of the black separators in a stack.
    pub const STACK_SEP_MARGIN: f32 = 18.0;
    pub const MIN_FRAME: f32 = 40.0;
}

struct Splitter {
    path: Vec<usize>,
    index: usize,
    axis: Axis,
    rect: Rect,
    /// Lengths of all children along the axis, in points.
    lengths: Vec<f32>,
    /// A panel on each side (accessibility name: "Resize Panels · A / B").
    between: [Option<PanelId>; 2],
}

/// The active panel of the first frame under `node`.
fn first_tab(node: &Node) -> Option<PanelId> {
    match node {
        Node::Frame(f) => f.tabs.get(f.active).or(f.tabs.first()).cloned(),
        Node::Split { children, .. } => children.iter().find_map(first_tab),
    }
}

/// The dock widget and its transient interaction state.
pub struct Dock {
    pub layout: Layout,
    focused: Option<FrameId>,
    maximized: Option<FrameId>,
    drag: Option<TabDrag>,
    actions: Vec<Action>,
    next_id: u32,
    id: Id,
    /// Where closed panels were: AE puts a reopened panel back in its place.
    closed: std::collections::HashMap<PanelId, ClosedAt>,
    /// The frames drawn last and where the pointer was over the window: AE's
    /// ` maximizes the panel under the pointer.
    last_frames: Vec<(FrameId, Rect)>,
    pointer: Option<Pos2>,
    /// Floating windows to grow by this much at their next frame (a viewer's
    /// Zoom In and Resize).
    grow: Vec<(u32, Vec2)>,
    /// Native floating windows placed already (a saved place off every
    /// screen is moved once, when the window opens).
    placed: std::collections::HashSet<u32>,
    /// The panel groups drawn this frame (drop targets).
    targets: Vec<Target>,
    /// The floating windows drawn this frame.
    windows: Vec<DrawnWindow>,
    /// The main window's panel area this frame.
    area: Rect,
    /// The layer the main window's panels are drawn in.
    layer: LayerId,
    /// Dragging between OS windows (`native_drag`).
    native: native_drag::NativeDrag,
}

impl Dock {
    pub fn new(root: Node) -> Self {
        Self::from_layout(Layout {
            root,
            floating: Vec::new(),
        })
    }

    pub fn from_layout(mut layout: Layout) -> Self {
        let mut next = layout
            .floating
            .iter()
            .map(|f| f.root.max_id())
            .max()
            .unwrap_or(0)
            .max(layout.root.max_id());
        layout.root.assign_ids(&mut next);
        for f in &mut layout.floating {
            f.root.assign_ids(&mut next);
            f.root.normalize();
            next += 1;
            f.window = next;
        }
        layout.floating.retain(|f| !f.root.is_empty());
        layout.root.normalize();
        Dock {
            layout,
            focused: None,
            maximized: None,
            drag: None,
            actions: Vec::new(),
            next_id: next,
            id: Id::new("bae-dock"),
            closed: std::collections::HashMap::new(),
            last_frames: Vec::new(),
            pointer: None,
            grow: Vec::new(),
            placed: std::collections::HashSet::new(),
            targets: Vec::new(),
            windows: Vec::new(),
            area: Rect::NOTHING,
            layer: LayerId::background(),
            native: Default::default(),
        }
    }

    /// Grow (or shrink) the floating window that holds `panel` by `delta`
    /// points, so the panel gets that much more room (AE's Zoom In and
    /// Resize). A docked panel keeps its size: false.
    pub fn grow_floating(&mut self, panel: &PanelId, delta: Vec2) -> bool {
        let Some(window) = self
            .layout
            .floating
            .iter()
            .find(|f| f.root.frame_of(panel).is_some())
            .map(|f| f.window)
        else {
            return false;
        };
        self.grow.retain(|(w, _)| *w != window);
        self.grow.push((window, delta));
        true
    }

    /// Replace the layout (switching or resetting a workspace).
    pub fn set_layout(&mut self, layout: Layout) {
        let id = self.id;
        *self = Dock::from_layout(layout);
        self.id = id;
    }

    /// The active panel of the focused frame, used to route shortcuts.
    pub fn focused_panel(&self) -> Option<&PanelId> {
        self.frame(self.focused?)?.active_panel()
    }

    pub fn frame(&self, id: FrameId) -> Option<&Frame> {
        self.layout
            .root
            .find(id)
            .or_else(|| self.layout.floating.iter().find_map(|f| f.root.find(id)))
    }

    fn frame_mut(&mut self, id: FrameId) -> Option<&mut Frame> {
        if let Some(f) = self.layout.root.find_mut(id) {
            return Some(f);
        }
        self.layout
            .floating
            .iter_mut()
            .find_map(|f| f.root.find_mut(id))
    }

    pub fn frame_of(&self, panel: &PanelId) -> Option<FrameId> {
        self.layout.root.frame_of(panel).or_else(|| {
            self.layout
                .floating
                .iter()
                .find_map(|f| f.root.frame_of(panel))
        })
    }

    fn tree(&self, tree: Tree) -> Option<&Node> {
        match tree {
            Tree::Main => Some(&self.layout.root),
            Tree::Floating(w) => self
                .layout
                .floating
                .iter()
                .find(|f| f.window == w)
                .map(|f| &f.root),
        }
    }

    fn tree_mut(&mut self, tree: Tree) -> Option<&mut Node> {
        match tree {
            Tree::Main => Some(&mut self.layout.root),
            Tree::Floating(w) => self
                .layout
                .floating
                .iter_mut()
                .find(|f| f.window == w)
                .map(|f| &mut f.root),
        }
    }

    /// The tree a group is in.
    fn tree_of(&self, frame: FrameId) -> Option<Tree> {
        if self.layout.root.find(frame).is_some() {
            return Some(Tree::Main);
        }
        self.layout
            .floating
            .iter()
            .find(|f| f.root.find(frame).is_some())
            .map(|f| Tree::Floating(f.window))
    }

    fn new_frame_id(&mut self) -> FrameId {
        self.next_id += 1;
        FrameId(self.next_id)
    }

    /// Opens a floating window holding `root`.
    fn add_window(&mut self, root: Node, pos: Option<[f32; 2]>, size: [f32; 2]) {
        self.next_id += 1;
        self.layout.floating.push(FloatingFrame {
            root,
            pos,
            size,
            window: self.next_id,
        });
    }

    pub fn contains(&self, panel: &PanelId) -> bool {
        self.frame_of(panel).is_some()
    }

    pub fn frame_ids(&self) -> Vec<FrameId> {
        let mut out = Vec::new();
        self.layout.root.frames(&mut out);
        out
    }

    /// Focus the frame holding `panel` and make it the active tab.
    pub fn focus_panel(&mut self, panel: &PanelId) {
        if let Some(fid) = self.frame_of(panel) {
            if let Some(f) = self.frame_mut(fid)
                && let Some(i) = f.tabs.iter().position(|t| t == panel)
            {
                f.activate(i);
            }
            self.focused = Some(fid);
        }
    }

    /// Brings the focused frame's next (`step` 1) or previous (−1) panel to
    /// the front, wrapping around.
    pub fn cycle_tab(&mut self, step: isize) {
        let Some(fid) = self.focused else {
            return;
        };
        if let Some(f) = self.frame_mut(fid)
            && !f.tabs.is_empty()
        {
            let n = f.tabs.len() as isize;
            let i = (f.active as isize + step).rem_euclid(n) as usize;
            f.activate(i);
        }
    }

    /// Bring a panel to front, or add it to the focused frame if it is closed.
    pub fn open(&mut self, panel: PanelId) {
        self.open_near(panel, &[]);
    }

    /// Open `panel` in a floating window whose content is `size` points, the
    /// first time; a panel that is open or was before goes there
    /// ([`Self::open_near`]). AE opens an extension's panel so, at the size
    /// its manifest gives.
    pub fn open_floating(&mut self, panel: PanelId, size: Vec2) {
        if self.frame_of(&panel).is_some() || self.closed.contains_key(&panel) {
            self.open_near(panel, &[]);
            return;
        }
        let mut frame = Frame::new(&[]);
        frame.id = self.new_frame_id();
        frame.tabs = vec![panel];
        self.focused = Some(frame.id);
        self.add_window(
            Node::Frame(frame),
            None,
            [size.x, size.y + metrics::TAB_BAR_H],
        );
    }

    /// Open (or bring to front) `panel`. A closed panel goes back where it was
    /// (its frame, else a frame holding a tab that was beside it), else into
    /// the frame of the first of `near` that is open, else the focused frame.
    pub fn open_near(&mut self, panel: PanelId, near: &[PanelId]) {
        if self.frame_of(&panel).is_none() {
            let closed = self.closed.remove(&panel);
            let (frame, index) = match &closed {
                Some(c) => (
                    self.frame(c.frame)
                        .map(|f| f.id)
                        .or_else(|| c.beside.iter().find_map(|b| self.frame_of(b))),
                    Some(c.index),
                ),
                None => (None, None),
            };
            // Its floating window has closed since: a new one where that
            // was, at its size (AE 26.2.1).
            if frame.is_none()
                && let Some((pos, size)) = closed.and_then(|c| c.window)
            {
                let mut f = Frame::new(&[]);
                f.id = self.new_frame_id();
                f.tabs = vec![panel];
                self.focused = Some(f.id);
                self.add_window(Node::Frame(f), pos, size);
                return;
            }
            let frame = frame.or_else(|| near.iter().find_map(|n| self.layout.root.frame_of(n)));
            if let Some(f) = frame.and_then(|f| self.frame_mut(f)) {
                let i = index.unwrap_or(f.tabs.len()).min(f.tabs.len());
                f.tabs.insert(i, panel);
                f.activate(i);
                self.focused = Some(f.id);
                return;
            }
        }
        if let Some(fid) = self.frame_of(&panel) {
            if let Some(f) = self.frame_mut(fid)
                && let Some(i) = f.tabs.iter().position(|t| *t == panel)
            {
                f.activate(i);
            }
            self.focused = Some(fid);
            return;
        }
        let target = self
            .focused
            .filter(|f| self.layout.root.find(*f).is_some())
            .or_else(|| self.frame_ids().first().copied());
        match target.and_then(|t| self.layout.root.find_mut(t)) {
            Some(f) => {
                f.tabs.push(panel);
                f.activate(f.tabs.len() - 1);
            }
            None => {
                self.next_id += 1;
                let mut f = Frame::new(&[]);
                f.id = FrameId(self.next_id);
                f.tabs.push(panel);
                self.layout.root = Node::Frame(f);
            }
        }
    }

    /// Maximize `frame` to fill the dock, or restore it if it is already
    /// maximized. Default: the panel under the pointer, else the focused one
    /// (AE 26: ` maximizes or restores the panel under the pointer).
    pub fn toggle_maximize(&mut self, frame: Option<FrameId>) {
        if self.maximized.is_some() {
            self.maximized = None;
        } else {
            self.maximized = frame
                .or_else(|| self.frame_under_pointer())
                .or(self.focused);
        }
    }

    /// The frame under the pointer when it was last over the dock.
    fn frame_under_pointer(&self) -> Option<FrameId> {
        let p = self.pointer?;
        self.last_frames
            .iter()
            .find(|(_, r)| r.contains(p))
            .map(|(f, _)| *f)
    }

    pub fn close(&mut self, panel: &PanelId) {
        if let Some(f) = self.frame_of(panel).and_then(|f| self.frame(f)) {
            let window = self
                .layout
                .floating
                .iter()
                .find(|w| w.root.find(f.id).is_some())
                .map(|w| (w.pos, w.size));
            let closed = ClosedAt {
                frame: f.id,
                index: f.tabs.iter().position(|t| t == panel).unwrap_or(0),
                beside: f.tabs.iter().filter(|t| *t != panel).cloned().collect(),
                window,
            };
            self.closed.insert(panel.clone(), closed);
        }
        self.take_panel(panel);
        self.tidy();
    }

    /// Removes `panel` from whichever tree holds it, leaving empty groups in
    /// place (ids stay valid until [`Self::tidy`]).
    fn take_panel(&mut self, panel: &PanelId) -> Option<FrameId> {
        self.layout.root.take_panel(panel).or_else(|| {
            self.layout
                .floating
                .iter_mut()
                .find_map(|f| f.root.take_panel(panel))
        })
    }

    /// Takes a group out of its tree, leaving an empty group in its place.
    fn take_frame(&mut self, id: FrameId) -> Option<Frame> {
        let node = match self.layout.root.find_node_mut(id) {
            Some(node) => node,
            None => self
                .layout
                .floating
                .iter_mut()
                .find_map(|f| f.root.find_node_mut(id))?,
        };
        match std::mem::replace(node, Node::tabs(&[])) {
            Node::Frame(f) => Some(f),
            other => {
                *node = other;
                None
            }
        }
    }

    /// Drops empty groups and closes floating windows left empty.
    fn tidy(&mut self) {
        self.layout.root.normalize();
        for f in &mut self.layout.floating {
            f.root.normalize();
        }
        self.layout.floating.retain(|f| !f.root.is_empty());
    }

    /// Move a panel into another group (`Center`; `index`: where among its
    /// tabs, else last) or beside it (a side). The group may be in a
    /// floating window: it splits there as in the main window.
    pub fn move_panel(
        &mut self,
        panel: &PanelId,
        target: FrameId,
        zone: DropZone,
        index: Option<usize>,
    ) {
        let Some(source) = self.frame_of(panel) else {
            return;
        };
        let Some((source_len, at)) = self
            .frame(source)
            .map(|f| (f.tabs.len(), f.tabs.iter().position(|t| t == panel)))
        else {
            return;
        };
        if source == target && (zone == DropZone::Center && index.is_none() || source_len == 1) {
            return;
        }
        if self.frame(target).is_none() {
            return;
        }
        // Moving along its own tab row: the index counts the tab itself.
        let index = match (index, at) {
            (Some(i), Some(at)) if source == target && at < i => Some(i - 1),
            _ => index,
        };
        // Remove from the source without tidying, so `target` keeps its node.
        self.take_panel(panel);
        let mut frame = Frame::new(&[]);
        frame.tabs.push(panel.clone());
        self.place(frame, target, zone, index);
        self.tidy();
    }

    /// Move a whole group into another one (`Center`: its panels join the
    /// tabs at `index`) or beside it (a side), keeping its settings.
    pub fn move_group(
        &mut self,
        group: FrameId,
        target: FrameId,
        zone: DropZone,
        index: Option<usize>,
    ) {
        if group == target || self.frame(target).is_none() {
            return;
        }
        let Some(frame) = self.take_frame(group) else {
            return;
        };
        self.place(frame, target, zone, index);
        self.tidy();
    }

    /// Puts `frame` (taken out of its tree) into `target` or beside it.
    fn place(&mut self, mut frame: Frame, target: FrameId, zone: DropZone, index: Option<usize>) {
        if zone == DropZone::Center {
            if let Some(f) = self.frame_mut(target) {
                let i = index.unwrap_or(f.tabs.len()).min(f.tabs.len());
                let active = i + frame.active.min(frame.tabs.len().saturating_sub(1));
                for (k, panel) in frame.tabs.into_iter().enumerate() {
                    f.tabs.insert(i + k, panel);
                }
                f.activate(active);
                self.focused = Some(target);
            }
            return;
        }
        if frame.id.0 == 0 {
            frame.id = self.new_frame_id();
        }
        let new_id = frame.id;
        let node = match self.layout.root.find_node_mut(target) {
            Some(node) => node,
            None => match self
                .layout
                .floating
                .iter_mut()
                .find_map(|f| f.root.find_node_mut(target))
            {
                Some(node) => node,
                None => return,
            },
        };
        let old = std::mem::replace(node, Node::tabs(&[]));
        let new = Node::Frame(frame);
        let (axis, children) = match zone {
            DropZone::Left => (Axis::Row, vec![new, old]),
            DropZone::Right => (Axis::Row, vec![old, new]),
            DropZone::Top => (Axis::Column, vec![new, old]),
            _ => (Axis::Column, vec![old, new]),
        };
        *node = Node::Split {
            axis,
            children,
            sizes: vec![1.0, 1.0],
        };
        self.focused = Some(new_id);
    }

    /// Dock a panel or group along a whole edge of a window (AE: docking
    /// zones along the edges of a window).
    fn dock_at_edge(&mut self, what: &Dragged, tree: Tree, side: DropZone) {
        // The window's only group cannot dock beside itself.
        let alone = match (self.tree(tree), what) {
            (Some(Node::Frame(f)), Dragged::Group(g)) => f.id == *g,
            (Some(Node::Frame(f)), Dragged::Panel(p)) => f.tabs == [p.clone()],
            (None, _) => true,
            _ => false,
        };
        if alone || side == DropZone::Center {
            return;
        }
        let frame = match what {
            Dragged::Panel(p) => {
                if self.take_panel(p).is_none() {
                    return;
                }
                let mut f = Frame::new(&[]);
                f.tabs.push(p.clone());
                f
            }
            Dragged::Group(g) => match self.take_frame(*g) {
                Some(f) => f,
                None => return,
            },
        };
        let mut frame = frame;
        if frame.id.0 == 0 {
            frame.id = self.new_frame_id();
        }
        let new_id = frame.id;
        let Some(root) = self.tree_mut(tree) else {
            return;
        };
        let old = std::mem::replace(root, Node::tabs(&[]));
        let new = Node::Frame(frame);
        let share = ae::WINDOW_EDGE_SHARE;
        let (axis, children, sizes) = match side {
            DropZone::Left => (Axis::Row, vec![new, old], vec![share, 1.0 - share]),
            DropZone::Right => (Axis::Row, vec![old, new], vec![1.0 - share, share]),
            DropZone::Top => (Axis::Column, vec![new, old], vec![share, 1.0 - share]),
            _ => (Axis::Column, vec![old, new], vec![1.0 - share, share]),
        };
        *root = Node::Split {
            axis,
            children,
            sizes,
        };
        self.focused = Some(new_id);
        self.tidy();
    }

    /// Carries out a drop.
    fn drop_dragged(&mut self, what: Dragged, drop: Landing) {
        match (what, drop) {
            (Dragged::Panel(p), Landing::Frame(f, zone, index)) => {
                self.move_panel(&p, f, zone, index)
            }
            (Dragged::Group(g), Landing::Frame(f, zone, index)) => {
                self.move_group(g, f, zone, index)
            }
            (what, Landing::Edge(tree, side)) => self.dock_at_edge(&what, tree, side),
            (Dragged::Panel(p), Landing::Float(pos)) => self.undock(&[p], Some(pos)),
            (Dragged::Group(g), Landing::Float(pos)) => self.undock_frame(g, Some(pos)),
            // (The panel does that: [`Self::apply`].)
            (_, Landing::Document(..)) => {}
        }
    }

    /// Show the dock in the remaining space of `ui`, plus any floating windows.
    pub fn show(&mut self, ui: &mut Ui, host: &mut impl PanelHost) {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, color::APP_BG);
        self.area = rect;
        self.layer = ui.layer_id();
        self.targets.clear();
        self.windows.clear();

        let native = !ui.ctx().embed_viewports();
        if native {
            self.native_drag_begin(ui.ctx());
        }
        let frames = self.show_tree(ui, Tree::Main, rect, host);
        if native {
            let outer = ui.input(|i| i.viewport().outer_rect);
            self.native_window_drawn(Tree::Main, outer, false);
        } else {
            self.follow_pointer(ui);
        }
        self.floating_windows(ui, host);
        if native {
            self.native_drop_here(ui, Tree::Main, rect);
            self.native_drag_end(ui.ctx());
        } else {
            self.drag_and_drop(ui);
        }
        // ` (window.maximize_frame in the keymap) uses these.
        self.pointer = ui.input(|i| i.pointer.hover_pos());
        self.last_frames = frames;
        self.apply(host);
    }

    /// Lays out and draws a tree's groups in `rect`; returns their rects.
    fn show_tree(
        &mut self,
        ui: &mut Ui,
        tree: Tree,
        rect: Rect,
        host: &mut impl PanelHost,
    ) -> Vec<(FrameId, Rect)> {
        let Some(root) = self.tree(tree).cloned() else {
            return Vec::new();
        };
        let mut frames = Vec::new();
        let maximized = match tree {
            Tree::Main => self.maximized.filter(|m| root.find(*m).is_some()),
            Tree::Floating(_) => None,
        };
        if let Some(m) = maximized {
            frames.push((m, rect));
        } else {
            if tree == Tree::Main {
                self.maximized = None;
            }
            let mins = frame_mins(&root, host);
            let viewers = viewer_frames(&root, host);
            let mut splitters = Vec::new();
            let mut out = LayoutOut {
                mins: &mins,
                viewers: &viewers,
                frames: &mut frames,
                splitters: &mut splitters,
            };
            layout_node(&root, rect, &mut Vec::new(), &mut out);
            let names: Vec<String> = splitters
                .iter()
                .map(|s| {
                    let [a, b] = s.between.clone().map(|p| {
                        p.map(|p| tr(host.tab(&p).spoken()).to_owned())
                            .unwrap_or_default()
                    });
                    crate::a11y::context(&[tr("Resize Panels"), &format!("{a} / {b}")])
                })
                .collect();
            if self.drag_splitters(ui, tree, &splitters, &names)
                && let Some(root) = self.tree(tree).cloned()
            {
                frames.clear();
                splitters.clear();
                let mut out = LayoutOut {
                    mins: &mins,
                    viewers: &viewers,
                    frames: &mut frames,
                    splitters: &mut splitters,
                };
                layout_node(&root, rect, &mut Vec::new(), &mut out);
            }
        }

        for &(fid, frect) in &frames {
            if let Some(frame) = self.frame(fid).cloned() {
                self.frame_ui(ui, frect, &frame, host);
                let tab_row = if frame.stacked {
                    0.0
                } else if frame.small_tabs {
                    metrics::TAB_BAR_H - 4.0
                } else {
                    metrics::TAB_BAR_H
                };
                self.targets.push(Target {
                    frame: fid,
                    tree,
                    zones: FrameZones::new(frect, tab_row),
                });
            }
        }
        frames
    }

    fn drag_splitters(
        &mut self,
        ui: &Ui,
        tree: Tree,
        splitters: &[Splitter],
        names: &[String],
    ) -> bool {
        let mut changed = false;
        for (s, name) in splitters.iter().zip(names) {
            let id = self.id.with(("split", tree, &s.path, s.index));
            let resp = ui
                .interact(s.rect.expand(1.0), id, Sense::drag())
                .labeled(egui::WidgetType::ResizeHandle, name);
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(match s.axis {
                    Axis::Row => CursorIcon::ResizeHorizontal,
                    Axis::Column => CursorIcon::ResizeVertical,
                });
            }
            if !resp.dragged() {
                continue;
            }
            let delta = match s.axis {
                Axis::Row => resp.drag_delta().x,
                Axis::Column => resp.drag_delta().y,
            };
            if delta == 0.0 {
                continue;
            }
            let Some(Node::Split { sizes, .. }) = self
                .tree_mut(tree)
                .and_then(|root| root.at_path_mut(&s.path))
            else {
                continue;
            };
            let mut lengths = s.lengths.clone();
            let (a, b) = (s.index, s.index + 1);
            let pair = lengths[a] + lengths[b];
            let min = geom::MIN_FRAME.min(pair / 2.0);
            lengths[a] = (lengths[a] + delta).clamp(min, pair - min);
            lengths[b] = pair - lengths[a];
            *sizes = lengths;
            changed = true;
        }
        changed
    }

    fn frame_ui(&mut self, ui: &mut Ui, rect: Rect, frame: &Frame, host: &mut impl PanelHost) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, color::PANEL);

        // Not what lies over the panel: a menu opened in the Timeline reaches up over the
        // Project panel, and what is chosen in it is still for the Timeline.
        let here = ui.rect_contains_pointer(rect);
        let pressed_inside =
            here && ui.input(|i| i.pointer.any_pressed()) || crate::a11y::pressed_in(ui, rect);
        // Where something is dropped is where one goes on.
        let dropped = here
            && egui::DragAndDrop::has_any_payload(ui.ctx())
            && ui.input(|i| i.pointer.any_released());
        if (pressed_inside || dropped) && self.focused != Some(frame.id) {
            self.actions.push(Action::Focus(frame.id));
        }

        if frame.tabs.is_empty() {
            return;
        }
        if frame.stacked {
            self.stack_ui(ui, rect, frame, host);
        } else {
            let mut tabs = Vec::with_capacity(frame.tabs.len());
            for (i, panel) in frame.tabs.iter().enumerate() {
                FrameTab::append_panel(&mut tabs, i, panel, host);
            }
            let content = match &tabs[..] {
                [only] if only.info.bare => self.bare_top(ui, rect, frame, only, host),
                _ => self.tab_bar(ui, rect, frame, &tabs, host),
            };
            if let Some(panel) = frame.active_panel() {
                panel_contents(ui, content, panel, host);
            }
        }

        if self.focused == Some(frame.id) {
            ui.painter().rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, color::FOCUS),
                StrokeKind::Inside,
            );
        }
    }

    /// What a panel without a tab has above it ([`TabInfo::bare`]): an empty strip to drag it by, with
    /// the menu of its tab; returns the content rect below it.
    fn bare_top(
        &mut self,
        ui: &Ui,
        rect: Rect,
        frame: &Frame,
        tab: &FrameTab,
        host: &mut impl PanelHost,
    ) -> Rect {
        let (grip, content) = rect.split_top_bottom_at_y(rect.top() + geom::BARE_TOP);
        let id = self.id.with(("tab", &frame.tabs[tab.panel_index]));
        let resp = ui
            .interact(grip, id, Sense::click_and_drag())
            .labeled(egui::WidgetType::SelectableLabel, tab.info.spoken());
        if resp.drag_started() {
            let title = tab.info.title.clone();
            self.start_drag(ui, Dragged::Group(frame.id), frame.id, title);
        }
        self.panel_menu(&resp, frame, tab.panel_index, host, true);
        self.store_tab_rects(ui, frame.id, Vec::new());
        content
    }

    /// Draws the tab row; returns the content rect below it.
    fn tab_bar(
        &mut self,
        ui: &Ui,
        rect: Rect,
        frame: &Frame,
        tabs: &[FrameTab],
        host: &mut impl PanelHost,
    ) -> Rect {
        let compact = if frame.small_tabs { 4.0 } else { 0.0 };
        let bar = Rect::from_min_size(rect.min, vec2(rect.width(), metrics::TAB_BAR_H - compact));
        theme::bar_fill(ui.painter(), bar, color::PANEL);
        let font = theme::body();
        let baseline = bar.top() + geom::BASELINE - compact * 0.5;
        let mut tab_rects = Vec::new();
        // Those of documents: the panel's and their own index.
        let mut document_rects: Vec<(usize, usize, Rect)> = Vec::new();

        let active_index = tabs
            .iter()
            .position(|tab| tab.selected && (frame.stacked || tab.panel_index == frame.active))
            .unwrap_or(0);
        // AE starts the first tab 13 pt in, 3 pt less while another tab is
        // the active one, unless it keeps a × slot (viewers, lockable
        // panels): that stays put (AE 26).
        let slot = tabs.first().is_some_and(|t| t.info.close_slot());
        let mut x = bar.left()
            + if active_index == 0 || slot {
                13.0
            } else {
                10.0
            };
        let titles: Vec<f32> = tabs
            .iter()
            .map(|tab| {
                ui.painter()
                    .layout_no_wrap(tab.title().to_owned(), font.clone(), color::TEXT)
                    .size()
                    .x
            })
            .collect();
        let extras: Vec<f32> = tabs
            .iter()
            .map(|tab| {
                let info = &tab.info;
                let mut w = 0.0;
                // AE keeps a × slot only on viewers and lockable panels; the
                // others show their × in the padding on hover.
                if info.close_slot() {
                    w += geom::CLOSE_W + geom::CLOSE_GAP;
                }
                if info.label.is_some() {
                    w += geom::SWATCH + geom::SWATCH_GAP;
                }
                // AE shows the lock on the active tab only, but inactive tabs
                // keep its room (after the title) like the ☰'s: tabs do not
                // move when another one is activated (AE 26).
                if info.locked.is_some() {
                    w += geom::LOCK_W + geom::LOCK_GAP;
                }
                w + geom::MENU_GAP + geom::MENU_W
            })
            .collect();
        // AE shows the » menu only once the tabs come close to the right edge.
        let natural = titles.iter().zip(&extras).map(|(t, e)| t + e).sum::<f32>()
            + geom::TAB_SPACING * tabs.len().saturating_sub(1) as f32;
        let multi = tabs.len() > 1 && x + natural > bar.right() - geom::OVERFLOW_ROOM;
        let tabs_right = if multi {
            bar.right() - geom::OVERFLOW_W - 4.0
        } else {
            bar.right()
        };
        let fit = fit_tabs(&titles, &extras, active_index, tabs_right - x);
        let strip = bar.with_max_x(tabs_right);

        for (i, tab) in tabs.iter().enumerate() {
            let panel = &frame.tabs[tab.panel_index];
            let Some(title_w) = fit.titles[i] else {
                continue;
            };
            let info = &tab.info;
            let active = i == active_index;
            // AE: viewers and lockable panels (Effect Controls) keep their ×
            // on the active tab too.
            let pinned_close = info.close_slot();
            let close_slot = pinned_close;
            let galley = if title_w + 0.5 < titles[i] {
                // Shortened with an ellipsis; the full title is in the » menu.
                let mut job = egui::text::LayoutJob::simple_singleline(
                    tab.title().to_owned(),
                    font.clone(),
                    color::TEXT,
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: title_w,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                ui.painter().layout_job(job)
            } else {
                ui.painter()
                    .layout_no_wrap(tab.title().to_owned(), font.clone(), color::TEXT)
            };
            let w = galley.size().x + extras[i];
            let tab_rect = Rect::from_min_max(
                pos2(x - geom::TAB_PAD / 2.0, bar.top()),
                pos2((x + w + geom::TAB_PAD / 2.0).min(tabs_right), bar.bottom()),
            );
            tab_rects.push((tab.panel_index, tab_rect));
            if tab.document.is_some() {
                let before = tabs[..i]
                    .iter()
                    .filter(|t| t.panel_index == tab.panel_index);
                document_rects.push((tab.panel_index, before.count(), tab_rect));
            }
            let panel_id = self.id.with(("tab", panel));
            let tab_id = tab
                .document
                .as_ref()
                .map_or(panel_id, |key| panel_id.with(key));
            let resp = ui
                .interact(tab_rect, tab_id, Sense::click_and_drag())
                .labeled_toggle(egui::WidgetType::SelectableLabel, tr(info.spoken()), active);
            let hovered = resp.hovered();

            if frame.stacked && active && resp.clicked() {
                self.actions
                    .push(Action::Collapse(frame.id, tab.panel_index));
            } else if resp.clicked() || resp.secondary_clicked() {
                self.select_tab(frame, tab, host);
            }
            // Something dragged from a panel (an effect, project items) held
            // over a tab in the back brings that panel to the front (AE).
            let spring = tab_id.with("spring");
            if !active && egui::DragAndDrop::has_any_payload(ui.ctx()) && resp.contains_pointer() {
                let now = ui.input(|i| i.time);
                let since = ui
                    .ctx()
                    .data_mut(|d| *d.get_temp_mut_or_insert_with(spring, || now));
                if now - since >= SPRING_LOAD_SECS {
                    self.select_tab(frame, tab, host);
                } else {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs_f64(
                            SPRING_LOAD_SECS - (now - since),
                        ));
                }
            } else {
                ui.ctx().data_mut(|d| d.remove::<f64>(spring));
            }
            if resp.drag_started() {
                let others = tabs.iter().filter(|t| t.panel_index == tab.panel_index);
                let document = tab.document.clone().filter(|_| others.count() > 1);
                self.start_drag(
                    ui,
                    Dragged::Panel(panel.clone()),
                    frame.id,
                    info.title.clone(),
                    document,
                );
            }
            self.panel_menu(&resp, frame, tab.panel_index, host, true);

            let painter = ui.painter_at(strip);
            for (k, c) in info.marks.iter().enumerate() {
                let center = pos2(
                    tab_rect.right() - 4.0 - 6.0 * k as f32,
                    tab_rect.top() + 5.0,
                );
                painter.circle_filled(center, 2.5, *c);
            }
            let mid_y = bar.top() + 12.5 - compact * 0.5;
            let mut cx = x;
            // Close button: always on viewers, on hover (in the padding) for
            // the rest.
            let close_x = if close_slot {
                cx
            } else {
                x - geom::TAB_PAD + 3.0
            };
            if close_slot {
                cx += geom::CLOSE_W + geom::CLOSE_GAP;
            }
            let close_rect = Rect::from_center_size(pos2(close_x + 0.5, mid_y), Vec2::splat(10.0));
            let close_resp = ui
                .interact(
                    close_rect.intersect(strip),
                    tab_id.with("close"),
                    Sense::click(),
                )
                .labeled(
                    egui::WidgetType::Button,
                    &crate::a11y::context(&[tr(info.spoken()), tab.close_label()]),
                );
            if (active && pinned_close) || hovered || close_resp.hovered() {
                let c = if close_resp.hovered() {
                    color::TEXT_STRONG
                } else {
                    color::TAB_CLOSE
                };
                paint_close(&painter, close_rect.center(), c);
            }
            if close_resp.clicked() {
                if let Some(key) = &tab.document {
                    host.document_tab_action(panel, key, DocumentTabAction::Close);
                } else {
                    self.actions.push(Action::Close(panel.clone()));
                }
            }
            if let Some(label) = info.label {
                let r = Rect::from_min_size(pos2(cx, mid_y - 5.5), Vec2::splat(geom::SWATCH));
                painter.rect_filled(r, 0.0, label);
                cx += geom::SWATCH + geom::SWATCH_GAP;
            }
            if let Some(locked) = info.locked.filter(|_| active) {
                // AE's lock is 8 × 11 pt.
                let r = Rect::from_center_size(
                    pos2(cx + geom::LOCK_W / 2.0, mid_y - 0.5),
                    Vec2::splat(11.0),
                );
                let lr = ui
                    .interact(r.intersect(strip), tab_id.with("lock"), Sense::click())
                    .labeled_toggle(
                        egui::WidgetType::Checkbox,
                        &crate::a11y::context(&[tr(info.spoken()), tr("Lock")]),
                        locked,
                    );
                let icon = if locked { Icon::Lock } else { Icon::Unlock };
                let c = if lr.hovered() {
                    color::TEXT_STRONG
                } else {
                    color::TAB_INACTIVE
                };
                icons::paint(&painter, r, icon, c);
                if lr.clicked() {
                    host.set_locked(panel, !locked);
                }
                cx += geom::LOCK_W + geom::LOCK_GAP;
            }
            let text_x = cx;
            let tc = if active || hovered {
                color::TAB_ACTIVE
            } else {
                color::TAB_INACTIVE
            };
            let text_top = baseline - theme::baseline_offset(&galley);
            painter.galley_with_override_text_color(pos2(text_x, text_top), galley.clone(), tc);
            cx += galley.size().x;
            if active {
                cx += geom::MENU_GAP;
                let mr = Rect::from_min_size(pos2(cx, mid_y - 6.0), vec2(geom::MENU_W, 12.0));
                let menu_resp = ui
                    .interact(
                        mr.expand(3.0).intersect(strip),
                        tab_id.with("menu"),
                        Sense::click(),
                    )
                    .labeled(
                        egui::WidgetType::Button,
                        &crate::a11y::context(&[tr(info.spoken()), tr("Panel Menu")]),
                    );
                // AE's ☰ stays #b0b0b0 beside the brighter active title.
                let mc = if menu_resp.hovered() {
                    color::TEXT_STRONG
                } else {
                    color::TAB_INACTIVE
                };
                paint_menu(&painter, pos2(mr.left(), mid_y), mc);
                self.panel_menu(&menu_resp, frame, tab.panel_index, host, false);
                cx += geom::MENU_W;
                if tabs.len() > 1 {
                    // AE underlines the whole tab, from its × to its ☰.
                    let from = if close_slot {
                        close_x - 2.0
                    } else {
                        text_x - 1.0
                    };
                    let ul = Rect::from_min_max(
                        pos2(from, bar.top() + geom::UNDERLINE_Y - compact),
                        pos2(cx - 1.0, bar.top() + geom::UNDERLINE_Y - compact + 1.0),
                    );
                    painter.rect_filled(ul, 0.5, color::TAB_ACTIVE);
                }
            }
            x += w + fit.spacing;
        }

        // The free part of the tab row is the group gripper (AE: drag it to
        // move the whole group, double-click it to maximize the group).
        let tabs_end = tab_rects
            .iter()
            .map(|(_, r)| r.right())
            .fold(bar.left(), f32::max);
        let grip = Rect::from_min_max(pos2(tabs_end, bar.top()), pos2(tabs_right, bar.bottom()));
        if grip.width() >= 1.0
            && let Some(tab) = tabs.get(active_index)
        {
            let name = crate::a11y::context(&[tr(tab.info.spoken()), tr("Panel Group")]);
            let resp = ui
                .interact(
                    grip,
                    self.id.with(("grip", frame.id)),
                    Sense::click_and_drag(),
                )
                .labeled(egui::WidgetType::Other, &name);
            if resp.drag_started() {
                self.start_drag(
                    ui,
                    Dragged::Group(frame.id),
                    frame.id,
                    tab.info.title.clone(),
                    None,
                );
            } else if crate::clicks::double_clicked(&resp) {
                self.actions.push(Action::ToggleMaximize(frame.id));
            }
        }
        if multi {
            self.overflow_menu(ui, bar, frame, tabs, active_index, host);
        }
        self.store_tab_rects(ui, frame.id, tab_rects);
        ui.data_mut(|d| d.insert_temp(self.id.with(("documentrects", frame.id)), document_rects));

        Rect::from_min_max(pos2(rect.left(), bar.bottom()), rect.max)
    }

    fn select_tab(&mut self, frame: &Frame, tab: &FrameTab, host: &mut impl PanelHost) {
        if let Some(key) = &tab.document {
            host.document_tab_action(&frame.tabs[tab.panel_index], key, DocumentTabAction::Select);
        }
        self.actions
            .push(Action::Activate(frame.id, tab.panel_index));
        self.actions.push(Action::Focus(frame.id));
    }

    fn overflow_menu(
        &mut self,
        ui: &Ui,
        bar: Rect,
        frame: &Frame,
        tabs: &[FrameTab],
        active_index: usize,
        host: &mut impl PanelHost,
    ) {
        let p = ui.painter();
        let sep_x = bar.right() - geom::OVERFLOW_W;
        p.vline(
            sep_x,
            (bar.top() + 6.0)..=(bar.top() + 21.0),
            Stroke::new(1.0, color::TAB_SEPARATOR),
        );
        let r = Rect::from_center_size(
            pos2(bar.right() - 11.5, bar.top() + 12.5),
            Vec2::splat(14.0),
        );
        let resp = ui
            .interact(
                r,
                self.id.with(("overflow", frame.id, tabs[0].panel_index)),
                Sense::click(),
            )
            .labeled(
                egui::WidgetType::Button,
                &crate::a11y::context(&[tr(tabs[0].info.spoken()), tr("More Panels")]),
            );
        let c = if resp.hovered() {
            color::TEXT_STRONG
        } else {
            color::TAB_INACTIVE
        };
        icons::paint(p, r, Icon::ChevronDoubleRight, c);
        egui::Popup::menu(&resp).show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    for (i, tab) in tabs.iter().enumerate() {
                        if ui
                            .selectable_label(i == active_index, tab.title())
                            .clicked()
                        {
                            self.select_tab(frame, tab, host);
                            ui.close();
                        }
                    }
                });
        });
    }

    fn store_tab_rects(&self, ui: &Ui, frame: FrameId, rects: Vec<(usize, Rect)>) {
        ui.data_mut(|d| d.insert_temp(self.id.with(("tabrects", frame)), rects));
    }

    /// Tab hit rects from the last pass, used to pick the insertion index on drop.
    fn tab_rects(&self, ctx: &egui::Context, frame: FrameId) -> Vec<(usize, Rect)> {
        ctx.data(|d| d.get_temp(self.id.with(("tabrects", frame))))
            .unwrap_or_default()
    }

    /// The ☰ panel menu: on click of `resp`, or on right click when `context`.
    fn panel_menu(
        &mut self,
        resp: &Response,
        frame: &Frame,
        index: usize,
        host: &mut impl PanelHost,
        context: bool,
    ) {
        let popup = if context {
            egui::Popup::context_menu(resp)
        } else {
            egui::Popup::menu(resp)
        };
        let fid = frame.id;
        let panel = frame.tabs[index].clone();
        let maximized = self.maximized == Some(fid);
        let mut actions = Vec::new();
        popup.show(|ui| {
            ui.set_min_width(190.0);
            if ui.button(tr("Close Panel")).clicked() {
                actions.push(Action::Close(panel.clone()));
            }
            if ui.button(tr("Undock Panel")).clicked() {
                actions.push(Action::Undock(panel.clone(), None));
            }
            let group_button = |ui: &mut Ui| frame.close_others_button(ui).clicked();
            if !context && host.tab(&panel).close_submenu {
                crate::widgets::menu_button(ui, tr("Close Other Panels"), |ui| {
                    if group_button(ui) {
                        actions.push(Action::CloseOthers(fid, index));
                    }
                    if !host.related_tabs_menu(ui, &panel) {
                        let similar: Vec<_> = self
                            .layout
                            .panel_ids()
                            .into_iter()
                            .filter(|id| id != &panel && id.kind() == panel.kind())
                            .collect();
                        if ui
                            .add_enabled(
                                !similar.is_empty(),
                                egui::Button::new(tr("Close Other Similar Panels")),
                            )
                            .clicked()
                        {
                            actions.extend(similar.into_iter().map(Action::Close));
                        }
                    }
                });
            } else if group_button(ui) {
                actions.push(Action::CloseOthers(fid, index));
            }
            crate::widgets::menu_button(ui, tr("Panel Group Settings"), |ui| {
                ui.set_min_width(170.0);
                if ui.button(tr("Close Panel Group")).clicked() {
                    actions.push(Action::CloseFrame(fid));
                }
                if ui.button(tr("Undock Panel Group")).clicked() {
                    actions.push(Action::UndockFrame(fid));
                }
                let max_label = if maximized {
                    "Restore Panel Group Size"
                } else {
                    "Maximize Panel Group"
                };
                if ui.button(tr(max_label)).clicked() {
                    actions.push(Action::ToggleMaximize(fid));
                }
                ui.separator();
                if check_item(ui, frame.stacked, tr("Stacked Panel Group")).clicked() {
                    actions.push(Action::ToggleStacked(fid));
                }
                if ui
                    .add_enabled_ui(frame.stacked, |ui| {
                        check_item(
                            ui,
                            frame.expanded_panels.is_none(),
                            tr("Solo Panels in Stack"),
                        )
                        .clicked()
                    })
                    .inner
                {
                    actions.push(Action::ToggleSolo(fid));
                }
                if check_item(ui, frame.small_tabs, tr("Small Tabs")).clicked() {
                    actions.push(Action::ToggleSmallTabs(fid));
                }
            });
            // Measure the panel-specific section first. Empty menus (e.g. Align and
            // Properties) end at Panel Group Settings without a trailing divider.
            let mut bounds = ui.available_rect_before_wrap();
            bounds.min.y += ui.spacing().item_spacing.y + 6.0;
            let mut section = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
            host.menu(&mut section, &panel);
            if section.min_rect().height() > 0.0 {
                ui.separator();
                ui.advance_cursor_after_rect(section.min_rect());
            }
        });
        self.actions.extend(actions);
    }

    fn stack_ui(&mut self, ui: &mut Ui, rect: Rect, frame: &Frame, host: &mut impl PanelHost) {
        let n = frame.tabs.len();
        let expanded = (0..n).filter(|i| frame.expanded(*i)).count();
        let compact = if frame.small_tabs { 4.0 } else { 0.0 };
        let closed_h = metrics::STACK_HEADER_H - compact;
        let open_h = metrics::TAB_BAR_H - compact;
        let headers_h =
            n as f32 * (closed_h + geom::STACK_SEP) + (open_h - closed_h) * expanded as f32;
        let free = (rect.height() - headers_h).max(0.0);
        // Panels that fit their contents take what they used last frame; the
        // other expanded panels share the rest (AE: Properties, then Effects &
        // Presets down to the bottom).
        let fits: Vec<Option<f32>> = (0..n)
            .map(|i| {
                (frame.expanded(i) && host.tab(&frame.tabs[i]).fit_height)
                    .then(|| fitted_height(ui.ctx(), self.id, &frame.tabs[i]).unwrap_or(0.0))
            })
            .collect();
        let flexible = expanded - fits.iter().flatten().count();
        let reserve = if flexible > 0 {
            120.0 * flexible as f32
        } else {
            0.0
        };
        let fit_room = (free - reserve).max(free * 0.5);
        let fit_total: f32 = fits.iter().flatten().sum();
        let fit_scale = if fit_total > fit_room {
            fit_room / fit_total
        } else {
            1.0
        };
        let fit_used: f32 = fits.iter().flatten().map(|h| h * fit_scale).sum();
        let share = (free - fit_used).max(0.0) / flexible.max(1) as f32;
        let content_h = frame.stack_height.map_or(share, |h| h.min(share));
        let sep_stroke_rect = |y: f32| {
            Rect::from_min_max(
                pos2(rect.left(), y),
                pos2(rect.right() - geom::STACK_SEP_MARGIN, y + geom::STACK_SEP),
            )
        };
        let mut y = rect.top();
        for (i, panel) in frame.tabs.iter().enumerate() {
            let info = host.tab(panel);
            let is_open = frame.expanded(i);
            let h = if is_open { open_h } else { closed_h };
            let header = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), h));
            let id = self.id.with(("tab", panel));
            self.stack_header(ui, header, frame, i, &info, host);
            y += h;
            if is_open {
                let own_h = fits[i].map_or(content_h, |h| (h * fit_scale).floor());
                let content = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), own_h));
                if fits[i].is_some() {
                    // Measure the contents with all the room they could get,
                    // then show the part that fits.
                    let measure =
                        Rect::from_min_size(content.min, vec2(rect.width(), free.max(1.0)));
                    let used = panel_contents_clipped(ui, measure, content, panel, host);
                    if (used - fits[i].unwrap_or(0.0)).abs() > 0.5 {
                        set_fitted_height(ui.ctx(), self.id, panel, used);
                        ui.ctx().request_repaint();
                    }
                } else {
                    panel_contents(ui, content, panel, host);
                }
                let content_h = own_h;
                y += content_h;
                // Drag the line under an expanded panel to change its height.
                let handle = sep_stroke_rect(y).expand2(vec2(0.0, 2.0));
                let hr = ui
                    .interact(handle, id.with("stack-resize"), Sense::drag())
                    .labeled(
                        egui::WidgetType::ResizeHandle,
                        &crate::a11y::context(&[tr("Resize Panels"), tr(info.spoken())]),
                    );
                if hr.hovered() || hr.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                }
                if hr.dragged() {
                    let h = (content_h + hr.drag_delta().y).clamp(20.0_f32.min(share), share);
                    self.actions.push(Action::StackHeight(frame.id, h));
                }
                ui.painter()
                    .rect_filled(sep_stroke_rect(y), 0.0, color::APP_BG);
                y += geom::STACK_SEP / 2.0;
            } else {
                ui.painter()
                    .rect_filled(sep_stroke_rect(y), 0.0, color::APP_BG);
                y += geom::STACK_SEP;
            }
        }
    }

    fn stack_header(
        &mut self,
        ui: &Ui,
        header: Rect,
        frame: &Frame,
        i: usize,
        info: &TabInfo,
        host: &mut impl PanelHost,
    ) {
        let panel = &frame.tabs[i];
        let is_open = frame.expanded(i);
        if is_open {
            let documents = host.document_tabs(panel);
            if !documents.is_empty() {
                let tabs: Vec<_> = documents
                    .into_iter()
                    .map(|doc| FrameTab::document(i, doc))
                    .collect();
                self.tab_bar(ui, header, frame, &tabs, host);
                return;
            }
        }
        let id = self.id.with(("tab", panel));
        let y = header.top();
        let compact = if frame.small_tabs { 4.0 } else { 0.0 };
        let resp = ui
            .interact(header, id, Sense::click_and_drag())
            .labeled_toggle(
                egui::WidgetType::CollapsingHeader,
                tr(info.spoken()),
                is_open,
            );
        if resp.clicked() {
            if is_open {
                self.actions.push(Action::Collapse(frame.id, i));
            } else {
                self.actions.push(Action::Activate(frame.id, i));
            }
            self.actions.push(Action::Focus(frame.id));
        }
        if resp.drag_started() {
            self.start_drag(
                ui,
                Dragged::Panel(panel.clone()),
                frame.id,
                info.title.clone(),
                None,
            );
        }
        self.panel_menu(&resp, frame, i, host, true);
        let painter = ui.painter_at(header);
        theme::bar_fill(&painter, header, color::PANEL);
        let tc = if is_open || resp.hovered() {
            color::TAB_ACTIVE
        } else {
            color::TAB_INACTIVE
        };
        let baseline_off = if is_open { geom::BASELINE } else { 18.0 } - compact * 0.5;
        let galley = painter.layout_no_wrap(tr(&info.title).to_owned(), theme::body(), tc);
        let top = y + baseline_off - theme::baseline_offset(&galley);
        let mut title_x = header.left() + 13.0;
        if let Some(label) = info.label {
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(title_x + geom::SWATCH / 2.0, header.center().y),
                    Vec2::splat(geom::SWATCH),
                ),
                0.0,
                label,
            );
            title_x += geom::SWATCH + geom::SWATCH_GAP;
        }
        painter.galley(pos2(title_x, top), galley, tc);
        if is_open {
            let mr = Rect::from_center_size(
                pos2(
                    header.right() - geom::STACK_SEP_MARGIN - 9.0,
                    y + 12.5 - compact * 0.5,
                ),
                Vec2::splat(16.0),
            );
            let menu_resp = ui.interact(mr, id.with("menu"), Sense::click()).labeled(
                egui::WidgetType::Button,
                &crate::a11y::context(&[tr(info.spoken()), tr("Panel Menu")]),
            );
            // AE's ☰ stays #b0b0b0 beside the brighter active title.
            let mc = if menu_resp.hovered() {
                color::TEXT_STRONG
            } else {
                color::TAB_INACTIVE
            };
            paint_menu(
                &painter,
                pos2(mr.center().x - geom::MENU_W / 2.0, mr.center().y),
                mc,
            );
            self.panel_menu(&menu_resp, frame, i, host, false);
        }
    }

    /// Starts dragging a panel or a group of `from`. When that is all its
    /// floating window holds, the window itself moves with the pointer.
    fn start_drag(
        &mut self,
        ui: &Ui,
        what: Dragged,
        from: FrameId,
        title: String,
        document: Option<String>,
    ) {
        let ctx = ui.ctx();
        let embedded = ctx.embed_viewports();
        let window = match self.tree_of(from) {
            Some(Tree::Floating(w)) if document.is_none() => {
                let fl = self.layout.floating.iter().find(|f| f.window == w);
                let whole = fl.is_some_and(|fl| match (&fl.root, &what) {
                    (Node::Frame(f), Dragged::Group(_)) => f.id == from,
                    (Node::Frame(f), Dragged::Panel(_)) => f.id == from && f.tabs.len() == 1,
                    _ => false,
                });
                whole.then(|| {
                    let start = fl.and_then(|f| f.pos);
                    let corner = start.map(Pos2::from).unwrap_or_else(|| {
                        ctx.memory(|m| m.area_rect(self.window_id(w)))
                            .map_or(Pos2::ZERO, |r| r.min)
                    });
                    let mut origin = ctx.input(|i| i.pointer.press_origin()).unwrap_or(corner);
                    // An OS window's place is on the screen.
                    if !embedded {
                        origin += ctx
                            .input(|i| i.viewport().inner_rect)
                            .map_or(Vec2::ZERO, |r| r.min.to_vec2());
                    }
                    WindowDrag {
                        window: w,
                        grab: origin - corner,
                        start,
                    }
                })
            }
            _ => None,
        };
        self.drag = Some(TabDrag {
            what,
            from,
            title,
            document,
            window,
            source: ctx.viewport_id(),
        });
    }

    /// A floating window being dragged follows the pointer.
    fn follow_pointer(&mut self, ui: &Ui) {
        let Some(TabDrag {
            window: Some(w), ..
        }) = self.drag
        else {
            return;
        };
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let corner = p - w.grab;
        if let Some(f) = self
            .layout
            .floating
            .iter_mut()
            .find(|f| f.window == w.window)
        {
            f.pos = Some([corner.x, corner.y]);
        }
    }

    /// Stops a drag without dropping: a moved window goes back.
    fn cancel_drag(&mut self) {
        if let Some(TabDrag {
            window: Some(w), ..
        }) = self.drag.take()
            && let Some(f) = self
                .layout
                .floating
                .iter_mut()
                .find(|f| f.window == w.window)
        {
            f.pos = w.start;
        }
    }

    fn drag_and_drop(&mut self, ui: &Ui) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let ctx = ui.ctx().clone();
        // Floating panels in OS windows: `native_drag`.
        if !ctx.embed_viewports() {
            return;
        }
        let (pos, released, down, command, escape) = ctx.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.modifiers.command,
                i.key_pressed(Key::Escape),
            )
        });
        if escape && ae::ESC_CANCELS {
            self.cancel_drag();
            return;
        }
        let Some(pos) = pos else {
            return;
        };
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        // Command / Ctrl: what is dragged leaves its place at once and
        // follows the pointer as a floating window; let go of the key, and the
        // zones dock it again (AE 26.2.1).
        if command && drag.window.is_none() && !released {
            self.float_now(&drag, pos);
            return;
        }

        let drop = self.drop_at(&ctx, &drag, pos, command);
        // The zones show on top of the window they are in, under the windows
        // above it.
        let painter = |tree: Tree| {
            let layer = match tree {
                Tree::Main => Some(self.layer),
                Tree::Floating(w) => self.windows.iter().find(|d| d.window == w).map(|d| d.layer),
            };
            ctx.layer_painter(layer.unwrap_or(LayerId::new(Order::Foreground, self.id.with("dnd"))))
        };
        match drop.as_ref() {
            Some((_, Paint::Zones(zones, hit, marker, tree))) => {
                zones.paint(&painter(*tree), *hit, *marker)
            }
            Some((_, Paint::Edge(area, side, tree))) => {
                zones::paint_window_edge(&painter(*tree), *area, *side)
            }
            _ => {}
        }
        if drag.window.is_none() && ae::GHOST_LABEL {
            // The dragged panel's name follows the pointer.
            let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, self.id.with("dnd")));
            let galley = painter.layout_no_wrap(
                tr(&drag.title).to_owned(),
                theme::body(),
                color::TAB_ACTIVE,
            );
            let ghost = Rect::from_min_size(pos + vec2(10.0, 8.0), galley.size() + vec2(16.0, 8.0));
            painter.rect_filled(ghost, 3.0, color::BUTTON_ON);
            painter.galley(ghost.min + vec2(8.0, 4.0), galley, color::TAB_ACTIVE);
        }

        if released || !down {
            self.drag = None;
            // Released away from the drop zones: a floating window being
            // dragged stays where it was let go; anything else stays put.
            if let Some((drop, _)) = drop {
                self.actions.push(Action::Drop(drag.what, drop));
            }
        }
    }

    /// Where a release at `pos` would put what is dragged, and what shows it.
    fn drop_at(
        &self,
        ctx: &egui::Context,
        drag: &TabDrag,
        pos: Pos2,
        command: bool,
    ) -> Option<(Landing, Paint)> {
        // Command / Ctrl held, or out of the app window: a new floating window
        // (Adobe help). A window of its own just moves.
        let outside = !ctx.content_rect().contains(pos);
        if command || outside {
            if drag.window.is_some() {
                return None;
            }
            // Native windows are placed on the screen.
            let origin = if ctx.embed_viewports() {
                Vec2::ZERO
            } else {
                ctx.input(|i| i.viewport().inner_rect)
                    .map_or(Vec2::ZERO, |r| r.min.to_vec2())
            };
            return Some((
                Landing::Float(pos + origin - Vec2::from(ae::FLOAT_GRAB)),
                Paint::Nothing,
            ));
        }
        // The topmost window under the pointer: a floating window (not the
        // one being dragged: it lets the pointer through), else the main one.
        let tree = ctx
            .layer_id_at(pos)
            .and_then(|layer| self.windows.iter().find(|d| d.embedded && d.layer == layer))
            .map_or(Tree::Main, |d| Tree::Floating(d.window));
        let area = match tree {
            Tree::Main => self.area,
            Tree::Floating(w) => self.windows.iter().find(|d| d.window == w)?.area,
        };
        self.drop_in(ctx, drag, tree, area, pos)
    }

    /// Where a release at `pos` (in its window's points) over `tree`'s panel
    /// `area` would put what is dragged.
    fn drop_in(
        &self,
        ctx: &egui::Context,
        drag: &TabDrag,
        tree: Tree,
        area: Rect,
        pos: Pos2,
    ) -> Option<(Landing, Paint)> {
        if !area.contains(pos) {
            return None;
        }
        let hit = self
            .targets
            .iter()
            .filter(|t| t.tree == tree)
            .find_map(|t| t.zones.hit(pos).map(|h| (*t, h)));
        // Tab rows first: they line the top of a window.
        if let Some((target, Hit::Tabs)) = hit {
            return self.frame_drop(ctx, drag, target, Hit::Tabs, pos);
        }
        if let Some(side) = zones::window_edge(area, pos)
            && !self.alone_in(&drag.what, tree)
        {
            return Some((Landing::Edge(tree, side), Paint::Edge(area, side, tree)));
        }
        let (target, hit) = hit?;
        self.frame_drop(ctx, drag, target, hit, pos)
    }

    fn frame_drop(
        &self,
        ctx: &egui::Context,
        drag: &TabDrag,
        target: Target,
        hit: Hit,
        pos: Pos2,
    ) -> Option<(Landing, Paint)> {
        let frame = self.frame(target.frame)?;
        if hit == Hit::Tabs
            && let Some(drop) = self.document_drop(ctx, drag, target, pos)
        {
            return Some(drop);
        }
        // Nothing would change: a group onto itself, the only panel of a
        // group onto that group.
        match &drag.what {
            Dragged::Group(g) if *g == target.frame => return None,
            Dragged::Panel(_) if drag.from == target.frame && frame.tabs.len() == 1 => {
                return None;
            }
            _ => {}
        }
        match hit {
            Hit::Tabs => {
                let rects = self.tab_rects(ctx, target.frame);
                let own_row = matches!(drag.what, Dragged::Panel(_)) && drag.from == target.frame;
                let (index, marker) = zones::insertion(&rects, pos.x, frame.tabs.len(), own_row);
                Some((
                    Landing::Frame(target.frame, DropZone::Center, Some(index)),
                    Paint::Zones(target.zones, hit, marker, target.tree),
                ))
            }
            Hit::Zone(zone) => Some((
                Landing::Frame(target.frame, zone, None),
                Paint::Zones(target.zones, hit, None, target.tree),
            )),
        }
    }

    /// The place among the documents of its panel for a document's tab held over its own row:
    /// before the one under the pointer, last on the tab that follows them or on the free
    /// part. Farther on are the tabs of other panels.
    fn document_drop(
        &self,
        ctx: &egui::Context,
        drag: &TabDrag,
        target: Target,
        pos: Pos2,
    ) -> Option<(Landing, Paint)> {
        let (Some(key), Dragged::Panel(panel)) = (&drag.document, &drag.what) else {
            return None;
        };
        let frame = self.frame(target.frame)?;
        if drag.from != target.frame {
            return None;
        }
        let own = frame.tabs.iter().position(|p| p == panel)?;
        let all: Vec<(usize, usize, Rect)> = ctx
            .data(|d| d.get_temp(self.id.with(("documentrects", target.frame))))
            .unwrap_or_default();
        let rects: Vec<(usize, Rect)> = all
            .into_iter()
            .filter(|(panel, ..)| *panel == own)
            .map(|(_, document, rect)| (document, rect))
            .collect();
        let (first, last) = (rects.first()?, rects.last()?);
        let next = self.tab_rects(ctx, target.frame);
        let next = next.iter().find(|(panel, _)| *panel == own + 1);
        if own > 0 && pos.x < first.1.left() || next.is_some_and(|(_, r)| pos.x > r.right()) {
            return None;
        }
        let (to, marker) = zones::insertion(&rects, pos.x, last.0 + 1, true);
        Some((
            Landing::Document(panel.clone(), key.clone(), to),
            Paint::Zones(target.zones, Hit::Tabs, marker, target.tree),
        ))
    }

    /// Turns the drag into one of a new floating window holding what is
    /// dragged, its corner by the pointer.
    fn float_now(&mut self, drag: &TabDrag, pos: Pos2) {
        let grab = Vec2::from(ae::FLOAT_GRAB);
        let corner = pos - grab;
        let windows = self.layout.floating.len();
        match &drag.what {
            Dragged::Panel(p) => self.undock(std::slice::from_ref(p), Some(corner)),
            Dragged::Group(g) => self.undock_frame(*g, Some(corner)),
        }
        let Some(fl) = self
            .layout
            .floating
            .last()
            .filter(|_| self.layout.floating.len() > windows)
        else {
            return;
        };
        let (window, from) = match &fl.root {
            Node::Frame(f) => (fl.window, f.id),
            _ => return,
        };
        self.drag = Some(TabDrag {
            from,
            window: Some(WindowDrag {
                window,
                grab,
                start: Some([corner.x, corner.y]),
            }),
            ..drag.clone()
        });
    }

    /// Whether `what` is all a tree holds (it cannot dock beside itself).
    fn alone_in(&self, what: &Dragged, tree: Tree) -> bool {
        match (self.tree(tree), what) {
            (Some(Node::Frame(f)), Dragged::Group(g)) => f.id == *g,
            (Some(Node::Frame(f)), Dragged::Panel(p)) => f.tabs.len() == 1 && f.tabs[0] == *p,
            (Some(_), _) => false,
            (None, _) => true,
        }
    }

    /// The panel-area size a new floating window gets for `what`.
    fn float_size(&self, what: &Dragged) -> Vec2 {
        match what {
            Dragged::Group(g) => self
                .targets
                .iter()
                .find(|t| t.frame == *g)
                .map_or(FLOATING_SIZE, |t| t.zones.frame.size()),
            Dragged::Panel(_) => FLOATING_SIZE,
        }
    }

    fn window_id(&self, window: u32) -> Id {
        self.id.with(("float", window))
    }

    fn viewport_id(&self, window: u32) -> ViewportId {
        ViewportId::from_hash_of(self.window_id(window))
    }

    fn floating_windows(&mut self, ui: &Ui, host: &mut impl PanelHost) {
        let ctx = ui.ctx().clone();
        let windows: Vec<u32> = self.layout.floating.iter().map(|f| f.window).collect();
        for (n, window) in windows.into_iter().enumerate() {
            if ctx.embed_viewports() {
                self.embedded_window(&ctx, n, window, host);
            } else {
                self.native_window(&ctx, n, window, host);
            }
        }
    }

    /// A floating window drawn inside the app window (the app draws its
    /// floating panels so): a title bar to move it and close it, and its
    /// panel groups below.
    fn embedded_window(
        &mut self,
        ctx: &egui::Context,
        n: usize,
        window: u32,
        host: &mut impl PanelHost,
    ) {
        let Some(fl) = self.layout.floating.iter().find(|f| f.window == window) else {
            return;
        };
        let title_h = metrics::FLOATING_TITLE_H;
        let size = vec2(fl.size[0], fl.size[1] + title_h);
        let area_id = self.window_id(window);
        let screen = ctx.content_rect();
        let pos = fl.pos.map(Pos2::from).unwrap_or_else(|| {
            // New windows cascade from the middle of the app window.
            (screen.center() - size / 2.0 + Vec2::splat(24.0 * (n % 8) as f32)).max(screen.min)
        });
        let title = first_tab(&fl.root)
            .map(|p| tr(host.tab(&p).spoken()).to_owned())
            .unwrap_or_default();
        let moving = self
            .drag
            .as_ref()
            .and_then(|d| d.window)
            .is_some_and(|w| w.window == window);
        let mut win = egui::Window::new(title.clone())
            .id(area_id)
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(true)
            .frame(egui::Frame::NONE)
            // Shows at once (also when a drag moves it to another layer).
            .fade_in(false)
            .fade_out(false)
            .default_size(size)
            .min_size(vec2(120.0, 80.0 + title_h))
            .current_pos(pos)
            // While it follows the pointer it shows above the drop zones and
            // lets the pointer through to the panels below.
            .order(if moving { Order::Tooltip } else { Order::Middle })
            .interactable(!moving);
        if let Some(i) = self.grow.iter().position(|(w, _)| *w == window) {
            let (_, delta) = self.grow.remove(i);
            let now = ctx
                .memory(|m| m.area_rect(area_id))
                .map_or(size, |r| r.size());
            // One frame at exactly this size: egui keeps it afterwards.
            let grown = (now + delta).max(vec2(120.0, 80.0 + title_h));
            win = win.min_size(grown).max_size(grown);
        }
        let mut close = false;
        let mut moved = Vec2::ZERO;
        let shown = win.show(ctx, |ui| {
            if moving {
                ui.multiply_opacity(ae::DRAGGED_WINDOW_OPACITY);
            }
            let rect = ui.available_rect_before_wrap();
            ui.allocate_rect(rect, Sense::hover());
            // (`with_clip_rect` would keep it within the window.)
            let mut around = ui.painter().clone();
            around.set_clip_rect(screen);
            let shadow = egui::Shadow {
                offset: [0, 6],
                blur: metrics::FLOATING_SHADOW,
                spread: 0,
                color: color::FLOATING_SHADOW,
            };
            around.add(shadow.as_shape(rect, 0.0));
            let bar = Rect::from_min_size(rect.min, vec2(rect.width(), title_h));
            (close, moved) = window_title_bar(ui, bar, area_id, &title);
            let panels = Rect::from_min_max(pos2(rect.left(), bar.bottom()), rect.max);
            ui.painter().rect_filled(panels, 0.0, color::APP_BG);
            self.show_tree(ui, Tree::Floating(window), panels, host);
            // Around the panels, not over them: a focused one has its own line there.
            let edge = Stroke::new(1.0, color::FLOATING_EDGE);
            around.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Outside);
            panels
        });
        let Some(shown) = shown else {
            return;
        };
        if let Some(panels) = shown.inner {
            self.windows.push(DrawnWindow {
                window,
                area: panels,
                layer: shown.response.layer_id,
                embedded: true,
            });
        }
        let rect = shown.response.rect;
        if let Some(f) = self.layout.floating.iter_mut().find(|f| f.window == window) {
            f.size = [rect.width(), (rect.height() - title_h).max(0.0)];
            let corner = rect.min + moved;
            f.pos = Some([corner.x, corner.y]);
        }
        if close {
            self.actions.push(Action::CloseWindow(window));
        }
    }

    /// A floating window in its own OS window (AE's floating panels are
    /// windows of their own: they go anywhere, also on another screen). Its
    /// place and size are on the screen, in points; a place off every
    /// screen (a screen unplugged since) is moved beside the main window
    /// when the window opens.
    fn native_window(
        &mut self,
        ctx: &egui::Context,
        n: usize,
        window: u32,
        host: &mut impl PanelHost,
    ) {
        if self.placed.insert(window)
            && let Some(fl) = self.layout.floating.iter_mut().find(|f| f.window == window)
        {
            let size = vec2(fl.size[0], fl.size[1]);
            let corner = visible_corner(ctx, fl.pos.map(Pos2::from), size, n);
            fl.pos = Some([corner.x, corner.y]);
        }
        let Some(fl) = self.layout.floating.iter().find(|f| f.window == window) else {
            return;
        };
        let title = first_tab(&fl.root)
            .map(|p| tr(host.tab(&p).spoken()).to_owned())
            .unwrap_or_default();
        // The window holds its title bar where the app draws it (macOS).
        let bar = vec2(0.0, crate::titlebar::height());
        let mut builder = ViewportBuilder::default()
            .with_title(title.clone())
            // AE's floating panel windows show no title, only the buttons.
            .with_title_shown(false)
            .with_inner_size(Vec2::from(fl.size) + bar)
            .with_min_inner_size(vec2(120.0, 80.0) + bar);
        builder = crate::titlebar::without_system_bar(builder);
        if let Some(i) = self.grow.iter().position(|(w, _)| *w == window) {
            let (_, delta) = self.grow.remove(i);
            // The OS window takes the new size (and stays resizable).
            let size = (vec2(fl.size[0], fl.size[1]) + delta).max(vec2(120.0, 80.0));
            builder = builder.with_inner_size(size + bar);
        }
        if let Some(pos) = fl.pos {
            builder = builder.with_position(pos);
        }
        let moving = self
            .drag
            .as_ref()
            .and_then(|d| d.window)
            .is_some_and(|w| w.window == window);
        let mut closed = false;
        ctx.show_viewport_immediate(self.viewport_id(window), builder, |ui, class| {
            let rect = ui.available_rect_before_wrap();
            ui.allocate_rect(rect, Sense::hover());
            if ui.input(|i| i.viewport().close_requested()) {
                closed = true;
            }
            // Where the window is now (moved or resized by the user; while
            // it follows the pointer, the dock moves it).
            let (inner, outer, focused) = ui.input(|i| {
                let v = i.viewport();
                (v.inner_rect, v.outer_rect, v.focused)
            });
            if class != ViewportClass::EmbeddedWindow
                && let Some(f) = self.layout.floating.iter_mut().find(|f| f.window == window)
            {
                if let Some(r) = inner {
                    f.size = [r.width(), (r.height() - bar.y).max(0.0)];
                }
                if let Some(r) = outer
                    && !moving
                {
                    f.pos = Some([r.min.x, r.min.y]);
                }
            }
            let rect = crate::titlebar::show_floating(ui, rect, &title);
            self.show_tree(ui, Tree::Floating(window), rect, host);
            self.windows.push(DrawnWindow {
                window,
                area: rect,
                layer: ui.layer_id(),
                embedded: false,
            });
            self.native_window_drawn(Tree::Floating(window), outer, focused == Some(true));
            self.native_drop_here(ui, Tree::Floating(window), rect);
        });
        if closed {
            self.actions.push(Action::CloseWindow(window));
        }
    }

    fn apply(&mut self, host: &mut impl PanelHost) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            match a {
                Action::Focus(f) => self.focused = Some(f),
                Action::Activate(f, i) => {
                    if let Some(fr) = self.frame_mut(f) {
                        fr.activate(i);
                    }
                }
                Action::Close(p) => {
                    self.close(&p);
                    host.on_close(&p);
                }
                Action::CloseOthers(f, keep) => {
                    let others: Vec<PanelId> = self
                        .frame(f)
                        .map(|fr| {
                            fr.tabs
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != keep)
                                .map(|(_, p)| p.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    for p in others {
                        self.close(&p);
                        host.on_close(&p);
                    }
                }
                Action::CloseFrame(f) => {
                    let tabs = self.frame(f).map(|fr| fr.tabs.clone()).unwrap_or_default();
                    for p in tabs {
                        self.close(&p);
                        host.on_close(&p);
                    }
                }
                Action::Undock(p, pos) => self.undock(&[p], pos),
                Action::UndockFrame(f) => self.undock_frame(f, None),
                Action::ToggleMaximize(f) => {
                    self.maximized = if self.maximized == Some(f) {
                        None
                    } else {
                        Some(f)
                    };
                }
                Action::ToggleStacked(f) => {
                    if let Some(fr) = self.frame_mut(f) {
                        fr.stacked = !fr.stacked;
                        fr.collapsed = false;
                    }
                }
                Action::ToggleSmallTabs(f) => {
                    if let Some(fr) = self.frame_mut(f) {
                        fr.small_tabs = !fr.small_tabs;
                    }
                }
                Action::ToggleSolo(f) => {
                    if let Some(fr) = self.frame_mut(f) {
                        fr.toggle_solo();
                    }
                }
                Action::Collapse(f, i) => {
                    if let Some(fr) = self.frame_mut(f) {
                        fr.collapse(i);
                    }
                }
                Action::StackHeight(f, h) => {
                    if let Some(fr) = self.frame_mut(f) {
                        fr.stack_height = Some(h);
                    }
                }
                Action::Drop(_, Landing::Document(panel, key, to)) => {
                    host.document_tab_action(&panel, &key, DocumentTabAction::Move(to));
                }
                Action::Drop(what, drop) => self.drop_dragged(what, drop),
                Action::CloseWindow(w) => {
                    if let Some(i) = self.layout.floating.iter().position(|f| f.window == w) {
                        let fl = self.layout.floating.remove(i);
                        let mut frames = Vec::new();
                        fl.root.collect_frames(&mut frames);
                        for p in frames.iter().flat_map(|f| &f.tabs) {
                            host.on_close(p);
                        }
                    }
                }
            }
        }
    }

    /// Opens `panels` in a new floating window with its corner at `pos`.
    fn undock(&mut self, panels: &[PanelId], pos: Option<Pos2>) {
        if panels.is_empty() {
            return;
        }
        for p in panels {
            self.close(p);
        }
        let mut frame = Frame::new(&[]);
        frame.id = self.new_frame_id();
        frame.tabs = panels.to_vec();
        self.add_window(
            Node::Frame(frame),
            pos.map(|p| [p.x, p.y]),
            [FLOATING_SIZE.x, FLOATING_SIZE.y],
        );
    }

    /// Opens a group, with its settings, in a new floating window.
    fn undock_frame(&mut self, id: FrameId, pos: Option<Pos2>) {
        let alone = self
            .layout
            .floating
            .iter()
            .any(|f| matches!(&f.root, Node::Frame(fr) if fr.id == id));
        if alone {
            return;
        }
        let size = self.float_size(&Dragged::Group(id));
        let Some(frame) = self.take_frame(id) else {
            return;
        };
        self.tidy();
        self.add_window(
            Node::Frame(frame),
            pos.map(|p| [p.x, p.y]),
            [size.x, size.y],
        );
    }
}

/// The panel area of a new floating window.
const FLOATING_SIZE: Vec2 = vec2(360.0, 420.0);

/// Opacity of a floating window while it follows the pointer (AE).
pub const DRAGGED_WINDOW_OPACITY: f32 = ae::DRAGGED_WINDOW_OPACITY;

/// Tells the dock where the screens are (their areas in points, on the
/// global desktop): a native floating window saved off every screen opens
/// beside the main window instead.
pub fn set_screens(ctx: &egui::Context, screens: Vec<Rect>) {
    ctx.data_mut(|d| d.insert_temp(screens_id(), screens));
}

fn screens_id() -> Id {
    Id::new("bae-dock-screens")
}

/// Where a native floating window of `size` opens: at `corner` when its
/// title bar is on a screen, else over the main window (the `n`th one a
/// little lower right), kept on that screen.
fn visible_corner(ctx: &egui::Context, corner: Option<Pos2>, size: Vec2, n: usize) -> Pos2 {
    let screens: Vec<Rect> = ctx.data(|d| d.get_temp(screens_id())).unwrap_or_default();
    let title_bar = |p: Pos2| Rect::from_min_size(p, vec2(size.x, 30.0));
    let on_screen = |p: Pos2| {
        screens.is_empty()
            || screens.iter().any(|s| {
                let seen = s.intersect(title_bar(p));
                seen.width() >= 60.0 && seen.height() >= 10.0
            })
    };
    if let Some(p) = corner.filter(|p| on_screen(*p)) {
        return p;
    }
    let main = ctx
        .input(|i| i.viewport().outer_rect)
        .or(screens.first().copied())
        .unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0)));
    let p = main.center() - size / 2.0 + Vec2::splat(24.0 * (n % 8) as f32);
    match screens.iter().find(|s| s.contains(main.center())) {
        Some(s) => p.clamp(s.min, (s.max - size - vec2(0.0, 30.0)).max(s.min)),
        None => p,
    }
}

/// What shows where a drop would land.
#[derive(Clone, Copy, Debug)]
enum Paint {
    /// A group's zones, the one hit, the tab marker's x; in a tree.
    Zones(FrameZones, Hit, Option<f32>, Tree),
    /// A window's docking zone along an edge.
    Edge(Rect, DropZone, Tree),
    /// Nothing to show (a release out of the app window).
    Nothing,
}

/// The title bar of a floating window drawn inside the app window: drag it
/// to move the window (no drop zones, as with a system title bar), click
/// its close button to close the window and its panels. Returns (close,
/// how far it was dragged).
fn window_title_bar(ui: &Ui, bar: Rect, id: Id, title: &str) -> (bool, Vec2) {
    let resp = ui
        .interact(bar, id.with("title"), Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, title);
    let painter = ui.painter();
    theme::bar_fill(painter, bar, color::FLOATING_BAR);
    painter.rect_filled(
        Rect::from_min_max(pos2(bar.left(), bar.bottom() - 1.0), bar.max),
        0.0,
        color::TITLE_LINE,
    );
    // macOS puts the close button left, Windows right.
    let center = if cfg!(target_os = "macos") {
        pos2(bar.left() + 13.0, bar.center().y)
    } else {
        pos2(bar.right() - 14.0, bar.center().y)
    };
    let close = ui
        .interact(
            Rect::from_center_size(center, Vec2::splat(14.0)),
            id.with("close"),
            Sense::click(),
        )
        .labeled(
            egui::WidgetType::Button,
            &crate::a11y::context(&[title, tr("Close")]),
        );
    if cfg!(target_os = "macos") {
        crate::titlebar::paint_close_light(
            ui,
            center,
            close.hovered(),
            close.is_pointer_button_down_on(),
        );
    } else {
        let c = if close.hovered() {
            color::TEXT_STRONG
        } else {
            color::TAB_CLOSE
        };
        paint_close(painter, center, c);
    }
    let moved = if resp.dragged() {
        resp.drag_delta()
    } else {
        Vec2::ZERO
    };
    (close.clicked(), moved)
}

/// A menu button with a check mark in front when `checked`. The mark is painted:
/// egui's built-in fonts have no check mark glyph (#135).
fn check_item(ui: &mut Ui, checked: bool, text: &str) -> Response {
    let response = ui.button(format!("     {text}"));
    if checked {
        let height = ui.text_style_height(&egui::TextStyle::Button);
        let left = response.rect.left() + ui.spacing().button_padding.x;
        crate::widgets::paint_check(
            ui.painter(),
            egui::Rect::from_min_size(
                egui::pos2(left, response.rect.center().y - height * 0.5),
                egui::vec2(height, height),
            ),
            ui.visuals().text_color(),
        );
    }
    response
}

/// How a frame's tabs share the tab bar.
#[derive(Debug, PartialEq)]
struct TabFit {
    /// Gap between tabs.
    spacing: f32,
    /// Width of each tab's title; `None` for tabs only in the » menu.
    titles: Vec<Option<f32>>,
}

/// Fits tabs into `avail` points: AE's spacing when there is room, then
/// tighter spacing, then shortened inactive titles, then a shortened active
/// title (a long one such as "Effect Controls: Dark Gray Solid 1"). Tabs move
/// to the » menu only when even that is not enough, from the end, never the
/// active one.
fn fit_tabs(titles: &[f32], extras: &[f32], active: usize, avail: f32) -> TabFit {
    const MIN_SPACING: f32 = 10.0;
    const MIN_TITLE: f32 = 28.0;
    let n = titles.len();
    let gaps = n.saturating_sub(1) as f32;
    let fixed: f32 = extras.iter().sum();
    let text: f32 = titles.iter().sum();
    let mut spacing = geom::TAB_SPACING;
    if text + fixed + spacing * gaps > avail && gaps > 0.0 {
        spacing = ((avail - text - fixed) / gaps).clamp(MIN_SPACING, geom::TAB_SPACING);
    }
    let mut out: Vec<Option<f32>> = titles.iter().copied().map(Some).collect();
    let mut excess = text + fixed + spacing * gaps - avail;
    if excess > 0.0 {
        let room: f32 = (0..n)
            .filter(|&i| i != active)
            .map(|i| (titles[i] - MIN_TITLE).max(0.0))
            .sum();
        let k = if room > 0.0 {
            (excess / room).min(1.0)
        } else {
            0.0
        };
        for i in (0..n).filter(|&i| i != active) {
            let shrink = (titles[i] - MIN_TITLE).max(0.0) * k;
            out[i] = Some(titles[i] - shrink);
            excess -= shrink;
        }
    }
    // Then the active title, down to a readable minimum, before any tab
    // leaves the bar.
    if excess > 0.0 {
        const MIN_ACTIVE: f32 = 64.0;
        let t = titles[active];
        let reduced = (t - excess).max(MIN_ACTIVE.min(t));
        out[active] = Some(reduced);
        excess -= t - reduced;
    }
    // Last resort: hide inactive tabs from the end.
    for i in (0..n).rev() {
        if excess <= 0.5 {
            break;
        }
        if i != active
            && let Some(title) = out[i].take()
        {
            excess -= title + extras[i] + spacing;
        }
    }
    TabFit {
        spacing,
        titles: out,
    }
}

/// A panel's content area and whether its contents fit last frame.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelArea {
    pub panel: PanelId,
    /// The content area below the tabs.
    pub rect: Rect,
    /// The size the contents asked for (larger than `rect` when they did not
    /// fit; the panel then scrolls).
    pub content: Vec2,
}

impl PanelArea {
    pub fn overflows(&self) -> bool {
        self.content.x > self.rect.width() + 0.5 || self.content.y > self.rect.height() + 0.5
    }
}

/// The panels drawn in the last frame, with their content areas: which
/// panel a widget belongs to, and whether a layout fits (tests, diagnostics).
pub fn panel_areas(ctx: &egui::Context) -> Vec<PanelArea> {
    let mut windows: Vec<(ViewportId, Vec<PanelArea>)> = ctx
        .data(|d| d.get_temp::<PanelAreas>(panel_areas_id()))
        .map(|areas| {
            areas
                .into_iter()
                .map(|(viewport, (_, areas))| (viewport, areas))
                .collect()
        })
        .unwrap_or_default();
    // The main window's first, then the floating windows' (each in its
    // window's points).
    windows.cold_sort_by_key(|(viewport, _)| *viewport != ViewportId::ROOT);
    windows.into_iter().flat_map(|(_, areas)| areas).collect()
}

/// Each window's panels of its last pass (its pass number, its panels).
type PanelAreas = std::collections::HashMap<ViewportId, (u64, Vec<PanelArea>)>;

fn panel_areas_id() -> Id {
    Id::new("bae-dock-panel-areas")
}

fn record_panel_area(ctx: &egui::Context, area: PanelArea) {
    let (viewport, pass) = (ctx.viewport_id(), ctx.cumulative_pass_nr());
    ctx.data_mut(|d| {
        let windows = d.get_temp_mut_or_default::<PanelAreas>(panel_areas_id());
        let entry = windows.entry(viewport).or_default();
        if entry.0 != pass {
            *entry = (pass, Vec::new());
        }
        entry.1.retain(|a| a.panel != area.panel);
        entry.1.push(area);
    });
}

/// Draws a panel into `rect`. Contents that do not fit are never cut off:
/// from the next frame on they scroll, until they fit again.
/// The content height a fit-height panel used last frame.
fn fitted_height(ctx: &egui::Context, dock: Id, panel: &PanelId) -> Option<f32> {
    ctx.data(|d| d.get_temp::<f32>(dock.with(("fit-height", panel))))
}

fn set_fitted_height(ctx: &egui::Context, dock: Id, panel: &PanelId, h: f32) {
    ctx.data_mut(|d| d.insert_temp(dock.with(("fit-height", panel)), h));
}

/// A fit-height panel laid out in `measure` but shown in `shown`; returns
/// the height its contents used. Contents taller than `shown` (the stack is
/// too short) scroll from the next frame on, until they fit again.
fn panel_contents_clipped(
    ui: &mut Ui,
    measure: Rect,
    shown: Rect,
    panel: &PanelId,
    host: &mut impl PanelHost,
) -> f32 {
    if measure.width() <= 0.0 {
        return 0.0;
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(measure)
            .id_salt(("bae-panel", panel))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(shown.intersect(ui.clip_rect()));
    let title = tr(host.tab(panel).spoken()).to_owned();
    let pane = child.unique_id();
    child.ctx().accesskit_node_builder(pane, |node| {
        node.set_role(egui::accesskit::Role::Pane);
        node.set_label(title);
        node.set_author_id(format!("panel:{}", panel.as_str()));
    });
    let scroll_id = child.id().with("fit-scroll");
    let scrolling = child
        .ctx()
        .data(|d| d.get_temp::<bool>(scroll_id))
        .unwrap_or(false);
    let used = if scrolling {
        let out = egui::ScrollArea::vertical()
            .id_salt(scroll_id)
            .max_height(shown.height())
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                // A scroll view for screen readers (egui only names the bar).
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::ScrollView);
                });
                host.ui(ui, panel)
            });
        out.content_size.y.ceil()
    } else {
        host.ui(&mut child, panel);
        (child.min_rect().bottom() - measure.top()).max(0.0).ceil()
    };
    let overflows = used > shown.height() + 0.5;
    if overflows != scrolling {
        child
            .ctx()
            .data_mut(|d| d.insert_temp(scroll_id, overflows));
        child.ctx().request_repaint();
    }
    record_panel_area(
        ui.ctx(),
        PanelArea {
            panel: panel.clone(),
            rect: shown,
            content: vec2(measure.width(), used),
        },
    );
    used
}

fn panel_contents(ui: &mut Ui, rect: Rect, panel: &PanelId, host: &mut impl PanelHost) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .id_salt(("bae-panel", panel))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    // The panel is a named region for screen readers; widgets inside it are
    // told apart within it (issue #128). Tests find a widget's panel through
    // its author id.
    let title = tr(host.tab(panel).spoken()).to_owned();
    let pane = child.unique_id();
    child.ctx().accesskit_node_builder(pane, |node| {
        node.set_role(egui::accesskit::Role::Pane);
        node.set_label(title);
        node.set_author_id(format!("panel:{}", panel.as_str()));
    });
    let scroll_id = child.id().with("overflow-scroll");
    // Scrolls along the axes that overflowed (both would give wrapping
    // contents unlimited width: they would fit, stop scrolling and overflow
    // again the next frame).
    // While the panel keeps its size an axis that scrolls keeps scrolling:
    // contents whose size depends on the scroll bars would otherwise flip.
    let size = [rect.width().round() as i32, rect.height().round() as i32];
    let (scrolling, scrolled_at) = child
        .ctx()
        .data(|d| d.get_temp::<([bool; 2], [i32; 2])>(scroll_id))
        .unwrap_or(([false, false], size));
    let scrolling = if scrolled_at == size {
        scrolling
    } else {
        [false, false]
    };
    let content = if scrolling != [false, false] {
        let out = egui::ScrollArea::new(scrolling)
            .id_salt(scroll_id)
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                // A scroll view for screen readers (egui only names the bar).
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::ScrollView);
                });
                host.ui(ui, panel)
            });
        out.content_size
    } else {
        host.ui(&mut child, panel);
        child.min_rect().max - rect.min
    };
    let area = PanelArea {
        panel: panel.clone(),
        rect,
        content,
    };
    let axes = [
        scrolling[0] || area.content.x > rect.width() + 0.5,
        scrolling[1] || area.content.y > rect.height() + 0.5,
    ];
    if axes != scrolling || scrolled_at != size {
        child
            .ctx()
            .data_mut(|d| d.insert_temp(scroll_id, (axes, size)));
        if axes != scrolling {
            child.ctx().request_repaint();
        }
    }
    record_panel_area(ui.ctx(), area);
}

/// Minimum sizes of the frames (tabs bar plus the largest content minimum of
/// their panels). Stacked frames have none.
fn frame_mins(root: &Node, host: &mut impl PanelHost) -> Vec<(FrameId, Vec2)> {
    fn walk(node: &Node, host: &mut impl PanelHost, out: &mut Vec<(FrameId, Vec2)>) {
        match node {
            Node::Frame(f) if !f.stacked => {
                let content = f
                    .tabs
                    .iter()
                    .map(|p| host.tab(p).min_size)
                    .fold(Vec2::ZERO, Vec2::max);
                if content != Vec2::ZERO {
                    out.push((f.id, content + vec2(0.0, metrics::TAB_BAR_H)));
                }
            }
            Node::Frame(_) => {}
            Node::Split { children, .. } => {
                for c in children {
                    walk(c, host, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, host, &mut out);
    out
}

/// Minimum size of a node: frames from `mins`, splits add up along their axis.
fn node_min(node: &Node, mins: &[(FrameId, Vec2)]) -> Vec2 {
    match node {
        Node::Frame(f) => mins
            .iter()
            .find(|(id, _)| *id == f.id)
            .map_or(Vec2::ZERO, |(_, m)| *m),
        Node::Split { axis, children, .. } => {
            let gaps = metrics::PANEL_GAP * children.len().saturating_sub(1) as f32;
            let sum = children
                .iter()
                .map(|c| node_min(c, mins))
                .fold(Vec2::ZERO, |acc, m| match axis {
                    Axis::Row => vec2(acc.x + m.x, acc.y.max(m.y)),
                    Axis::Column => vec2(acc.x.max(m.x), acc.y + m.y),
                });
            match axis {
                Axis::Row => sum + vec2(gaps, 0.0),
                Axis::Column => sum + vec2(0.0, gaps),
            }
        }
    }
}

/// AE's panel menu glyph: three 8 × 1 pt lines 3 pt apart, centered on `left_mid`'s y.
fn paint_menu(painter: &egui::Painter, left_mid: Pos2, color: Color32) {
    let x = left_mid.x.round();
    let y = (left_mid.y - 0.5).round();
    for dy in [-3.0, 0.0, 3.0] {
        painter.rect_filled(
            Rect::from_min_size(pos2(x, y + dy), vec2(geom::MENU_W, 1.0)),
            0.0,
            color,
        );
    }
}

/// AE's tab close glyph: a thin 6 × 6 pt cross.
fn paint_close(painter: &egui::Painter, center: Pos2, color: Color32) {
    let c = pos2(center.x.round(), center.y.round());
    let s = Stroke::new(1.0, color);
    painter.line_segment([c + vec2(-2.5, -2.5), c + vec2(2.5, 2.5)], s);
    painter.line_segment([c + vec2(2.5, -2.5), c + vec2(-2.5, 2.5)], s);
}

/// Frames with a viewer tab.
fn viewer_frames(root: &Node, host: &mut impl PanelHost) -> Vec<FrameId> {
    fn walk(node: &Node, host: &mut impl PanelHost, out: &mut Vec<FrameId>) {
        match node {
            Node::Frame(f) => {
                if f.tabs.iter().any(|p| host.tab(p).viewer) {
                    out.push(f.id);
                }
            }
            Node::Split { children, .. } => {
                for c in children {
                    walk(c, host, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, host, &mut out);
    out
}

/// AE gives a change of the window size to the viewers: along a split whose
/// sizes are points (presets, dragged splitters), the children holding a
/// viewer (Composition, Layer, Footage, Timeline) share the difference in
/// proportion and the others keep their size; without viewers a stacked frame
/// (the utility panels) takes it. Measured in AE 26 at 1920 × 960 and
/// 1520 × 760: Project stays 320 wide, the right column 316, Preview 52 high;
/// Composition and Timeline scale together.
fn resize_weights(weights: &[f32], children: &[Node], avail: f32, viewers: &[FrameId]) -> Vec<f32> {
    fn holds(node: &Node, f: &dyn Fn(&Frame) -> bool) -> bool {
        match node {
            Node::Frame(frame) => f(frame),
            Node::Split { children, .. } => children.iter().any(|c| holds(c, f)),
        }
    }
    let total: f32 = weights.iter().sum();
    // Ratios such as [1, 1] (a new split) stay proportional.
    if total <= 0.0 || total < avail * 0.5 || total > avail * 2.0 {
        return weights.to_vec();
    }
    let mut grow: Vec<bool> = children
        .iter()
        .map(|c| holds(c, &|f| viewers.contains(&f.id)))
        .collect();
    if !grow.contains(&true) {
        grow = children.iter().map(|c| holds(c, &|f| f.stacked)).collect();
    }
    if !grow.contains(&true) || !grow.contains(&false) {
        return weights.to_vec();
    }
    let share: f32 = weights
        .iter()
        .zip(&grow)
        .filter(|(_, g)| **g)
        .map(|(w, _)| *w)
        .sum();
    let delta = avail - total;
    let out: Vec<f32> = weights
        .iter()
        .zip(&grow)
        .map(|(w, g)| {
            if *g {
                w + delta * w / share.max(1e-6)
            } else {
                *w
            }
        })
        .collect();
    // Too small for the viewers to absorb: plain proportions.
    if out.iter().zip(&grow).any(|(w, g)| *g && *w < 40.0) {
        return weights.to_vec();
    }
    out
}

/// Splits `avail` by `weights`, raising children to their minimum and taking
/// the difference from the others. When the minimums do not all fit, plain
/// proportions (the panels then scroll).
fn distribute(weights: &[f32], mins: &[f32], avail: f32) -> Vec<f32> {
    let n = weights.len();
    let proportional = |fixed: &[bool], rest: f32| -> Vec<f32> {
        let w: f32 = (0..n)
            .filter(|&i| !fixed[i])
            .map(|i| weights[i])
            .sum::<f32>()
            .max(1e-6);
        (0..n)
            .map(|i| {
                if fixed[i] {
                    mins[i]
                } else {
                    weights[i] / w * rest
                }
            })
            .collect()
    };
    let mut fixed = vec![false; n];
    if mins.iter().sum::<f32>() >= avail {
        return proportional(&fixed, avail);
    }
    loop {
        let rest = avail - (0..n).filter(|&i| fixed[i]).map(|i| mins[i]).sum::<f32>();
        let out = proportional(&fixed, rest);
        let short: Vec<usize> = (0..n).filter(|&i| !fixed[i] && out[i] < mins[i]).collect();
        if short.is_empty() {
            return out;
        }
        for i in short {
            fixed[i] = true;
        }
    }
}

struct LayoutOut<'a> {
    mins: &'a [(FrameId, Vec2)],
    /// Frames holding a viewer tab (Composition, Layer, Footage, Timeline).
    viewers: &'a [FrameId],
    frames: &'a mut Vec<(FrameId, Rect)>,
    splitters: &'a mut Vec<Splitter>,
}

fn layout_node(node: &Node, rect: Rect, path: &mut Vec<usize>, out: &mut LayoutOut<'_>) {
    match node {
        Node::Frame(f) => out.frames.push((f.id, rect)),
        Node::Split {
            axis,
            children,
            sizes,
        } => {
            let n = children.len();
            if n == 0 {
                return;
            }
            let gap = metrics::PANEL_GAP;
            let span = match axis {
                Axis::Row => rect.width(),
                Axis::Column => rect.height(),
            };
            let avail = (span - gap * (n - 1) as f32).max(0.0);
            let weights: Vec<f32> = (0..n)
                .map(|i| sizes.get(i).copied().unwrap_or(1.0))
                .collect();
            let weights = resize_weights(&weights, children, avail, out.viewers);
            let mins: Vec<f32> = children
                .iter()
                .map(|c| {
                    let m = node_min(c, out.mins);
                    match axis {
                        Axis::Row => m.x,
                        Axis::Column => m.y,
                    }
                })
                .collect();
            // Round to whole points so frame edges stay on the pixel grid.
            let mut lengths: Vec<f32> = distribute(&weights, &mins, avail)
                .into_iter()
                .map(f32::round)
                .collect();
            let used: f32 = lengths.iter().sum();
            if let Some(last) = lengths.last_mut() {
                *last += avail - used;
            }
            let mut pos = match axis {
                Axis::Row => rect.left(),
                Axis::Column => rect.top(),
            };
            for (i, child) in children.iter().enumerate() {
                let len = lengths[i];
                let r = match axis {
                    Axis::Row => {
                        Rect::from_min_size(pos2(pos, rect.top()), vec2(len, rect.height()))
                    }
                    Axis::Column => {
                        Rect::from_min_size(pos2(rect.left(), pos), vec2(rect.width(), len))
                    }
                };
                path.push(i);
                layout_node(child, r, path, out);
                path.pop();
                pos += len;
                if i + 1 < n {
                    let handle = match axis {
                        Axis::Row => {
                            Rect::from_min_size(pos2(pos, rect.top()), vec2(gap, rect.height()))
                        }
                        Axis::Column => {
                            Rect::from_min_size(pos2(rect.left(), pos), vec2(rect.width(), gap))
                        }
                    };
                    out.splitters.push(Splitter {
                        path: path.clone(),
                        index: i,
                        axis: *axis,
                        rect: handle,
                        lengths: lengths.clone(),
                        between: [first_tab(child), children.get(i + 1).and_then(first_tab)],
                    });
                    pos += gap;
                }
            }
        }
    }
}

/// Lay out a node without drawing (for tests and for hosts that need frame rects).
pub fn frame_rects(root: &Node, rect: Rect) -> Vec<(FrameId, Rect)> {
    let mut frames = Vec::new();
    let mut out = LayoutOut {
        mins: &[],
        viewers: &[],
        frames: &mut frames,
        splitters: &mut Vec::new(),
    };
    layout_node(root, rect, &mut Vec::new(), &mut out);
    frames
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    /// AE 26: ` maximizes the panel under the pointer, not the focused one;
    /// with the pointer outside the panels, the focused one; again restores.
    #[test]
    fn maximize_takes_the_panel_under_the_pointer() {
        let mut dock = Dock::new(ae_default());
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 900.0));
        dock.last_frames = frame_rects(&dock.layout.root, screen);
        let (a, _) = dock.last_frames[0];
        let (b, rb) = dock.last_frames[1];
        dock.focused = Some(a);
        dock.pointer = Some(rb.center());
        dock.toggle_maximize(None);
        assert_eq!(dock.maximized, Some(b));
        dock.toggle_maximize(None);
        assert_eq!(dock.maximized, None);
        dock.pointer = None;
        dock.toggle_maximize(None);
        assert_eq!(dock.maximized, Some(a));
    }

    /// AE's Select Next / Previous Panel in Frame (Alt+Shift+. / ,): the
    /// focused group's tabs in turn, wrapping around.
    #[test]
    fn cycle_tab_walks_the_focused_frame() {
        let mut dock = Dock::new(ae_default());
        let project = PanelId::new("project");
        dock.focus_panel(&project);
        dock.cycle_tab(1);
        assert_eq!(dock.focused_panel(), Some(&PanelId::new("effect_controls")));
        dock.cycle_tab(1);
        assert_eq!(dock.focused_panel(), Some(&project));
        dock.cycle_tab(-1);
        assert_eq!(dock.focused_panel(), Some(&PanelId::new("effect_controls")));
    }

    /// AE 2026 "Default" workspace below the toolbar (1728×1000 window).
    fn ae_default() -> Node {
        Node::row(vec![
            (
                1406.0,
                Node::column(vec![
                    (
                        640.0,
                        Node::row(vec![
                            (320.0, Node::tabs(&["project", "effect_controls"])),
                            (1082.0, Node::tabs(&["composition"])),
                        ]),
                    ),
                    (295.0, Node::tabs(&["timeline"])),
                ]),
            ),
            (
                316.0,
                Node::column(vec![
                    (52.0, Node::tabs(&["preview"])),
                    (
                        883.0,
                        Node::frame(
                            Frame::new(&["properties", "align", "audio", "effects"]).stacked(None),
                        ),
                    ),
                ]),
            ),
        ])
    }

    fn rect_of(dock: &Dock, screen: Rect, panel: &str) -> Rect {
        let fid = dock.frame_of(&panel.into()).unwrap();
        frame_rects(&dock.layout.root, screen)
            .into_iter()
            .find(|(f, _)| *f == fid)
            .unwrap()
            .1
    }

    struct Host;
    impl PanelHost for Host {
        fn tab(&mut self, panel: &PanelId) -> TabInfo {
            TabInfo::new(panel.as_str())
        }
        fn ui(&mut self, ui: &mut Ui, panel: &PanelId) {
            ui.label(panel.as_str());
        }
    }

    #[test]
    fn splits_give_panels_their_minimum_size() {
        // Proportions alone: preview gets 52 of 935.
        assert_eq!(
            distribute(&[52.0, 883.0], &[0.0, 0.0], 800.0)[0].round(),
            44.0
        );
        // With a minimum of 84 it gets 84, the stack the rest.
        let l = distribute(&[52.0, 883.0], &[84.0, 0.0], 800.0);
        assert_eq!(l, vec![84.0, 716.0]);
        // Several minimums; one already satisfied by its proportion.
        let l = distribute(&[1.0, 1.0, 8.0], &[300.0, 10.0, 0.0], 1000.0);
        assert_eq!(l[0], 300.0);
        assert!((l[1] - 700.0 / 9.0).abs() < 1e-3 && (l.iter().sum::<f32>() - 1000.0).abs() < 1e-3);
        // Minimums that cannot all fit: plain proportions (the panels scroll).
        assert_eq!(
            distribute(&[1.0, 1.0], &[600.0, 600.0], 1000.0),
            vec![500.0, 500.0]
        );
        // Through the layout: the right column's preview frame.
        let root = ae_default();
        let preview = match &root {
            Node::Split { children, .. } => match &children[1] {
                Node::Split { children, .. } => match &children[0] {
                    Node::Frame(f) => f.id,
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        let mins = [(preview, vec2(200.0, 84.0))];
        let mut frames = Vec::new();
        let mut out = LayoutOut {
            mins: &mins,
            viewers: &[],
            frames: &mut frames,
            splitters: &mut Vec::new(),
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 800.0));
        layout_node(&root, screen, &mut Vec::new(), &mut out);
        let r = frames.iter().find(|(id, _)| *id == preview).unwrap().1;
        assert!(r.height() >= 84.0 && r.width() >= 200.0, "{r:?}");
    }

    #[test]
    fn tabs_tighten_then_shorten_and_keep_the_active_one() {
        let titles = [45.0, 90.0, 82.0];
        let extras = [13.5, 13.5, 20.5];
        // Room for everything: AE spacing, full titles.
        let fit = fit_tabs(&titles, &extras, 2, 400.0);
        assert_eq!(fit.spacing, geom::TAB_SPACING);
        assert_eq!(fit.titles, vec![Some(45.0), Some(90.0), Some(82.0)]);
        // A little short: tighter spacing first.
        let fit = fit_tabs(&titles, &extras, 2, 290.0);
        assert!(fit.spacing < geom::TAB_SPACING && fit.spacing >= 10.0);
        assert_eq!(fit.titles, vec![Some(45.0), Some(90.0), Some(82.0)]);
        // Shorter still: inactive titles shrink, the active one does not.
        let fit = fit_tabs(&titles, &extras, 2, 223.0);
        assert_eq!(fit.spacing, 10.0);
        assert_eq!(fit.titles[2], Some(82.0));
        let used: f32 = (0..3)
            .map(|i| fit.titles[i].unwrap() + extras[i])
            .sum::<f32>()
            + 20.0;
        assert!(used <= 223.5, "{fit:?}");
        assert!(fit.titles[1].unwrap() < 90.0);
        // A long active title is shortened too before a tab is hidden.
        let long = [45.0, 220.0, 82.0];
        let fit = fit_tabs(&long, &extras, 1, 260.0);
        assert!(fit.titles.iter().all(Option::is_some), "{fit:?}");
        assert!(fit.titles[1].unwrap() < 220.0);
        // Far too small: inactive tabs go to the » menu, the active one stays.
        let fit = fit_tabs(&titles, &extras, 0, 80.0);
        assert!(fit.titles[0].is_some());
        assert!(fit.titles[2].is_none());
    }

    #[test]
    fn layout_matches_ae_default() {
        let dock = Dock::new(ae_default());
        // Area below the toolbar: x 1..1727, y 61..1000 in AE.
        let screen = Rect::from_min_max(pos2(1.0, 61.0), pos2(1727.0, 1000.0));
        assert_eq!(frame_rects(&dock.layout.root, screen).len(), 5);
        let close = |a: f32, b: f32| (a - b).abs() <= 1.0;
        let project = rect_of(&dock, screen, "project");
        assert_eq!(project.left(), 1.0);
        assert!(
            close(project.right(), 321.0) && close(project.bottom(), 701.0),
            "{project:?}"
        );
        let comp = rect_of(&dock, screen, "composition");
        assert!(
            close(comp.left(), 325.0) && close(comp.right(), 1407.0),
            "{comp:?}"
        );
        let timeline = rect_of(&dock, screen, "timeline");
        assert!(
            close(timeline.top(), 705.0) && close(timeline.right(), 1407.0),
            "{timeline:?}"
        );
        let preview = rect_of(&dock, screen, "preview");
        assert!(
            close(preview.left(), 1411.0) && close(preview.bottom(), 113.0),
            "{preview:?}"
        );
        let stack = rect_of(&dock, screen, "properties");
        assert!(
            close(stack.top(), 117.0) && close(stack.bottom(), 1000.0),
            "{stack:?}"
        );
    }

    #[test]
    fn window_resizes_go_to_the_viewers_like_ae() {
        // AE 26 at 1920 × 960 and 1520 × 760 (dock below the toolbar from
        // y 66): Project 320 and the right column 316 wide, Preview 52 high;
        // Composition and Timeline share the height in proportion.
        let dock = Dock::new(ae_default());
        let viewers: Vec<FrameId> = ["composition", "timeline"]
            .iter()
            .filter_map(|p| dock.frame_of(&(*p).into()))
            .collect();
        for (w, h, top, timeline_top) in
            [(1920.0, 960.0, 66.0, 679.0), (1520.0, 760.0, 66.0, 543.0)]
        {
            let screen = Rect::from_min_max(pos2(1.0, top), pos2(w - 1.0, h));
            let mut frames = Vec::new();
            let mut out = LayoutOut {
                mins: &[],
                viewers: &viewers,
                frames: &mut frames,
                splitters: &mut Vec::new(),
            };
            layout_node(&dock.layout.root, screen, &mut Vec::new(), &mut out);
            let rect = |p: &str| {
                let id = dock.frame_of(&p.into()).unwrap();
                frames.iter().find(|(f, _)| *f == id).unwrap().1
            };
            let close = |a: f32, b: f32| (a - b).abs() <= 2.0;
            assert_eq!(rect("project").width(), 320.0, "{w}");
            assert_eq!(rect("preview").width(), 316.0, "{w}");
            assert_eq!(rect("preview").height(), 52.0, "{w}");
            assert!(
                close(rect("timeline").top(), timeline_top),
                "{w}: {:?}",
                rect("timeline")
            );
        }
    }

    #[test]
    fn move_to_edge_splits_and_cleans_up() {
        let mut dock = Dock::new(ae_default());
        let comp = dock.frame_of(&"composition".into()).unwrap();
        dock.move_panel(&"preview".into(), comp, DropZone::Right, None);
        // Preview's old frame is gone and a new one sits right of the comp;
        // the right column now holds only the stack.
        assert_eq!(dock.frame_ids().len(), 5);
        let preview = dock.frame_of(&"preview".into()).unwrap();
        assert_ne!(preview, comp);
        // Moving into the center adds a tab.
        dock.move_panel(&"preview".into(), comp, DropZone::Center, None);
        assert_eq!(dock.frame_of(&"preview".into()), Some(comp));
        assert_eq!(dock.frame(comp).unwrap().tabs.len(), 2);
        assert_eq!(dock.frame_ids().len(), 4);
    }

    #[test]
    fn reopened_panels_go_back_where_they_were() {
        let mut dock = Dock::new(ae_default());
        let project = dock.frame_of(&"project".into()).unwrap();
        let focus_elsewhere = dock.frame_of(&"timeline".into()).unwrap();
        // Effect Controls (2nd tab next to Project) closed, the Timeline focused:
        // F3 brings it back beside Project, not into the Timeline (AE).
        dock.close(&"effect_controls".into());
        dock.focused = Some(focus_elsewhere);
        dock.open("effect_controls".into());
        let f = dock.frame(project).unwrap();
        assert_eq!(f.tabs[f.active], PanelId::from("effect_controls"));
        assert_eq!(
            f.tabs.iter().position(|t| t.kind() == "effect_controls"),
            Some(1)
        );
        // A panel never opened goes into the frame of a panel it is placed near.
        dock.open_near("render_queue".into(), &["timeline".into()]);
        assert_eq!(dock.frame_of(&"render_queue".into()), Some(focus_elsewhere));
    }

    /// Window ▸ a floating window's only panel closes the window; choosing it
    /// again opens a floating window where that was, at its size, not in the
    /// focused group (AE 26.2.1).
    #[test]
    fn a_panel_closed_in_its_own_floating_window_reopens_there() {
        let mut dock = Dock::new(ae_default());
        dock.undock(&["align".into()], Some(pos2(500.0, 300.0)));
        let window = |d: &Dock| (d.layout.floating[0].pos, d.layout.floating[0].size);
        let before = window(&dock);
        dock.close(&"align".into());
        assert!(dock.layout.floating.is_empty());
        dock.focused = dock.frame_of(&"timeline".into());
        dock.open("align".into());
        assert_eq!(dock.layout.floating.len(), 1);
        assert_eq!(window(&dock), before);
        assert!(dock.layout.root.frame_of(&"align".into()).is_none());
        assert_eq!(dock.focused_panel(), Some(&PanelId::from("align")));
    }

    /// A panel closed in a floating window that stays open goes back into its
    /// group there, at its place among the tabs.
    #[test]
    fn a_panel_closed_beside_others_in_a_floating_window_goes_back_there() {
        let mut dock = Dock::new(ae_default());
        dock.undock(&["align".into()], Some(pos2(500.0, 300.0)));
        let group = dock.frame_of(&"align".into()).unwrap();
        dock.move_panel(&"audio".into(), group, DropZone::Center, None);
        assert_eq!(dock.frame(group).unwrap().tabs.len(), 2);
        dock.close(&"align".into());
        assert_eq!(dock.layout.floating.len(), 1);
        dock.focused = dock.frame_of(&"timeline".into());
        dock.open("align".into());
        assert_eq!(dock.layout.floating.len(), 1);
        let f = dock.frame(group).unwrap();
        assert_eq!(f.tabs[0], PanelId::from("align"));
        assert_eq!(f.tabs[f.active], PanelId::from("align"));
    }

    #[test]
    fn layout_roundtrips_through_json() {
        let mut dock = Dock::new(ae_default());
        dock.undock(&["align".into()], None);
        let json = dock.layout.to_json();
        let back = Dock::from_layout(Layout::from_json(&json).unwrap());
        assert_eq!(back.frame_ids(), dock.frame_ids());
        assert_eq!(back.layout.floating.len(), 1);
        assert!(back.contains(&"align".into()));
        let stack = back.frame_of(&"properties".into()).unwrap();
        assert!(back.frame(stack).unwrap().stacked);
        let ids = back.layout.panel_ids();
        assert_eq!(ids.last().unwrap().as_str(), "align");
        assert!(ids.iter().any(|p| p.as_str() == "timeline"));
    }

    #[test]
    fn panel_id_kind_and_instance() {
        let id = PanelId::new("timeline:comp-1");
        assert_eq!(id.kind(), "timeline");
        assert_eq!(id.instance(), Some("comp-1"));
        let id = PanelId::new("project");
        assert_eq!(id.kind(), "project");
        assert_eq!(id.instance(), None);
    }

    #[test]
    fn close_others_uses_the_selected_tabs_group() {
        let align = Frame::new(&["align"]);
        let properties = Frame::new(&["properties", "info"]);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            assert!(!align.close_others_button(ui).enabled());
            assert!(properties.close_others_button(ui).enabled());
        });
        output.textures_delta.clear();
        assert_eq!(
            crate::i18n::translation("Close Other Panels in Group"),
            Some("关闭组中的其他面板")
        );
    }

    fn run(ctx: &egui::Context, dock: &mut Dock, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1728.0, 1000.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            dock.show(ui, &mut Host);
        });
        out.textures_delta.clear();
    }

    /// Zoom In and Resize: a floating panel's window grows by what the panel
    /// asks and keeps that size; a docked panel's frame is left alone.
    #[test]
    fn panels_can_open_floating_the_first_time() {
        let mut dock = Dock::new(ae_default());
        dock.open_floating("cep.a".into(), vec2(300.0, 200.0));
        let float = &dock.layout.floating[0];
        let Node::Frame(frame) = &float.root else {
            panic!("one group: {:?}", float.root);
        };
        assert_eq!(frame.tabs, [PanelId::from("cep.a")]);
        assert_eq!(float.size, [300.0, 200.0 + metrics::TAB_BAR_H]);
        assert_eq!(dock.focused_panel(), Some(&"cep.a".into()));
        // Open already (docked or floating): it stays where it is.
        dock.open_floating("cep.a".into(), vec2(10.0, 10.0));
        dock.open_floating("timeline".into(), vec2(10.0, 10.0));
        assert_eq!(dock.layout.floating.len(), 1);
    }

    #[test]
    fn floating_windows_grow_for_their_panel() {
        let ctx = egui::Context::default();
        let mut dock = Dock::new(ae_default());
        assert!(!dock.grow_floating(&"timeline".into(), vec2(100.0, 50.0)));
        dock.undock(&["align".into()], Some(pos2(200.0, 200.0)));
        let size = |d: &Dock| d.layout.floating[0].size;
        for _ in 0..3 {
            run(&ctx, &mut dock, Vec::new());
        }
        let before = size(&dock);
        assert!(dock.grow_floating(&"align".into(), vec2(100.0, 50.0)));
        for _ in 0..3 {
            run(&ctx, &mut dock, Vec::new());
        }
        let after = size(&dock);
        assert!(
            (after[0] - before[0] - 100.0).abs() < 1.0 && (after[1] - before[1] - 50.0).abs() < 1.0,
            "{before:?} → {after:?}"
        );
    }

    fn press(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn dragging_a_splitter_resizes() {
        let ctx = crate::testing::ctx_with_fonts();
        let mut dock = Dock::new(ae_default());
        run(&ctx, &mut dock, vec![]);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1728.0, 1000.0));
        let project = rect_of(&dock, screen, "project");
        let x = project.right() + 2.0;
        let y = project.center().y;
        run(&ctx, &mut dock, vec![Event::PointerMoved(pos2(x, y))]);
        run(&ctx, &mut dock, vec![press(pos2(x, y), true)]);
        for dx in [10.0, 30.0, 50.0] {
            run(&ctx, &mut dock, vec![Event::PointerMoved(pos2(x + dx, y))]);
        }
        run(&ctx, &mut dock, vec![press(pos2(x + 50.0, y), false)]);
        let after = rect_of(&dock, screen, "project");
        assert!(
            (after.right() - (project.right() + 50.0)).abs() <= 1.0,
            "{after:?}"
        );
    }

    #[test]
    fn dragging_a_tab_onto_a_frame_edge_redocks() {
        let ctx = crate::testing::ctx_with_fonts();
        let mut dock = Dock::new(ae_default());
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1728.0, 1000.0));
        run(&ctx, &mut dock, vec![]);
        let project = rect_of(&dock, screen, "project");
        let timeline = rect_of(&dock, screen, "timeline");
        let project_frame = dock.frame_of(&"project".into()).unwrap();
        // Second tab ("effect_controls") sits right of "project".
        let tab = dock.tab_rects(&ctx, project_frame);
        let grab = tab
            .get(1)
            .map(|(_, r)| r.center())
            .unwrap_or(project.left_top() + vec2(120.0, 12.0));
        run(&ctx, &mut dock, vec![Event::PointerMoved(grab)]);
        run(&ctx, &mut dock, vec![press(grab, true)]);
        let target = pos2(timeline.right() - 20.0, timeline.center().y);
        for t in [0.1, 0.5, 1.0] {
            let p = grab + (target - grab) * t;
            run(&ctx, &mut dock, vec![Event::PointerMoved(p)]);
        }
        run(&ctx, &mut dock, vec![press(target, false)]);
        run(&ctx, &mut dock, vec![]);
        let ec = dock.frame_of(&"effect_controls".into()).unwrap();
        let tl = dock.frame_of(&"timeline".into()).unwrap();
        assert_ne!(ec, tl);
        let ec_rect = rect_of(&dock, screen, "effect_controls");
        let tl_rect = rect_of(&dock, screen, "timeline");
        assert!(ec_rect.left() > tl_rect.right(), "{ec_rect:?} {tl_rect:?}");
        assert_eq!(
            dock.frame(project_frame).unwrap().tabs,
            vec![PanelId::from("project")]
        );
    }
}

#[cfg(test)]
mod stack_menu_tests {
    use super::*;
    #[test]
    fn solo_and_multi_panel_modes_retain_the_visible_panels() {
        let mut frame = Frame::new(&["info", "preview", "audio"]).stacked(None);
        // AE 26 stacks have full-size headers (28 pt open, 24 pt closed).
        assert!(!frame.small_tabs && frame.expanded(0));
        frame.toggle_solo();
        frame.activate(1);
        assert!(frame.expanded(0) && frame.expanded(1));
        frame.collapse(1);
        assert!(frame.expanded(0) && !frame.expanded(1));
        frame.activate(2);
        frame.toggle_solo();
        assert!(!frame.expanded(0) && frame.expanded(2));
        frame.collapse(2);
        assert!((0..3).all(|i| !frame.expanded(i)));
    }
}

/// Dragging panels, groups and floating windows with real egui pointer
/// events, in a dock below a 60 pt bar (like the app's toolbar) so there is
/// room outside the panels.
#[cfg(test)]
mod drag_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    const SCREEN: Rect = Rect {
        min: Pos2::ZERO,
        max: pos2(1728.0, 1000.0),
    };
    const DOCK: Rect = Rect {
        min: pos2(0.0, 60.0),
        max: pos2(1728.0, 1000.0),
    };

    struct Host;
    impl PanelHost for Host {
        fn tab(&mut self, panel: &PanelId) -> TabInfo {
            TabInfo::new(panel.as_str())
        }
        fn ui(&mut self, ui: &mut Ui, panel: &PanelId) {
            ui.label(panel.as_str());
        }
    }

    fn ae_default() -> Node {
        Node::row(vec![
            (
                1406.0,
                Node::column(vec![
                    (
                        640.0,
                        Node::row(vec![
                            (320.0, Node::tabs(&["project", "effect_controls"])),
                            (1082.0, Node::tabs(&["composition"])),
                        ]),
                    ),
                    (295.0, Node::tabs(&["timeline"])),
                ]),
            ),
            (
                316.0,
                Node::column(vec![
                    (52.0, Node::tabs(&["preview"])),
                    (
                        883.0,
                        Node::frame(
                            Frame::new(&["properties", "align", "audio", "effects"]).stacked(None),
                        ),
                    ),
                ]),
            ),
        ])
    }

    struct Rig {
        ctx: egui::Context,
        dock: Dock,
    }

    impl Rig {
        fn new() -> Self {
            let mut rig = Rig {
                ctx: crate::testing::ctx_with_fonts(),
                dock: Dock::new(ae_default()),
            };
            rig.pass(Vec::new());
            rig
        }

        /// `panel` alone in a floating window with its corner at `corner`,
        /// 240 × 160 pt of panels.
        fn float(&mut self, panel: &str, corner: Pos2) {
            self.dock.undock(&[panel.into()], Some(corner));
            if let Some(f) = self
                .dock
                .layout
                .floating
                .iter_mut()
                .find(|f| f.root.frame_of(&panel.into()).is_some())
            {
                f.size = [240.0, 160.0];
            }
            for _ in 0..3 {
                self.pass(Vec::new());
            }
        }

        fn pass(&mut self, events: Vec<Event>) -> Vec<egui::epaint::ClippedShape> {
            let input = RawInput {
                screen_rect: Some(SCREEN),
                events,
                ..Default::default()
            };
            let dock = &mut self.dock;
            let mut out = self.ctx.run_ui(input, |ui| {
                let mut child = ui.new_child(UiBuilder::new().max_rect(DOCK));
                dock.show(&mut child, &mut Host);
            });
            out.textures_delta.clear();
            out.shapes
        }

        fn frame(&self, panel: &str) -> FrameId {
            self.dock.frame_of(&panel.into()).unwrap()
        }

        /// The zones of the group holding `panel`, as drawn last.
        fn zones(&self, panel: &str) -> FrameZones {
            let fid = self.frame(panel);
            self.dock
                .targets
                .iter()
                .find(|t| t.frame == fid)
                .unwrap()
                .zones
        }

        fn rect(&self, panel: &str) -> Rect {
            self.zones(panel).frame
        }

        /// The middle of `panel`'s tab.
        fn tab(&self, panel: &str) -> Pos2 {
            let fid = self.frame(panel);
            let index = self
                .dock
                .frame(fid)
                .unwrap()
                .tabs
                .iter()
                .position(|t| t.as_str() == panel)
                .unwrap();
            self.dock
                .tab_rects(&self.ctx, fid)
                .into_iter()
                .find(|(i, _)| *i == index)
                .unwrap()
                .1
                .center()
        }

        fn tabs(&self, panel: &str) -> Vec<&str> {
            let f = self.dock.frame(self.frame(panel)).unwrap();
            f.tabs.iter().map(PanelId::as_str).collect()
        }

        /// Presses at `from` and moves to `to` with `modifiers` held, without
        /// releasing.
        fn hold(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
            self.pass(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(from),
            ]);
            self.pass(vec![button(from, true, modifiers)]);
            for t in [0.05, 0.1, 0.3, 0.6, 0.9, 1.0] {
                self.pass(vec![Event::PointerMoved(from + (to - from) * t)]);
            }
            self.pass(Vec::new());
        }

        fn release(&mut self, at: Pos2, modifiers: Modifiers) {
            self.pass(vec![button(at, false, modifiers)]);
            self.pass(vec![Event::ModifiersChanged(Modifiers::NONE)]);
            self.pass(Vec::new());
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.hold(from, to, Modifiers::NONE);
            self.release(to, Modifiers::NONE);
        }
    }

    fn button(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        }
    }

    /// A point well inside each zone of a group.
    fn zone_point(z: &FrameZones, zone: Option<DropZone>) -> Pos2 {
        let (c, i) = (z.content, z.center);
        match zone {
            None => pos2(z.frame.right() - 30.0, z.frame.top() + 12.0),
            Some(DropZone::Center) => i.center(),
            Some(DropZone::Left) => pos2(c.left() + 15.0, c.center().y),
            Some(DropZone::Right) => pos2(c.right() - 15.0, c.center().y),
            Some(DropZone::Top) => pos2(c.center().x, c.top() + 15.0),
            Some(DropZone::Bottom) => pos2(c.center().x, c.bottom() - 15.0),
        }
    }

    /// (The panels of both are equally dark.)
    #[test]
    fn a_floating_window_stands_out_from_what_is_below() {
        let mut rig = Rig::new();
        rig.float("audio", pos2(600.0, 300.0));
        let shapes = rig.pass(Vec::new());
        let size = Vec2::from(rig.dock.layout.floating[0].size);
        let window = Rect::from_min_size(
            pos2(600.0, 300.0),
            size + vec2(0.0, metrics::FLOATING_TITLE_H),
        );
        let find = |down: f32, what: &dyn Fn(&egui::epaint::RectShape) -> bool| {
            let at = window.translate(vec2(0.0, down));
            shapes.iter().position(|s| {
                matches!(&s.shape, egui::Shape::Rect(r) if r.rect == at && what(r))
                    && s.clip_rect.contains_rect(window.expand(1.0))
            })
        };
        let shadow = find(6.0, &|r| {
            r.fill == color::FLOATING_SHADOW && r.blur_width > 0.0
        });
        let edge = find(0.0, &|r| {
            r.stroke == Stroke::new(1.0, color::FLOATING_EDGE)
                && r.stroke_kind == egui::StrokeKind::Outside
        });
        assert!(shadow.is_some() && shadow < edge, "{shadow:?} {edge:?}");
        let (shadow, panel) = (color::FLOATING_SHADOW, color::PANEL);
        for a in [
            theme::Appearance::Darkest,
            theme::Appearance::Dark,
            theme::Appearance::Light,
        ] {
            assert_eq!(theme::adjust(shadow, a), shadow, "dark in every theme");
            let (edge, panel) = (
                theme::adjust(color::FLOATING_EDGE, a),
                theme::adjust(panel, a),
            );
            assert!(edge.r().abs_diff(panel.r()) > 50, "{edge:?} on {panel:?}");
        }
    }

    /// AE: a floating panel dragged by its tab onto a docked group's center
    /// or tab row joins its tabs (the center: last; the free part of the tab
    /// row: first, as AE 26.2.1 does); onto a side, it docks on that side.
    /// Its window, left empty, closes.
    #[test]
    fn a_floating_panel_docks_in_each_zone_of_a_group() {
        for zone in [
            None,
            Some(DropZone::Center),
            Some(DropZone::Left),
            Some(DropZone::Right),
            Some(DropZone::Top),
            Some(DropZone::Bottom),
        ] {
            let mut rig = Rig::new();
            rig.float("align", pos2(20.0, 780.0));
            assert_eq!(rig.dock.layout.floating.len(), 1);
            let comp = rig.frame("composition");
            let before = rig.rect("composition");
            let to = zone_point(&rig.zones("composition"), zone);
            rig.drag(rig.tab("align"), to);
            assert!(rig.dock.layout.floating.is_empty(), "{zone:?}");
            match zone {
                None => {
                    assert_eq!(rig.frame("align"), comp);
                    assert_eq!(rig.tabs("composition"), ["align", "composition"]);
                    assert_eq!(rig.rect("composition"), before);
                }
                Some(DropZone::Center) => {
                    assert_eq!(rig.frame("align"), comp);
                    assert_eq!(rig.tabs("composition"), ["composition", "align"]);
                    assert_eq!(rig.rect("composition"), before);
                }
                Some(side) => {
                    assert_ne!(rig.frame("align"), comp);
                    let (a, c) = (rig.rect("align"), rig.rect("composition"));
                    // The two share what the group had, split on that side.
                    let shared = a.union(c);
                    assert!((shared.width() - before.width()).abs() <= 5.0, "{side:?}");
                    assert!((shared.height() - before.height()).abs() <= 5.0, "{side:?}");
                    let beside = match side {
                        DropZone::Left => a.right() <= c.left(),
                        DropZone::Right => a.left() >= c.right(),
                        DropZone::Top => a.bottom() <= c.top(),
                        _ => a.top() >= c.bottom(),
                    };
                    assert!(beside, "{side:?}: {a:?} {c:?}");
                }
            }
        }
    }

    /// While a floating window's only panel is dragged, the window follows
    /// the pointer, translucent above the zones; let go away from the
    /// panels (over the toolbar, or out of the app window) it stays
    /// floating where it was dropped.
    #[test]
    fn released_away_from_the_panels_a_floating_window_stays_floating() {
        let mut rig = Rig::new();
        rig.float("align", pos2(400.0, 700.0));
        let start = Pos2::from(rig.dock.layout.floating[0].pos.unwrap());
        let grab = rig.tab("align");
        // Over the bar above the panels.
        let to = pos2(900.0, 50.0);
        rig.hold(grab, to, Modifiers::NONE);
        let moved = Pos2::from(rig.dock.layout.floating[0].pos.unwrap());
        assert!(
            ((moved - start) - (to - grab)).length() < 1.0,
            "{start:?} → {moved:?}"
        );
        let drawn = rig.dock.windows[0];
        assert_eq!(drawn.layer.order, Order::Tooltip);
        // The window under the pointer does not hide the panels below it.
        let comp = rig.zones("composition");
        rig.pass(vec![Event::PointerMoved(comp.center.center())]);
        let drop = rig.dock.drag.clone().and_then(|d| {
            rig.dock
                .drop_at(&rig.ctx, &d, comp.center.center(), false)
                .map(|(drop, _)| drop)
        });
        assert_eq!(
            drop,
            Some(Landing::Frame(
                rig.frame("composition"),
                DropZone::Center,
                None
            ))
        );
        rig.pass(vec![Event::PointerMoved(to)]);
        rig.release(to, Modifiers::NONE);
        assert_eq!(rig.dock.layout.floating.len(), 1);
        assert_eq!(rig.dock.windows[0].layer.order, Order::Middle);
        let left = Pos2::from(rig.dock.layout.floating[0].pos.unwrap());
        assert!(((left - start) - (to - grab)).length() < 1.0, "{left:?}");
        assert!(rig.dock.layout.root.frame_of(&"align".into()).is_none());

        // Out of the app window: it stays floating, kept on screen.
        let grab = rig.tab("align");
        rig.drag(grab, pos2(1900.0, 500.0));
        assert_eq!(rig.dock.layout.floating.len(), 1);
        assert!(rig.dock.layout.root.frame_of(&"align".into()).is_none());
    }

    /// AE 26.2.1: dropped on a group's tab row, the tab goes before the tab
    /// under the pointer; on the free part of the row, last on its own row
    /// and first on another group's.
    #[test]
    fn tab_row_drops_insert_at_the_pointer() {
        let mut rig = Rig::new();
        // Between Project and Effect Controls.
        let to = pos2(
            (rig.tab("project").x + rig.tab("effect_controls").x) / 2.0 + 10.0,
            rig.tab("project").y,
        );
        rig.drag(rig.tab("timeline"), to);
        assert_eq!(
            rig.tabs("project"),
            ["project", "timeline", "effect_controls"]
        );
        // Before the first tab.
        let first = rig.zones("project").frame.left() + 4.0;
        rig.drag(
            rig.tab("effect_controls"),
            pos2(first, rig.tab("project").y),
        );
        assert_eq!(
            rig.tabs("project"),
            ["effect_controls", "project", "timeline"]
        );
        // Along its own row, to the end.
        let end = rig.zones("project").frame.right() - 20.0;
        rig.drag(rig.tab("effect_controls"), pos2(end, rig.tab("project").y));
        assert_eq!(
            rig.tabs("project"),
            ["project", "timeline", "effect_controls"]
        );
        // From a floating window, after the first tab.
        rig.float("audio", pos2(900.0, 700.0));
        let between = (rig.tab("project").x + rig.tab("timeline").x) / 2.0 + 10.0;
        rig.drag(rig.tab("audio"), pos2(between, rig.tab("project").y));
        assert_eq!(
            rig.tabs("project"),
            ["project", "audio", "timeline", "effect_controls"]
        );
        // The free part of another group's row.
        let free = rig.zones("project").frame.right() - 20.0;
        rig.drag(rig.tab("preview"), pos2(free, rig.tab("project").y));
        assert_eq!(
            rig.tabs("project"),
            ["preview", "project", "audio", "timeline", "effect_controls"]
        );
    }

    /// Adobe help: Command (macOS) / Ctrl held while dragging opens the
    /// panel in a new floating window where it is released. AE 26.2.1 takes
    /// it out of its group at once and moves it as a translucent window;
    /// letting go of the key brings the zones back.
    #[test]
    fn command_drag_floats_a_docked_panel() {
        let mut rig = Rig::new();
        let to = rig.zones("composition").center.center();
        rig.hold(rig.tab("effect_controls"), to, Modifiers::COMMAND);
        assert_eq!(rig.tabs("project"), ["project"]);
        assert_eq!(rig.dock.layout.floating.len(), 1);
        assert_eq!(rig.dock.windows[0].layer.order, Order::Tooltip);
        rig.release(to, Modifiers::COMMAND);
        assert_eq!(rig.dock.layout.floating.len(), 1);
        let fl = &rig.dock.layout.floating[0];
        assert!(fl.root.frame_of(&"effect_controls".into()).is_some());
        let corner = Pos2::from(fl.pos.unwrap());
        // egui keeps windows on whole points.
        assert!(
            (corner - (to - Vec2::from(ae::FLOAT_GRAB))).length() <= 1.0,
            "{corner:?}"
        );
        assert_eq!(rig.tabs("project"), ["project"]);

        // Command let go during the drag: the zones dock it.
        let mut rig = Rig::new();
        let to = rig.zones("timeline").center.center();
        rig.hold(rig.tab("effect_controls"), to, Modifiers::COMMAND);
        rig.pass(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        rig.pass(vec![Event::PointerMoved(to + vec2(1.0, 0.0))]);
        rig.release(to, Modifiers::NONE);
        assert!(rig.dock.layout.floating.is_empty());
        assert_eq!(rig.tabs("timeline"), ["timeline", "effect_controls"]);
    }

    /// Adobe help: docking zones along the edges of a window dock the panel
    /// along the whole edge.
    #[test]
    fn window_edges_dock_along_the_whole_edge() {
        let mut rig = Rig::new();
        rig.drag(rig.tab("preview"), pos2(DOCK.left() + 3.0, 500.0));
        let preview = rig.rect("preview");
        assert_eq!(preview.left(), DOCK.left());
        assert_eq!(
            (preview.top(), preview.bottom()),
            (DOCK.top(), DOCK.bottom())
        );
        assert!(rig.rect("project").left() > preview.right());
        rig.drag(rig.tab("timeline"), pos2(900.0, DOCK.bottom() - 3.0));
        let timeline = rig.rect("timeline");
        assert_eq!(timeline.bottom(), DOCK.bottom());
        assert_eq!(
            (timeline.left(), timeline.right()),
            (DOCK.left(), DOCK.right())
        );
    }

    /// Adobe help: the group gripper moves the whole group; the group keeps
    /// its id and its tabs.
    #[test]
    fn the_group_gripper_moves_the_whole_group() {
        let mut rig = Rig::new();
        let group = rig.frame("project");
        let grip = pos2(rig.rect("project").right() - 20.0, rig.tab("project").y);
        let to = zone_point(&rig.zones("timeline"), Some(DropZone::Right));
        rig.drag(grip, to);
        assert_eq!(rig.frame("project"), group);
        assert_eq!(rig.tabs("project"), ["project", "effect_controls"]);
        assert!(rig.rect("project").left() >= rig.rect("timeline").right());
        // Into another group's center: its panels join that group's tabs.
        let grip = pos2(rig.rect("project").right() - 20.0, rig.tab("project").y);
        rig.drag(grip, rig.zones("composition").center.center());
        assert_eq!(
            rig.tabs("composition"),
            ["composition", "project", "effect_controls"]
        );
    }

    /// A floating window docks like the main window: a panel dropped on a
    /// side of its group splits the window.
    #[test]
    fn a_panel_dropped_on_a_floating_groups_side_splits_the_window() {
        let mut rig = Rig::new();
        rig.float("align", pos2(700.0, 300.0));
        rig.dock.layout.floating[0].size = [400.0, 300.0];
        for _ in 0..3 {
            rig.pass(Vec::new());
        }
        let to = zone_point(&rig.zones("align"), Some(DropZone::Right));
        rig.drag(rig.tab("timeline"), to);
        assert_eq!(rig.dock.layout.floating.len(), 1);
        let Node::Split { axis, children, .. } = &rig.dock.layout.floating[0].root else {
            panic!("{:?}", rig.dock.layout.floating[0].root);
        };
        assert_eq!(*axis, Axis::Row);
        assert_eq!(first_tab(&children[0]), Some("align".into()));
        assert_eq!(first_tab(&children[1]), Some("timeline".into()));
        assert!(rig.rect("timeline").left() > rig.rect("align").right());
        // Its center groups.
        rig.drag(rig.tab("preview"), rig.zones("align").center.center());
        assert_eq!(rig.tabs("align"), ["align", "preview"]);
    }

    /// Esc while dragging: nothing moves, a dragged window goes back.
    #[test]
    fn escape_cancels_a_drag() {
        let mut rig = Rig::new();
        rig.float("align", pos2(400.0, 700.0));
        let start = rig.dock.layout.floating[0].pos;
        let to = rig.zones("composition").center.center();
        rig.hold(rig.tab("align"), to, Modifiers::NONE);
        rig.pass(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        rig.release(to, Modifiers::NONE);
        assert_eq!(rig.dock.layout.floating.len(), 1);
        assert_eq!(rig.dock.layout.floating[0].pos, start);
    }

    /// A layout with a split floating window saves and loads unchanged;
    /// layouts saved before floating windows could split still load.
    #[test]
    fn layouts_with_split_floating_windows_roundtrip() {
        let mut rig = Rig::new();
        rig.float("align", pos2(700.0, 300.0));
        let align = rig.frame("align");
        rig.dock
            .move_panel(&"audio".into(), align, DropZone::Bottom, None);
        let json = rig.dock.layout.to_json();
        let back = Dock::from_layout(Layout::from_json(&json).unwrap());
        assert_eq!(back.layout, rig.dock.layout);
        assert_eq!(back.layout.to_json(), json);
        assert!(matches!(back.layout.floating[0].root, Node::Split { .. }));
        assert_eq!(
            back.frame_of(&"audio".into()),
            rig.dock.frame_of(&"audio".into())
        );

        let old = r#"{"root":{"frame":{"id":1,"tabs":["project"],"active":0}},
            "floating":[{"frame":{"id":2,"tabs":["info","audio"],"active":1},
            "pos":[10.0,20.0],"size":[300.0,200.0]}]}"#;
        let dock = Dock::from_layout(Layout::from_json(old).unwrap());
        let fl = &dock.layout.floating[0];
        let Node::Frame(f) = &fl.root else {
            panic!("{:?}", fl.root);
        };
        assert_eq!((f.id, f.active), (FrameId(2), 1));
        assert_eq!(fl.pos, Some([10.0, 20.0]));
        assert_eq!(dock.layout.panel_ids().len(), 3);
    }
}

/// Floating panels as OS windows (egui's immediate viewports), with a
/// headless backend standing in for the app's: each window's place and
/// size on the screen come from `WINDOWS`.
#[cfg(test)]
mod native_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, ViewportInfo};
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        /// What each floating window reports (by viewport): its inner rect
        /// on the screen, and whether the user closed it.
        static WINDOWS: RefCell<HashMap<ViewportId, (Rect, bool)>> = RefCell::default();
        /// The builders the dock gave each window last.
        static BUILT: RefCell<HashMap<ViewportId, ViewportBuilder>> = RefCell::default();
        /// Pointer events for a window's next pass.
        static EVENTS: RefCell<HashMap<ViewportId, Vec<Event>>> = RefCell::default();
    }

    const SCREEN: Rect = Rect {
        min: Pos2::ZERO,
        max: pos2(1920.0, 1080.0),
    };
    /// The main window on the screen (its panels from its top left).
    const MAIN: Rect = Rect {
        min: pos2(100.0, 50.0),
        max: pos2(1500.0, 950.0),
    };

    struct Host(Vec<PanelId>);
    impl PanelHost for Host {
        fn tab(&mut self, panel: &PanelId) -> TabInfo {
            TabInfo::new(panel.as_str())
        }
        fn ui(&mut self, ui: &mut Ui, panel: &PanelId) {
            ui.label(panel.as_str());
        }
        fn on_close(&mut self, panel: &PanelId) {
            self.0.push(panel.clone());
        }
    }

    fn info(inner: Rect, close: bool) -> ViewportInfo {
        ViewportInfo {
            inner_rect: Some(inner),
            outer_rect: Some(inner.with_min_y(inner.min.y - 28.0)),
            events: if close {
                vec![egui::ViewportEvent::Close]
            } else {
                Vec::new()
            },
            ..Default::default()
        }
    }

    fn context() -> egui::Context {
        let ctx = crate::testing::ctx_with_fonts();
        ctx.set_embed_viewports(false);
        egui::Context::set_immediate_viewport_renderer(|ctx, viewport| {
            let egui::ImmediateViewport {
                ids,
                builder,
                mut viewport_ui_cb,
            } = viewport;
            let before = BUILT.with(|b| b.borrow_mut().insert(ids.this, builder.clone()));
            // A new window opens where it was asked to; asked to go elsewhere,
            // it moves (an OS would).
            let (inner, close) = WINDOWS.with(|w| {
                let mut windows = w.borrow_mut();
                let window = windows.entry(ids.this).or_insert_with(|| {
                    let corner = builder.position.unwrap_or_default() + vec2(0.0, 28.0);
                    let size = builder.inner_size.unwrap_or(vec2(300.0, 200.0));
                    (Rect::from_min_size(corner, size), false)
                });
                if let (Some(was), Some(now)) = (before.and_then(|b| b.position), builder.position)
                    && was != now
                {
                    window.0 = Rect::from_min_size(now + vec2(0.0, 28.0), window.0.size());
                }
                *window
            });
            let events = EVENTS.with(|e| e.borrow_mut().remove(&ids.this).unwrap_or_default());
            let input = RawInput {
                viewport_id: ids.this,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, inner.size())),
                viewports: [
                    (ViewportId::ROOT, info(MAIN, false)),
                    (ids.this, info(inner, close)),
                ]
                .into_iter()
                .collect(),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| viewport_ui_cb(ui));
            out.textures_delta.clear();
        });
        crate::dock::set_screens(&ctx, vec![SCREEN]);
        ctx
    }

    fn pass(ctx: &egui::Context, dock: &mut Dock, host: &mut Host, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN.size())),
            viewports: [(ViewportId::ROOT, info(MAIN, false))]
                .into_iter()
                .collect(),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| dock.show(ui, host));
        out.textures_delta.clear();
    }

    fn layout() -> Node {
        Node::row(vec![
            (1.0, Node::tabs(&["project", "effect_controls"])),
            (3.0, Node::tabs(&["composition"])),
        ])
    }

    fn window_of(dock: &Dock, panel: &str) -> u32 {
        dock.layout
            .floating
            .iter()
            .find(|f| f.root.frame_of(&panel.into()).is_some())
            .unwrap()
            .window
    }

    /// A floating panel opens where its layout put it on the screen; a place
    /// off every screen (a screen unplugged since) moves over the main window.
    #[test]
    fn floating_windows_open_where_saved_or_over_the_main_window() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.layout.floating = vec![
            FloatingFrame::new(Frame::new(&["info"]), Some([200.0, 120.0]), [240.0, 160.0]),
            FloatingFrame::new(
                Frame::new(&["audio"]),
                Some([2600.0, 300.0]),
                [240.0, 160.0],
            ),
        ];
        dock = Dock::from_layout(dock.layout.clone());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let info = dock.layout.floating[0].pos.unwrap();
        assert_eq!(info, [200.0, 120.0]);
        let audio = Pos2::from(dock.layout.floating[1].pos.unwrap());
        assert!(MAIN.contains(audio), "{audio:?}");
        assert!(SCREEN.contains(audio + vec2(240.0, 30.0)), "{audio:?}");
        // The dock asked for windows there, untitled as AE's are.
        let vid = dock.viewport_id(window_of(&dock, "info"));
        let built = BUILT.with(|b| b.borrow().get(&vid).cloned()).unwrap();
        assert_eq!(built.position, Some(pos2(200.0, 120.0)));
        assert_eq!(built.inner_size, Some(vec2(240.0, 160.0) + bar()));
        assert_eq!(built.title_shown, Some(false));
    }

    /// Moved or resized by the user, the window's place and size go into
    /// the layout, which saves and loads them.
    #[test]
    fn a_moved_floating_window_keeps_its_place_in_the_layout() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.open_floating("info".into(), vec2(240.0, 160.0));
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "info"));
        let moved = Rect::from_min_size(pos2(1600.0, 700.0), vec2(300.0, 250.0) + bar());
        WINDOWS.with(|w| w.borrow_mut().insert(vid, (moved, false)));
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let fl = &dock.layout.floating[0];
        assert_eq!(fl.size, [300.0, 250.0]);
        assert_eq!(fl.pos, Some([1600.0, 672.0]));
        let back = Layout::from_json(&dock.layout.to_json()).unwrap();
        assert_eq!(back.floating[0].pos, Some([1600.0, 672.0]));
        assert_eq!(back.floating[0].size, [300.0, 250.0]);
    }

    /// Zoom In and Resize grows a floating window by what its panel asks;
    /// the window stays resizable (no size held fixed).
    #[test]
    fn a_floating_window_grows_and_stays_resizable() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.open_floating("info".into(), vec2(240.0, 160.0));
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "info"));
        let before = dock.layout.floating[0].size;
        assert!(dock.grow_floating(&"info".into(), vec2(100.0, 50.0)));
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let built = BUILT.with(|b| b.borrow().get(&vid).cloned()).unwrap();
        assert_eq!(
            built.inner_size,
            Some(vec2(before[0] + 100.0, before[1] + 50.0) + bar())
        );
        assert_eq!(built.max_inner_size, None);
        assert_eq!(built.min_inner_size, Some(vec2(120.0, 80.0) + bar()));
    }

    /// The title bar the app draws at the top of a floating window (macOS).
    fn bar() -> Vec2 {
        vec2(0.0, crate::titlebar::height())
    }

    /// On macOS the window's title bar is AE's: the strip is above the
    /// panels, its close button closes the window, and dragged beside the
    /// buttons it moves the window as a system title bar does.
    #[test]
    fn a_floating_windows_title_bar_closes_and_moves_it() {
        if bar().y == 0.0 {
            return;
        }
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.open_floating("info".into(), vec2(240.0, 160.0));
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "info"));
        let mut asked = |events: Vec<Event>| {
            EVENTS.with(|e| e.borrow_mut().insert(vid, events));
            let main = info(MAIN, false);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN.size())),
                viewports: [(ViewportId::ROOT, main)].into_iter().collect(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| dock.show(ui, &mut host));
            out.textures_delta.clear();
            assert_eq!(dock.windows[0].area.min.y, bar().y);
            out.viewport_output.remove(&vid).unwrap().commands
        };
        let close = pos2(13.0, 13.0);
        asked(vec![Event::PointerMoved(close)]);
        asked(vec![button(close, true)]);
        assert_eq!(
            asked(vec![button(close, false)]),
            [egui::ViewportCommand::Close]
        );
        let beside = pos2(150.0, 12.0);
        asked(vec![Event::PointerMoved(beside)]);
        asked(vec![button(beside, true)]);
        assert_eq!(
            asked(vec![Event::PointerMoved(beside + vec2(20.0, 5.0))]),
            [egui::ViewportCommand::StartDrag]
        );
    }

    /// Closing a floating window closes its panels (AE).
    #[test]
    fn closing_a_floating_window_closes_its_panels() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.undock(&["effect_controls".into()], Some(pos2(600.0, 400.0)));
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "effect_controls"));
        WINDOWS.with(|w| w.borrow_mut().get_mut(&vid).unwrap().1 = true);
        pass(&ctx, &mut dock, &mut host, Vec::new());
        assert!(dock.layout.floating.is_empty());
        assert_eq!(host.0, [PanelId::from("effect_controls")]);
        assert!(!dock.contains(&"effect_controls".into()));
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// The zones of the group holding `panel`, and where its window's
    /// panels start on the screen.
    fn zones_of(dock: &Dock, panel: &str) -> (FrameZones, Vec2) {
        let fid = dock.frame_of(&panel.into()).unwrap();
        let target = dock.targets.iter().find(|t| t.frame == fid).unwrap();
        let origin = match target.tree {
            Tree::Main => MAIN.min.to_vec2(),
            Tree::Floating(w) => {
                let vid = dock.viewport_id(w);
                WINDOWS.with(|ws| ws.borrow()[&vid].0.min.to_vec2())
            }
        };
        (target.zones, origin)
    }

    /// The middle of `panel`'s tab, in its window's points.
    fn tab_of(ctx: &egui::Context, dock: &Dock, panel: &str) -> Pos2 {
        let fid = dock.frame_of(&panel.into()).unwrap();
        let index = dock
            .frame(fid)
            .unwrap()
            .tabs
            .iter()
            .position(|t| t.as_str() == panel)
            .unwrap();
        dock.tab_rects(ctx, fid)
            .into_iter()
            .find(|(i, _)| *i == index)
            .unwrap()
            .1
            .center()
    }

    /// Drags from `from` (in the window of `viewport`, `origin` its panels'
    /// place on the screen) to `to` on the screen, as the OS reports it.
    #[allow(clippy::too_many_arguments)]
    fn drag_across(
        ctx: &egui::Context,
        dock: &mut Dock,
        host: &mut Host,
        viewport: ViewportId,
        origin: Vec2,
        from: Pos2,
        to: Pos2,
        check: impl Fn(&egui::Context, &Dock),
    ) {
        let send = |events: Vec<Event>| {
            if viewport == ViewportId::ROOT {
                events
            } else {
                EVENTS.with(|e| e.borrow_mut().insert(viewport, events));
                Vec::new()
            }
        };
        pass(ctx, dock, host, send(vec![Event::PointerMoved(from)]));
        pass(ctx, dock, host, send(vec![button(from, true)]));
        let start = from + origin;
        for t in [0.05, 0.2, 0.5, 0.8, 1.0, 1.0] {
            let screen = start + (to - start) * t;
            crate::dock::set_pointer(
                ctx,
                Some(ScreenPointer {
                    pos: screen,
                    down: true,
                }),
            );
            pass(
                ctx,
                dock,
                host,
                send(vec![Event::PointerMoved(screen - origin)]),
            );
        }
        check(ctx, dock);
        crate::dock::set_pointer(
            ctx,
            Some(ScreenPointer {
                pos: to,
                down: false,
            }),
        );
        pass(ctx, dock, host, send(vec![button(to - origin, false)]));
        crate::dock::set_pointer(ctx, None);
        pass(ctx, dock, host, Vec::new());
        pass(ctx, dock, host, Vec::new());
    }

    /// AE: a floating window's only panel dragged by its tab moves the whole
    /// window with the pointer, translucent; let go over the main window's
    /// Composition panel it docks there and the window closes.
    #[test]
    fn a_floating_window_dragged_onto_the_main_window_docks() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.undock(&["info".into()], Some(pos2(1550.0, 300.0)));
        dock.layout.floating[0].size = [240.0, 160.0];
        pass(&ctx, &mut dock, &mut host, Vec::new());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "info"));
        let (_, origin) = zones_of(&dock, "info");
        let (comp, main) = zones_of(&dock, "composition");
        let to = comp.center.center() + main;
        let from = tab_of(&ctx, &dock, "info");
        let start = dock.layout.floating[0].pos.unwrap();
        drag_across(
            &ctx,
            &mut dock,
            &mut host,
            vid,
            origin,
            from,
            to,
            |ctx, dock| {
                assert_eq!(translucent_window(ctx), Some(vid));
                assert!(dragging(ctx));
                let pos = Pos2::from(dock.layout.floating[0].pos.unwrap());
                let moved = to - (from + origin);
                assert!(
                    (pos - (Pos2::from(start) + moved)).length() < 1.0,
                    "{pos:?}"
                );
            },
        );
        assert!(dock.layout.floating.is_empty());
        let comp = dock
            .frame(dock.frame_of(&"composition".into()).unwrap())
            .unwrap();
        assert_eq!(comp.tabs, ["composition", "info"].map(PanelId::from));
        assert_eq!(translucent_window(&ctx), None);
        assert!(!dragging(&ctx));
    }

    /// A docked panel dragged onto a floating window's group: the window
    /// shows the zones; on a side the panel docks beside the group in that
    /// window.
    #[test]
    fn a_docked_panel_dragged_onto_a_floating_window_docks_in_it() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.undock(&["info".into()], Some(pos2(1500.0, 300.0)));
        dock.layout.floating[0].size = [380.0, 300.0];
        pass(&ctx, &mut dock, &mut host, Vec::new());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let (info, origin) = zones_of(&dock, "info");
        // Past the window's own 20 pt edge strip, in the right trapezoid.
        let to = pos2(info.content.right() - 30.0, info.content.center().y) + origin;
        let from = tab_of(&ctx, &dock, "effect_controls");
        drag_across(
            &ctx,
            &mut dock,
            &mut host,
            ViewportId::ROOT,
            MAIN.min.to_vec2(),
            from,
            to,
            |ctx, dock| {
                assert_eq!(translucent_window(ctx), None);
                assert_eq!(
                    dock.native.over,
                    Some(Tree::Floating(dock.layout.floating[0].window))
                );
                assert_eq!(
                    dock.native.landing,
                    Some(Landing::Frame(
                        dock.frame_of(&"info".into()).unwrap(),
                        DropZone::Right,
                        None
                    ))
                );
            },
        );
        assert_eq!(dock.layout.floating.len(), 1);
        let Node::Split { axis, children, .. } = &dock.layout.floating[0].root else {
            panic!("{:?}", dock.layout.floating[0].root);
        };
        assert_eq!(*axis, Axis::Row);
        assert_eq!(first_tab(&children[1]), Some("effect_controls".into()));
        let project = dock
            .frame(dock.frame_of(&"project".into()).unwrap())
            .unwrap();
        assert_eq!(project.tabs, [PanelId::from("project")]);
    }

    /// Let go out of every window, a docked panel floats there; a floating
    /// window being moved stays where it was let go.
    #[test]
    fn let_go_out_of_every_window_a_panel_floats_there() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let from = tab_of(&ctx, &dock, "effect_controls");
        let to = pos2(1700.0, 980.0);
        drag_across(
            &ctx,
            &mut dock,
            &mut host,
            ViewportId::ROOT,
            MAIN.min.to_vec2(),
            from,
            to,
            |_, _| {},
        );
        assert_eq!(dock.layout.floating.len(), 1);
        let corner = Pos2::from(dock.layout.floating[0].pos.unwrap());
        assert!(
            (corner - (to - Vec2::from(ae::FLOAT_GRAB))).length() < 1.0,
            "{corner:?}"
        );
        // The new window moved by its tab, let go on the desktop.
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "effect_controls"));
        let (_, origin) = zones_of(&dock, "effect_controls");
        let from = tab_of(&ctx, &dock, "effect_controls");
        let to = pos2(1650.0, 80.0);
        drag_across(&ctx, &mut dock, &mut host, vid, origin, from, to, |_, _| {});
        assert_eq!(dock.layout.floating.len(), 1);
        let corner = Pos2::from(dock.layout.floating[0].pos.unwrap());
        let expected = to - (from + origin - Pos2::from(dock.layout.floating[0].pos.unwrap()));
        assert!(SCREEN.contains(corner), "{corner:?} {expected:?}");
        assert!(
            dock.layout
                .root
                .frame_of(&"effect_controls".into())
                .is_none()
        );
    }

    /// Two screens: the main one, and one to its left and above it (negative
    /// coordinates on the desktop), as with a second monitor placed so.
    const LEFT: Rect = Rect {
        min: pos2(-1280.0, -300.0),
        max: pos2(0.0, 724.0),
    };

    /// A floating window saved on the left screen opens there; with that
    /// screen unplugged it moves over the main window; its place survives
    /// saving and loading.
    #[test]
    fn floating_windows_on_another_screen() {
        let ctx = context();
        crate::dock::set_screens(&ctx, vec![SCREEN, LEFT]);
        let mut host = Host(Vec::new());
        let layout = Layout {
            root: layout(),
            floating: vec![FloatingFrame::new(
                Frame::new(&["info"]),
                Some([-900.0, -200.0]),
                [240.0, 160.0],
            )],
        };
        let json = layout.to_json();
        let mut dock = Dock::from_layout(Layout::from_json(&json).unwrap());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        assert_eq!(dock.layout.floating[0].pos, Some([-900.0, -200.0]));
        let back = Layout::from_json(&dock.layout.to_json()).unwrap();
        assert_eq!(back.floating[0].pos, Some([-900.0, -200.0]));

        // The left screen unplugged: the same layout opens over the main window.
        let ctx = context();
        crate::dock::set_screens(&ctx, vec![SCREEN]);
        let mut dock = Dock::from_layout(Layout::from_json(&json).unwrap());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let corner = Pos2::from(dock.layout.floating[0].pos.unwrap());
        assert!(MAIN.contains(corner), "{corner:?}");
    }

    /// Dragged from the main screen onto the left one: a floating window
    /// follows the pointer there and stays; a docked panel let go there opens
    /// a floating window there.
    #[test]
    fn dragging_onto_another_screen() {
        let ctx = context();
        crate::dock::set_screens(&ctx, vec![SCREEN, LEFT]);
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        dock.undock(&["info".into()], Some(pos2(1500.0, 300.0)));
        dock.layout.floating[0].size = [240.0, 160.0];
        pass(&ctx, &mut dock, &mut host, Vec::new());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let vid = dock.viewport_id(window_of(&dock, "info"));
        let (_, origin) = zones_of(&dock, "info");
        let from = tab_of(&ctx, &dock, "info");
        let to = pos2(-700.0, 100.0);
        drag_across(&ctx, &mut dock, &mut host, vid, origin, from, to, |_, _| {});
        assert_eq!(dock.layout.floating.len(), 1);
        let corner = Pos2::from(dock.layout.floating[0].pos.unwrap());
        let grab = from + origin - pos2(1500.0, 300.0);
        assert!((corner - (to - grab)).length() < 1.0, "{corner:?}");
        assert!(LEFT.contains(corner), "{corner:?}");

        let from = tab_of(&ctx, &dock, "effect_controls");
        let to = pos2(-300.0, 500.0);
        drag_across(
            &ctx,
            &mut dock,
            &mut host,
            ViewportId::ROOT,
            MAIN.min.to_vec2(),
            from,
            to,
            |_, _| {},
        );
        let fl = dock
            .layout
            .floating
            .iter()
            .find(|f| f.root.frame_of(&"effect_controls".into()).is_some())
            .unwrap();
        let corner = Pos2::from(fl.pos.unwrap());
        assert!(
            (corner - (to - Vec2::from(ae::FLOAT_GRAB))).length() < 1.0,
            "{corner:?}"
        );
        assert!(LEFT.contains(corner));
    }

    /// A tab dragged out of the main window becomes a floating window at
    /// the pointer, on the screen.
    #[test]
    fn a_tab_dragged_out_of_the_main_window_floats_on_the_screen() {
        let ctx = context();
        let mut host = Host(Vec::new());
        let mut dock = Dock::new(layout());
        pass(&ctx, &mut dock, &mut host, Vec::new());
        let fid = dock.frame_of(&"effect_controls".into()).unwrap();
        let (_, tab) = dock
            .tab_rects(&ctx, fid)
            .into_iter()
            .find(|(i, _)| *i == 1)
            .unwrap();
        let from = tab.center();
        let to = pos2(-60.0, 300.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        pass(&ctx, &mut dock, &mut host, vec![Event::PointerMoved(from)]);
        pass(&ctx, &mut dock, &mut host, vec![button(from, true)]);
        for t in [0.1, 0.5, 1.0] {
            let p = from + (to - from) * t;
            pass(&ctx, &mut dock, &mut host, vec![Event::PointerMoved(p)]);
        }
        pass(&ctx, &mut dock, &mut host, vec![button(to, false)]);
        pass(&ctx, &mut dock, &mut host, Vec::new());
        assert_eq!(dock.layout.floating.len(), 1);
        let corner = Pos2::from(dock.layout.floating[0].pos.unwrap());
        let expected = MAIN.min + to.to_vec2() - Vec2::from(ae::FLOAT_GRAB);
        assert!(
            (corner - expected).length() < 1.0,
            "{corner:?} {expected:?}"
        );
    }
}
