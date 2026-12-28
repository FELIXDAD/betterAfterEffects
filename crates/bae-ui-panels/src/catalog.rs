//! A tree of things to look for and drag out: the Effects panel. Folders open and close, a
//! search opens every folder with something found in it, the arrow keys go through the rows, a
//! double-click uses what is there and a drag takes it to a layer or a clip.
//!
//! What is in the tree is the craft's ([`CatalogSide::tree`]): After Effects lists categories,
//! Premiere has folders with icons and bins of the user's own. So are the menus, what is above
//! and below the tree, and what a double-click does.

use std::collections::HashSet;
use std::sync::Arc;

use bae_ui::icons::{self, Icon};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Invocation, PanelContext, drag, tr, widgets};
use egui::{Align, Button, Layout, Rect, Response, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::effects::{EffectDrag, What};

/// The rows of a tree, each folder's right after it.
#[derive(Debug, Default)]
pub struct Tree {
    rows: Vec<Row>,
    /// The folder that is added to now.
    parent: Option<usize>,
}

#[derive(Debug)]
struct Row {
    kind: Kind,
    depth: usize,
    /// The folder it is in.
    parent: Option<usize>,
    /// The row after the last one in it.
    end: usize,
}

#[derive(Debug)]
enum Kind {
    Folder(Folder),
    Entry(Entry),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// Names it among the open ones, whatever the language.
    pub id: String,
    /// As shown.
    pub title: String,
    /// It shows, open, whatever is looked for.
    pub stays: bool,
    /// After Effects' categories: the title is only a title, and all that is in it starts at a
    /// column of its own.
    pub plain: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub what: What,
    /// As shown.
    pub name: String,
    /// All it is found by, in small letters: its names in both languages, the names of the
    /// folders it is in where they count.
    pub find: String,
    /// Before the name.
    pub icon: Option<Icon>,
    /// A frame around the icon: Premiere's default transition.
    pub marked: bool,
    /// At the right end, one column each: that it is accelerated, works in 32 bits.
    pub badges: Vec<Icon>,
    /// Why it cannot be used; it is shown gray and says so.
    pub why_not: Option<&'static str>,
}

impl Entry {
    pub fn new(what: What, name: impl Into<String>, find: impl Into<String>) -> Self {
        Entry {
            what,
            name: name.into(),
            find: find.into(),
            icon: None,
            marked: false,
            badges: Vec::new(),
            why_not: None,
        }
    }
}

impl Tree {
    /// Adds `folder` with what `inside` adds.
    pub fn folder(&mut self, folder: Folder, inside: impl FnOnce(&mut Tree)) {
        let at = self.rows.len();
        self.push(Kind::Folder(folder));
        let before = self.parent.replace(at);
        inside(self);
        self.parent = before;
        self.rows[at].end = self.rows.len();
    }

    pub fn entry(&mut self, entry: Entry) {
        self.push(Kind::Entry(entry));
    }

    fn push(&mut self, kind: Kind) {
        self.rows.push(Row {
            kind,
            depth: self.parent.map_or(0, |p| self.rows[p].depth + 1),
            parent: self.parent,
            end: self.rows.len() + 1,
        });
    }

    /// The rows that show, by their numbers: what is in open folders; when `query` is looked
    /// for, what is found and the folders it is in.
    fn shown(&self, query: &str, open: &HashSet<String>) -> Vec<usize> {
        let searching = !query.is_empty();
        let mut found = vec![!searching; self.rows.len()];
        if searching {
            for (at, row) in self.rows.iter().enumerate().rev() {
                found[at] = match &row.kind {
                    Kind::Entry(entry) => entry.find.contains(query),
                    Kind::Folder(folder) => folder.stays || found[at + 1..row.end].contains(&true),
                };
            }
        }
        let (mut out, mut at) = (Vec::new(), 0);
        while let Some(row) = self.rows.get(at) {
            let closed =
                matches!(&row.kind, Kind::Folder(f) if !searching && !open.contains(&f.id));
            if found[at] {
                out.push(at);
            }
            at = if closed || !found[at] {
                row.end
            } else {
                at + 1
            };
        }
        out
    }

    fn folder_at(&self, at: Option<usize>) -> Option<&Folder> {
        match &self.rows.get(at?)?.kind {
            Kind::Folder(folder) => Some(folder),
            Kind::Entry(_) => None,
        }
    }

    /// What selects row `at`.
    fn name(&self, at: usize) -> Picked {
        match &self.rows[at].kind {
            Kind::Folder(folder) => Picked::Folder(folder.id.clone()),
            Kind::Entry(entry) => {
                let folder = self.folder_at(self.rows[at].parent);
                Picked::Entry(
                    entry.what.clone(),
                    folder.map(|f| f.id.clone()).unwrap_or_default(),
                )
            }
        }
    }

    fn is(&self, at: usize, picked: &Picked) -> bool {
        match (&self.rows[at].kind, picked) {
            (Kind::Folder(folder), Picked::Folder(id)) => folder.id == *id,
            (Kind::Entry(entry), Picked::Entry(what, id)) => {
                let folder = self.folder_at(self.rows[at].parent);
                entry.what == *what && folder.map_or("", |f| &f.id) == id
            }
            _ => false,
        }
    }

    fn at(&self, picked: &Picked) -> Option<usize> {
        (0..self.rows.len()).find(|at| self.is(*at, picked))
    }
}

/// What is selected.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Picked {
    Folder(String),
    /// An entry, and the folder it was picked in (one can be in several).
    Entry(What, String),
}

/// What is selected, for the craft's menus and buttons.
#[derive(Clone, Copy, Debug)]
pub enum On<'a> {
    Folder(&'a Folder),
    Entry(&'a Entry),
}

/// The measures of a tree's rows, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    pub height: f32,
    pub gap: f32,
    pub indent: f32,
}

/// How the tree is drawn. The default is After Effects' way.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The height of a row, what is between two, and how much farther in a folder's rows are.
    /// `None`: as everything in the program.
    pub rows: Option<Rows>,
    /// A faint line down the left of what is in a folder.
    pub lines: bool,
    /// Before the name of a closed and of an open folder.
    pub folder_icons: Option<[Icon; 2]>,
    /// A click on a folder's name selects it; else it opens or closes it.
    pub folders_picked: bool,
    /// Entries have a menu ([`CatalogSide::entry_menu`]).
    pub entry_menus: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            rows: None,
            lines: true,
            folder_icons: None,
            folders_picked: false,
            entry_menus: false,
        }
    }
}

/// What another part of the program asks of the panel, once.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    /// Show this folder open, with nothing looked for, from the top.
    pub browse: Option<String>,
}

/// Rows and folders the arrow keys went by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    /// Rows down (up when negative).
    pub step: i32,
    /// Open (positive) or close (negative) the folder the selection is or is in.
    pub fold: i32,
}

/// What the panel asks its craft.
pub trait CatalogSide {
    /// What there is. Asked every frame: make it again only when something changed.
    fn tree(&mut self, cx: &PanelContext<'_>) -> Arc<Tree>;

    fn look(&self) -> Look {
        Look::default()
    }

    /// `entry` was double-clicked.
    fn use_it(&mut self, cx: &mut PanelContext<'_>, entry: &Entry);

    fn asked(&mut self, cx: &PanelContext<'_>) -> Asked {
        let _ = cx;
        Asked::default()
    }

    /// Right of the search field, which leaves [`CatalogSide::beside_width`] for it.
    fn beside(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let _ = (ui, cx);
    }

    fn beside_width(&self) -> f32 {
        0.0
    }

    /// The row of buttons under the tree, [`CatalogSide::below_height`] high.
    fn below(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, picked: Option<On<'_>>) {
        let _ = (ui, cx, picked);
    }

    fn below_height(&self) -> f32 {
        0.0
    }

    /// The panel's own menu.
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, picked: Option<On<'_>>) {
        let _ = (ui, cx, picked);
    }

    /// The menu of one entry ([`Look::entry_menus`]).
    fn entry_menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, entry: &Entry) {
        let _ = (ui, cx, entry);
    }

    /// Whether `folder` takes what is dragged over it (a bin of the user's own).
    fn takes(&self, folder: &Folder, dragged: &EffectDrag) -> bool {
        let _ = (folder, dragged);
        false
    }

    /// It was dropped there.
    fn dropped(&mut self, cx: &mut PanelContext<'_>, folder: &Folder, dragged: &EffectDrag) {
        let _ = (cx, folder, dragged);
    }

    /// The list is drawn in `area`: what else can be dropped on it.
    fn over(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, area: Rect) {
        let _ = (ui, cx, area);
    }

    /// A command while the panel has the focus. The arrow keys are added to `keys`.
    fn action(
        &mut self,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
        keys: &mut Keys,
        picked: Option<On<'_>>,
    ) -> bool {
        let _ = (action, cx, keys, picked);
        false
    }
}

/// The rows of a tree that show, until something changes.
struct Shown {
    tree: Arc<Tree>,
    query: String,
    rows: Vec<usize>,
}

/// The panel. The craft's [`bae_ui::Panel`] holds one and calls it.
#[derive(Default)]
pub struct Catalog {
    search: String,
    open: HashSet<String>,
    picked: Option<Picked>,
    shown: Option<Shown>,
    keys: Keys,
    /// Scroll the selection into view.
    reveal: bool,
}

/// What the rows did this frame.
#[derive(Default)]
struct Did {
    toggle: Option<usize>,
    pick: Option<usize>,
    used: Option<usize>,
    drop: Option<(usize, Arc<EffectDrag>)>,
}

impl Catalog {
    /// What is selected, as it is in the tree now.
    fn picked<'a>(&self, tree: &'a Tree) -> Option<On<'a>> {
        let at = tree.at(self.picked.as_ref()?)?;
        Some(match &tree.rows[at].kind {
            Kind::Folder(folder) => On::Folder(folder),
            Kind::Entry(entry) => On::Entry(entry),
        })
    }

    pub fn menu(&mut self, side: &mut dyn CatalogSide, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let tree = self.shown.as_ref().map(|s| s.tree.clone());
        let picked = tree.as_deref().and_then(|tree| self.picked(tree));
        side.menu(ui, cx, picked);
    }

    pub fn on_action(
        &mut self,
        side: &mut dyn CatalogSide,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
    ) -> bool {
        let tree = self.shown.as_ref().map(|s| s.tree.clone());
        let picked = tree.as_deref().and_then(|tree| self.picked(tree));
        side.action(action, cx, &mut self.keys, picked)
    }

    /// The rows of `tree` that show.
    fn list(&mut self, tree: Arc<Tree>) {
        let query = self.search.trim().to_lowercase();
        let same = |s: &Shown| Arc::ptr_eq(&s.tree, &tree) && s.query == query;
        if self.shown.as_ref().is_some_and(same) {
            return;
        }
        let rows = tree.shown(&query, &self.open);
        self.shown = Some(Shown { tree, query, rows });
    }

    fn set_open(&mut self, id: &str, open: bool) {
        let changed = match open {
            true => self.open.insert(id.to_owned()),
            false => self.open.remove(id),
        };
        if changed && let Some(shown) = &mut self.shown {
            shown.rows = shown.tree.shown(&shown.query, &self.open);
        }
    }

    /// The arrow keys since the last frame.
    fn navigate(&mut self, look: &Look) {
        let Keys { step, fold } = std::mem::take(&mut self.keys);
        let Some(shown) = &self.shown else { return };
        if (step, fold) == (0, 0) {
            return;
        }
        let tree = shown.tree.clone();
        let was = self.picked.as_ref().and_then(|p| tree.at(p));
        if step != 0 {
            let can = |at: &usize| match &tree.rows[*at].kind {
                Kind::Folder(_) => look.folders_picked,
                Kind::Entry(entry) => entry.why_not.is_none(),
            };
            let rows: Vec<usize> = shown.rows.iter().copied().filter(can).collect();
            if let Some(last) = rows.len().checked_sub(1) {
                let next = match was.and_then(|at| rows.iter().position(|r| *r == at)) {
                    Some(i) => i.saturating_add_signed(step as isize).min(last),
                    None if step > 0 => 0,
                    None => last,
                };
                self.picked = Some(tree.name(rows[next]));
                self.reveal = true;
            }
        }
        if fold != 0
            && let Some(at) = was
            && let Some(folder) = tree
                .folder_at(Some(at))
                .or_else(|| tree.folder_at(tree.rows[at].parent))
        {
            self.set_open(&folder.id, fold > 0);
        }
    }

    /// Draws the panel.
    pub fn ui(&mut self, side: &mut dyn CatalogSide, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let look = side.look();
        let browse = side.asked(cx).browse;
        if let Some(id) = &browse {
            self.search.clear();
            self.set_open(id, true);
        }
        ui.horizontal(|ui| {
            let beside = side.beside_width();
            let width = match beside > 0.0 {
                true => (ui.available_width() - beside).max(40.0),
                false => f32::INFINITY,
            };
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(tr("Search"))
                    .desired_width(width),
            );
            field.labeled_value(egui::WidgetType::TextEdit, tr("Search"), &self.search);
            if beside > 0.0 {
                side.beside(ui, cx);
            }
        });
        ui.add_space(4.0);
        let tree = side.tree(cx);
        self.list(tree.clone());
        self.navigate(&look);
        let below = side.below_height();
        let mut did = Did::default();
        let area = ui.available_rect_before_wrap();
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if below > 0.0 {
            scroll = scroll.max_height((ui.available_height() - below).max(0.0));
        }
        if browse.is_some() {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_viewport(ui, |ui, view| {
            self.rows(side, ui, cx, &look, view, &mut did);
        });
        side.over(ui, cx, area.with_max_y(area.bottom() - below));
        if below > 0.0 {
            let rect = ui.available_rect_before_wrap();
            let line = Rect::from_min_size(rect.min, vec2(rect.width(), below));
            let layout = Layout::left_to_right(Align::Center);
            ui.scope_builder(UiBuilder::new().max_rect(line).layout(layout), |ui| {
                side.below(ui, cx, self.picked(&tree));
            });
        }
        if let Some(at) = did.pick {
            self.picked = Some(tree.name(at));
        }
        if let Some(folder) = tree.folder_at(did.toggle) {
            let open = !self.open.contains(&folder.id);
            self.set_open(&folder.id, open);
            ui.ctx().request_repaint();
        }
        if let Some((at, dragged)) = did.drop
            && let Some(folder) = tree.folder_at(Some(at))
        {
            side.dropped(cx, folder, &dragged);
        }
        if let Some(at) = did.used
            && let Kind::Entry(entry) = &tree.rows[at].kind
        {
            side.use_it(cx, entry);
        }
    }

    /// Draws the rows in `view` (in the list's own coordinates).
    fn rows(
        &mut self,
        side: &mut dyn CatalogSide,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        look: &Look,
        view: Rect,
        did: &mut Did,
    ) {
        let Some(Shown { tree, query, rows }) = &self.shown else {
            return;
        };
        let spacing = ui.spacing();
        let measures = look.rows.unwrap_or(Rows {
            height: spacing.interact_size.y,
            gap: spacing.item_spacing.y,
            indent: spacing.indent,
        });
        let pitch = measures.height + measures.gap;
        ui.set_height((pitch * rows.len() as f32 - measures.gap).max(0.0));
        let area = ui.max_rect();
        let row_rect = |i: usize| {
            let top = area.top() + pitch * i as f32;
            Rect::from_x_y_ranges(area.x_range(), top..=top + measures.height)
        };
        let is_picked = |at: usize| self.picked.as_ref().is_some_and(|p| tree.is(at, p));
        if self.reveal {
            if let Some(i) = rows.iter().position(|at| is_picked(*at)) {
                ui.scroll_to_rect(row_rect(i), None);
            }
            self.reveal = false;
        }
        let first = (view.min.y / pitch).max(0.0) as usize;
        for (i, at) in rows.iter().copied().enumerate().skip(first) {
            if i as f32 * pitch > view.max.y {
                break;
            }
            let row = Drawn {
                tree,
                at,
                rect: row_rect(i),
                look,
                indent: measures.indent,
                picked: is_picked(at),
                searching: !query.is_empty(),
                open: !query.is_empty()
                    || (tree.folder_at(Some(at))).is_some_and(|f| self.open.contains(&f.id)),
            };
            row.draw(side, ui, cx, did);
        }
        if look.lines {
            let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
            for (i, at) in rows.iter().copied().enumerate() {
                // (Rows are in the tree's order.)
                let last = rows.partition_point(|r| *r < tree.rows[at].end) - 1;
                let plain = tree.folder_at(Some(at)).is_none_or(|f| f.plain);
                if plain || last == i || last < first {
                    continue;
                }
                if i as f32 * pitch > view.max.y {
                    break;
                }
                let x = area.left() + measures.indent * (tree.rows[at].depth as f32 + 0.5);
                let (top, bottom) = (row_rect(i + 1).top(), row_rect(last).bottom() - 2.0);
                ui.painter()
                    .line_segment([pos2(x, top), pos2(x, bottom)], stroke);
            }
        }
    }
}

/// One row, as it is drawn.
struct Drawn<'a> {
    tree: &'a Tree,
    at: usize,
    rect: Rect,
    look: &'a Look,
    indent: f32,
    picked: bool,
    searching: bool,
    open: bool,
}

/// Where the names in a [`Folder::plain`] one start.
const PLAIN_COLUMN: f32 = 28.0;
/// A column of [`Entry::badges`].
const BADGE: f32 = 18.0;

impl Drawn<'_> {
    fn draw(
        &self,
        side: &mut dyn CatalogSide,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        did: &mut Did,
    ) {
        let row = &self.tree.rows[self.at];
        let in_plain = self.tree.folder_at(row.parent).is_some_and(|f| f.plain);
        let x = match in_plain {
            true => self.indent * (row.depth as f32 - 1.0) + PLAIN_COLUMN,
            false => self.indent * row.depth as f32,
        };
        let mut rect = self.rect;
        rect.min.x += x;
        let layout = Layout::left_to_right(Align::Center);
        let build = UiBuilder::new().id_salt(self.at).max_rect(rect);
        let ui = &mut ui.new_child(build.layout(layout));
        match &row.kind {
            Kind::Folder(folder) => self.folder(folder, side, ui, did),
            Kind::Entry(entry) => self.entry(entry, in_plain, side, ui, cx, did),
        }
    }

    fn folder(&self, folder: &Folder, side: &dyn CatalogSide, ui: &mut Ui, did: &mut Did) {
        let mut open = self.open;
        let mut toggle = widgets::disclosure(ui, &mut open).clicked();
        if let Some([closed, opened]) = self.look.folder_icons {
            icon(ui, if self.open { opened } else { closed }, false);
        }
        if folder.plain {
            ui.label(&folder.title);
        } else {
            let name = ui.selectable_label(self.picked, &folder.title);
            if self.look.folders_picked {
                if name.clicked() {
                    did.pick = Some(self.at);
                }
                toggle |= bae_ui::clicks::double_clicked(&name);
            } else {
                toggle |= name.clicked();
            }
        }
        if toggle && !self.searching {
            did.toggle = Some(self.at);
        }
        if let Some(dragged) = egui::DragAndDrop::payload::<EffectDrag>(ui.ctx())
            && ui.rect_contains_pointer(self.rect)
            && side.takes(folder, &dragged)
        {
            drag::accept(ui.ctx());
            let stroke = Stroke::new(1.0, color::ACCENT);
            ui.painter()
                .rect_stroke(self.rect, 2.0, stroke, egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.primary_released()) {
                did.drop = Some((self.at, dragged));
            }
        }
    }

    fn entry(
        &self,
        entry: &Entry,
        in_plain: bool,
        side: &mut dyn CatalogSide,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        did: &mut Did,
    ) {
        if let Some(kind) = entry.icon {
            icon(ui, kind, entry.marked);
        }
        let mut at = self.rect.right();
        for badge in entry.badges.iter().rev() {
            at -= BADGE;
            let square = Rect::from_center_size(
                pos2(at + BADGE / 2.0, self.rect.center().y),
                vec2(12.0, 12.0),
            );
            icons::paint(ui.painter(), square, *badge, color::ICON);
        }
        if let Some(why) = entry.why_not {
            let text = egui::RichText::new(&entry.name).color(color::TEXT_DISABLED);
            ui.add(egui::Label::new(text).sense(Sense::hover()))
                .on_hover_text(tr(why));
            return;
        }
        let mut text = egui::RichText::new(&entry.name);
        if in_plain {
            text = text.color(color::TEXT);
        }
        let name: Response =
            ui.add(Button::selectable(self.picked, text).sense(Sense::click_and_drag()));
        drag::source(&name, || drag::Ghost::of(&name, 1), || entry.what.drag());
        if name.clicked() || name.secondary_clicked() {
            did.pick = Some(self.at);
        }
        if bae_ui::clicks::double_clicked(&name) {
            did.used = Some(self.at);
        }
        if self.look.entry_menus {
            name.context_menu(|ui| side.entry_menu(ui, cx, entry));
        }
    }
}

/// `kind` before a name, `marked` with a frame around it.
fn icon(ui: &mut Ui, kind: Icon, marked: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    icons::paint(ui.painter(), rect, kind, color::ICON);
    if marked {
        let stroke = Stroke::new(1.0, color::ACCENT);
        ui.painter()
            .rect_stroke(rect.expand(1.0), 2.0, stroke, egui::StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests;
