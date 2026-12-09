//! Docking: a tree of splitters and panel frames, shaped like AE's workspace files.
//!
//! A [`Node::Split`] lays its children out in a row or a column with a 4pt
//! black gap; the gaps are the drag handles. A [`Frame`] holds a group of
//! panels shown either as tabs or, when `stacked`, as a column of headers with
//! one panel expanded (AE's stacked panel groups). Panels are identified by a
//! [`PanelId`]; their titles and contents come from a [`PanelHost`].
//!
//! Tabs can be dragged onto another frame (center = add as a tab, edge =
//! split), or out of the window to float. The serializable part of the dock is
//! [`Layout`], which is what workspaces save and restore.

use egui::{
    Color32, CursorIcon, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    ViewportBuilder, ViewportClass, ViewportId, pos2, vec2,
};
use serde::{Deserialize, Serialize};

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

/// A frame floating in its own OS window.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FloatingFrame {
    pub frame: Frame,
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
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
            out.extend(f.frame.tabs.iter().cloned());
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
    /// The hamburger offers a Close Other Panels submenu; tab context menus keep the group command.
    pub close_submenu: bool,
    /// The smallest content area (below the tabs) that shows the panel
    /// completely; the dock gives the panel at least this much when it fits.
    pub min_size: Vec2,
    /// In a stack, the panel is as tall as its contents (AE's Properties);
    /// the other expanded panels share what is left.
    pub fit_height: bool,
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

#[derive(Clone, Debug)]
struct TabDrag {
    panel: PanelId,
    from: FrameId,
    title: String,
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
    Move(PanelId, FrameId, DropZone, Option<usize>),
}

/// Geometry constants measured from AE 2026.
mod geom {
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
    /// Where closed panels were (frame, tab index, the tabs beside them): AE
    /// puts a reopened panel back in its place.
    closed: std::collections::HashMap<PanelId, (FrameId, usize, Vec<PanelId>)>,
    /// The frames drawn last and where the pointer was over the window: AE's
    /// ` maximizes the panel under the pointer.
    last_frames: Vec<(FrameId, Rect)>,
    pointer: Option<Pos2>,
    /// Floating windows to grow by this much at their next frame (a viewer's
    /// Zoom In and Resize).
    grow: Vec<(FrameId, Vec2)>,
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
            .map(|f| f.frame.id.0)
            .max()
            .unwrap_or(0)
            .max(layout.root.max_id());
        layout.root.assign_ids(&mut next);
        for f in &mut layout.floating {
            if f.frame.id.0 == 0 {
                next += 1;
                f.frame.id = FrameId(next);
            }
        }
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
        }
    }

    /// Grow (or shrink) the floating window that holds `panel` by `delta`
    /// points, so the panel gets that much more room (AE's Zoom In and
    /// Resize). A docked panel keeps its size: false.
    pub fn grow_floating(&mut self, panel: &PanelId, delta: Vec2) -> bool {
        let Some(fid) = self
            .layout
            .floating
            .iter()
            .find(|f| f.frame.tabs.contains(panel))
            .map(|f| f.frame.id)
        else {
            return false;
        };
        self.grow.retain(|(f, _)| *f != fid);
        self.grow.push((fid, delta));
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
        self.layout.root.find(id).or_else(|| {
            self.layout
                .floating
                .iter()
                .find(|f| f.frame.id == id)
                .map(|f| &f.frame)
        })
    }

    fn frame_mut(&mut self, id: FrameId) -> Option<&mut Frame> {
        if let Some(f) = self.layout.root.find_mut(id) {
            return Some(f);
        }
        self.layout
            .floating
            .iter_mut()
            .find(|f| f.frame.id == id)
            .map(|f| &mut f.frame)
    }

    pub fn frame_of(&self, panel: &PanelId) -> Option<FrameId> {
        self.layout.root.frame_of(panel).or_else(|| {
            self.layout
                .floating
                .iter()
                .find(|f| f.frame.tabs.contains(panel))
                .map(|f| f.frame.id)
        })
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
        self.next_id += 1;
        let mut frame = Frame::new(&[]);
        frame.id = FrameId(self.next_id);
        frame.tabs = vec![panel];
        self.focused = Some(frame.id);
        self.layout.floating.push(FloatingFrame {
            frame,
            pos: None,
            size: [size.x, size.y + metrics::TAB_BAR_H],
        });
    }

    /// Open (or bring to front) `panel`. A closed panel goes back where it was
    /// (its frame, else a frame holding a tab that was beside it), else into
    /// the frame of the first of `near` that is open, else the focused frame.
    pub fn open_near(&mut self, panel: PanelId, near: &[PanelId]) {
        if self.frame_of(&panel).is_none() {
            let (frame, index) = match self.closed.remove(&panel) {
                Some((frame, index, beside)) => (
                    self.layout
                        .root
                        .find(frame)
                        .map(|f| f.id)
                        .or_else(|| beside.iter().find_map(|b| self.layout.root.frame_of(b))),
                    Some(index),
                ),
                None => (None, None),
            };
            let frame = frame.or_else(|| near.iter().find_map(|n| self.layout.root.frame_of(n)));
            if let Some(f) = frame.and_then(|f| self.layout.root.find_mut(f)) {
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
        if let Some(f) = self
            .layout
            .root
            .frame_of(panel)
            .and_then(|f| self.layout.root.find(f))
        {
            let index = f.tabs.iter().position(|t| t == panel).unwrap_or(0);
            let beside = f.tabs.iter().filter(|t| *t != panel).cloned().collect();
            self.closed.insert(panel.clone(), (f.id, index, beside));
        }
        self.layout.root.take_panel(panel);
        for f in &mut self.layout.floating {
            if let Some(i) = f.frame.tabs.iter().position(|t| t == panel) {
                f.frame.remove_tab(i);
            }
        }
        self.layout.floating.retain(|f| !f.frame.tabs.is_empty());
        self.layout.root.normalize();
    }

    /// Move a panel next to or into another frame.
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
        let source_len = self.frame(source).map_or(0, |f| f.tabs.len());
        if source == target && (zone == DropZone::Center && index.is_none() || source_len == 1) {
            return;
        }
        if self.frame(target).is_none() {
            return;
        }
        // Remove from the source without normalizing, so `target` keeps its node.
        if self.layout.root.take_panel(panel).is_none() {
            for f in &mut self.layout.floating {
                if let Some(i) = f.frame.tabs.iter().position(|t| t == panel) {
                    f.frame.remove_tab(i);
                }
            }
        }
        match zone {
            DropZone::Center => {
                if let Some(f) = self.frame_mut(target) {
                    let i = index.unwrap_or(f.tabs.len()).min(f.tabs.len());
                    f.tabs.insert(i, panel.clone());
                    f.activate(i);
                }
            }
            edge => {
                self.next_id += 1;
                let mut frame = Frame::new(&[]);
                frame.id = FrameId(self.next_id);
                frame.tabs.push(panel.clone());
                let new_id = frame.id;
                if let Some(node) = self.layout.root.find_node_mut(target) {
                    let old = std::mem::replace(node, Node::tabs(&[]));
                    let axis = match edge {
                        DropZone::Left | DropZone::Right => Axis::Row,
                        _ => Axis::Column,
                    };
                    let new = Node::Frame(frame);
                    let children = match edge {
                        DropZone::Left | DropZone::Top => vec![new, old],
                        _ => vec![old, new],
                    };
                    *node = Node::Split {
                        axis,
                        children,
                        sizes: vec![1.0, 1.0],
                    };
                    self.focused = Some(new_id);
                } else if let Some(fl) = self
                    .layout
                    .floating
                    .iter_mut()
                    .find(|f| f.frame.id == target)
                {
                    // Splitting inside a floating window: keep it simple and add as a tab.
                    fl.frame.tabs.push(panel.clone());
                    fl.frame.activate(fl.frame.tabs.len() - 1);
                }
            }
        }
        self.layout.floating.retain(|f| !f.frame.tabs.is_empty());
        self.layout.root.normalize();
    }

    /// Show the dock in the remaining space of `ui`, plus any floating windows.
    pub fn show(&mut self, ui: &mut Ui, host: &mut impl PanelHost) {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, color::APP_BG);

        let mut frames = Vec::new();
        if let Some(m) = self
            .maximized
            .filter(|m| self.layout.root.find(*m).is_some())
        {
            frames.push((m, rect));
        } else {
            self.maximized = None;
            let mins = frame_mins(&self.layout.root, host);
            let viewers = viewer_frames(&self.layout.root, host);
            let mut splitters = Vec::new();
            let mut out = LayoutOut {
                mins: &mins,
                viewers: &viewers,
                frames: &mut frames,
                splitters: &mut splitters,
            };
            layout_node(&self.layout.root, rect, &mut Vec::new(), &mut out);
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
            if self.drag_splitters(ui, &splitters, &names) {
                frames.clear();
                splitters.clear();
                let mut out = LayoutOut {
                    mins: &mins,
                    viewers: &viewers,
                    frames: &mut frames,
                    splitters: &mut splitters,
                };
                layout_node(&self.layout.root, rect, &mut Vec::new(), &mut out);
            }
        }

        for &(fid, frect) in &frames {
            if let Some(frame) = self.layout.root.find(fid).cloned() {
                self.frame_ui(ui, frect, &frame, host);
            }
        }

        self.drag_and_drop(ui, &frames);
        self.floating_windows(ui, host);
        // ` (window.maximize_frame in the keymap) uses these.
        self.pointer = ui.input(|i| i.pointer.hover_pos());
        self.last_frames = frames;
        self.apply(host);
    }

    fn drag_splitters(&mut self, ui: &Ui, splitters: &[Splitter], names: &[String]) -> bool {
        let mut changed = false;
        for (s, name) in splitters.iter().zip(names) {
            let id = self.id.with(("split", &s.path, s.index));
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
            let Some(Node::Split { sizes, .. }) = self.layout.root.at_path_mut(&s.path) else {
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

        let pressed_inside = ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
        });
        if pressed_inside && self.focused != Some(frame.id) {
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
            let content = self.tab_bar(ui, rect, frame, &tabs, host);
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

        let active_index = tabs
            .iter()
            .position(|tab| tab.selected && (frame.stacked || tab.panel_index == frame.active))
            .unwrap_or(0);
        // AE starts the first tab 13 pt in, 3 pt less while another tab is
        // the active one, unless it keeps a × slot (viewers, lockable
        // panels): that stays put (AE 26).
        let slot = tabs
            .first()
            .is_some_and(|t| t.info.viewer || t.info.locked.is_some());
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
                if info.viewer || info.locked.is_some() {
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
            let pinned_close = info.viewer || info.locked.is_some();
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
                self.drag = Some(TabDrag {
                    panel: panel.clone(),
                    from: frame.id,
                    title: info.title.clone(),
                });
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

        if multi {
            self.overflow_menu(ui, bar, frame, tabs, active_index, host);
        }
        self.store_tab_rects(ui, frame.id, tab_rects);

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
            self.drag = Some(TabDrag {
                panel: panel.clone(),
                from: frame.id,
                title: info.title.clone(),
            });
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

    fn drag_and_drop(&mut self, ui: &Ui, frames: &[(FrameId, Rect)]) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let (pos, released, down) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
            )
        });
        let Some(pos) = pos else {
            return;
        };
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);

        let target = frames
            .iter()
            .find(|(_, r)| r.contains(pos))
            .map(|&(fid, r)| {
                let zone = drop_zone(r, pos);
                (fid, r, zone)
            });
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            self.id.with("dnd"),
        ));
        let mut index = None;
        if let Some((fid, r, zone)) = target {
            let same_single =
                fid == drag.from && self.frame(fid).is_some_and(|f| f.tabs.len() == 1);
            if !same_single {
                let hl = zone_rect(r, zone);
                painter.rect_filled(hl, 0.0, color::DROP_ZONE);
                painter.rect_stroke(hl, 0.0, Stroke::new(2.0, color::ACCENT), StrokeKind::Inside);
            }
            if zone == DropZone::Center {
                let rects = self.tab_rects(ui.ctx(), fid);
                index = rects
                    .iter()
                    .find(|(_, tr)| pos.x < tr.center().x && pos.y < tr.bottom())
                    .map(|(i, _)| *i);
            }
        }
        // Ghost tab following the pointer.
        let galley =
            painter.layout_no_wrap(tr(&drag.title).to_owned(), theme::body(), color::TAB_ACTIVE);
        let ghost = Rect::from_min_size(pos + vec2(10.0, 8.0), galley.size() + vec2(16.0, 8.0));
        painter.rect_filled(ghost, 3.0, color::BUTTON_ON);
        painter.galley(ghost.min + vec2(8.0, 4.0), galley, color::TAB_ACTIVE);

        if released || !down {
            self.drag = None;
            match target {
                Some((fid, _, zone)) => {
                    self.actions
                        .push(Action::Move(drag.panel, fid, zone, index));
                }
                None if !ui.ctx().content_rect().contains(pos) => {
                    self.actions.push(Action::Undock(drag.panel, Some(pos)));
                }
                None => {}
            }
        }
    }

    fn floating_windows(&mut self, ui: &Ui, host: &mut impl PanelHost) {
        let mut closed = Vec::new();
        let floating = self.layout.floating.clone();
        for fl in floating {
            let fid = fl.frame.id;
            let title = fl
                .frame
                .active_panel()
                .map(|p| tr(host.tab(p).spoken()).to_owned())
                .unwrap_or_default();
            let vid = ViewportId::from_hash_of(self.id.with(("float", fid)));
            // Embedded, the window is an egui area of the viewport's id.
            let window = Id::new(vid);
            let mut builder = ViewportBuilder::default()
                .with_title(title)
                .with_inner_size(fl.size)
                .with_min_inner_size([120.0, 80.0]);
            if let Some(i) = self.grow.iter().position(|(f, _)| *f == fid) {
                let (_, delta) = self.grow.remove(i);
                let now = ui
                    .ctx()
                    .memory(|m| m.area_rect(window))
                    .map_or(vec2(fl.size[0], fl.size[1]), |r| r.size());
                // One frame at exactly this size: egui keeps it afterwards.
                let size = (now + delta).max(vec2(120.0, 80.0));
                builder = builder.with_min_inner_size(size).with_max_inner_size(size);
            }
            if let Some(pos) = fl.pos {
                builder = builder.with_position(pos);
            }
            ui.ctx().show_viewport_immediate(vid, builder, |ui, class| {
                let rect = ui.available_rect_before_wrap();
                ui.allocate_rect(rect, Sense::hover());
                if ui.input(|i| i.viewport().close_requested()) {
                    closed.push(fid);
                }
                // Embedded (no multi-window backend), the input is the main
                // window's: the size is the egui window's.
                let size = if class == ViewportClass::EmbeddedWindow {
                    ui.ctx().memory(|m| m.area_rect(window)).map(|r| r.size())
                } else {
                    ui.input(|i| i.viewport().inner_rect.map(|r| r.size()))
                };
                if let Some(size) = size
                    && let Some(f) = self.layout.floating.iter_mut().find(|f| f.frame.id == fid)
                {
                    f.size = [size.x, size.y];
                }
                if let Some(frame) = self
                    .layout
                    .floating
                    .iter()
                    .find(|f| f.frame.id == fid)
                    .map(|f| f.frame.clone())
                {
                    self.frame_ui(ui, rect, &frame, host);
                }
            });
        }
        for fid in closed {
            if let Some(i) = self.layout.floating.iter().position(|f| f.frame.id == fid) {
                let fl = self.layout.floating.remove(i);
                for p in &fl.frame.tabs {
                    host.on_close(p);
                }
            }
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
                Action::UndockFrame(f) => {
                    let tabs = self.frame(f).map(|fr| fr.tabs.clone()).unwrap_or_default();
                    self.undock(&tabs, None);
                }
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
                Action::Move(p, f, zone, index) => self.move_panel(&p, f, zone, index),
            }
        }
    }

    fn undock(&mut self, panels: &[PanelId], pos: Option<Pos2>) {
        if panels.is_empty() {
            return;
        }
        for p in panels {
            self.close(p);
        }
        self.next_id += 1;
        let mut frame = Frame::new(&[]);
        frame.id = FrameId(self.next_id);
        frame.tabs = panels.to_vec();
        self.layout.floating.push(FloatingFrame {
            frame,
            pos: pos.map(|p| [p.x, p.y]),
            size: [360.0, 420.0],
        });
    }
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
    ctx.data(|d| d.get_temp::<(u64, Vec<PanelArea>)>(panel_areas_id()))
        .map(|(_, areas)| areas)
        .unwrap_or_default()
}

fn panel_areas_id() -> Id {
    Id::new("bae-dock-panel-areas")
}

fn record_panel_area(ctx: &egui::Context, area: PanelArea) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let entry = d.get_temp_mut_or_default::<(u64, Vec<PanelArea>)>(panel_areas_id());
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

fn drop_zone(r: Rect, pos: Pos2) -> DropZone {
    if pos.y < r.top() + metrics::TAB_BAR_H {
        return DropZone::Center;
    }
    let u = (pos.x - r.left()) / r.width();
    let v = (pos.y - r.top()) / r.height();
    let edges = [
        (u, DropZone::Left),
        (1.0 - u, DropZone::Right),
        (v, DropZone::Top),
        (1.0 - v, DropZone::Bottom),
    ];
    let (d, zone) = edges
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((1.0, DropZone::Center));
    if d < 0.25 { zone } else { DropZone::Center }
}

fn zone_rect(r: Rect, zone: DropZone) -> Rect {
    let (w, h) = (r.width() / 2.0, r.height() / 2.0);
    match zone {
        DropZone::Center => r,
        DropZone::Left => Rect::from_min_size(r.min, vec2(w, r.height())),
        DropZone::Right => Rect::from_min_size(pos2(r.left() + w, r.top()), vec2(w, r.height())),
        DropZone::Top => Rect::from_min_size(r.min, vec2(r.width(), h)),
        DropZone::Bottom => Rect::from_min_size(pos2(r.left(), r.top() + h), vec2(r.width(), h)),
    }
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
        assert_eq!(float.frame.tabs, [PanelId::from("cep.a")]);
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
