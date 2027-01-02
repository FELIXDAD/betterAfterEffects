//! The Project panel: the project's folders, footage and what the crafts add to them, as a
//! list with columns or as icons. It searches, sorts, renames, moves into folders and is
//! dragged from ([`ItemDrag`]); everything that is a craft's own is asked of its
//! [`ProjectSide`].

mod cells;
pub mod elsewhere;
mod side;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use bae_app::Registry;
use bae_model::{Change, PrimPath, PrimType, Stage, asset};
use bae_ui::drag::{self, ItemDrag};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, Invocation, Panel, PanelContext, TabInfo, tr, widgets};
use egui::{Rect, Sense, Ui, pos2, vec2};
use serde_json::{Map, Value, json};

pub use cells::{footage_type, format_bytes};
pub use side::{
    Asked, Chosen, Facts, Footer, Item, ItemKind, Kind, Look, On, OpenFolder, ProjectSide, View,
    kind_of,
};

use crate::columns::{Column, Columns};
use crate::fields::{context_menu, rename_field};
use crate::footage_status::{self, FootageStatus, Unavailable};
use crate::people;
use cells::{Cells, Order};
use side::Kinds;

/// The search that lists the footage whose file is not found (AE's File ▸ Dependencies ▸ Find
/// Missing Footage).
pub const MISSING_FOOTAGE: &str = "Missing Footage";

/// A cell in the view of icons, its picture, and the bar with the way back.
const CELL: egui::Vec2 = vec2(116.0, 92.0);
const PICTURE: egui::Vec2 = vec2(106.0, 60.0);
const PATH_H: f32 = 22.0;

pub struct ProjectPanel {
    side: Arc<dyn ProjectSide>,
    kinds: Arc<Registry<dyn ItemKind>>,
    collapsed: HashSet<PrimPath>,
    search: String,
    columns: Columns,
    /// The column it is sorted by, and whether from the last to the first. `None`: as they are
    /// in the project.
    sorted: Option<(String, bool)>,
    view: View,
    icon_scale: f32,
    /// Only what is in this folder is shown.
    inside: Option<PrimPath>,
    /// Settings of the craft's.
    own: Map<String, Value>,
    /// Edit ▸ Find: focus the search field next frame.
    focus_search: bool,
    rename: Option<(PrimPath, String)>,
    /// The row to scroll to.
    scroll_to: Option<PrimPath>,
    /// The last rows and what they were built from: the panel draws every
    /// frame, and walking every item (a heavy project has hundreds) took a
    /// tenth of the UI thread while scrubbing.
    rows_cache: RefCell<Option<RowsCache>>,
    /// Footage whose file is missing or cannot be read (AE's colour-bars
    /// icon and italic name).
    unavailable: footage_status::Items,
    new_from: Option<Rect>,
}

struct RowsCache {
    revision: u64,
    search: String,
    collapsed: HashSet<PrimPath>,
    sorted: Option<(String, bool)>,
    inside: Option<PrimPath>,
    /// The view of icons shows no folder open.
    view: View,
    rows: Arc<[Row]>,
}

#[derive(Clone)]
struct Row {
    path: PrimPath,
    depth: usize,
    kind: Kind,
}

/// What was done to the items while they were drawn.
#[derive(Default)]
struct Done {
    opened: Option<(PrimPath, Kind)>,
    /// The Enter that commits a rename must not start a new one.
    rename_finished: bool,
    /// Folder rows, for what is dropped on them.
    folders: Vec<(Rect, PrimPath)>,
}

/// What the user calls `item`.
fn name_of(stage: &Stage, item: &PrimPath) -> String {
    let view = stage.prim(item);
    view.map_or_else(|| item.name().to_owned(), |v| v.display_name())
}

/// The search `needle` is (in English or as shown).
pub fn is_search(needle: &str, term: &str) -> bool {
    needle == tr(term).to_lowercase() || needle == term.to_lowercase()
}

/// Whether `item` has a proxy: `Some(true)` while it is used.
fn proxy_state(stage: &Stage, item: &PrimPath) -> Option<bool> {
    asset::proxy_of(stage, item)?;
    Some(asset::proxy_in_use(stage, item).is_some())
}

/// An item's name in its row, clipped with an ellipsis; italic for footage
/// that cannot be shown (AE).
fn name_text(
    p: &egui::Painter,
    pos: egui::Pos2,
    name: &str,
    color: egui::Color32,
    max_w: f32,
    italic: bool,
) {
    if !italic {
        widgets::clipped_text(p, pos, name, theme::body(), color, max_w);
        return;
    }
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat {
            italics: true,
            ..egui::TextFormat::simple(theme::body(), color)
        },
    );
    job.wrap.max_width = max_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = p.layout_job(job);
    p.galley(pos - vec2(0.0, galley.size().y / 2.0), galley, color);
}

/// The frame of what takes a drop.
fn light_up(ui: &Ui, rect: Rect) {
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(2.0, color::ACCENT),
        egui::StrokeKind::Inside,
    );
}

/// The top-level folders the model keeps comps, footage and the other kinds of items in: not
/// folders of the user's, what is in them shows at the top.
fn is_container(stage: &Stage, path: &PrimPath, kinds: &Kinds) -> bool {
    if path.parent().is_none_or(|p| !p.is_root()) {
        return false;
    }
    matches!(path.name(), "comps" | "assets")
        || kinds.homes().any(|home| home == path.name())
            && stage.prim(path).is_some_and(|v| v.attr("name").is_none())
}

impl ProjectPanel {
    /// `kinds`: the app's (`app.registry::<dyn ItemKind>()`). `state`: what
    /// [`Panel::save_state`] kept.
    pub fn new(
        side: Arc<dyn ProjectSide>,
        kinds: Arc<Registry<dyn ItemKind>>,
        state: Option<&Value>,
    ) -> Self {
        let mut own = state
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut kept = |key: &str| own.remove(key).unwrap_or_default();
        let (columns, sorted, view) = (kept("columns"), kept("sorted"), kept("view"));
        let view = serde_json::from_value(view).unwrap_or_default();
        ProjectPanel {
            icon_scale: 1.0,
            view: match side.views().contains(&view) {
                true => view,
                false => side.views().first().copied().unwrap_or_default(),
            },
            side,
            kinds,
            collapsed: HashSet::new(),
            search: String::new(),
            columns: serde_json::from_value(columns).unwrap_or_default(),
            sorted: serde_json::from_value(sorted).unwrap_or_default(),
            inside: None,
            own,
            focus_search: false,
            rename: None,
            scroll_to: None,
            rows_cache: RefCell::default(),
            unavailable: footage_status::Items::default(),
            new_from: None,
        }
    }

    // ---------------------------------------------------------------- for the side

    pub fn view(&self) -> View {
        self.view
    }

    pub fn set_view(&mut self, view: View) {
        if self.side.views().contains(&view) {
            self.view = view;
        }
    }

    /// Keep the label height and padding unchanged as the thumbnail scales.
    pub fn zoom_icons(&mut self, factor: f32) {
        self.icon_scale = (self.icon_scale * factor).clamp(0.5, 3.0);
    }

    pub fn scroll_to_item(&mut self, item: PrimPath) {
        self.scroll_to = Some(item);
    }

    /// The search field gets the keys.
    pub fn find(&mut self) {
        self.focus_search = true;
    }

    /// What is searched for.
    pub fn searched(&self) -> &str {
        self.search.trim()
    }

    /// The items shown, in their order; `found`: what a search that is not for a name finds.
    pub fn shown(
        &self,
        stage: &Stage,
        found: &dyn Fn(&str) -> Option<HashSet<PrimPath>>,
    ) -> Vec<PrimPath> {
        let rows = self.rows(stage, &Kinds::of(&self.kinds), found);
        rows.iter().map(|r| r.path.clone()).collect()
    }

    fn listed(&self, cx: &PanelContext<'_>) -> Vec<PrimPath> {
        self.shown(cx.stage, &|needle| self.side.find(cx, needle))
    }

    /// Selects the next or the previous item; `add`: too.
    pub fn step(&mut self, cx: &PanelContext<'_>, next: bool, add: bool) {
        let rows = self.listed(cx);
        let mut selected = self.side.selected(cx);
        let at = rows.iter().rposition(|r| selected.contains(r));
        let to = match (at, next) {
            (Some(i), true) => (i + 1).min(rows.len().saturating_sub(1)),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => rows.len().saturating_sub(1),
        };
        let Some(target) = rows.get(to).cloned() else {
            return;
        };
        if !add {
            selected = vec![target.clone()];
        } else if !selected.contains(&target) {
            selected.push(target.clone());
        }
        self.side.select(cx, selected);
        self.scroll_to = Some(target);
    }

    /// Opens or closes the selected folders in their place.
    pub fn twirl(&mut self, cx: &PanelContext<'_>, open: bool) {
        for item in self.side.selected(cx) {
            if self.kind(cx.stage, &item) == Some(Kind::Folder) {
                if open {
                    self.collapsed.remove(&item);
                } else {
                    self.collapsed.insert(item);
                }
            }
        }
    }

    /// The first selected item opens as a double-click opens it.
    pub fn open_selected(&mut self, cx: &mut PanelContext<'_>) {
        let first = self.side.selected(cx).into_iter().next();
        let kind = first.as_ref().and_then(|i| self.kind(cx.stage, i));
        if let Some(opened) = first.zip(kind) {
            self.open(cx, &opened);
        }
    }

    /// The name of the first selected item is changed in its row.
    pub fn rename_selected(&mut self, cx: &PanelContext<'_>) {
        if let Some(item) = self.side.selected(cx).into_iter().next() {
            let name = name_of(cx.stage, &item);
            self.start_rename(item, &name);
        }
    }

    /// `ask`: first where that is usual.
    pub fn delete_selected(&self, cx: &mut PanelContext<'_>, ask: bool) {
        let items = self.side.selected(cx);
        self.side.delete(cx, items, ask);
    }

    /// Out of the folder that is shown alone.
    pub fn leave_folder(&mut self, stage: &Stage) {
        let kinds = Kinds::of(&self.kinds);
        let up = self.inside.take().and_then(|f| f.parent());
        self.inside = up.filter(|p| !p.is_root() && !is_container(stage, p, &kinds));
    }

    /// The name of `item` is changed in its row, which says `text` first.
    pub fn start_rename(&mut self, item: PrimPath, text: &str) {
        self.rename = Some((item, text.to_owned()));
    }

    /// Where items can be dropped for something new, as it was drawn last.
    pub fn new_from(&self) -> Option<Rect> {
        self.new_from
    }

    pub fn is_renaming(&self) -> bool {
        self.rename.is_some()
    }

    fn kind(&self, stage: &Stage, item: &PrimPath) -> Option<Kind> {
        kind_of(stage, item, &|t| self.kinds.get(t.as_str()).is_some())
    }

    // ---------------------------------------------------------------- what is listed

    /// The rows shown, filtered by the latest background scan for Missing Footage.
    fn rows(
        &self,
        stage: &Stage,
        kinds: &Kinds,
        found: &dyn Fn(&str) -> Option<HashSet<PrimPath>>,
    ) -> Arc<[Row]> {
        let needle = self.search.trim().to_lowercase();
        let missing_footage = is_search(&needle, MISSING_FOOTAGE);
        // These searches look at files and effects: never cached.
        let found = if missing_footage || needle.is_empty() {
            None
        } else {
            found(&needle)
        };
        let cacheable = !missing_footage && found.is_none();
        // Nothing in a comp shows here.
        let mut whole: Option<PrimPath> = None;
        let mut in_an_item = |path: &PrimPath| {
            if !whole.as_ref().is_some_and(|c| c.is_ancestor_of(path)) {
                let is = |p: &PrimPath| {
                    let prim = stage.prim(p);
                    prim.is_some_and(|v| v.prim_type().is_some_and(|t| kinds.has(t)))
                };
                whole = path.ancestors().find(is);
            }
            whole.is_some()
        };
        let shows = |change: &Change| {
            let from = match change {
                Change::PrimMoved { from, .. } => Some(from),
                _ => None,
            };
            !in_an_item(change.path()) || from.is_some_and(|p| !in_an_item(p))
        };
        if cacheable
            && let Some(c) = self.rows_cache.borrow_mut().as_mut()
            && c.search == self.search
            && c.collapsed == self.collapsed
            && c.sorted == self.sorted
            && c.inside == self.inside
            && c.view == self.view
            && stage.holds_since(c.revision, shows)
        {
            c.revision = stage.revision();
            return c.rows.clone();
        }
        let is_missing = |c: &PrimPath| {
            self.unavailable.get(c) == Some(&Unavailable::Missing)
                && (stage.prim(c)).is_some_and(|v| bae_model::AssetFile::from_prim(&v).is_some())
        };
        let matches = |c: &PrimPath, kind: &Kind, name: &str| match &found {
            Some(found) => found.contains(c),
            None if missing_footage => *kind == Kind::Footage && is_missing(c),
            None => needle.is_empty() || name.contains(&needle),
        };
        let walk = Walk {
            panel: self,
            stage,
            kinds,
            searching: !needle.is_empty(),
            matches: &matches,
            named: match cacheable {
                true => &needle,
                // (No folder is called this: only those with something in them are shown.)
                false => "\u{0}",
            },
        };
        let mut out = Vec::new();
        let top = self.inside.clone().filter(|f| stage.has_prim(f));
        walk.go(&top.unwrap_or_else(PrimPath::root), 0, &mut out);
        let rows: Arc<[Row]> = out.into();
        if cacheable {
            *self.rows_cache.borrow_mut() = Some(RowsCache {
                revision: stage.revision(),
                search: self.search.clone(),
                collapsed: self.collapsed.clone(),
                sorted: self.sorted.clone(),
                inside: self.inside.clone(),
                view: self.view,
                rows: rows.clone(),
            });
        }
        rows
    }
}

/// A walk through the folders for [`ProjectPanel::rows`].
struct Walk<'a> {
    panel: &'a ProjectPanel,
    stage: &'a Stage,
    kinds: &'a Kinds,
    searching: bool,
    matches: &'a dyn Fn(&PrimPath, &Kind, &str) -> bool,
    /// Folders with this in their name are shown without anything in them, too.
    named: &'a str,
}

impl Walk<'_> {
    fn go(&self, parent: &PrimPath, depth: usize, out: &mut Vec<Row>) {
        let is_kind = |t: &PrimType| self.kinds.has(t);
        let at_top = depth == 0 && parent.is_root();
        let mut inside = Vec::new();
        let items = |parent: &PrimPath, into: &mut Vec<(PrimPath, Kind)>| {
            let kind = |c: PrimPath| kind_of(self.stage, &c, &is_kind).map(|kind| (c, kind));
            into.extend(self.stage.children(parent).into_iter().filter_map(kind));
        };
        items(parent, &mut inside);
        if at_top {
            // The model's own containers (/comps, /assets) are not AE
            // folders: their items show at the project's top level.
            for (c, kind) in std::mem::take(&mut inside) {
                match is_container(self.stage, &c, self.kinds) {
                    true => items(&c, &mut inside),
                    false => inside.push((c, kind)),
                }
            }
        }
        if let Some((title, down)) = &self.panel.sorted {
            self.sort(&mut inside, title, *down);
        }
        for (path, kind) in inside {
            let name = name_of(self.stage, &path).to_lowercase();
            if kind != Kind::Folder {
                if (self.matches)(&path, &kind, &name) {
                    out.push(Row { path, depth, kind });
                }
                continue;
            }
            let start = out.len();
            let folder = path.clone();
            out.push(Row { path, depth, kind });
            let open = match self.panel.view {
                View::List => !self.panel.collapsed.contains(&folder),
                View::Icons => false,
            };
            if open || self.searching {
                self.go(&folder, depth + 1, out);
            }
            // Hide folders without matches while searching.
            if self.searching && out.len() == start + 1 && !name.contains(self.named) {
                out.pop();
            }
        }
    }

    fn sort(&self, items: &mut Vec<(PrimPath, Kind)>, title: &str, down: bool) {
        let order = |(path, kind): &(PrimPath, Kind)| -> (Order, Order) {
            let cells = Cells {
                stage: self.stage,
                path,
                kind,
                kinds: self.kinds,
                facts: cells::facts(self.stage, path, kind, self.kinds),
            };
            (cells.order(title), cells.order("Name"))
        };
        let mut all: Vec<_> = items.drain(..).map(|i| (order(&i), i)).collect();
        all.sort_by(|((a, a_name), _), ((b, b_name), _)| {
            let order = a.compare(b);
            let order = if down { order.reverse() } else { order };
            order.then_with(|| a_name.compare(b_name))
        });
        items.extend(all.into_iter().map(|(_, i)| i));
    }
}

// -------------------------------------------------------------------- drawing

impl ProjectPanel {
    fn item<'a>(&'a self, path: &'a PrimPath, kind: &'a Kind) -> Item<'a> {
        Item {
            path,
            kind,
            unavailable: self.unavailable.get(path),
        }
    }

    fn icon(&self, kind: &Kind, kinds: &Kinds) -> Icon {
        match kind {
            Kind::Folder => Icon::Folder,
            Kind::Footage | Kind::Solid | Kind::Subclip => Icon::Footage,
            Kind::Of(of) => kinds.get(of).map_or(Icon::Footage, |k| k.icon()),
        }
    }

    fn paint_icon(
        &self,
        p: &egui::Painter,
        stage: &bae_model::Stage,
        at: Rect,
        item: Item<'_>,
        kinds: &Kinds,
    ) {
        if !BASELINE.load(std::sync::atomic::Ordering::Relaxed)
            && *item.kind != Kind::Folder
            && bae_ui::file_icon::paint(p, stage, item.path, at)
        {
            return;
        }
        // AE: footage that cannot be shown has the colour-bars icon.
        if item.unavailable.is_some() {
            footage_status::paint_icon(p, at);
        } else {
            icons::paint(p, at, self.icon(item.kind, kinds), color::ICON);
        }
    }

    fn open(&mut self, cx: &mut PanelContext<'_>, (path, kind): &(PrimPath, Kind)) {
        if *kind == Kind::Folder {
            match self.side.open_folder() {
                OpenFolder::Enters => self.enter(path.clone()),
                OpenFolder::Twirls => {
                    if !self.collapsed.remove(path) {
                        self.collapsed.insert(path.clone());
                    }
                }
            }
            return;
        }
        let side = self.side.clone();
        if side.open(cx, self.item(path, kind)) {
            return;
        }
        if let Kind::Of(of) = kind
            && let Some(kind) = self.kinds.get(of.as_str())
        {
            kind.open(cx, path);
        }
    }

    fn enter(&mut self, folder: PrimPath) {
        self.inside = Some(folder);
        self.search.clear();
    }

    /// Above the items while only a folder is shown: its name, and a click goes back.
    fn way_back(&mut self, ui: &mut Ui, stage: &Stage) {
        let Some(folder) = self.inside.clone().filter(|f| stage.has_prim(f)) else {
            self.inside = None;
            return;
        };
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), PATH_H), Sense::click());
        let name = name_of(stage, &folder);
        let resp = resp.labeled_value(egui::WidgetType::Button, tr("Up One Folder"), &name);
        let ink = if resp.hovered() {
            color::TEXT_STRONG
        } else {
            color::TEXT
        };
        let p = ui.painter();
        let icon = Rect::from_center_size(rect.left_center() + vec2(14.0, 0.0), vec2(12.0, 12.0));
        icons::paint(p, icon, Icon::ChevronLeft, ink);
        let at = rect.left_center() + vec2(26.0, 0.0);
        widgets::clipped_text(p, at, &name, theme::body(), ink, rect.width() - 34.0);
        if resp.on_hover_text(tr("Up One Folder")).clicked() {
            self.leave_folder(stage);
        }
    }

    /// The titles of the columns, and where each column is.
    fn header(&mut self, ui: &mut Ui, width: f32, cells: &[(&'static Column, f32)], panel: Rect) {
        // A 1 pt line above and below the 18 pt header.
        let (head, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
        let line = egui::Stroke::new(1.0, color::FIELD);
        ui.painter().hline(head.x_range(), head.top() + 0.5, line);
        ui.painter()
            .hline(head.x_range(), head.bottom() - 0.5, line);
        let side = self.side.clone();
        for &(col, x) in cells {
            let r = Rect::from_min_size(
                pos2(head.left() + x, head.top()),
                vec2(col.width, head.height()),
            );
            // The divider at each column's left edge.
            ui.painter().vline(
                r.left() + 0.5,
                (r.top() + 5.0)..=(r.bottom() - 5.0),
                egui::Stroke::new(1.0, color::FIELD_BORDER),
            );
            if col.title == "Label" {
                let tag = Rect::from_center_size(r.center() + vec2(1.0, 0.0), vec2(13.0, 13.0));
                icons::paint(ui.painter(), tag, Icon::Tag, color::ICON);
            } else {
                widgets::clipped_text(
                    ui.painter(),
                    r.left_center() + vec2(7.0, 0.0),
                    tr(col.title),
                    theme::small(),
                    color::TEXT,
                    col.width - 9.0,
                );
            }
            // The arrow at the column's right; where nothing else can be chosen it is the
            // name's (AE's default).
            let down = match &self.sorted {
                Some((title, down)) => (title == col.title).then_some(*down),
                None => (col.title == "Name" && !side.sorts()).then_some(false),
            };
            if let Some(down) = down {
                let a = pos2(r.right() - 11.0, r.center().y);
                let up = if down { -1.0 } else { 1.0 };
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        a + vec2(-5.0, 2.5 * up),
                        a + vec2(5.0, 2.5 * up),
                        a + vec2(0.0, -2.5 * up),
                    ],
                    color::ICON,
                    egui::Stroke::NONE,
                ));
            }
            let visible = r.intersect(ui.clip_rect()).intersect(panel);
            if visible.is_positive() {
                let name = bae_ui::a11y::context(&[tr("Project Columns"), tr(col.title)]);
                let resp = ui
                    .interact(visible, ui.id().with(col.title), Sense::click())
                    .labeled(egui::WidgetType::Button, &name);
                if side.sorts() && resp.clicked() {
                    self.sorted = Some((col.title.to_owned(), down == Some(false)));
                }
                context_menu(&resp, &mut |ui| {
                    self.columns.header_menu(ui, side.columns(), col);
                });
            }
        }
    }

    /// One row of the list, at `rect`.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        list: &List<'_>,
        row: &Row,
        rect: Rect,
        selected: &mut Vec<PrimPath>,
        done: &mut Done,
    ) {
        let stage = cx.stage;
        // Keyed by the item, so a press and its release (and the
        // clicks of a double-click) land on the same row whatever
        // selecting it changes above.
        let id = ui.make_persistent_id(("project_row", row.path.as_str()));
        let visible = rect.intersect(ui.clip_rect()).intersect(list.panel);
        if !visible.is_positive() {
            return;
        }
        let resp = ui.interact(visible, id, Sense::click_and_drag());
        if row.kind == Kind::Folder {
            done.folders.push((rect, row.path.clone()));
        }
        let name = name_of(stage, &row.path);
        let is_selected = selected.contains(&row.path);
        let resp = resp.labeled_toggle(egui::WidgetType::SelectableLabel, &name, is_selected);
        let p = ui.painter();
        // AE 26: no stripes; a 1 pt line under each row; a
        // selected row is gray with its name on a light field.
        if is_selected {
            p.rect_filled(rect, 0.0, color::ROW_SELECTED);
        }
        p.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0, color::SEPARATOR),
        );
        // Label swatch.
        if let Some(&(col, x)) = list.cells.iter().find(|(c, _)| c.title == "Label") {
            let at = pos2(
                rect.left() + x + col.width / 2.0 + 1.0,
                rect.center().y - 0.5,
            );
            let ink = self.side.label_color(label_of(stage, &row.path));
            icons::swatch(p, at, 10.0, ink);
        }
        // Name with icon and twirl.
        let indent = row.depth as f32 * 14.0;
        let mut x = rect.left() + 2.0 + indent;
        if row.kind == Kind::Folder {
            let open = !self.collapsed.contains(&row.path);
            let tw = Rect::from_center_size(pos2(x + 5.0, rect.center().y), vec2(12.0, 12.0));
            let icon = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            icons::paint(p, tw, icon, color::ICON);
            if pressed_in(ui, tw) {
                if open {
                    self.collapsed.insert(row.path.clone());
                } else {
                    self.collapsed.remove(&row.path);
                }
            }
        }
        // AE's proxy square left of the item: filled while the
        // proxy is used, hollow while it is off; a click toggles.
        if row.kind != Kind::Folder
            && let Some(on) = proxy_state(stage, &row.path)
        {
            let r = Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(7.0, 7.0));
            // A proxy whose file is gone: drawn in the warning color;
            // the original is used (its tooltip says so).
            let missing = asset::proxy_of(stage, &row.path)
                .is_some_and(|p| self.unavailable.get(&p) == Some(&Unavailable::Missing));
            let ink = if missing {
                ui.visuals().warn_fg_color
            } else {
                color::TEXT
            };
            if on {
                ui.painter().rect_filled(r, 0.0, ink);
            } else {
                ui.painter().rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(1.0, ink),
                    egui::StrokeKind::Inside,
                );
            }
            if missing {
                let id = ui.id().with(("proxy_missing", row.path.as_str()));
                ui.interact(r.expand(3.0), id, Sense::hover())
                    .on_hover_text(tr("The proxy file is missing; the original is used."));
            }
            if pressed_in(ui, r.expand(3.0)) {
                cx.invoke_with("item.set_proxy_enabled", json!({"items": [row.path]}));
            }
        }
        x += 14.0;
        if self.side.look().labels_by_name {
            let ink = self.side.label_color(label_of(stage, &row.path));
            icons::swatch(ui.painter(), pos2(x + 6.5, rect.center().y), 12.5, ink);
            x += 16.0;
        }
        let icon_rect = Rect::from_center_size(pos2(x + 9.5, rect.center().y), vec2(15.0, 15.0));
        let unavailable = self.unavailable.get(&row.path).cloned();
        self.paint_icon(
            ui.painter(),
            stage,
            icon_rect,
            self.item(&row.path, &row.kind),
            list.kinds,
        );
        x += 21.0;
        // The outline a drag carries (AE): the icon and the name column.
        let name_rect = Rect::from_min_max(
            pos2(x - 2.0, rect.top() + 2.0),
            pos2(rect.left() + list.name_right - 4.0, rect.bottom() - 2.0),
        );
        let width = rect.left() + list.name_right - x - 4.0;
        if self.rename.as_ref().is_some_and(|(r, _)| r == &row.path) {
            let field = Rect::from_min_max(
                pos2(x, rect.top() + 1.0),
                pos2(rect.left() + list.name_right - 4.0, rect.bottom() - 1.0),
            );
            self.rename_in(ui, cx, field, &row.path, &name, done);
        } else {
            let mut ink = color::TEXT;
            if is_selected {
                let field = Rect::from_min_max(
                    pos2(x - 2.0, rect.top()),
                    pos2(rect.left() + list.name_right - 2.0, rect.bottom() - 1.0),
                );
                ui.painter().rect_filled(field, 0.0, color::NAME_FIELD);
                ink = color::NAME_TEXT;
            }
            let at = pos2(x, rect.center().y);
            name_text(ui.painter(), at, &name, ink, width, unavailable.is_some());
        }
        let right = pos2(rect.left() + list.name_right - 6.0, rect.center().y);
        people::dots(ui.painter(), right, list.people, &row.path);
        if let Some(why) = &unavailable
            && resp.hovered()
        {
            resp.clone().on_hover_text(why.describe());
        }
        let cells = Cells {
            stage,
            path: &row.path,
            kind: &row.kind,
            kinds: list.kinds,
            facts: cells::facts(stage, &row.path, &row.kind, list.kinds),
        };
        for &(col, x) in list.cells {
            if col.title == "Name" || col.title == "Label" {
                continue;
            }
            let r = Rect::from_min_size(
                pos2(rect.left() + x, rect.top()),
                vec2(col.width, rect.height()),
            );
            if ui.is_rect_visible(r) {
                widgets::clipped_text(
                    ui.painter(),
                    r.left_center() + vec2(4.0, 0.0),
                    &cells.text(col.title),
                    theme::small(),
                    color::TEXT,
                    col.width - 8.0,
                );
            }
        }
        self.interact(
            ui,
            cx,
            list,
            row,
            &resp,
            (icon_rect, name_rect),
            selected,
            done,
        );
    }

    /// The name of `item` as it is typed, in `at`.
    fn rename_in(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        at: Rect,
        item: &PrimPath,
        name: &str,
        done: &mut Done,
    ) {
        let Some((_, buf)) = &mut self.rename else {
            return;
        };
        let id = ui.id().with(("rename", item.as_str()));
        let Some(result) = rename_field(ui, at, buf, id) else {
            return;
        };
        done.rename_finished = true;
        if let Some(new) = result.filter(|n| !n.trim().is_empty() && *n != name) {
            let value = json!({"type": "string", "value": new});
            let set = json!({"path": item, "attr": "name", "value": value});
            cx.invoke_with("attr.set", set);
        }
        self.rename = None;
    }

    /// Clicks, drags and the menu of an item, in either view. `outline`: of its icon and its
    /// name, for what follows the pointer.
    #[allow(clippy::too_many_arguments)]
    fn interact(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        list: &List<'_>,
        row: &Row,
        resp: &egui::Response,
        outline: (Rect, Rect),
        selected: &mut Vec<PrimPath>,
        done: &mut Done,
    ) {
        let side = self.side.clone();
        if resp.clicked() {
            let mods = ui.input(|i| i.modifiers);
            if mods.command || mods.shift {
                match selected.iter().position(|p| p == &row.path) {
                    Some(i) => drop(selected.remove(i)),
                    None => selected.push(row.path.clone()),
                }
            } else {
                *selected = vec![row.path.clone()];
            }
            side.select(cx, selected.clone());
        }
        let thumbnail = outline.0.intersect(ui.clip_rect());
        if selected.contains(&row.path) {
            bae_ui::suite::Source::Project.locate(ui.ctx(), &row.path, thumbnail);
        }
        if bae_ui::clicks::double_clicked(resp)
            && !bae_ui::suite::Source::open_project_item(ui.ctx(), cx, &row.path, thumbnail)
        {
            done.opened = Some((row.path.clone(), row.kind.clone()));
        }
        if resp.clicked() && bae_ui::suite::enabled(ui.ctx()) && selected.len() == 1 {
            bae_ui::suite::select_for_copy(ui.ctx(), row.path.clone());
        }
        // A drag takes the selected items (this one when it is not
        // selected), in list order.
        if resp.drag_started() && !selected.contains(&row.path) {
            *selected = vec![row.path.clone()];
            side.select(cx, selected.clone());
        }
        let dragged = || {
            let is = |r: &&Row| selected.contains(&r.path);
            let rows = list.rows.iter().filter(is);
            rows.map(|r| r.path.clone()).collect::<Vec<_>>()
        };
        drag::source(
            resp,
            || drag::Ghost::row(outline.0, outline.1, resp, dragged().len()),
            || ItemDrag(dragged()),
        );
        let mut rename = false;
        context_menu(resp, &mut |ui| {
            if !selected.contains(&row.path) {
                *selected = vec![row.path.clone()];
                side.select(cx, selected.clone());
            }
            let on = On::Item(self.item(&row.path, &row.kind));
            rename |= side.menu(ui, cx, on) == Some(Chosen::Rename);
        });
        if rename {
            self.start_rename(row.path.clone(), &name_of(cx.stage, &row.path));
        }
    }

    /// What is left of the list below the items.
    fn blank(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, selected: &mut Vec<PrimPath>) {
        // Empty area: deselect / context menu; a double-click opens
        // Import File, as AE does. A point short of the bottom:
        // fractional heights at 1.5x must not make the list scroll.
        let rest = ui.available_rect_before_wrap();
        let height = (rest.height() - 1.0).floor().max(0.0);
        let rest = Rect::from_min_size(rest.min, vec2(rest.width(), height));
        if rest.height() <= 4.0 {
            return;
        }
        let resp = ui
            .allocate_rect(rest, Sense::click())
            .labeled(egui::WidgetType::Other, tr("Project Items"));
        if resp.clicked() {
            selected.clear();
            self.side.select(cx, Vec::new());
        }
        if bae_ui::clicks::double_clicked(&resp) {
            self.side.open_blank(cx);
        }
        context_menu(&resp, &mut |ui| {
            self.side.menu(ui, cx, On::Blank);
        });
    }

    /// Allocate the entire scroll extent once and visit only the visible bands.
    /// A pending reveal can address an off-screen item without instantiating its row.
    fn visible_bands(
        &mut self,
        ui: &mut Ui,
        rows: &[Row],
        across: usize,
        width: f32,
        height: f32,
    ) -> (Rect, std::ops::Range<usize>) {
        let count = rows.len().div_ceil(across);
        let (_, area) = ui.allocate_space(vec2(width, height * count as f32));
        if let Some(target) = self.scroll_to.as_ref()
            && let Some(i) = rows.iter().position(|row| row.path == *target)
        {
            let at = area.min + vec2(0., (i / across) as f32 * height);
            ui.scroll_to_rect(
                Rect::from_min_size(at, vec2(width, height)),
                Some(egui::Align::Center),
            );
            self.scroll_to = None;
        }
        let clip = ui.clip_rect();
        let first = ((clip.top() - area.top()) / height).floor() as usize;
        let end = ((clip.bottom() - area.top()) / height).ceil() as usize;
        (area, first.min(count)..end.min(count))
    }

    /// The items as pictures with their names.
    fn icons(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        list: &List<'_>,
        height: f32,
        selected: &mut Vec<PrimPath>,
        done: &mut Done,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("project_icons")
            // A residual wheel delta would cancel an animated reveal.
            .animated(self.scroll_to.is_none())
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let width = ui.available_width();
                let cell = CELL + PICTURE * (self.icon_scale - 1.0);
                let across = ((width / cell.x).floor() as usize).max(1);
                if BASELINE.load(std::sync::atomic::Ordering::Relaxed) {
                    for line in list.rows.chunks(across) {
                        let (_, band) = ui.allocate_space(vec2(width, cell.y));
                        for (i, row) in line.iter().enumerate() {
                            let at = band.min + vec2(cell.x * i as f32, 0.0);
                            let at = Rect::from_min_size(at, cell);
                            self.cell(ui, cx, list, row, at, selected, done);
                        }
                    }
                } else {
                    let (area, visible) = self.visible_bands(ui, list.rows, across, width, cell.y);
                    for band in visible {
                        let line = &list.rows[band * across..];
                        for (i, row) in line.iter().take(across).enumerate() {
                            let at = area.min + vec2(cell.x * i as f32, band as f32 * cell.y);
                            let at = Rect::from_min_size(at, cell);
                            self.cell(ui, cx, list, row, at, selected, done);
                        }
                    }
                }
                self.blank(ui, cx, selected);
            });
    }

    /// One item of the view of icons, in `rect`.
    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        list: &List<'_>,
        row: &Row,
        rect: Rect,
        selected: &mut Vec<PrimPath>,
        done: &mut Done,
    ) {
        let stage = cx.stage;
        let id = ui.make_persistent_id(("project_cell", row.path.as_str()));
        let visible = rect.intersect(ui.clip_rect()).intersect(list.panel);
        if !visible.is_positive() {
            return;
        }
        let resp = ui.interact(visible, id, Sense::click_and_drag());
        if row.kind == Kind::Folder {
            done.folders.push((rect, row.path.clone()));
        }
        let name = name_of(stage, &row.path);
        let is_selected = selected.contains(&row.path);
        let resp = resp.labeled_toggle(egui::WidgetType::SelectableLabel, &name, is_selected);
        let picture = Rect::from_min_size(rect.min + vec2(5.0, 5.0), PICTURE * self.icon_scale);
        if is_selected {
            ui.painter()
                .rect_filled(rect.shrink(1.0), 2.0, color::ROW_SELECTED);
        }
        ui.painter().rect_filled(picture, 1.0, color::FIELD);
        let side = self.side.clone();
        let item = self.item(&row.path, &row.kind);
        let unavailable = item.unavailable.is_some();
        if unavailable || !side.thumbnail(ui, cx, item, picture) {
            let icon = Rect::from_center_size(picture.center(), vec2(24.0, 24.0));
            self.paint_icon(ui.painter(), stage, icon, item, list.kinds);
        } else if let Some(icon) = bae_ui::file_icon::source(stage, item.path) {
            let badge = Rect::from_min_size(picture.min + vec2(2., 2.), vec2(16., 16.));
            ui.painter()
                .rect_filled(badge.expand(1.), 2., egui::Color32::from_black_alpha(148));
            icon.paint(ui.painter(), badge);
        }
        let swatch = pos2(picture.left() + 5.0, picture.bottom() + 11.0);
        icons::swatch(
            ui.painter(),
            swatch,
            8.0,
            self.side.label_color(label_of(stage, &row.path)),
        );
        let text = Rect::from_min_max(
            pos2(picture.left() + 12.0, picture.bottom() + 2.0),
            pos2(picture.right(), picture.bottom() + 20.0),
        );
        if self.rename.as_ref().is_some_and(|(r, _)| r == &row.path) {
            self.rename_in(ui, cx, text, &row.path, &name, done);
        } else {
            let ink = if is_selected {
                color::TEXT_STRONG
            } else {
                color::TEXT
            };
            name_text(
                ui.painter(),
                text.left_center(),
                &name,
                ink,
                text.width(),
                unavailable,
            );
        }
        let right = pos2(picture.right() - 3.0, picture.top() + 6.0);
        people::dots(ui.painter(), right, list.people, &row.path);
        if let Some(why) = self.unavailable.get(&row.path)
            && resp.hovered()
        {
            resp.clone().on_hover_text(why.describe());
        }
        self.interact(ui, cx, list, row, &resp, (picture, text), selected, done);
    }

    /// Items and files that are over the panel, or let go there.
    fn drops(
        &self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        panel: Rect,
        folders: &[(Rect, PrimPath)],
        new_from: Option<Rect>,
    ) {
        // Files and folders dragged from Finder / Explorer: the panel lights up
        // while they hover over it; a drop imports them into the folder under
        // the pointer (else the default folder), like AE.
        let (hovering, dropped, pointer) = ui.input(|i| {
            let files = i.raw.dropped_files.iter();
            (
                !i.raw.hovered_files.is_empty(),
                files.map(|f| f.path().to_path_buf()).collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        let under = |p: egui::Pos2| folders.iter().find(|(r, _)| r.contains(p));
        let over = pointer.is_none_or(|p| panel.contains(p));
        if hovering && over {
            light_up(ui, panel.shrink(1.0));
        }
        if !dropped.is_empty() && over {
            let into = pointer.and_then(under).map(|(_, f)| f.clone());
            let into = into.or_else(|| self.inside.clone());
            self.side.files_dropped(ui.ctx(), cx, dropped, into);
        }
        let Some(drag) = egui::DragAndDrop::payload::<ItemDrag>(ui.ctx()) else {
            return;
        };
        let Some(pointer) = pointer else { return };
        let released = || ui.input(|i| i.pointer.primary_released());
        // Dragged onto the button of something new (AE's New Composition): it is made from
        // them.
        if let Some(button) = new_from.filter(|r| r.contains(pointer)) {
            if self.side.new_from(cx, &drag.0, false) {
                drag::accept(ui.ctx());
                light_up(ui, button.expand(1.0));
                if released() {
                    self.side.new_from(cx, &drag.0, true);
                }
            }
            return;
        }
        if !panel.contains(pointer) {
            return;
        }
        // Onto a folder they go into it (the folder lights
        // up); onto the rest of the panel, to the top of the project (AE).
        let target = under(pointer).map(|(r, f)| (*r, f.clone()));
        let folder = target
            .as_ref()
            .map(|(_, f)| f.clone())
            .or_else(|| self.inside.clone());
        let parent = folder.clone().unwrap_or_else(PrimPath::root);
        let into_itself = |item: &PrimPath| {
            (folder.as_ref()).is_some_and(|f| f == item || f.ancestors().any(|a| a == *item))
        };
        let moves = !drag.0.iter().any(into_itself)
            && (drag.0.iter()).any(|item| item.parent().as_ref() != Some(&parent));
        if moves {
            drag::accept(ui.ctx());
            light_up(ui, target.map_or(panel, |(r, _)| r).shrink(1.0));
            if released() {
                cx.invoke_with("item.move", json!({"items": drag.0, "folder": folder}));
            }
        }
    }
}

/// What every row of a frame needs.
struct List<'a> {
    rows: &'a [Row],
    kinds: &'a Kinds,
    cells: &'a [(&'static Column, f32)],
    /// From the left of a row.
    name_right: f32,
    panel: Rect,
    /// A shared project: dots on the comps others have open.
    people: &'a [bae_ui::presence::Collaborator],
}

fn label_of(stage: &Stage, item: &PrimPath) -> usize {
    let label = (stage.prim(item)).and_then(|v| v.static_value("label")?.as_f64());
    label.map_or(0, |v| v as usize)
}

fn pressed_in(ui: &Ui, rect: Rect) -> bool {
    ui.input(|i| i.pointer.primary_clicked())
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|pos| rect.contains(pos))
}

impl Panel for ProjectPanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        let title = self.side.title(cx);
        TabInfo::new(title.unwrap_or_else(|| tr(cx.kind_title).to_owned()))
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let side = self.side.clone();
        self.columns.menu(ui, side.columns());
        side.panel_menu(ui, cx, &mut self.own);
    }

    fn save_state(&self) -> Option<Value> {
        let mut state = self.own.clone();
        state.insert("columns".into(), json!(self.columns));
        if let Some(sorted) = &self.sorted {
            state.insert("sorted".into(), json!(sorted));
        }
        if self.side.views().len() > 1 {
            state.insert("view".into(), json!(self.view));
        }
        Some(Value::Object(state))
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let panel_rect = ui.max_rect();
        let side = self.side.clone();
        side.begin(cx);
        let stage = cx.stage;
        let status = FootageStatus::shared(ui.ctx());
        self.unavailable = status.items(stage, cx.resources, ui.ctx());
        let asked = side.asked(cx);
        if let Some(p) = asked.rename.filter(|p| stage.has_prim(p)) {
            let name = name_of(stage, &p);
            self.start_rename(p, &name);
        }
        if let Some(text) = asked.search {
            self.search = text;
        }
        // Open the folders above the item, select it and bring it into view (AE).
        if let Some(item) = asked.reveal.filter(|p| stage.has_prim(p)) {
            for folder in item.ancestors() {
                self.collapsed.remove(&folder);
            }
            self.search.clear();
            self.inside = match side.open_folder() {
                OpenFolder::Twirls => None,
                OpenFolder::Enters => {
                    let kinds = Kinds::of(&self.kinds);
                    let folder = item.parent().filter(|p| !p.is_root());
                    folder.filter(|p| !is_container(stage, p, &kinds))
                }
            };
            side.select(cx, vec![item.clone()]);
            self.scroll_to = Some(item);
        }
        let mut selected = side.selected(cx);
        let selected_first = selected.first().cloned();
        let first_kind = selected_first.as_ref().and_then(|p| self.kind(stage, p));
        let head = selected_first.as_ref().zip(first_kind.as_ref());
        side.head(ui, cx, &self.own, head.map(|(p, kind)| self.item(p, kind)));

        let look = side.look();
        // (Not in a panel with hardly room for the field.)
        let beside = match ui.available_width() > look.beside + 90.0 {
            true => look.beside,
            false => 0.0,
        };
        let searched = ui.horizontal(|ui| {
            ui.add_space(6.0);
            let field = widgets::search_field(
                ui,
                &mut self.search,
                (ui.available_width() - 12.0 - beside).max(60.0),
            );
            if std::mem::take(&mut self.focus_search) {
                field.request_focus();
            }
        });
        let searched = searched.response.rect;
        ui.add_space(7.0);
        if self.inside.is_some() {
            self.way_back(ui, stage);
        }

        let width = ui.available_width();
        let kinds = Kinds::of(&self.kinds);
        let rows = self.rows(stage, &kinds, &|needle| side.find(cx, needle));
        if beside > 0.0 {
            let right = panel_rect.right() - 6.0;
            let at = Rect::from_x_y_ranges(right - beside..=right, searched.y_range());
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let place = egui::UiBuilder::new().max_rect(at).layout(layout);
            side.beside(&mut ui.new_child(place), cx, rows.len());
        }
        let people = people::others(cx.resources);
        let footer_h = 25.0;
        let mut done = Done::default();
        if self.view == View::Icons {
            let height = ui.available_height() - footer_h - ui.spacing().item_spacing.y;
            let list = List {
                rows: &rows,
                kinds: &kinds,
                cells: &[],
                name_right: 0.0,
                panel: panel_rect,
                people: &people,
            };
            self.icons(ui, cx, &list, height.max(20.0), &mut selected, &mut done);
        } else {
            // The 20 pt header (with its lines) above the list, the column
            // scroll bar and the footer below it.
            let list_h = (ui.available_height()
                - footer_h
                - 20.0
                - ui.spacing().scroll.bar_width
                - 3.0 * ui.spacing().item_spacing.y)
                .max(20.0);
            let scroll = egui::ScrollArea::horizontal()
                .id_salt("project_columns")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    // The header touches the list (AE).
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // AE 26: Name, then the label column, Type, Size, Frame Rate …; a
                    // 16 pt gutter for folder twirls comes first.
                    let mut x = 16.0;
                    let mut cells = Vec::new();
                    for col in side.columns() {
                        if self.columns.visible(col) {
                            cells.push((col, x));
                            x += col.width;
                        }
                    }
                    // (Of the list only: what is below it is as wide as the panel.)
                    let width = width.max(x);
                    self.header(ui, width, &cells, panel_rect);
                    let name = cells.iter().find(|(col, _)| col.title == "Name");
                    let list = List {
                        rows: &rows,
                        kinds: &kinds,
                        cells: &cells,
                        name_right: name.map_or(width, |(col, x)| x + col.width),
                        panel: panel_rect,
                        people: &people,
                    };
                    egui::ScrollArea::vertical()
                        .animated(self.scroll_to.is_none())
                        .max_height(list_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Rows touch: each is 18 pt plus its line (AE).
                            ui.spacing_mut().item_spacing.y = 0.0;
                            if BASELINE.load(std::sync::atomic::Ordering::Relaxed) {
                                for row in &*rows {
                                    let (_, rect) = ui.allocate_space(vec2(width, look.row));
                                    self.row(ui, cx, &list, row, rect, &mut selected, &mut done);
                                }
                            } else {
                                let (area, visible) =
                                    self.visible_bands(ui, &rows, 1, width, look.row);
                                for i in visible {
                                    let at = area.min + vec2(0., i as f32 * look.row);
                                    let rect = Rect::from_min_size(at, vec2(width, look.row));
                                    self.row(
                                        ui,
                                        cx,
                                        &list,
                                        &rows[i],
                                        rect,
                                        &mut selected,
                                        &mut done,
                                    );
                                }
                            }
                            self.blank(ui, cx, &mut selected);
                        });
                });
            // egui identifies its native scroll bars by axis (horizontal is zero).
            if let Some(bar) = ui.ctx().read_response(scroll.id.with(0_usize)) {
                bar.labeled(egui::WidgetType::ScrollBar, tr("Scroll Project Columns"));
            }
        }

        let (foot, _) = ui.allocate_exact_size(vec2(width, footer_h), Sense::hover());
        ui.painter().hline(
            foot.x_range(),
            foot.top() + 0.5,
            egui::Stroke::new(1.0, color::APP_BG),
        );
        let clicked = side.footer(ui, cx, foot);
        self.new_from = clicked.new_from;
        if clicked.new_folder {
            let into = selected_first
                .as_ref()
                .filter(|_| first_kind == Some(Kind::Folder));
            let into = into.cloned().or_else(|| self.inside.clone());
            side.new_folder(cx, into.as_ref());
        }
        if clicked.delete {
            side.delete(cx, side.selected(cx), true);
        }
        if let Some(view) = clicked.view.filter(|v| side.views().contains(v)) {
            self.view = view;
        }
        if let Some(opened) = done.opened {
            self.open(cx, &opened);
        }
        self.drops(ui, cx, panel_rect, &done.folders, clicked.new_from);
        // Enter renames the selected item (AE) — unless a focused widget, e.g. a
        // button in another panel, took the Enter.
        if cx.focused
            && !done.rename_finished
            && self.rename.is_none()
            && bae_ui::panel_key_pressed(ui, egui::Key::Enter)
            && let Some(p) = &selected_first
        {
            match side.enter_opens() {
                true => self.open_selected(cx),
                false => self.start_rename(p.clone(), &name_of(stage, p)),
            }
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let side = self.side.clone();
        side.action(self, action, cx)
    }
}

/// Chinese of what this panel says itself (keys are the English text, see `bae_ui::i18n`).
/// A craft registers it, before its own words for the same.
pub const ZH: &[(&str, &str)] = &[
    (
        "The file is missing. Colour bars are shown instead.",
        "文件缺失，显示为彩条。",
    ),
    (
        "BAE cannot read this file. Colour bars are shown instead.",
        "BAE 无法读取此文件，显示为彩条。",
    ),
    (
        "The proxy file is missing; the original is used.",
        "代理文件缺失，正在使用原始素材。",
    ),
    (MISSING_FOOTAGE, "缺失素材"),
    ("Name", "名称"),
    ("Label", "标签"),
    ("Type", "类型"),
    ("Size", "大小"),
    ("Duration", "持续时间"),
    ("Frame Rate", "帧速率"),
    ("Folder", "文件夹"),
    ("Footage", "素材"),
    ("Solid", "纯色"),
    ("Subclip", "子剪辑"),
    ("Placeholder", "占位符"),
    ("Untitled", "未命名"),
    ("Columns", "列数"),
    ("Hide This", "隐藏此项"),
    ("Rename This...", "重命名此项..."),
    ("Up One Folder", "返回上一级"),
];

#[cfg(test)]
mod tests;

static BASELINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
