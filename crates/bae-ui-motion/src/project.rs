//! Project panel: the project's folders, comps, footage and solids, with AE's
//! columns (Name, Type, Size, Duration, Frame Rate) and the New Folder / New
//! Composition / Delete buttons. Double-click a comp to open it; drag an item into
//! the timeline or viewer to add it as a layer.

use std::collections::HashSet;

use bae_anim::glam::DVec2;
use bae_model::{LayerKind, PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_ui::Accessible as _;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::widgets;
use bae_ui::{Invocation, Panel, PanelContext, tr};
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::common;
use crate::panel_columns::{Column, Columns};
use crate::session::SharedSession;

pub(crate) use bae_ui::drag::ItemDrag;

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
        for (k, item) in items.iter().enumerate() {
            let placement = match &placement {
                DropPlacement::Viewer(p) => DropPlacement::Viewer(*p),
                DropPlacement::Timeline { index, start } => DropPlacement::Timeline {
                    index: index + k,
                    start: *start,
                },
            };
            add_item_layer(cx, session, item, placement);
        }
    }
}

/// Add one project item to the active comp as a layer.
fn add_item_layer(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    item: &PrimPath,
    placement: DropPlacement,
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
    let v = stage.prim(item)?;
    let num = |a: &str| v.value(a).and_then(Value::as_f64);
    Some((num("width")?, num("height")?))
}

#[derive(Default)]
pub struct ProjectPanel {
    collapsed: HashSet<PrimPath>,
    search: String,
    columns: Columns,
    thumbnail_grid: bool,
    /// Edit ▸ Find: focus the search field next frame.
    focus_search: bool,
    rename: Option<(PrimPath, String)>,
    /// Layer ▸ Reveal … in Project: the row to scroll to.
    scroll_to: Option<PrimPath>,
    /// Where the New Composition button was drawn (tests drop items on it).
    #[cfg(test)]
    pub(crate) new_comp_button: Option<Rect>,
    /// The last rows and what they were built from: the panel draws every
    /// frame, and walking every item (a heavy project has hundreds) took a
    /// tenth of the UI thread while scrubbing.
    rows_cache: std::cell::RefCell<Option<RowsCache>>,
    /// Footage whose file is missing or cannot be read (AE's colour-bars
    /// icon and italic name).
    unavailable: crate::footage_status::Items,
}

struct RowsCache {
    revision: u64,
    search: String,
    collapsed: HashSet<PrimPath>,
    rows: Vec<Row>,
}

#[derive(Clone)]
struct Row {
    path: PrimPath,
    depth: usize,
    kind: ItemKind,
}

/// File ▸ Dependencies ▸ Find Missing Footage: the Project panel search that
/// lists the footage whose file is not found (AE).
pub(crate) const MISSING_FOOTAGE: &str = "Missing Footage";
/// Find Missing Effects / Fonts: the searches that list the comps using an
/// effect BAE does not have, or a font that is not installed.
pub(crate) const MISSING_EFFECTS: &str = "Missing Effects";
pub(crate) const MISSING_FONTS: &str = "Missing Fonts";

/// Whether `item` has a proxy: `Some(true)` while it is used.
fn proxy_state(stage: &Stage, item: &PrimPath) -> Option<bool> {
    bae_model::asset::proxy_of(stage, item)?;
    Some(bae_model::asset::proxy_in_use(stage, item).is_some())
}

/// The search `needle` is (in English or as shown).
fn is_search(needle: &str, term: &str) -> bool {
    needle == tr(term).to_lowercase() || needle == term.to_lowercase()
}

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

impl ItemKind {
    pub(crate) fn context_kind(self) -> u8 {
        use crate::context_menu as m;
        match self {
            Self::Comp => m::COMP,
            Self::Folder => m::FOLDER,
            Self::Solid => m::SOLID,
            Self::Footage => m::FOOTAGE,
        }
    }
}

pub(crate) fn item_kind(stage: &Stage, path: &PrimPath) -> Option<ItemKind> {
    let v = stage.prim(path)?;
    let t = v.prim_type()?;
    if *t == PrimType::FOLDER {
        Some(ItemKind::Folder)
    } else if *t == PrimType::COMP {
        Some(ItemKind::Comp)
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

/// AE 26: 18 pt rows, each above a 1 pt line.
const ROW_H: f32 = 19.0;

/// The top-level folders the model keeps comps and footage in.
pub(crate) fn is_container(path: &PrimPath) -> bool {
    path.parent().is_some_and(|p| p.is_root()) && matches!(path.name(), "comps" | "assets")
}

impl ProjectPanel {
    /// The rows shown, filtered by the latest background scan for Missing Footage.
    fn rows(&self, stage: &Stage, effects: Option<&crate::effects::EffectRegistries>) -> Vec<Row> {
        let needle = self.search.trim().to_lowercase();
        let missing_footage = is_search(&needle, MISSING_FOOTAGE);
        // The Find Missing searches look at files and effects: never cached.
        let cacheable = !missing_footage
            && !is_search(&needle, MISSING_EFFECTS)
            && !is_search(&needle, MISSING_FONTS);
        // Nothing in a comp shows here.
        let mut comp: Option<PrimPath> = None;
        let mut in_a_comp = |path: &PrimPath| {
            if !comp.as_ref().is_some_and(|c| c.is_ancestor_of(path)) {
                let is = |p: &PrimPath| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::COMP));
                comp = path.ancestors().find(is);
            }
            comp.is_some()
        };
        let shows = |change: &bae_model::Change| {
            let from = match change {
                bae_model::Change::PrimMoved { from, .. } => Some(from),
                _ => None,
            };
            !in_a_comp(change.path()) || from.is_some_and(|p| !in_a_comp(p))
        };
        if cacheable
            && let Some(c) = self.rows_cache.borrow_mut().as_mut()
            && c.search == self.search
            && c.collapsed == self.collapsed
            && stage.holds_since(c.revision, shows)
        {
            c.revision = stage.revision();
            return c.rows.clone();
        }
        let mut out = Vec::new();
        // Find Missing Effects / Fonts: the comps that use them.
        let missing_comps = if is_search(&needle, MISSING_EFFECTS) {
            Some(comps_missing_effects(stage, effects))
        } else if is_search(&needle, MISSING_FONTS) {
            Some(comps_missing_fonts(stage))
        } else {
            None
        };
        let missing_only = missing_footage || missing_comps.is_some();
        let matches = |c: &PrimPath, name: &str| {
            if let Some(comps) = &missing_comps {
                comps.contains(c)
            } else if missing_footage {
                item_kind(stage, c) == Some(ItemKind::Footage)
                    && matches!(
                        self.unavailable.get(c),
                        Some(crate::footage_status::Unavailable::Missing)
                    )
                    && stage
                        .prim(c)
                        .and_then(|v| bae_model::AssetFile::from_prim(&v))
                        .is_some()
            } else {
                needle.is_empty() || name.contains(&needle)
            }
        };
        let needle = if missing_only {
            "\u{0}".to_owned()
        } else {
            needle.clone()
        };
        fn walk(
            p: &ProjectPanel,
            stage: &Stage,
            parent: &PrimPath,
            depth: usize,
            needle: &str,
            matches: &dyn Fn(&PrimPath, &str) -> bool,
            out: &mut Vec<Row>,
        ) {
            for c in stage.children(parent) {
                let Some(kind) = item_kind(stage, &c) else {
                    continue;
                };
                // The model's own containers (/comps, /assets) are not AE
                // folders: their items show at the project's top level.
                if depth == 0 && is_container(&c) {
                    walk(p, stage, &c, depth, needle, matches, out);
                    continue;
                }
                let name = query::display_name_of(stage, &c).to_lowercase();
                let start = out.len();
                if kind == ItemKind::Folder {
                    out.push(Row {
                        path: c.clone(),
                        depth,
                        kind,
                    });
                    if !p.collapsed.contains(&c) || !needle.is_empty() {
                        walk(p, stage, &c, depth + 1, needle, matches, out);
                    }
                    // Hide folders without matches while searching.
                    if !needle.is_empty() && out.len() == start + 1 && !name.contains(needle) {
                        out.pop();
                    }
                } else if matches(&c, &name) {
                    out.push(Row {
                        path: c,
                        depth,
                        kind,
                    });
                }
            }
        }
        walk(
            self,
            stage,
            &PrimPath::root(),
            0,
            &needle,
            &matches,
            &mut out,
        );
        if cacheable {
            *self.rows_cache.borrow_mut() = Some(RowsCache {
                revision: stage.revision(),
                search: self.search.clone(),
                collapsed: self.collapsed.clone(),
                rows: out.clone(),
            });
        }
        out
    }

    fn info_area(&self, ui: &mut Ui, cx: &PanelContext<'_>, selected: Option<&PrimPath>) {
        // AE 26: a 114 × 64 pt thumbnail and three lines beside it, 108 pt
        // above the search field.
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.0), Sense::hover());
        let p = ui.painter();
        let Some(path) = selected else {
            return;
        };
        let stage = cx.stage;
        let x = if crate::prefs::current(cx.resources)
            .bool("appearance.disable_thumbnails_in_project_panel")
        {
            rect.left() + 8.0
        } else {
            let thumb = Rect::from_min_size(rect.min + vec2(7.0, 2.0), vec2(114.0, 64.0));
            if self.thumbnail_grid {
                crate::viewer::checkerboard(p, thumb, cx.resources);
            } else {
                p.rect_filled(thumb, 1.0, color::FIELD);
            }
            let icon = match item_kind(stage, path) {
                Some(ItemKind::Comp) => Icon::Composition,
                Some(ItemKind::Folder) => Icon::Folder,
                _ => Icon::Footage,
            };
            // AE: a missing item's thumbnail is its colour bars.
            if self.unavailable.contains_key(path) {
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

/// A footage file's size, read once per path (the list redraws every frame).
fn file_size(path: &str) -> Option<u64> {
    thread_local! {
        static SIZES: std::cell::RefCell<std::collections::HashMap<String, Option<u64>>> =
            std::cell::RefCell::default();
    }
    SIZES.with(|m| {
        *m.borrow_mut()
            .entry(path.to_owned())
            .or_insert_with(|| std::fs::metadata(path).ok().map(|m| m.len()))
    })
}

/// "834 KB", "2.3 MB" (AE's Size column).
pub(crate) fn format_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    let b = n as f64;
    if b < KB {
        format!("{n} bytes")
    } else if b < KB * KB {
        format!("{:.0} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

fn column_value(stage: &Stage, row: &Row, title: &str) -> String {
    let Some(v) = stage.prim(&row.path) else {
        return String::new();
    };
    let value = |key: &str| query::static_value(&v, key);
    let time = |key: &str| match value(key) {
        Some(Value::Time(t)) => Some(t),
        _ => None,
    };
    let comp = query::comp_info(stage, &row.path);
    let rate = comp
        .as_ref()
        .map(|c| c.frame_rate)
        .or_else(|| match value("frame_rate") {
            Some(Value::FrameRate(rate)) => Some(rate),
            Some(n) => n
                .as_f64()
                .filter(|fps| *fps > 0.0)
                .map(bae_model::FrameRate::from_fps),
            None => None,
        });
    let duration = comp
        .as_ref()
        .map(|c| c.duration)
        .or_else(|| bae_model::asset::item_duration(&v));
    let start = comp
        .as_ref()
        .map(|c| c.display_start)
        .or_else(|| time("media_start"))
        .unwrap_or(Time::ZERO);
    let end = duration
        .zip(rate)
        .map(|(d, r)| start + (d - r.frame_to_time(1)).max(Time::ZERO));
    let text = |key: &str| {
        value(key)
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    match title {
        "Type" => describe(stage, &row.path, row.kind).0,
        // AE's Size is the file's size (empty for comps, solids, folders).
        "Size" if row.kind == ItemKind::Footage => bae_model::asset::AssetFile::from_prim(&v)
            .and_then(|f| file_size(&f.original))
            .map(format_bytes)
            .unwrap_or_default(),
        "Size" => String::new(),
        // "30", "29.97" (AE drops trailing zeros).
        "Frame Rate" => rate
            .map(|r| {
                format!("{:.2}", r.as_f64())
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            })
            .unwrap_or_default(),
        "File Path" => bae_model::asset::AssetFile::from_prim(&v)
            .map(|f| bae_model::asset::shown(&f.original).into_owned())
            .unwrap_or_default(),
        "Tape Name" => text("tape_name"),
        "Comment" => text("comment"),
        "Date" => bae_model::asset::AssetFile::from_prim(&v)
            .and_then(|f| f.mtime_ms)
            .and_then(|ms| {
                let duration = std::time::Duration::from_millis(ms.unsigned_abs());
                if ms < 0 {
                    std::time::UNIX_EPOCH.checked_sub(duration)
                } else {
                    std::time::UNIX_EPOCH.checked_add(duration)
                }
            })
            .map(crate::dates::moment)
            .unwrap_or_default(),
        "Video Info" => {
            let size = describe(stage, &row.path, row.kind).1;
            match (size.is_empty(), rate) {
                (false, Some(r)) => format!("{size} ({:.2} fps)", r.as_f64()),
                _ => size,
            }
        }
        _ => {
            let t = match title {
                "Media Start" => duration.map(|_| start),
                "In Point" => time("in_point").or(duration.map(|_| start)),
                "Media End" => end,
                "Out Point" => time("out_point").or(end),
                "Duration" | "Media Duration" => duration,
                _ => None,
            };
            t.zip(rate)
                .map(|(t, r)| widgets::timecode(r.time_to_frame(t), r.as_f64()))
                .unwrap_or_default()
        }
    }
}

/// The project's color depth in bits per channel (Project Settings).
pub(crate) fn project_depth(stage: &bae_model::Stage) -> String {
    bae_motion::project_settings::bit_depth(stage).to_string()
}

/// What the project's frames render at (its color depth).
pub(crate) fn render_depth(stage: &bae_model::Stage) -> bae_render::BitDepth {
    bae_render::BitDepth::of_bits(bae_motion::project_settings::bit_depth(stage))
}

#[cfg(test)]
impl ProjectPanel {
    /// An item is being renamed.
    pub(crate) fn is_renaming(&self) -> bool {
        self.rename.is_some()
    }

    /// The items the list shows (search applied; absolute footage paths).
    pub(crate) fn shown_items(
        &self,
        stage: &Stage,
        effects: Option<&crate::effects::EffectRegistries>,
    ) -> Vec<PrimPath> {
        self.rows(stage, effects)
            .into_iter()
            .map(|r| r.path)
            .collect()
    }

    pub(crate) fn start_rename(&mut self, item: PrimPath, text: &str) {
        self.rename = Some((item, text.to_owned()));
    }
}

impl Panel for ProjectPanel {
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.columns.menu(ui, COLUMNS);
        if ui.button(tr("Project Settings...")).clicked() {
            cx.invoke(crate::actions::ids::PROJECT_SETTINGS);
            ui.close();
        }
        let thumbnails = !crate::prefs::current(cx.resources)
            .bool("appearance.disable_thumbnails_in_project_panel");
        if ui
            .add_enabled(
                thumbnails,
                egui::Checkbox::new(&mut self.thumbnail_grid, tr("Thumbnail Transparency Grid")),
            )
            .changed()
        {
            ui.close();
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!({"columns": self.columns, "thumbnail_grid": self.thumbnail_grid}))
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let panel_rect = ui.max_rect();
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        let stage = cx.stage;
        self.unavailable = crate::footage_status::FootageStatus::shared(ui.ctx()).items(
            stage,
            cx.resources,
            ui.ctx(),
        );
        // Another panel asked to rename an item here (the Timeline's Rename).
        if let Some(p) = session.lock().rename_item.take()
            && stage.has_prim(&p)
        {
            self.rename = Some((p.clone(), query::display_name_of(stage, &p)));
        }
        // Layer ▸ Reveal … in Project: open the folders above the item, select
        // it and bring it into view (AE).
        if let Some(text) = session.lock().project_search.take() {
            self.search = text;
        }
        let reveal = session.lock().reveal_in_project.take();
        if let Some(item) = reveal
            && stage.has_prim(&item)
        {
            for folder in item.ancestors() {
                self.collapsed.remove(&folder);
            }
            self.search.clear();
            session.lock().selected_items = vec![item.clone()];
            self.scroll_to = Some(item);
        }
        let selected_first = session.lock().selected_items.first().cloned();
        self.info_area(ui, cx, selected_first.as_ref());

        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let field = widgets::search_field(
                ui,
                &mut self.search,
                (ui.available_width() - 12.0).max(60.0),
            );
            if std::mem::take(&mut self.focus_search) {
                field.request_focus();
            }
        });
        ui.add_space(7.0);

        let width = ui.available_width();
        let effects = crate::effects::registries(cx.resources);
        let unavailable = self.unavailable.clone();
        let proxy_missing = |item: &PrimPath| {
            bae_model::asset::proxy_of(stage, item).is_some_and(|p| {
                matches!(
                    unavailable.get(&p),
                    Some(crate::footage_status::Unavailable::Missing)
                )
            })
        };
        let rows = self.rows(stage, effects.as_ref());
        let footer_h = 25.0;
        // The 20 pt header (with its lines) above the list, the column
        // scroll bar and the footer below it.
        let list_h = (ui.available_height()
            - footer_h
            - 20.0
            - ui.spacing().scroll.bar_width
            - 3.0 * ui.spacing().item_spacing.y)
            .max(20.0);
        let mut open_comp: Option<PrimPath> = None;
        let mut open_footage: Option<PrimPath> = None;
        // The Enter that commits a rename must not start a new one.
        let mut rename_finished = false;
        let mut menu_new_comp = false;
        let mut menu_new_folder = false;
        let mut delete: Vec<PrimPath> = Vec::new();
        // Folder rows, for files dropped from Finder / Explorer.
        let mut folder_rows: Vec<(Rect, PrimPath)> = Vec::new();
        let scroll = egui::ScrollArea::horizontal().id_salt("project_columns").auto_shrink([false, true]).show(ui, |ui| {
        // The header touches the list (AE).
        ui.spacing_mut().item_spacing.y = 0.0;
        // AE 26: Name, then the label column, Type, Size, Frame Rate …; a
        // 16 pt gutter for folder twirls comes first.
        let mut x = 16.0;
        let mut cells = Vec::new();
        for col in COLUMNS {
            if self.columns.visible(col) {
                cells.push((col, x));
                x += col.width;
            }
        }
        let width = width.max(x);
        // A 1 pt line above and below the 18 pt header.
        let (head, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
        ui.painter().hline(head.x_range(), head.top() + 0.5, egui::Stroke::new(1.0, color::FIELD));
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, egui::Stroke::new(1.0, color::FIELD));
        for &(col, x) in &cells {
            let r = Rect::from_min_size(pos2(head.left()+x, head.top()), vec2(col.width, head.height()));
            // The divider at each column's left edge.
            ui.painter().vline(r.left() + 0.5, (r.top() + 5.0)..=(r.bottom() - 5.0), egui::Stroke::new(1.0, color::FIELD_BORDER));
            if col.title == "Label" {
                icons::paint(ui.painter(), Rect::from_center_size(r.center() + vec2(1.0, 0.0), vec2(13.0,13.0)), Icon::Tag, color::ICON);
            } else {
                widgets::clipped_text(ui.painter(), r.left_center()+vec2(7.0,0.0), tr(col.title), theme::small(), color::TEXT, col.width - 9.0);
            }
            // Sorted by name (AE's default): the arrow at the column's right.
            if col.title == "Name" {
                let a = pos2(r.right() - 11.0, r.center().y);
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![a + vec2(-5.0, 2.5), a + vec2(5.0, 2.5), a + vec2(0.0, -2.5)],
                    color::ICON,
                    egui::Stroke::NONE,
                ));
            }
            let visible = r.intersect(ui.clip_rect()).intersect(panel_rect);
            if visible.is_positive() {
                let name = bae_ui::a11y::context(&[tr("Project Columns"), tr(col.title)]);
                let resp = ui.interact(visible, ui.id().with(col.title), Sense::click())
                    .labeled(egui::WidgetType::Button, &name);
                common::context_menu(&resp, &mut |ui| self.columns.header_menu(ui, COLUMNS, col));
            }
        }
        let name_left = cells.iter().find(|(col,_)| col.title == "Name").unwrap().1;
        let name_right = name_left + COLUMNS[0].width;
        egui::ScrollArea::vertical()
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Rows touch: each is 18 pt plus its line (AE).
                ui.spacing_mut().item_spacing.y = 0.0;
                // A shared project: dots on the comps others have open.
                let people = crate::presence::others(cx.resources);
                for (i, row) in rows.iter().enumerate() {
                    let (_, rect) = ui.allocate_space(vec2(width, ROW_H));
                    // Keyed by the item, so a press and its release (and the
                    // clicks of a double-click) land on the same row whatever
                    // selecting it changes above.
                    let id = ui.make_persistent_id(("project_row", row.path.as_str()));
                    if self.scroll_to.as_ref() == Some(&row.path) {
                        ui.scroll_to_rect(rect, Some(egui::Align::Center));
                        self.scroll_to = None;
                    }
                    let visible = rect.intersect(ui.clip_rect()).intersect(panel_rect);
                    if !visible.is_positive() {
                        continue;
                    }
                    let resp = ui.interact(visible, id, Sense::click_and_drag());
                    if row.kind == ItemKind::Folder {
                        folder_rows.push((rect, row.path.clone()));
                    }
                    let selected = session.lock().selected_items.contains(&row.path);
                    let resp =
                        resp.labeled_toggle(egui::WidgetType::SelectableLabel, &query::display_name_of(stage, &row.path), selected);
                    let p = ui.painter();
                    // AE 26: no stripes; a 1 pt line under each row; a
                    // selected row is gray with its name on a light field.
                    let _ = i;
                    if selected {
                        p.rect_filled(rect, 0.0, color::ROW_SELECTED);
                    }
                    p.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, color::SEPARATOR));
                    // Label swatch.
                    let label = stage
                        .prim(&row.path)
                        .and_then(|v| query::static_value(&v, "label"))
                        .and_then(|v| v.as_f64())
                        .map_or(0, |v| v as usize);
                    if let Some(&(col, x)) = cells.iter().find(|(c, _)| c.title == "Label") {
                        icons::swatch(p, pos2(rect.left() + x + col.width / 2.0 + 1.0, rect.center().y - 0.5), 10.0, theme::label_color(label));
                    }
                    // Name with icon and twirl.
                    let indent = row.depth as f32 * 14.0;
                    let mut x = rect.left() + 2.0 + indent;
                    if row.kind == ItemKind::Folder {
                        let open = !self.collapsed.contains(&row.path);
                        let tw = Rect::from_center_size(pos2(x + 5.0, rect.center().y), vec2(12.0, 12.0));
                        icons::paint(p, tw, if open { Icon::ChevronDown } else { Icon::ChevronRight }, color::ICON);
                        if ui.input(|i| i.pointer.primary_clicked())
                            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| tw.contains(pos))
                        {
                            if open {
                                self.collapsed.insert(row.path.clone());
                            } else {
                                self.collapsed.remove(&row.path);
                            }
                        }
                    }
                    // AE's proxy square left of the item: filled while the
                    // proxy is used, hollow while it is off; a click toggles.
                    if row.kind != ItemKind::Folder
                        && let Some(on) = proxy_state(stage, &row.path)
                    {
                        let r = Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(7.0, 7.0));
                        // A proxy whose file is gone: drawn in the warning color;
                        // the original is used (its tooltip says so).
                        let missing = proxy_missing(&row.path);
                        let ink = if missing { ui.visuals().warn_fg_color } else { color::TEXT };
                        if on {
                            ui.painter().rect_filled(r, 0.0, ink);
                        } else {
                            ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
                        }
                        if missing {
                            ui.interact(r.expand(3.0), ui.id().with(("proxy_missing", row.path.as_str())), egui::Sense::hover())
                                .on_hover_text(tr("The proxy file is missing; the original is used."));
                        }
                        if ui.input(|i| i.pointer.primary_clicked())
                            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| r.expand(3.0).contains(pos))
                        {
                            cx.invoke_with("item.set_proxy_enabled", json!({"items": [row.path]}));
                        }
                    }
                    x += 14.0;
                    let icon = match row.kind {
                        ItemKind::Folder => Icon::Folder,
                        ItemKind::Comp => Icon::Composition,
                        ItemKind::Footage | ItemKind::Solid => Icon::Footage,
                    };
                    let p = ui.painter();
                    let icon_rect = Rect::from_center_size(pos2(x + 9.5, rect.center().y), vec2(15.0, 15.0));
                    // AE: footage that cannot be shown has the colour-bars
                    // icon and an italic name.
                    let unavailable = unavailable.get(&row.path);
                    if unavailable.is_some() {
                        crate::footage_status::paint_icon(p, icon_rect);
                    } else {
                        icons::paint(p, icon_rect, icon, color::ICON);
                    }
                    x += 21.0;
                    // The outline a drag carries (AE): the icon and the name column.
                    let name_rect = Rect::from_min_max(
                        pos2(x - 2.0, rect.top() + 2.0),
                        pos2(rect.left() + name_right - 4.0, rect.bottom() - 2.0),
                    );
                    let name = query::display_name_of(stage, &row.path);
                    let renaming = self.rename.as_ref().is_some_and(|(r, _)| r == &row.path);
                    if renaming {
                        let field = Rect::from_min_max(pos2(x, rect.top() + 1.0), pos2(rect.left() + name_right - 4.0, rect.bottom() - 1.0));
                        let mut done = None;
                        if let Some((_, buf)) = &mut self.rename {
                            let id = ui.id().with(("rename", row.path.as_str()));
                            done = common::rename_field(ui, field, buf, id);
                        }
                        if let Some(result) = done {
                            rename_finished = true;
                            if let Some(new) = result.filter(|n| !n.trim().is_empty() && *n != name) {
                                cx.invoke_with(
                                    "attr.set",
                                    json!({"path": row.path, "attr": "name", "value": {"type": "string", "value": new}}),
                                );
                            }
                            self.rename = None;
                        }
                    } else if selected {
                        let field = Rect::from_min_max(pos2(x - 2.0, rect.top()), pos2(rect.left() + name_right - 2.0, rect.bottom() - 1.0));
                        p.rect_filled(field, 0.0, color::NAME_FIELD);
                        name_text(p, pos2(x, rect.center().y), &name, color::NAME_TEXT, rect.left() + name_right - x - 4.0, unavailable.is_some());
                    } else {
                        name_text(p, pos2(x, rect.center().y), &name, color::TEXT, rect.left() + name_right - x - 4.0, unavailable.is_some());
                    }
                    crate::presence::dots(
                        ui.painter(),
                        pos2(rect.left() + name_right - 6.0, rect.center().y),
                        &people,
                        &row.path,
                    );
                    if let Some(why) = unavailable
                        && resp.hovered()
                    {
                        resp.clone().on_hover_text(why.describe());
                    }
                    for &(col, x) in &cells {
                        if col.title == "Name" || col.title == "Label" { continue; }
                        let r = Rect::from_min_size(pos2(rect.left()+x, rect.top()), vec2(col.width, rect.height()));
                        if ui.is_rect_visible(r) {
                            widgets::clipped_text(ui.painter(), r.left_center()+vec2(4.0,0.0), &column_value(stage, row, col.title), theme::small(), color::TEXT, col.width-8.0);
                        }
                    }

                    // Interaction.
                    let missing = matches!(
                        unavailable,
                        Some(crate::footage_status::Unavailable::Missing)
                    );
                    if resp.clicked() {
                        let mods = ui.input(|i| i.modifiers);
                        let mut s = session.lock();
                        if mods.command || mods.shift {
                            if let Some(i) = s.selected_items.iter().position(|p| p == &row.path) {
                                s.selected_items.remove(i);
                            } else {
                                s.selected_items.push(row.path.clone());
                            }
                        } else {
                            s.selected_items = vec![row.path.clone()];
                        }
                    }
                    if bae_ui::clicks::double_clicked(&resp) {
                        match row.kind {
                            ItemKind::Comp => open_comp = Some(row.path.clone()),
                            // AE asks where missing footage is; the other
                            // footage and solids open in the Footage panel.
                            ItemKind::Footage if missing => {
                                session.lock().selected_items = vec![row.path.clone()];
                                cx.invoke(crate::actions::ids::REPLACE_FOOTAGE);
                            }
                            ItemKind::Footage | ItemKind::Solid => {
                                open_footage = Some(row.path.clone())
                            }
                            ItemKind::Folder if !self.collapsed.remove(&row.path) => {
                                self.collapsed.insert(row.path.clone());
                            }
                            _ => {}
                        }
                    }
                    // A drag takes the selected items (this one when it is not
                    // selected), in list order.
                    if resp.drag_started() {
                        let mut s = session.lock();
                        if !s.selected_items.contains(&row.path) {
                            s.selected_items = vec![row.path.clone()];
                        }
                    }
                    let dragged = || {
                        let selected = session.lock().selected_items.clone();
                        rows.iter()
                            .filter(|r| selected.contains(&r.path))
                            .map(|r| r.path.clone())
                            .collect::<Vec<_>>()
                    };
                    crate::drag_feedback::source(
                        &resp,
                        || crate::drag_feedback::Ghost::row(icon_rect, name_rect, &resp, dragged().len()),
                        || ItemDrag(dragged()),
                    );
                    // AE 26's item menu (the same for comps, footage and folders).
                    common::context_menu(&resp, &mut |ui| {
                        {
                            let mut s = session.lock();
                            if !s.selected_items.contains(&row.path) {
                                s.selected_items = vec![row.path.clone()];
                            }
                        }
                        use crate::context_menu as m;
                        let kind = row.kind.context_kind();
                        let model = || {
                            let item = cx.stage.prim(&row.path);
                            item.is_some_and(|v| crate::model_layers::is_model(&v))
                        };
                        let entries = match missing {
                            true => m::PROJECT_MISSING,
                            false if model() => m::PROJECT_MODEL,
                            false => m::PROJECT_ITEM,
                        };
                        let chosen = m::show_item(ui, cx, entries, &[], kind);
                        if chosen == Some(m::LINK_MISSING) {
                            session.lock().selected_items = vec![row.path.clone()];
                            cx.invoke(crate::actions::ids::REPLACE_FOOTAGE);
                        }
                        if chosen == Some(crate::model_layers::FIND_PICTURES) {
                            session.lock().selected_items = vec![row.path.clone()];
                            cx.invoke(crate::actions::ids::FIND_MODEL_PICTURES);
                        }
                        if chosen == Some("Rename") {
                            self.rename = Some((row.path.clone(), name.clone()));
                        }
                    });
                }
                // Empty area: deselect / context menu; a double-click opens
                // Import File, as AE does. A point short of the bottom:
                // fractional heights at 1.5x must not make the list scroll.
                let rest = ui.available_rect_before_wrap();
                let rest = Rect::from_min_size(rest.min, vec2(rest.width(), (rest.height() - 1.0).floor().max(0.0)));
                if rest.height() > 4.0 {
                    let resp = ui
                        .allocate_rect(rest, Sense::click())
                        .labeled(egui::WidgetType::Other, tr("Project Items"));
                    if resp.clicked() {
                        session.lock().selected_items.clear();
                    }
                    if bae_ui::clicks::double_clicked(&resp) {
                        cx.invoke(crate::actions::ids::IMPORT_FILE);
                    }
                    common::context_menu(&resp, &mut |ui| {
                        crate::context_menu::show(ui, cx, crate::context_menu::PROJECT_BLANK);
                    });
                }
            });

        });

        // egui identifies its native scroll bars by axis (horizontal is zero).
        if let Some(bar) = ui.ctx().read_response(scroll.id.with(0_usize)) {
            bar.labeled(egui::WidgetType::ScrollBar, tr("Scroll Project Columns"));
        }

        // Footer (AE 26): a black line, then at the left Interpret Footage,
        // New Folder, New Composition, project render settings, the project's
        // color depth in a field and Delete.
        let (foot, _) = ui.allocate_exact_size(vec2(width, footer_h), Sense::hover());
        ui.painter().hline(
            foot.x_range(),
            foot.top() + 0.5,
            egui::Stroke::new(1.0, color::APP_BG),
        );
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
        if button(ui, 12.0, Icon::InterpretFootage, "Interpret Footage").clicked() {
            cx.invoke(crate::actions::ids::INTERPRET_FOOTAGE);
        }
        if button(ui, 35.0, Icon::Folder, "New Folder").clicked() {
            menu_new_folder = true;
        }
        let new_comp_button = button(ui, 59.0, Icon::Composition, "New Composition");
        #[cfg(test)]
        {
            self.new_comp_button = Some(new_comp_button.rect);
        }
        if new_comp_button.clicked() {
            menu_new_comp = true;
        }
        // AE 26: a rocket (the project's renderer) opens Project Settings.
        const RENDER_TIP: &str =
            "Click to open Project Settings and adjust project render settings.";
        if button(ui, 82.0, Icon::Launch, RENDER_TIP).clicked() {
            cx.invoke("motion.file.project_settings");
        }
        // AE: the project's color depth; a click opens Project Settings.
        let depth = project_depth(stage);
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
        if button(ui, 162.0, Icon::Trash, "Delete").clicked() {
            delete = session.lock().selected_items.clone();
        }

        // Apply.
        let target_folder = selected_first
            .as_ref()
            .filter(|p| item_kind(stage, p) == Some(ItemKind::Folder))
            .cloned();
        if menu_new_comp {
            common::new_comp(cx, &session, target_folder.as_ref());
            cx.open_panel("composition");
        }
        if menu_new_folder {
            crate::actions::new_folder(cx, &session);
        }
        // AE asks first when the items are in use.
        crate::dialogs::delete_items::delete(cx, delete, true);
        if let Some(asset) = &open_footage
            && matches!(
                unavailable.get(asset),
                Some(crate::footage_status::Unavailable::Missing)
            )
        {
            crate::import::choose_replacement(cx, asset.clone());
        } else if let Some(asset) = open_footage {
            session.lock().footage_view = Some(asset);
            cx.invoke_with(
                bae_ui::action::ids::OPEN_PANEL,
                serde_json::json!({"id": "footage"}),
            );
        }
        if let Some(c) = open_comp {
            session.lock().open_comp(&c);
            cx.open_panel("timeline");
            cx.open_panel("composition");
        }
        // Files and folders dragged from Finder / Explorer: the panel lights up
        // while they hover over it; a drop imports them into the folder under
        // the pointer (else the default folder), like AE.
        let (hovering, dropped, pointer) = ui.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        let over = pointer.is_none_or(|p| panel_rect.contains(p));
        if hovering && over {
            ui.painter().rect_stroke(
                panel_rect.shrink(1.0),
                2.0,
                egui::Stroke::new(2.0, color::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        if !dropped.is_empty() && over {
            let folder = pointer.and_then(|p| {
                folder_rows
                    .iter()
                    .find(|(r, _)| r.contains(p))
                    .map(|(_, f)| f.clone())
            });
            // AE projects dropped here are imported, as in AE; a BAE
            // project opens.
            crate::import::take_drop(ui.ctx());
            let (projects, files): (Vec<_>, Vec<_>) = dropped
                .into_iter()
                .partition(|p| crate::import::is_bae_project(p));
            if let Some(project) = projects.first() {
                cx.invoke_with(
                    bae_ui::action::ids::OPEN_PROJECT,
                    serde_json::json!({ "path": project }),
                );
            }
            if !files.is_empty() {
                crate::import::drop_paths(cx, &files, folder, None);
            }
        }
        // Footage and comps dragged onto New Composition: New Comp from
        // Selection with them (AE: one item makes its comp and opens it).
        let on_new_comp = pointer.is_some_and(|p| new_comp_button.rect.contains(p));
        if on_new_comp
            && let Some(drag) = egui::DragAndDrop::payload::<ItemDrag>(ui.ctx())
            && !crate::actions::comp_items(stage, &drag.0).is_empty()
        {
            crate::drag_feedback::accept(ui.ctx());
            ui.painter().rect_stroke(
                new_comp_button.rect.expand(1.0),
                2.0,
                egui::Stroke::new(2.0, color::ACCENT),
                egui::StrokeKind::Inside,
            );
            if ui.input(|i| i.pointer.primary_released()) {
                crate::actions::new_comp_from_items(cx, &session, &drag.0);
            }
        }
        // Project items dragged onto a folder go into it (the folder lights
        // up); onto the rest of the panel, to the top of the project (AE).
        if let Some(drag) = egui::DragAndDrop::payload::<ItemDrag>(ui.ctx())
            && let Some(p) = pointer.filter(|p| panel_rect.contains(*p) && !on_new_comp)
        {
            let target = folder_rows
                .iter()
                .find(|(r, _)| r.contains(p))
                .map(|(r, f)| (*r, f.clone()));
            let folder = target.as_ref().map(|(_, f)| f.clone());
            let parent = folder.clone().unwrap_or_else(PrimPath::root);
            let into_itself = |item: &PrimPath| {
                folder
                    .as_ref()
                    .is_some_and(|f| f == item || f.ancestors().any(|a| a == *item))
            };
            let moves = !drag.0.iter().any(into_itself)
                && drag
                    .0
                    .iter()
                    .any(|item| item.parent().as_ref() != Some(&parent));
            if moves {
                crate::drag_feedback::accept(ui.ctx());
                let mark = target.map_or(panel_rect, |(r, _)| r);
                ui.painter().rect_stroke(
                    mark.shrink(1.0),
                    2.0,
                    egui::Stroke::new(2.0, color::ACCENT),
                    egui::StrokeKind::Inside,
                );
                if ui.input(|i| i.pointer.primary_released()) {
                    cx.invoke_with("item.move", json!({"items": drag.0, "folder": folder}));
                }
            }
        }
        // Enter renames the selected item (AE) — unless a focused widget, e.g. a
        // button in another panel, took the Enter.
        if cx.focused
            && !rename_finished
            && self.rename.is_none()
            && bae_ui::panel_key_pressed(ui, egui::Key::Enter)
            && let Some(p) = &selected_first
        {
            self.rename = Some((p.clone(), query::display_name_of(stage, p)));
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let session = common::session(cx.resources);
        // Edit ▸ Find (Ctrl+F): the search field.
        if action.id == "motion.file.find" {
            self.focus_search = true;
            return true;
        }
        // Down / Up (Shift adds): the next / previous row; Right / Left: open
        // / close the selected folders (AE's Project panel).
        if matches!(
            action.id.as_str(),
            crate::render_queue::keys::SELECT_NEXT | crate::render_queue::keys::SELECT_PREVIOUS
        ) {
            let effects = crate::effects::registries(cx.resources);
            let rows: Vec<PrimPath> = self
                .rows(cx.stage, effects.as_ref())
                .into_iter()
                .map(|r| r.path)
                .collect();
            let mut s = session.lock();
            let at = rows.iter().rposition(|r| s.selected_items.contains(r));
            let next = match (at, action.id == crate::render_queue::keys::SELECT_NEXT) {
                (Some(i), true) => (i + 1).min(rows.len().saturating_sub(1)),
                (Some(i), false) => i.saturating_sub(1),
                (None, true) => 0,
                (None, false) => rows.len().saturating_sub(1),
            };
            if let Some(target) = rows.get(next).cloned() {
                if action.params["add"].as_bool() == Some(true) {
                    if !s.selected_items.contains(&target) {
                        s.selected_items.push(target.clone());
                    }
                } else {
                    s.selected_items = vec![target.clone()];
                }
                self.scroll_to = Some(target);
            }
            return true;
        }
        if matches!(
            action.id.as_str(),
            crate::render_queue::keys::TWIRL_OPEN | crate::render_queue::keys::TWIRL_CLOSED
        ) {
            let open = action.id == crate::render_queue::keys::TWIRL_OPEN;
            for item in session.lock().selected_items.clone() {
                if item_kind(cx.stage, &item) == Some(ItemKind::Folder) {
                    if open {
                        self.collapsed.remove(&item);
                    } else {
                        self.collapsed.insert(item);
                    }
                }
            }
            return true;
        }
        // Numpad Enter (AE: Open Footage Item in Footage Panel): the selected
        // composition, footage or solid opens as a double-click opens it.
        if action.id == crate::actions::ids::OPEN_ITEM {
            let item =
                session
                    .lock()
                    .selected_items
                    .iter()
                    .find_map(|i| match item_kind(cx.stage, i) {
                        Some(k @ (ItemKind::Comp | ItemKind::Footage | ItemKind::Solid)) => {
                            Some((i.clone(), k))
                        }
                        _ => None,
                    });
            match item {
                Some((comp, ItemKind::Comp)) => {
                    session.lock().open_comp(&comp);
                    cx.open_panel("timeline");
                    cx.open_panel("composition");
                }
                Some((footage, _)) => {
                    session.lock().footage_view = Some(footage);
                    cx.open_panel("footage");
                }
                None => {}
            }
            return true;
        }
        let clear = action.id == crate::actions::ids::CLEAR_WITHOUT_WARNING;
        if clear || action.id == crate::actions::ids::DELETE {
            let items = session.lock().selected_items.clone();
            crate::dialogs::delete_items::delete(cx, items, !clear);
            return true;
        }
        let stage = cx.stage;
        let effects = crate::effects::registries(cx.resources);
        // Select All: in closed folders, too, but only what a search shows (AE).
        let all = || match self.search.trim() {
            "" => bae_motion::items::items(stage),
            _ => {
                let rows = self.rows(stage, effects.as_ref()).into_iter();
                rows.map(|r| r.path).collect()
            }
        };
        crate::item_keys::run(action, cx, &session, all)
            || crate::actions::handle(action, cx, &session)
    }
}

fn describe(stage: &Stage, path: &PrimPath, kind: ItemKind) -> (String, String, String) {
    match kind {
        ItemKind::Folder => (tr("Folder").to_owned(), String::new(), String::new()),
        ItemKind::Comp => match query::comp_info(stage, path) {
            Some(info) => (
                tr("Composition").to_owned(),
                format!("{} × {}", info.width, info.height),
                format!("Δ {}", common::duration_code(&info, info.duration)),
            ),
            None => (tr("Composition").to_owned(), String::new(), String::new()),
        },
        ItemKind::Solid | ItemKind::Footage => {
            let v = stage.prim(path);
            let num = |a: &str| {
                v.as_ref()
                    .and_then(|v| query::static_value(v, a))
                    .and_then(|v| v.as_f64())
            };
            let size = match (num("width"), num("height")) {
                (Some(w), Some(h)) => format!("{w} × {h}"),
                _ => String::new(),
            };
            (
                tr(type_name(stage, path, kind)).to_owned(),
                size,
                String::new(),
            )
        }
    }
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
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "project",
        bae_ui::PanelKind::new("Project", |spawn| {
            let mut panel = ProjectPanel::default();
            if let Some(s) = spawn.state {
                panel.columns = serde_json::from_value(s["columns"].clone()).unwrap_or_default();
                panel.thumbnail_grid = s["thumbnail_grid"].as_bool().unwrap_or_default();
            }
            Box::new(panel)
        }),
    );
}
