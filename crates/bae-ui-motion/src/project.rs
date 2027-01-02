//! What motion answers the Project panel ([`bae_ui_panels::project`]), with AE's columns, menus
//! and buttons (New Folder / New Composition / Delete), and what a comp is as an item of it.
//! Double-click a comp to open it; drag an item into the timeline or viewer to add it as a
//! layer.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use bae_anim::glam::DVec2;
use bae_app::Registry;
use bae_model::{LayerKind, PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_ui::Accessible as _;
pub(crate) use bae_ui::drag::ItemDrag;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{Invocation, Panel, PanelContext, tr};
pub(crate) use bae_ui_panels::project::format_bytes;
use bae_ui_panels::project::{
    self as shared, Asked, Chosen, Facts, Footer, Item, Kind, On, OpenFolder, ProjectSide,
};
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Map, Value as Json, json};

use crate::common;
use crate::panel_columns::Column;
use crate::session::SharedSession;

pub(crate) enum DropPlacement {
    Viewer(Option<DVec2>),
    Timeline { index: usize, start: Option<Time> },
}

/// What a comp makes of project items dropped on it.
pub(crate) trait AsLayers {
    /// The items that can become layers of `comp` (not folders, not `comp`
    /// itself or a comp that contains it).
    fn layer_items(&self, stage: &Stage, comp: &PrimPath) -> Vec<PrimPath>;

    /// Add the items to the active comp as layers, in order (drag and drop).
    fn add_as_layer(
        &self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        placement: DropPlacement,
    );
}

impl AsLayers for ItemDrag {
    fn layer_items(&self, stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
        self.0
            .iter()
            .filter(|item| match item_kind(stage, item) {
                Some(ItemKind::Comp) => !query::would_nest_recursively(stage, comp, item),
                Some(ItemKind::Footage | ItemKind::Solid) => true,
                _ => false,
            })
            .cloned()
            .collect()
    }

    fn add_as_layer(
        &self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        placement: DropPlacement,
    ) {
        let Some(active) = session.lock().active_comp.clone() else {
            return;
        };
        let items = self.layer_items(cx.stage, &active);
        let group = (items.len() > 1).then(bae_model::UndoGroup::new);
        for (k, item) in items.iter().enumerate() {
            let placement = match &placement {
                DropPlacement::Viewer(p) => DropPlacement::Viewer(*p),
                DropPlacement::Timeline { index, start } => DropPlacement::Timeline {
                    index: index + k,
                    start: *start,
                },
            };
            add_item_layer(cx, session, item, placement, group);
        }
    }
}

/// Add one project item to the active comp as a layer.
fn add_item_layer(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    item: &PrimPath,
    placement: DropPlacement,
    group: Option<bae_model::UndoGroup>,
) {
    let stage = cx.stage;
    let kind = if query::comp_info(stage, item).is_some() {
        LayerKind::PreComp
    } else {
        match stage
            .prim(item)
            .and_then(|v| query::static_value(&v, "kind"))
        {
            Some(Value::Enum(k)) if k == "solid" => LayerKind::Solid,
            _ if stage.prim(item).is_some_and(|v| {
                v.value("has_audio").and_then(Value::as_bool) == Some(true)
                    && v.value("has_video").and_then(Value::as_bool) == Some(false)
            }) =>
            {
                LayerKind::Audio
            }
            _ => LayerKind::Footage,
        }
    };
    let mut extra = json!({"source": item, "name": query::display_name_of(stage, item)});
    if let Some(group) = group {
        extra[bae_model::UNDO_GROUP] = json!(group);
    }
    match placement {
        DropPlacement::Viewer(Some(p)) => extra["position"] = json!([p.x, p.y]),
        DropPlacement::Viewer(None) => {}
        DropPlacement::Timeline { index, start } => {
            extra["index"] = json!(index);
            if let Some(start) = start {
                extra["start"] = json!(start);
            }
        }
    }
    common::new_layer(cx, session, kind, extra);
}

/// The size (pixels) of a project item that has one: a comp, footage, a solid.
pub(crate) fn item_size(stage: &Stage, item: &PrimPath) -> Option<(f64, f64)> {
    if let Some(info) = query::comp_info(stage, item) {
        return Some((f64::from(info.width), f64::from(info.height)));
    }
    if let Some([w, h]) = bae_model::document::still(stage, item) {
        return Some((w, h));
    }
    let v = stage.prim(item)?;
    let num = |a: &str| v.value(a).and_then(Value::as_f64);
    Some((num("width")?, num("height")?))
}

/// File ▸ Dependencies ▸ Find Missing Footage: the Project panel search that
/// lists the footage whose file is not found (AE).
pub(crate) use bae_ui_panels::project::MISSING_FOOTAGE;
/// Find Missing Effects / Fonts: the searches that list the comps using an
/// effect BAE does not have, or a font that is not installed.
pub(crate) const MISSING_EFFECTS: &str = "Missing Effects";
pub(crate) const MISSING_FONTS: &str = "Missing Fonts";

/// The comp of a prim inside one (an effect, a layer).
fn comp_of(stage: &Stage, p: &PrimPath) -> Option<PrimPath> {
    p.ancestors()
        .find(|a| stage.prim(a).is_some_and(|v| v.is_a(&PrimType::COMP)))
}

/// Comps with an effect whose definition the app does not have.
fn comps_missing_effects(
    stage: &Stage,
    effects: Option<&crate::effects::EffectRegistries>,
) -> HashSet<PrimPath> {
    let Some(effects) = effects else {
        return HashSet::new();
    };
    stage
        .traverse()
        .into_iter()
        .filter(|p| {
            stage.prim(p).is_some_and(|v| {
                v.is_a(&PrimType::EFFECT)
                    && v.value("match_name")
                        .and_then(|m| m.as_str())
                        .is_some_and(|m| {
                            effects.def(m).is_none() && bae_model::effect::left_out(m).is_none()
                        })
            })
        })
        .filter_map(|p| comp_of(stage, &p))
        .collect()
}

/// Comps with a text layer using a font that is neither installed nor came with
/// a project (once the fonts are indexed; before that nothing counts as
/// missing).
fn comps_missing_fonts(stage: &Stage) -> HashSet<PrimPath> {
    let Some(catalog) = crate::ae_panels::character::whole_catalog() else {
        return HashSet::new();
    };
    let missing = |doc: &bae_model::TextDocument| {
        std::iter::once(&doc.style)
            .chain(doc.runs.iter().map(|r| &r.style))
            .any(|s| catalog.lookup(&s.font).is_none())
    };
    let mut out = HashSet::new();
    for comp in query::comps(stage) {
        for layer in query::comp_layers(stage, &comp) {
            let Some(spec) = query::attr_spec(stage, &layer, "text:source") else {
                continue;
            };
            let docs = spec
                .value
                .iter()
                .chain(spec.keyframes.values().map(|k| &k.value));
            if docs
                .filter_map(|v| match v {
                    bae_model::Value::TextDocument(d) => Some(d.as_ref()),
                    _ => None,
                })
                .any(missing)
            {
                out.insert(comp.clone());
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemKind {
    Folder,
    Comp,
    Footage,
    Solid,
}

pub(crate) fn item_kind(stage: &Stage, path: &PrimPath) -> Option<ItemKind> {
    let v = stage.prim(path)?;
    let t = v.prim_type()?;
    if *t == PrimType::FOLDER {
        Some(ItemKind::Folder)
    } else if *t == PrimType::COMP {
        Some(ItemKind::Comp)
    } else if bae_model::document::is_still(&v) {
        Some(ItemKind::Footage)
    } else if *t == PrimType::ASSET {
        let kind = query::static_value(&v, "kind");
        Some(if matches!(&kind, Some(Value::Enum(k)) if k == "solid") {
            ItemKind::Solid
        } else {
            ItemKind::Footage
        })
    } else {
        None
    }
}

/// The prim type a comp is registered under ([`shared::ItemKind`]).
const COMP: &str = "Comp";

/// The setting of the panel's menu for a checkerboard behind the picture of an item.
const GRID: &str = "thumbnail_grid";

/// The session has what is selected, for AE's commands.
struct MotionSide;

impl ProjectSide for MotionSide {
    fn selected(&self, cx: &PanelContext<'_>) -> Vec<PrimPath> {
        common::session(cx.resources).lock().selected_items.clone()
    }

    fn select(&self, cx: &PanelContext<'_>, items: Vec<PrimPath>) {
        common::session(cx.resources).lock().selected_items = items;
    }

    fn begin(&self, cx: &PanelContext<'_>) {
        common::session(cx.resources).lock().sync(cx.stage);
    }

    fn asked(&self, cx: &PanelContext<'_>) -> Asked {
        let session = common::session(cx.resources);
        let mut s = session.lock();
        Asked {
            // The Timeline's Rename.
            rename: s.rename_item.take(),
            search: s.project_search.take(),
            // Layer ▸ Reveal … in Project.
            reveal: s.reveal_in_project.take(),
        }
    }

    fn columns(&self) -> &'static [Column] {
        COLUMNS
    }

    fn head(
        &self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        own: &Map<String, Json>,
        of: Option<Item<'_>>,
    ) {
        // AE 26: a 114 × 64 pt thumbnail and three lines beside it, 108 pt
        // above the search field.
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.0), Sense::hover());
        let p = ui.painter();
        let Some(item) = of else {
            return;
        };
        let path = item.path;
        let stage = cx.stage;
        let x = if crate::prefs::current(cx.resources)
            .bool("appearance.disable_thumbnails_in_project_panel")
        {
            rect.left() + 8.0
        } else {
            let thumb = Rect::from_min_size(rect.min + vec2(7.0, 2.0), vec2(114.0, 64.0));
            if own.get(GRID).and_then(Json::as_bool) == Some(true) {
                crate::viewer::checkerboard(p, thumb, cx.resources);
            } else {
                p.rect_filled(thumb, 1.0, color::FIELD);
            }
            let icon = match item.kind {
                Kind::Folder => Icon::Folder,
                Kind::Of(of) if *of == PrimType::COMP => Icon::Composition,
                _ => Icon::Footage,
            };
            // AE: a missing item's thumbnail is its colour bars.
            if item.unavailable.is_some() {
                crate::footage_status::paint_icon(p, thumb.shrink(1.0));
            } else {
                icons::paint(
                    p,
                    Rect::from_center_size(thumb.center(), vec2(20.0, 20.0)),
                    icon,
                    color::ICON_DIM,
                );
            }
            thumb.right() + 5.0
        };
        let mut y = rect.top() + 7.5;
        let mut line = |text: String, c| {
            p.text(pos2(x, y), Align2::LEFT_CENTER, text, theme::body(), c);
            y += 13.0;
        };
        line(query::display_name_of(stage, path), color::TEXT_STRONG);
        if let Some(info) = query::comp_info(stage, path) {
            line(
                format!(
                    "{} x {} ({:.2})",
                    info.width, info.height, info.pixel_aspect
                ),
                color::TEXT,
            );
            line(
                format!(
                    "Δ {}, {:.2} fps",
                    common::duration_code(&info, info.duration),
                    info.frame_rate.as_f64()
                ),
                color::TEXT,
            );
        } else if let Some(v) = stage.prim(path) {
            let w = query::static_value(&v, "width").and_then(|v| v.as_f64());
            let h = query::static_value(&v, "height").and_then(|v| v.as_f64());
            if let (Some(w), Some(h)) = (w, h) {
                line(format!("{w} x {h}"), color::TEXT);
            }
        }
    }
    fn footer(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, foot: Rect) -> Footer {
        // AE 26: at the left Interpret Footage,
        // New Folder, New Composition, project render settings, the project's
        // color depth in a field and Delete.
        let session = common::session(cx.resources);
        let button = |ui: &mut Ui, cx_: f32, icon: Icon, tip: &str| {
            let r = Rect::from_center_size(
                pos2(foot.left() + cx_, foot.center().y + 0.5),
                vec2(22.0, 22.0),
            );
            let resp = ui
                .put(r, |ui: &mut Ui| icons::button(ui, icon, 22.0, false))
                .labeled(egui::WidgetType::Button, tr(tip));
            resp.on_hover_text(tr(tip))
        };
        let mut footer = Footer::default();
        if button(ui, 12.0, Icon::InterpretFootage, "Interpret Footage").clicked() {
            cx.invoke(crate::actions::ids::INTERPRET_FOOTAGE);
        }
        footer.new_folder = button(ui, 35.0, Icon::Folder, "New Folder").clicked();
        let new_comp = button(ui, 59.0, Icon::Composition, "New Composition");
        footer.new_from = Some(new_comp.rect);
        if new_comp.clicked() {
            let first = session.lock().selected_items.first().cloned();
            let folder = first.filter(|p| item_kind(cx.stage, p) == Some(ItemKind::Folder));
            common::new_comp(cx, &session, folder.as_ref());
            cx.open_panel("composition");
        }
        // AE 26: a rocket (the project's renderer) opens Project Settings.
        const RENDER_TIP: &str =
            "Click to open Project Settings and adjust project render settings.";
        if button(ui, 82.0, Icon::Launch, RENDER_TIP).clicked() {
            cx.invoke("motion.file.project_settings");
        }
        // AE: the project's color depth; a click opens Project Settings.
        let depth = project_depth(cx.stage);
        let label = format!("{depth} bpc");
        let r = Rect::from_min_size(pos2(foot.left() + 99.0, foot.top() + 6.0), vec2(50.0, 14.0));
        let bpc = ui
            .interact(r, ui.id().with("bpc"), Sense::click())
            .labeled_value(egui::WidgetType::Button, tr("Project Settings"), &label)
            .on_hover_text(tr("Project Settings"));
        ui.painter().rect_filled(r, 4.0, color::FIELD);
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            &label,
            theme::small(),
            color::TEXT,
        );
        if bpc.clicked() {
            cx.invoke("motion.file.project_settings");
        }
        footer.delete = button(ui, 162.0, Icon::Trash, "Delete").clicked();
        footer
    }

    fn panel_menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, own: &mut Map<String, Json>) {
        if ui.button(tr("Project Settings...")).clicked() {
            cx.invoke(crate::actions::ids::PROJECT_SETTINGS);
            ui.close();
        }
        let thumbnails = !crate::prefs::current(cx.resources)
            .bool("appearance.disable_thumbnails_in_project_panel");
        let mut grid = own.get(GRID).and_then(Json::as_bool) == Some(true);
        if ui
            .add_enabled(
                thumbnails,
                egui::Checkbox::new(&mut grid, tr("Thumbnail Transparency Grid")),
            )
            .changed()
        {
            own.insert(GRID.into(), grid.into());
            ui.close();
        }
    }

    fn menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, on: On<'_>) -> Option<Chosen> {
        use crate::context_menu as m;
        let On::Item(item) = on else {
            m::show(ui, cx, m::PROJECT_BLANK);
            return None;
        };
        // AE 26's item menu (the same for comps, footage and folders).
        let kind = match item.kind {
            Kind::Folder => m::FOLDER,
            Kind::Of(_) => m::COMP,
            Kind::Solid => m::SOLID,
            Kind::Footage | Kind::Subclip => m::FOOTAGE,
        };
        let model = || {
            let item = cx.stage.prim(item.path);
            item.is_some_and(|v| crate::model_layers::is_model(&v))
        };
        let entries = match item.is_missing() {
            true => m::PROJECT_MISSING,
            false if model() => m::PROJECT_MODEL,
            false => m::PROJECT_ITEM,
        };
        let chosen = m::show_item(ui, cx, entries, &[], kind);
        let select = || self.select(cx, vec![item.path.clone()]);
        if chosen == Some(m::LINK_MISSING) {
            select();
            cx.invoke(crate::actions::ids::REPLACE_FOOTAGE);
        }
        if chosen == Some(crate::model_layers::FIND_PICTURES) {
            self.select(cx, vec![item.path.clone()]);
            cx.invoke(crate::actions::ids::FIND_MODEL_PICTURES);
        }
        (chosen == Some("Rename")).then_some(Chosen::Rename)
    }

    fn open(&self, cx: &mut PanelContext<'_>, item: Item<'_>) -> bool {
        match item.kind {
            Kind::Of(of) if *of == PrimType::COMP => open_comp(cx, item.path),
            Kind::Of(_) | Kind::Folder => return false,
            // AE asks where missing footage is; the other
            // footage and solids open in the Footage panel.
            Kind::Footage if item.is_missing() => {
                self.select(cx, vec![item.path.clone()]);
                cx.invoke(crate::actions::ids::REPLACE_FOOTAGE);
            }
            Kind::Footage | Kind::Subclip | Kind::Solid => {
                common::session(cx.resources).lock().footage_view = Some(item.path.clone());
                cx.invoke_with(bae_ui::action::ids::OPEN_PANEL, json!({"id": "footage"}));
            }
        }
        true
    }

    fn open_folder(&self) -> OpenFolder {
        OpenFolder::Twirls
    }

    fn open_blank(&self, cx: &mut PanelContext<'_>) {
        cx.invoke(crate::actions::ids::IMPORT_FILE);
    }

    fn new_folder(&self, cx: &mut PanelContext<'_>, _into: Option<&PrimPath>) {
        let session = common::session(cx.resources);
        crate::actions::new_folder(cx, &session);
    }

    fn delete(&self, cx: &mut PanelContext<'_>, items: Vec<PrimPath>, ask: bool) {
        // AE asks first when the items are in use.
        crate::dialogs::delete_items::delete(cx, items, ask);
    }

    fn new_from(&self, cx: &mut PanelContext<'_>, items: &[PrimPath], now: bool) -> bool {
        // New Comp from Selection with them (AE: one item makes its comp and opens it).
        if crate::actions::comp_items(cx.stage, items).is_empty() {
            return false;
        }
        if now {
            let session = common::session(cx.resources);
            crate::actions::new_comp_from_items(cx, &session, items);
        }
        true
    }

    fn files_dropped(
        &self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        files: Vec<PathBuf>,
        into: Option<PrimPath>,
    ) {
        // AE projects dropped here are imported, as in AE; a BAE
        // project opens.
        bae_ui::drag::take_files(ctx);
        let (projects, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|p| crate::import::is_bae_project(p));
        if let Some(project) = projects.first() {
            cx.invoke_with(
                bae_ui::action::ids::OPEN_PROJECT,
                json!({ "path": project }),
            );
        }
        if !files.is_empty() {
            crate::import::drop_paths(cx, &files, into, None);
        }
    }

    fn find(&self, cx: &PanelContext<'_>, needle: &str) -> Option<HashSet<PrimPath>> {
        let effects = crate::effects::registries(cx.resources);
        find_missing(cx.stage, needle, effects.as_ref())
    }

    fn action(
        &self,
        panel: &mut shared::ProjectPanel,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
    ) -> bool {
        use crate::actions::ids;
        use crate::render_queue::keys;
        let session = common::session(cx.resources);
        match action.id.as_str() {
            // Edit ▸ Find (Ctrl+F): the search field.
            "motion.file.find" => panel.find(),
            // Down / Up (Shift adds): the next / previous row; Right / Left: open
            // / close the selected folders (AE's Project panel).
            keys::SELECT_NEXT | keys::SELECT_PREVIOUS => {
                let add = action.params["add"].as_bool() == Some(true);
                panel.step(cx, action.id == keys::SELECT_NEXT, add);
            }
            keys::TWIRL_OPEN | keys::TWIRL_CLOSED => {
                panel.twirl(cx, action.id == keys::TWIRL_OPEN);
            }
            // Numpad Enter (AE: Open Footage Item in Footage Panel): the selected
            // composition, footage or solid opens as a double-click opens it.
            ids::OPEN_ITEM => {
                let items = session.lock().selected_items.clone();
                let item = items.iter().find_map(|i| match item_kind(cx.stage, i)? {
                    ItemKind::Folder => None,
                    kind => Some((i, kind)),
                });
                match item {
                    Some((comp, ItemKind::Comp)) => open_comp(cx, comp),
                    Some((footage, _)) => {
                        session.lock().footage_view = Some(footage.clone());
                        cx.open_panel("footage");
                    }
                    None => {}
                }
            }
            ids::CLEAR_WITHOUT_WARNING => panel.delete_selected(cx, false),
            ids::DELETE => panel.delete_selected(cx, true),
            _ => {
                // Select All: in closed folders, too, but only what a search shows (AE).
                let stage = cx.stage;
                let effects = crate::effects::registries(cx.resources);
                let all = || match panel.searched() {
                    "" => bae_motion::items::items(stage),
                    _ => panel.shown(stage, &|n| find_missing(stage, n, effects.as_ref())),
                };
                return crate::item_keys::run(action, cx, &session, all)
                    || crate::actions::handle(action, cx, &session);
            }
        }
        true
    }
}

fn open_comp(cx: &mut PanelContext<'_>, comp: &PrimPath) {
    common::session(cx.resources).lock().open_comp(comp);
    cx.open_panel("timeline");
    cx.open_panel("composition");
}

/// The comps of the searches Find Missing Effects and Fonts.
fn find_missing(
    stage: &Stage,
    needle: &str,
    effects: Option<&crate::effects::EffectRegistries>,
) -> Option<HashSet<PrimPath>> {
    if shared::is_search(needle, MISSING_EFFECTS) {
        Some(comps_missing_effects(stage, effects))
    } else if shared::is_search(needle, MISSING_FONTS) {
        Some(comps_missing_fonts(stage))
    } else {
        None
    }
}

/// A comp as an item, for the Project panel of any workspace.
struct Comps;

impl shared::ItemKind for Comps {
    fn type_name(&self) -> &'static str {
        "Composition"
    }

    fn icon(&self) -> Icon {
        Icon::Composition
    }

    fn facts(&self, stage: &Stage, item: &PrimPath) -> Facts {
        let Some(info) = query::comp_info(stage, item) else {
            return Facts::default();
        };
        Facts {
            size: Some([f64::from(info.width), f64::from(info.height)]),
            rate: Some(info.frame_rate),
            start: Some(info.display_start),
            duration: Some(info.duration),
            used: None,
        }
    }

    fn home(&self) -> Option<&'static str> {
        Some("comps")
    }
}

/// The Project panel of the motion workspaces.
pub struct ProjectPanel {
    panel: shared::ProjectPanel,
    /// Where the New Composition button was drawn (tests drop items on it).
    #[cfg(test)]
    pub(crate) new_comp_button: Option<Rect>,
}

impl ProjectPanel {
    fn new(kinds: Arc<Registry<dyn shared::ItemKind>>, state: Option<&Json>) -> Self {
        ProjectPanel {
            panel: shared::ProjectPanel::new(Arc::new(MotionSide), kinds, state),
            #[cfg(test)]
            new_comp_button: None,
        }
    }
}

/// With comps alone.
impl Default for ProjectPanel {
    fn default() -> Self {
        let mut app = bae_app::AppBuilder::new();
        let _ = app.register_arc::<dyn shared::ItemKind>(COMP, Arc::new(Comps));
        ProjectPanel::new(app.registry(), None)
    }
}

#[cfg(test)]
impl ProjectPanel {
    /// An item is being renamed.
    pub(crate) fn is_renaming(&self) -> bool {
        self.panel.is_renaming()
    }

    /// The items the list shows (search applied; absolute footage paths).
    pub(crate) fn shown_items(
        &self,
        stage: &Stage,
        effects: Option<&crate::effects::EffectRegistries>,
    ) -> Vec<PrimPath> {
        (self.panel).shown(stage, &|needle| find_missing(stage, needle, effects))
    }

    pub(crate) fn start_rename(&mut self, item: PrimPath, text: &str) {
        self.panel.start_rename(item, text);
    }
}

impl Panel for ProjectPanel {
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.panel.menu(ui, cx);
    }

    fn save_state(&self) -> Option<Json> {
        self.panel.save_state()
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.panel.ui(ui, cx);
        #[cfg(test)]
        {
            self.new_comp_button = self.panel.new_from();
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        self.panel.on_action(action, cx)
    }
}

pub(crate) const COLUMNS: &[Column] = &[
    // AE 26's default widths (a 16 pt twirl gutter comes first).
    Column::new("Name", 103.0, true, true),
    Column::new("Label", 23.0, true, false),
    Column::new("Type", 75.0, true, false),
    Column::new("Size", 48.0, true, false),
    Column::new("Frame Rate", 60.0, true, false),
    Column::new("Media Start", 90.0, false, false),
    Column::new("Media End", 90.0, false, false),
    Column::new("Media Duration", 96.0, false, false),
    Column::new("In Point", 90.0, true, false),
    Column::new("Out Point", 90.0, true, false),
    Column::new("Duration", 90.0, false, false),
    Column::new("Tape Name", 90.0, true, false),
    Column::new("Comment", 110.0, true, false),
    Column::new("File Path", 200.0, true, false),
    Column::new("Date", 100.0, false, false),
    Column::new("Video Info", 130.0, true, false),
];

/// The project's color depth in bits per channel (Project Settings).
pub(crate) fn project_depth(stage: &bae_model::Stage) -> String {
    bae_motion::project_settings::bit_depth(stage).to_string()
}

/// What the project's frames render at (its color depth).
pub(crate) fn render_depth(stage: &bae_model::Stage) -> bae_render::BitDepth {
    bae_render::BitDepth::of_bits(bae_motion::project_settings::bit_depth(stage))
}

/// The Type column's text for an item (English, for `tr`).
pub(crate) fn type_name(stage: &Stage, path: &PrimPath, kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Folder => "Folder",
        ItemKind::Comp => "Composition",
        ItemKind::Solid => "Solid",
        ItemKind::Footage => {
            let placeholder = stage
                .prim(path)
                .and_then(|v| query::static_value(&v, "kind"))
                .is_some_and(|k| matches!(k, Value::Enum(k) if k == "placeholder"));
            if placeholder {
                "Placeholder"
            } else {
                "Footage"
            }
        }
    }
}

/// Chinese strings of this module (keys are the English text, see
/// `bae_ui::i18n`).
pub(crate) const ZH: &[(&str, &str)] = &[
    (
        "The file is missing. Colour bars are shown instead.",
        "文件缺失，显示为彩条。",
    ),
    (
        "BAE cannot read this file. Colour bars are shown instead.",
        "BAE 无法读取此文件，显示为彩条。",
    ),
    // Footer: the project color depth button opens Project Settings.
    // Project panel
    ("Name", "名称"),
    ("Type", "类型"),
    ("Size", "大小"),
    ("Duration", "持续时间"),
    ("Frame Rate", "帧速率"),
    ("Folder", "文件夹"),
    ("Footage", "素材"),
    ("Solid", "纯色"),
    ("Placeholder", "占位符"),
    ("New Composition", "新建合成"),
    ("New Composition...", "新建合成..."),
    ("Animation", "动画"),
    ("Arrange", "排列"),
    ("Edit", "编辑"),
    ("New Folder", "新建文件夹"),
    // Items dragged onto a folder (`item.move`).
    ("Move Items", "移动项目"),
    ("Open in Timeline", "在时间轴内打开"),
    ("Rename", "重命名"),
    ("Delete", "删除"),
    ("Add to Composition", "添加到合成"),
    ("items", "项"),
    ("Comp", "合成"),
    ("Untitled", "未命名"),
    // Project panel menus (AE 26 zh_CN, MenuID 0238 / 0242 / 0244).
    (
        "New Adobe Photoshop File...",
        "新建 Adobe Photoshop 文件...",
    ),
    (
        "New Maxon Cinema 4D File...",
        "新建 Maxon Cinema 4D 文件...",
    ),
    ("Reveal Project in Finder", "在 Finder 中显示项目"),
    ("Reveal Project in Explorer", "在资源管理器中显示项目"),
    ("New Comp from Selection", "基于所选项新建合成"),
    ("Replace with Precomp", "替换为预合成"),
    ("Reveal in Composition", "在合成中显示"),
    ("Solids Folder", "纯色文件夹"),
    ("Thumbnail Transparency Grid", "缩览图透明网格"),
    ("Hide This", "隐藏此项"),
    ("Rename This...", "重命名此项..."),
    ("Columns", "列数"),
];

/// Registers this module's Chinese strings and panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(shared::ZH);
    bae_ui::i18n::register(ZH);
    let _ = app.register_arc::<dyn shared::ItemKind>(COMP, Arc::new(Comps));
    let kinds = app.registry::<dyn shared::ItemKind>();
    crate::register_panel(
        app,
        "project",
        bae_ui::PanelKind::new("Project", move |spawn| {
            Box::new(ProjectPanel::new(kinds.clone(), spawn.state))
        }),
    );
}
