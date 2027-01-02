//! The Preferences dialog (AE 26: Edit > Preferences on Windows, After Effects >
//! Settings… on macOS; the window is titled Preferences on both), built from
//! [`bae_prefs::schema`] (generated from R1's reading of AE 26.0): a fixed-size
//! modal window with the 16 pages listed on the left, the current page in the
//! middle and OK, Cancel, Previous, Next in a column at the top right. Edits go to
//! a draft; OK hands it back to the host to store, Cancel drops it. Previous and
//! Next wrap around.
//!
//! The host opens it for the `app.settings` action (parameter `page`, e.g.
//! `startup_repair`) and runs the buttons it handles (Reveal Preferences,
//! Choose Folder…) from [`SettingsDialog::take_requests`]; every other button is
//! drawn disabled.

mod expression_preview;
mod interface_size;
mod memory_bar;
mod skins;

pub use interface_size::{MIN_WINDOW, apply_interface_size};
pub use memory_bar::MemoryBar;
pub use skins::{EXPORT_SKIN, IMPORT_SKIN, paint_skin_thumbnail};

use bae_prefs::schema::{self, Item, Kind, PAGES, Pref, Style};
use bae_prefs::{Preferences, parse_timecode};
use egui::{Color32, Key, RichText, Ui, vec2};
use serde_json::Value;

use crate::a11y::Accessible as _;
use crate::color_picker::{self, ColorEdit};
use crate::dialog;
use crate::theme::color;
use crate::widgets;

/// Action id that opens the dialog; parameter `{"page": "<page id>"}`.
pub const ACTION: &str = "app.settings";
pub const TRANSMIT_ACTION: &str = "motion.view.mercury_transmit";

/// The window's content in points, inside its title bar and margins (AE 26.2.1
/// on macOS: a 932 × 829 window).
pub const SIZE: egui::Vec2 = vec2(892.0, 757.0);
/// Page list width and row height (R1: 210 px, 24 px rows).
const LIST_W: f32 = 210.0;
const LIST_ROW: f32 = 24.0;
/// The groups' column, with the page list before and the buttons after it.
const CONTENT_X: f32 = LIST_W + 20.0;
const CONTENT_GAP: f32 = 8.0;
/// Width of OK, Cancel, Previous and Next (wider for longer texts).
const BUTTON_W: f32 = 62.0;
const BUTTON_GAP: f32 = 8.0;
/// The dropdowns of Memory & CPU ▸ Performance.
const CHOICE_W: f32 = 240.0;

/// Several AE 26 group titles stay in English in the Chinese Preferences dialog.
fn tr(en: &str) -> &str {
    if crate::i18n::lang() == crate::Lang::En {
        return crate::i18n::tr(en);
    }
    if let Some(text) = bae_prefs::i18n::zh(en) {
        return text;
    }
    if bae_prefs::pages::SAME_IN_ZH.binary_search(&en).is_ok() {
        return en;
    }
    crate::i18n::tr(en)
}

/// A label of the dialog in the UI language.
pub fn text(en: &str) -> &str {
    tr(en)
}

/// Window title: "Preferences" on both platforms. On macOS the app menu item reads
/// "Settings…" (the system renames AE's Preferences item since macOS 13), but the
/// window keeps its title (`docs/reference/ae/mac/menus.md` §4).
pub fn title() -> &'static str {
    "Preferences"
}

/// Registers the `app.settings` action, one named variant per page (Keyboard
/// Shortcuts window, menus) and AE's shortcut for Startup & Repair (Cmd+Opt+; /
/// Ctrl+Alt+;).
pub fn register(app: &mut bae_app::AppBuilder) {
    // The app's own terms win: only labels it does not translate yet are added.
    let new: Vec<(&'static str, &'static str)> = bae_prefs::i18n::ZH
        .iter()
        .chain(bae_prefs::i18n::DEFAULT_VALUES_ZH)
        .copied()
        .filter(|(en, _)| !crate::i18n::has_translation(en))
        .collect();
    crate::i18n::register(&new);
    crate::i18n::register_table!(&[
        ("Toggle Mercury Transmit", "切换 Mercury Transmit"),
        ("No second display", "没有第二块屏幕"),
        ("Main window", "主窗口"),
        ("Monitor", "显示器"),
        ("System Default", "系统默认值"),
        ("Output device unavailable", "输出设备不可用"),
        ("Current device buffer", "当前设备缓冲区"),
    ]);
    let zh = |en: &'static str| bae_prefs::i18n::zh(en).unwrap_or(en);
    let owner = app.current_owner();
    let actions = app.registry::<crate::ActionInfo>();
    if !actions.snapshot().contains(ACTION) {
        let _ = actions.register(owner.clone(), ACTION, crate::ActionInfo::new(title()));
    }
    let _ = actions.register(
        owner.clone(),
        TRANSMIT_ACTION,
        crate::ActionInfo::new("Toggle Mercury Transmit"),
    );
    // One named variant per page ("Preferences: Project"), as the Keyboard
    // Shortcuts window and the menus list them.
    let zh_title = zh(title());
    let mut names: Vec<(&'static str, &'static str)> = Vec::new();
    let variants = app.registry::<crate::CommandVariant>();
    variants.batch(|tx| {
        for page in PAGES {
            let en: &'static str =
                Box::leak(format!("{}: {}", title(), page.title).into_boxed_str());
            let zh_page = zh(page.title);
            names.push((
                en,
                Box::leak(format!("{zh_title}：{zh_page}").into_boxed_str()),
            ));
            let id = format!("{ACTION}.{}", page.id);
            if !tx.contains(id.as_str()) {
                let v =
                    crate::CommandVariant::new(ACTION, serde_json::json!({ "page": page.id }), en);
                let _ = tx.register(owner.clone(), id.as_str(), v);
            }
        }
    });
    crate::i18n::register(&names);
    let bindings = crate::KeymapBindings::new(
        crate::presets::AE_KEYMAP,
        // AE has no Cmd+, (Settings live in the app menu's Settings ▸).
        vec![
            crate::Binding::new("Cmd+Alt+;", ACTION)
                .params(serde_json::json!({"page": "startup_repair"})),
        ],
    );
    let _ = app.register(ACTION, bindings);
}

/// The displayed swatch for a label in this palette: a color left at AE's
/// value shows the skin's own (`theme::default_label_color`).
pub fn label_color(prefs: &Preferences, index: usize) -> Color32 {
    if index == 0 || prefs.label_color_is_default(index) {
        crate::theme::default_label_color(index)
    } else {
        let [r, g, b] = prefs.label_color(index);
        Color32::from_rgb(r, g, b)
    }
}

/// Applies the preferences the UI shell draws with: the skin and color theme
/// (Appearance), label colors and names (Labels page). Call at startup and
/// after OK. A label color left at AE's value is drawn in the skin's color
/// for it (the Classic skin: as measured on screen in AE, `theme::LABELS`); a
/// changed one is drawn as chosen.
pub fn apply(prefs: &Preferences) {
    let skin = crate::skin::selected(prefs);
    let id = prefs.str(bae_prefs::keys::MOTION_SKIN);
    match id {
        "follow" | "" => crate::pointers::apply_profile(skin.as_ref()),
        "default" => crate::pointers::apply_profile(None),
        _ => crate::pointers::apply_profile(crate::skin::by_id(prefs, id).as_ref()),
    }
    apply_with_skin(prefs, skin);
}

/// Use the saved color theme and labels without opening the selected skin.
pub fn apply_classic(prefs: &Preferences) {
    crate::pointers::apply_profile(None);
    apply_with_skin(prefs, None);
}

fn apply_with_skin(prefs: &Preferences, skin: Option<crate::skin::Skin>) {
    use bae_prefs::keys;
    crate::theme::set_skin(skin);
    crate::theme::set_label_colors(std::array::from_fn(|i| label_color(prefs, i)));
    crate::theme::set_label_names(std::array::from_fn(|i| {
        let name = prefs.label_name(i);
        (i > 0 && !name.is_empty() && name != schema::LABEL_NAMES[i]).then(|| name.to_owned())
    }));
    crate::theme::set_gradients(prefs.bool("appearance.use_gradients"));
    crate::theme::set_accessible_contrast(prefs.bool("appearance.use_accessible_contrast"));
    crate::theme::set_appearance(crate::theme::Appearance::from_id(
        prefs.str(keys::COLOR_THEME),
    ));
}

/// Preferences > Grids & Guides, as the Composition viewer draws them.
#[derive(Clone, Debug, PartialEq)]
pub struct GridGuides {
    pub grid_color: Color32,
    /// `lines`, `dashed_lines` or `dots`.
    pub grid_style: &'static str,
    /// Gridline spacing in composition pixels.
    pub spacing: f32,
    pub subdivisions: u32,
    pub guide_color: Color32,
    pub guide_style: &'static str,
    /// Action-safe and title-safe margins (fractions of the frame).
    pub action_safe: f32,
    pub title_safe: f32,
    /// Center-cut action-safe and title-safe margins (fractions of the width).
    pub cc_action_safe: f32,
    pub cc_title_safe: f32,
    /// Proportional grid cells.
    pub proportional: [u32; 2],
}

impl GridGuides {
    pub fn from_prefs(p: &Preferences) -> Self {
        use bae_prefs::keys;
        let c = |k| {
            let [r, g, b] = p.color(k);
            Color32::from_rgb(r, g, b)
        };
        let pct = |k| (p.float(k) / 100.0) as f32;
        // No allocation per frame: the style is one of the schema's options.
        let style = |k| match p.str(k) {
            "dashed_lines" => "dashed_lines",
            "dots" => "dots",
            _ => "lines",
        };
        GridGuides {
            grid_color: c(keys::GRID_COLOR),
            grid_style: style(keys::GRID_STYLE),
            spacing: p.float(keys::GRID_SPACING) as f32,
            subdivisions: p.int(keys::GRID_SUBDIVISIONS).max(1) as u32,
            guide_color: c(keys::GUIDE_COLOR),
            guide_style: style(keys::GUIDE_STYLE),
            action_safe: pct(keys::ACTION_SAFE),
            title_safe: pct(keys::TITLE_SAFE),
            cc_action_safe: pct(keys::CC_ACTION_SAFE),
            cc_title_safe: pct(keys::CC_TITLE_SAFE),
            proportional: [
                p.int(keys::PROP_GRID_H).max(1) as u32,
                p.int(keys::PROP_GRID_V).max(1) as u32,
            ],
        }
    }

    /// The current values from the app's `Arc<PrefsStore>` (defaults without one).
    pub fn current(resources: &bae_app::Resources) -> Self {
        match resources.get::<std::sync::Arc<bae_prefs::PrefsStore>>() {
            Some(store) => Self::from_prefs(&store.display()),
            None => Self::from_prefs(&Preferences::default()),
        }
    }

    /// Draws the grid over `comp` (screen rect of the frame) at `scale` screen
    /// points per composition pixel: gridlines every `spacing` pixels, fainter
    /// subdivisions in between, in the grid style.
    pub fn paint_grid(&self, painter: &egui::Painter, comp: egui::Rect, scale: f32) {
        let major = self.spacing * scale;
        let minor = major / self.subdivisions as f32;
        if minor < 3.0 {
            return;
        }
        let strong = egui::Stroke::new(1.0, self.grid_color);
        let faint = egui::Stroke::new(1.0, self.grid_color.gamma_multiply(0.45));
        let mut i = 0u32;
        let mut x = comp.left();
        while x <= comp.right() + 0.5 {
            let s = if i.is_multiple_of(self.subdivisions) {
                strong
            } else {
                faint
            };
            self.line(
                painter,
                [egui::pos2(x, comp.top()), egui::pos2(x, comp.bottom())],
                s,
            );
            x += minor;
            i += 1;
        }
        let mut i = 0u32;
        let mut y = comp.top();
        while y <= comp.bottom() + 0.5 {
            let s = if i.is_multiple_of(self.subdivisions) {
                strong
            } else {
                faint
            };
            self.line(
                painter,
                [egui::pos2(comp.left(), y), egui::pos2(comp.right(), y)],
                s,
            );
            y += minor;
            i += 1;
        }
    }

    fn line(&self, painter: &egui::Painter, [a, b]: [egui::Pos2; 2], stroke: egui::Stroke) {
        match self.grid_style {
            "dashed_lines" => {
                painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 4.0, 3.0));
            }
            "dots" => {
                painter.extend(egui::Shape::dotted_line(&[a, b], stroke.color, 4.0, 0.75));
            }
            _ => {
                painter.line_segment([a, b], stroke);
            }
        }
    }

    /// The action-safe and title-safe rectangles of `comp`, and the center-cut
    /// x positions (left/right pairs, action then title).
    pub fn safe_rects(&self, comp: egui::Rect) -> ([egui::Rect; 2], [[f32; 2]; 2]) {
        let shrink = |f: f32| egui::Rect::from_center_size(comp.center(), comp.size() * (1.0 - f));
        let cc = |f: f32| {
            let half = comp.width() * (1.0 - f) / 2.0;
            [comp.center().x - half, comp.center().x + half]
        };
        (
            [shrink(self.action_safe), shrink(self.title_safe)],
            [cc(self.cc_action_safe), cc(self.cc_title_safe)],
        )
    }

    /// The lines of the safe margins (Title/Action Safe) of `comp` besides the two rectangles,
    /// as AE 26.2.1 has them: a cross in the middle, a tick inward from the middle of each side
    /// of the action-safe one, and in a wide picture the sides of its 4:3 middle, from the top
    /// of the title-safe one to its bottom.
    pub fn safe_lines(&self, comp: egui::Rect) -> Vec<[egui::Pos2; 2]> {
        use egui::{pos2, vec2};
        // (Measured at 1920×1080 and 1440×1080: 50, 40 and 30 pixels of 1920, 1440 and 1080.)
        const TICK: f32 = 1.0 / 37.0;
        // (720×576 is no wide picture, though its pixels are not square: 1.37.)
        const WIDE: f32 = 1.4;
        let ([action, title], cut) = self.safe_rects(comp);
        let c = comp.center();
        let tick = comp.size() * TICK;
        let arm = tick.x / 2.0;
        let mut lines = vec![
            [c - vec2(arm, 0.0), c + vec2(arm, 0.0)],
            [c - vec2(0.0, arm), c + vec2(0.0, arm)],
            [pos2(action.left(), c.y), pos2(action.left() + tick.x, c.y)],
            [
                pos2(action.right() - tick.x, c.y),
                pos2(action.right(), c.y),
            ],
            [pos2(c.x, action.top()), pos2(c.x, action.top() + tick.y)],
            [
                pos2(c.x, action.bottom() - tick.y),
                pos2(c.x, action.bottom()),
            ],
        ];
        if comp.width() > comp.height() * WIDE {
            let sides = cut.into_iter().flatten();
            lines.extend(sides.map(|x| [pos2(x, title.top()), pos2(x, title.bottom())]));
        }
        lines
    }

    /// Draws the safe margins (Title/Action Safe) in `stroke`.
    pub fn paint_safe(&self, painter: &egui::Painter, comp: egui::Rect, stroke: egui::Stroke) {
        for r in self.safe_rects(comp).0 {
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
        }
        for line in self.safe_lines(comp) {
            painter.line_segment(line, stroke);
        }
    }
}

/// What the dialog produced this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Still open (or closed).
    None,
    /// OK: store these values.
    Ok(Preferences),
    /// Cancel, Esc or the close button: nothing is stored.
    Cancel,
}

/// A button the host runs (`startup_repair.reveal_preferences_in_explorer`,
/// `choose:<key>` for Choose…).
pub type Request = String;

/// A row of a table the host fills ([`SettingsDialog::set_table`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableRow {
    pub cells: Vec<String>,
    /// Which of [`SettingsDialog::with_row_buttons`] do something for this row.
    pub buttons: &'static [&'static str],
}

/// A note of those the host fills in ([`SettingsDialog::set_notes`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Note {
    /// What it is about.
    pub name: String,
    pub text: String,
    /// Where that is; also shown when the pointer is on it.
    pub path: String,
}

/// Memory & CPU ▸ Performance Level.
#[derive(Clone, Copy)]
pub struct Levels {
    /// The level Automatic is on this computer, as the preference has it.
    pub automatic: &'static str,
    /// What a level decides here ([`bae_prefs::keys::LEVEL_DETAILS`]).
    pub details: fn(&str) -> Vec<(&'static str, Value)>,
}

/// One physical display, in system order. Names need not be unique.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoDevice {
    pub id: String,
    pub name: String,
    pub size: [u32; 2],
    pub main: bool,
}

/// The Preferences window.
#[derive(Default)]
pub struct SettingsDialog {
    installed_ram: Option<u64>,
    /// Memory & CPU ▸ GPU Memory.
    memory_bar: MemoryBar,
    /// The [`Item::Fold`]s that are open, by title.
    open_folds: Vec<&'static str>,
    details_height: f32,
    details_motion: Option<crate::motion::Fold>,
    cache_root: Option<std::path::PathBuf>,
    open: bool,
    confirm_reset: bool,
    confirm_layout: bool,
    suggested_for: Option<String>,
    save_theme_name: Option<String>,
    display_changed: bool,
    page: usize,
    /// The page the list was last scrolled to.
    listed: Option<usize>,
    draft: Preferences,
    requests: Vec<Request>,
    pub video_devices: Vec<VideoDevice>,
    audio_device: String,
    pen_choices: Vec<(String, String)>,
    pen_index: usize,
    system_output: String,
    audio_outputs: std::sync::Arc<[(String, String)]>,
    levels: Option<Levels>,
    /// The graphics cards of this computer, and the one in use.
    graphics_cards: Vec<String>,
    graphics_card: String,
    audio_channels: u16,
    audio_rate: u32,
    audio_buffer_ms: Option<f64>,
    /// Buttons the host implements (others are drawn disabled); `choose` stands
    /// for every Choose… button.
    host_buttons: Vec<String>,
    /// Host buttons the host greys for now ([`Self::set_button_enabled`]).
    greyed_buttons: Vec<String>,
    /// Buttons that are not drawn.
    left_out: Vec<String>,
    /// Values the host fills in for `<…>` placeholders ([`Self::set_info`]).
    infos: Vec<(String, String)>,
    /// The rows of the tables the host fills, by the table's label; and which row of which
    /// is chosen.
    tables: Vec<(&'static str, Vec<TableRow>)>,
    chosen: Option<(&'static str, usize)>,
    /// The notes the host fills in, each a name with a text, by their title.
    notes: Vec<(&'static str, Vec<Note>)>,
    /// Host buttons for the row chosen.
    row_buttons: &'static [&'static str],
    /// The UI language when the window opened and the Language value shown: a
    /// new choice switches the UI at once, Cancel switches it back.
    lang_at_open: Option<(String, String)>,
    /// Inside a line of several dropdowns: each fits its options instead of
    /// the usual 220 pt, so the line stays inside its box.
    fit_dropdowns: bool,
    /// Width of the current group's label column (0: labels stand before
    /// their fields).
    column: f32,
    /// Labels wider than 40% of the page have their own line.
    above: Vec<&'static str>,
    choice: f32,
    /// The same for the second fields of its rows of two.
    second: f32,
    /// The color a picker opened on, to go back to on Cancel.
    color_before: Option<(&'static str, String)>,
    /// A custom skin's color being picked: the skin before, for Cancel.
    skin_edit: Option<skins::SkinEdit>,
    skin_hover: skins::Hover,
    /// Shift at launch changes the display only, even after an unrelated OK.
    recovered_skin: Option<String>,
    skin_chosen: bool,
    /// Draws the page called About ([`Self::with_about`]).
    about: Option<HostPage>,
}

/// A page only the host can draw; what was pressed on it that the host has to run.
pub type HostPage = Box<dyn FnMut(&mut Ui) -> Option<&'static str> + Send>;

impl SettingsDialog {
    /// Update the Audio page from the already-open preview stream.
    pub fn set_audio_output(
        &mut self,
        output: Option<(&str, u16, u32)>,
        buffer_ms: Option<f64>,
        system_output: &str,
        outputs: std::sync::Arc<[(String, String)]>,
    ) {
        if self.system_output != system_output {
            system_output.clone_into(&mut self.system_output);
        }
        self.audio_outputs = outputs;
        let (name, channels, rate) = output.unwrap_or(("", 0, 0));
        if self.audio_device != name {
            name.clone_into(&mut self.audio_device);
        }
        self.audio_channels = channels;
        self.audio_rate = rate;
        self.audio_buffer_ms = buffer_ms;
    }

    /// The page called About: it has pictures and links of the program's own.
    pub fn with_about(mut self, page: HostPage) -> Self {
        self.about = Some(page);
        self
    }

    /// The names of this computer's graphics cards, and that of the one BAE draws with (set
    /// before [`Self::open`]).
    pub fn set_graphics_cards(&mut self, cards: Vec<String>, used: &str) {
        self.graphics_cards = cards;
        used.clone_into(&mut self.graphics_card);
    }

    /// Buttons the host handles from [`Self::take_requests`]; every other button
    /// is drawn disabled.
    pub fn with_host_buttons(mut self, ids: &[&str]) -> Self {
        self.host_buttons = ids.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// Buttons of the pages that this host has no use for: they are not drawn.
    pub fn without_buttons(mut self, ids: &[&str]) -> Self {
        self.left_out = ids.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// Greys a host button (`false`) or enables it again (`true`).
    pub fn set_button_enabled(&mut self, id: &str, enabled: bool) {
        self.greyed_buttons.retain(|b| b != id);
        if !enabled {
            self.greyed_buttons.push(id.to_owned());
        }
    }

    /// The text shown for an [`Item::Info`]'s `placeholder` (like
    /// `<AepDefaultApp>`); placeholders not set show "—".
    pub fn set_info(&mut self, placeholder: &str, value: impl Into<String>) {
        let value = value.into();
        match self.infos.iter_mut().find(|(p, _)| p == placeholder) {
            Some((_, v)) => *v = value,
            None => self.infos.push((placeholder.to_owned(), value)),
        }
    }

    /// Fills the table called `label`; the row that was chosen stays so if it is still there.
    pub fn set_table(&mut self, label: &'static str, rows: Vec<TableRow>) {
        let chosen = self.chosen_row(label).cloned();
        self.chosen = self.chosen.take().filter(|(of, _)| *of != label);
        if let Some(at) = chosen.and_then(|c| rows.iter().position(|r| r.cells == c.cells)) {
            self.chosen = Some((label, at));
        }
        self.tables.retain(|(of, _)| *of != label);
        self.tables.push((label, rows));
    }

    /// Fills the notes called `title`.
    pub fn set_notes(&mut self, title: &'static str, notes: Vec<Note>) {
        self.notes.retain(|(of, _)| *of != title);
        self.notes.push((title, notes));
    }

    /// The row chosen in the table called `label`.
    pub fn chosen_row(&self, label: &str) -> Option<&TableRow> {
        let (of, at) = self.chosen.filter(|(of, _)| *of == label)?;
        let (_, rows) = self.tables.iter().find(|(l, _)| *l == of)?;
        rows.get(at)
    }

    /// Host buttons that are for the row chosen in a table: greyed while it is none they do
    /// something for ([`TableRow::buttons`]).
    pub fn with_row_buttons(mut self, ids: &'static [&'static str]) -> Self {
        self.row_buttons = ids;
        self
    }

    pub fn with_cache_root(mut self, root: Option<std::path::PathBuf>) -> Self {
        self.cache_root = root;
        self
    }

    pub fn with_installed_ram(mut self, bytes: Option<u64>) -> Self {
        self.installed_ram = bytes;
        self
    }

    /// Known once the GPU is in use; set before [`Self::open`].
    pub fn set_levels(&mut self, levels: Levels) {
        self.levels = Some(levels);
    }

    /// The details show what the level stands for, not what somebody once set.
    fn show_level(&mut self) {
        let level = self.draft.str(bae_prefs::keys::PERFORMANCE_LEVEL);
        if let Some(levels) = self.levels
            && level != "custom"
        {
            let details = (levels.details)(level);
            self.draft.show_level(&details);
        }
    }

    /// Preferences keeps its own draft until the user accepts it.
    pub fn set_pens(&mut self, choices: Vec<(String, String)>, chosen: Option<&str>) {
        self.pen_index = choices
            .iter()
            .position(|(id, _)| Some(id.as_str()) == chosen)
            .map_or(0, |i| i + 1);
        self.pen_choices = choices;
    }

    pub fn chosen_pen(&self) -> Option<&str> {
        self.pen_choices
            .get(self.pen_index.checked_sub(1)?)
            .map(|p| p.0.as_str())
    }

    /// Who has the graphics memory now.
    pub fn set_memory_bar(&mut self, bar: MemoryBar) {
        self.memory_bar = bar;
    }

    /// Opens on `page` (an id like `grids_guides`; unknown or `None`: the first
    /// page, Startup & Repair) with a copy of `current`.
    pub fn open(&mut self, page: Option<&str>, current: &Preferences) {
        self.page = page
            .and_then(|id| PAGES.iter().position(|p| p.id == id))
            .unwrap_or(0);
        self.listed = None;
        self.draft = current.clone();
        self.skin_chosen = false;
        if self.recovered_skin.is_some() {
            self.draft.set(bae_prefs::keys::SKIN, crate::skin::ADOBE);
        }
        if let Some(total) = self.installed_ram {
            self.draft.set_installed_ram(total);
        }
        self.show_level();
        self.open = true;
        self.confirm_reset = false;
        self.confirm_layout = false;
        self.suggested_for = None;
        self.save_theme_name = None;
        self.display_changed = false;
        self.skin_edit = None;
        self.skin_hover = skins::Hover::default();
        self.lang_at_open = Some((
            current.str(bae_prefs::keys::LANGUAGE).to_owned(),
            current.str(bae_prefs::keys::LANGUAGE).to_owned(),
        ));
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Id of the page shown.
    pub fn page(&self) -> &'static str {
        PAGES[self.page].id
    }

    /// A consent is for the chosen skin only and does not outlive the dialog.
    pub fn use_skin_layout(&self) -> bool {
        self.suggested_for.as_deref() == Some(self.draft.str(bae_prefs::keys::SKIN))
    }

    /// The edited, not yet stored values.
    pub fn draft(&self) -> &Preferences {
        &self.draft
    }

    /// A shortcut can select a first monitor while the dialog is open.
    pub fn preview_video(&mut self, prefs: &Preferences) {
        self.set(
            bae_prefs::keys::TRANSMIT,
            prefs.bool(bae_prefs::keys::TRANSMIT),
        );
        for id in prefs.video_devices() {
            if !self.draft.video_devices().any(|d| d == id) {
                self.draft.set_video_device(id, true);
                self.display_changed = true;
            }
        }
    }

    /// Sets a draft value (host answers to Choose…, tests).
    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.skin_chosen |= key == bae_prefs::keys::SKIN;
        if self.draft.set(key, value) {
            self.display_changed |= visual_setting(key);
            if key == bae_prefs::keys::SKIN {
                // A newly installed skin can offer a layout. Built-in skins
                // keep the same explicit button without an installation prompt.
                self.suggested_for = None;
                self.confirm_layout = crate::skin::preset(self.draft.str(key)).is_none()
                    && crate::skin::selected(&self.draft)
                        .and_then(|skin| skin.extension)
                        .is_some_and(|e| {
                            !e.layout.center.is_empty() || !e.layout.toolbar.is_empty()
                        });
            }
            if key == "disk.disk_cache_folder" {
                self.request_disk_measurement();
            }
            if key == bae_prefs::keys::PERFORMANCE_LEVEL {
                self.show_level();
            }
        }
    }

    fn request_disk_measurement(&mut self) {
        self.requests.push("disk.measure_free_space".into());
    }

    pub fn set_cache_free_space(&mut self, folder: &std::path::Path, free: u64) {
        if self.open
            && self
                .cache_root
                .as_ref()
                .is_some_and(|root| self.draft.preview_cache_dir(root) == folder)
        {
            self.draft.set_cache_free_space(free);
        }
    }

    /// New display values from this frame, including an in-progress number drag.
    pub fn take_display_preview(&mut self) -> Option<&Preferences> {
        std::mem::take(&mut self.display_changed)
            .then_some(self.skin_hover.preview.as_ref().unwrap_or(&self.draft))
    }

    /// Buttons pressed since the last call that the host has to run.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Shows the window; returns OK / Cancel on the frame the user closes it.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        if !self.open {
            return Outcome::None;
        }
        self.skin_hover.seen = false;
        let mut outcome = Outcome::None;
        // Clicks outside the window do nothing (modal), without dimming the app.
        let screen = ctx.content_rect();
        let blocker = egui::Id::new("bae-settings-blocker");
        crate::panel::set_see_through(ctx, blocker);
        egui::Area::new(blocker)
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_response(screen.size(), egui::Sense::click_and_drag());
            });
        let mut window_open = true;
        // Enter is OK even on a focused button or menu (AE); Space clicks it.
        let enter = crate::dialog::take_enter(ctx);
        let id = egui::Id::new("bae-settings");
        if let Some(o) = dialog::window(ctx, id, tr(title()), |ui| self.contents(ui)) {
            outcome = o;
        } else if dialog::closed_by_title_bar(ctx, id) {
            window_open = false;
        }
        if self.skin_hover.open && !self.confirm_layout {
            self.skin_picker(ctx);
            if !self.skin_hover.seen {
                self.restore_skin();
            }
            return Outcome::None;
        }
        if let Some(name) = &mut self.save_theme_name {
            let id = egui::Id::new("save-expression-theme");
            let draft = &self.draft;
            let shown = dialog::window(ctx, id, tr("Save Theme"), |ui| {
                ui.set_width(280.0);
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    let label = ui.label(tr("Theme name"));
                    ui.add_space(8.0);
                    let width = ui.available_width();
                    let input = ui.add(dialog::text_edit(name, width)).labelled_by(label.id);
                    if !input.has_focus() && ui.ctx().memory(|m| m.focused().is_none()) {
                        input.request_focus();
                    }
                    dialog::select_on_entry(&input, name);
                });
                let available = draft.can_save_expression_theme(name);
                dialog::buttons_labeled(ui, available, tr("Save"), tr("Cancel"))
            });
            let closed = shown.is_none() && dialog::closed_by_title_bar(ctx, id);
            if shown == Some(dialog::Outcome::Ok) {
                self.draft.save_expression_theme(name);
            }
            if closed || matches!(shown, Some(dialog::Outcome::Ok | dialog::Outcome::Cancel)) {
                self.save_theme_name = None;
            }
            return Outcome::None;
        }
        if self.confirm_layout {
            let id = egui::Id::new("temporary-skin-layout");
            let shown = dialog::window(ctx, id, tr("Suggested Layout"), |ui| {
                ui.set_width(358.);
                ui.label(tr("Try this panel and toolbar layout after clicking OK? Your saved workspace stays unchanged."));
                dialog::buttons_labeled(ui, true, tr("Try Layout"), tr("Keep Current Layout"))
            });
            if shown == Some(dialog::Outcome::Ok) {
                self.suggested_for = Some(self.draft.str(bae_prefs::keys::SKIN).to_owned());
            }
            if matches!(shown, Some(dialog::Outcome::Ok | dialog::Outcome::Cancel))
                || (shown.is_none() && dialog::closed_by_title_bar(ctx, id))
            {
                self.confirm_layout = false;
            }
            return Outcome::None;
        }
        if self.confirm_reset {
            let id = egui::Id::new("reset-all-preferences");
            let shown = dialog::window(ctx, id, tr(title()), |ui| {
                ui.set_width(340.0);
                ui.label(tr("Reset All Preferences to Default..."));
                dialog::buttons(ui, true)
            });
            let ok = shown == Some(dialog::Outcome::Ok) || enter;
            if ok {
                self.draft = self.draft.factory_defaults();
                self.skin_chosen = true;
                self.skin_hover.cards = None;
                self.request_disk_measurement();
                self.display_changed = true;
            }
            if ok
                || shown == Some(dialog::Outcome::Cancel)
                || shown.is_none() && dialog::closed_by_title_bar(ctx, id)
            {
                self.confirm_reset = false;
            }
            self.preview_language(false);
            return Outcome::None;
        }
        let typing = ctx.egui_wants_keyboard_input();
        if !window_open || (!typing && ctx.input(|i| i.key_pressed(Key::Escape))) {
            outcome = Outcome::Cancel;
        } else if enter || (!typing && ctx.input(|i| i.key_pressed(Key::Enter))) {
            outcome = Outcome::Ok(self.draft.clone());
        }
        if !self.skin_hover.seen || outcome != Outcome::None {
            self.restore_skin();
        }
        if let Outcome::Ok(saved) = &mut outcome {
            self.confirm_skin(saved);
        }
        self.preview_language(outcome == Outcome::Cancel);
        if outcome != Outcome::None {
            self.skin_hover.cards = None;
            self.open = false;
        }
        outcome
    }

    /// Shows the UI in the Language chosen in the draft right away (no restart);
    /// `cancel` goes back to the language the window opened with.
    fn preview_language(&mut self, cancel: bool) {
        let Some((before, shown)) = &mut self.lang_at_open else {
            return;
        };
        let value = self.draft.str(bae_prefs::keys::LANGUAGE);
        if cancel {
            crate::data::set_language(before);
        } else if value != shown.as_str() {
            *shown = value.to_owned();
            crate::data::set_language(value);
        }
    }

    /// Page list | current page | OK, Cancel, Previous, Next at the top right.
    fn contents(&mut self, ui: &mut Ui) -> Outcome {
        let mut outcome = Outcome::None;
        // Lower where the app's window is.
        let work = dialog::work_area(ui.ctx());
        let room = work.height() - dialog::TITLE_BAR_H - 2.0 * dialog::MARGIN;
        let width = (work.width() - 2.0 * dialog::MARGIN - 2.0).clamp(480.0, SIZE.x);
        let height = SIZE.y.min(room - 24.0).max(200.0);
        let texts = [tr("OK"), tr("Cancel"), tr("Previous"), tr("Next")];
        let button_w = texts
            .iter()
            .map(|t| crate::form::button_width(ui, t) + 4.0)
            .fold(BUTTON_W, f32::max);
        let (all, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
        let part = |ui: &mut Ui, x: f32, width: f32| {
            let rect = egui::Rect::from_min_size(all.min + vec2(x, 0.0), vec2(width, height));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.set_clip_rect(rect.expand(1.0).intersect(ui.clip_rect()));
            child
        };
        let list_w = LIST_W;
        #[cfg(target_os = "linux")]
        let list_w = PAGES.iter().fold(list_w, |width, page| {
            let title = ui.painter().layout_no_wrap(
                tr(page.title).to_owned(),
                crate::theme::body(),
                color::TEXT,
            );
            width.max(title.size().x.ceil() + 22.0)
        });
        let list = egui::Rect::from_min_size(all.min, vec2(list_w, height));
        ui.painter().rect(
            list,
            4.0,
            color::FIELD,
            egui::Stroke::new(1.0, color::FIELD_BORDER),
            egui::StrokeKind::Inside,
        );
        let mut pages = part(ui, 1.0, list_w - 2.0);
        pages.spacing_mut().item_spacing.y = 0.0;
        pages.add_space(2.0);
        egui::ScrollArea::vertical()
            .id_salt("pages")
            .auto_shrink([false, false])
            .show(&mut pages, |ui| self.page_list(ui));
        let content_x = CONTENT_X + (list_w - LIST_W);
        let content_w = width - content_x - CONTENT_GAP - button_w;
        let mut page = part(ui, content_x, content_w);
        egui::ScrollArea::new([width < SIZE.x, true])
            .id_salt(PAGES[self.page].id)
            .auto_shrink([false, false])
            .show(&mut page, |ui| {
                if width < SIZE.x {
                    ui.set_min_width(SIZE.x - content_x - CONTENT_GAP - button_w);
                }
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                let items = PAGES[self.page].items;
                self.page_columns(ui, items);
                self.items(ui, items);
                if let Some(slide) = &mut self.details_motion
                    && !slide.finish(ui)
                {
                    self.details_motion = None;
                }
                if self.page() == "appearance" {
                    ui.add_space(12.);
                }
            });
        let mut buttons = part(ui, width - button_w, button_w);
        buttons.spacing_mut().item_spacing.y = BUTTON_GAP;
        let clicked = texts.map(|text| {
            dialog::pill_width(&mut buttons, text, text == texts[0], true, button_w).clicked()
        });
        // Previous / Next wrap around and are never disabled (AE 26).
        let n = PAGES.len();
        match clicked.iter().position(|c| *c) {
            Some(0) => outcome = Outcome::Ok(self.draft.clone()),
            Some(1) => outcome = Outcome::Cancel,
            Some(2) => self.page = (self.page + n - 1) % n,
            Some(3) => self.page = (self.page + 1) % n,
            _ => {}
        }
        outcome
    }

    fn page_list(&mut self, ui: &mut Ui) {
        for (i, page) in PAGES.iter().enumerate() {
            let selected = i == self.page;
            let size = vec2(ui.available_width(), LIST_ROW);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            let title = tr(page.title);
            let resp = resp.labeled_toggle(egui::WidgetType::SelectableLabel, title, selected);
            let fill = if selected {
                Some(color::HOVER)
            } else if resp.hovered() {
                Some(color::PANEL)
            } else {
                None
            };
            if let Some(fill) = fill {
                ui.painter().rect_filled(rect, 0.0, fill);
            }
            let ink = if selected {
                color::TEXT_STRONG
            } else {
                color::TEXT
            };
            let at = rect.left_center() + vec2(6.0, 0.0);
            let anchor = egui::Align2::LEFT_CENTER;
            #[cfg(target_os = "linux")]
            {
                let label =
                    ui.painter()
                        .layout_no_wrap(title.to_owned(), crate::theme::body(), ink);
                let label = crate::theme::mixed_label(ui.ctx(), label);
                ui.painter()
                    .galley(anchor.anchor_size(at, label.size()).min, label, ink);
            }
            #[cfg(not(target_os = "linux"))]
            ui.painter()
                .text(at, anchor, title, crate::theme::body(), ink);
            // In a low window the list is longer than its room.
            if selected && self.listed != Some(i) {
                self.listed = Some(i);
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
            if resp.clicked() {
                self.page = i;
            }
        }
    }

    /// A page shares one field edge, including the fields in closed folds.
    fn page_columns(&mut self, ui: &Ui, items: &'static [Item]) {
        self.column = 0.0;
        self.second = 0.0;
        self.above.clear();
        self.measure_columns(ui, items, 0.0);
        if self.page() == "memory_cpu" {
            // Reserve room for the longest note before fitting the card name.
            let notes = dialog::widest(ui, &[tr("Previews and speed only"), tr("After a restart")]);
            let room = ui.available_width()
                - 10.0
                - self.column
                - 2.0 * ui.spacing().item_spacing.x
                - 10.0
                - notes;
            let automatic = format!("{} - {}", tr("Automatic"), self.graphics_card);
            let mut cards = vec![
                automatic.as_str(),
                self.draft.str(bae_prefs::keys::GRAPHICS_CARD),
            ];
            cards.extend(self.graphics_cards.iter().map(String::as_str));
            self.choice = crate::form::dropdown_width(ui, &cards)
                .max(CHOICE_W)
                .min(room.floor().max(80.0));
        }
    }

    fn measure_columns(&mut self, ui: &Ui, items: &'static [Item], inset: f32) {
        for item in items {
            match item {
                Item::Group(_, rows) => self.measure_columns(ui, rows, inset + 10.0),
                Item::Fold(_, rows) => self.measure_columns(ui, rows, inset),
                Item::Cols(cols) => {
                    for rows in *cols {
                        self.measure_columns(ui, rows, inset);
                    }
                }
                _ => {
                    if let Some(label) = second_label(item) {
                        self.second = self.second.max(dialog::widest(ui, &[label]));
                    }
                    let (label, width) = if let Some(label) = checkbox_label(item) {
                        (label, widgets::checkbox_width(ui, label).ceil())
                    } else if let Some(label) = column_label(item) {
                        (label, dialog::widest(ui, &[label]))
                    } else {
                        continue;
                    };
                    if width > ui.available_width() * 0.4 {
                        self.above.push(label);
                    } else {
                        self.column = self.column.max(inset + width);
                    }
                }
            }
        }
    }

    /// Keep a full-width label above its control out of the column calculation.
    fn label(&self, ui: &mut Ui, label: &str) {
        if label.is_empty() {
            return;
        }
        let above = self.above.contains(&label);
        if self.column > 0.0 {
            let size = vec2(self.column, ui.spacing().interact_size.y);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
            if !above {
                if ui.is_rect_visible(rect) {
                    let ink = if ui.is_enabled() {
                        color::TEXT
                    } else {
                        widgets::DISABLED_INK
                    };
                    widgets::unfaded(ui).text(
                        rect.left_center(),
                        egui::Align2::LEFT_CENTER,
                        label,
                        crate::theme::body(),
                        ink,
                    );
                }
                response.labeled(egui::WidgetType::Label, label);
            }
        } else if !above {
            ui.label(label);
        }
    }

    fn items(&mut self, ui: &mut Ui, items: &'static [Item]) {
        for item in items {
            if !self.above.is_empty()
                && let Some(label) = column_label(item)
                && self.above.contains(&label)
            {
                ui.add(egui::Label::new(label).wrap());
            }
            self.item(ui, item);
        }
    }

    fn item(&mut self, ui: &mut Ui, item: &'static Item) {
        match item {
            Item::P(p) => self.pref(ui, p),
            Item::Row(list) => {
                if let Some(label) = checkbox_label(item) {
                    let above = self.above.contains(&label);
                    if above {
                        self.item(ui, &list[0]);
                    }
                    line(ui, is_tall(&list[1]), |ui| {
                        if !above {
                            self.item(ui, &list[0]);
                        }
                        let value_x = self.column + ui.spacing().item_spacing.x;
                        dialog::at_x(ui, value_x);
                        self.item(ui, &list[1]);
                    });
                    return;
                }
                let dropdowns = list
                    .iter()
                    .filter(|item| {
                        matches!(
                            item,
                            Item::P(Pref {
                                kind: Kind::Choice {
                                    style: Style::Dropdown,
                                    ..
                                },
                                ..
                            })
                        )
                    })
                    .count();
                let outer = std::mem::replace(&mut self.fit_dropdowns, dropdowns > 1);
                // Two labelled fields side by side: the second ones of a
                // group's rows line up too (AE's Grids & Guides).
                let pair = second_label(item).is_some();
                line(ui, list.iter().any(is_tall), |ui| {
                    let column = self.column;
                    let half = ui.available_width() / 2.0;
                    for (i, item) in list.iter().enumerate() {
                        if i == 1 && pair && self.second > 0.0 {
                            dialog::at_x(ui, half);
                            self.column = self.second;
                        }
                        match item {
                            // A word on what is before it.
                            Item::Info(note, "") if i > 0 => {
                                ui.label(RichText::new(tr(note)).color(color::TEXT_DIM));
                            }
                            item => self.item(ui, item),
                        }
                        // Only the row's first label is in the column.
                        self.column = 0.0;
                        if i + 1 < list.len() {
                            ui.add_space(10.0);
                        }
                    }
                    self.column = column;
                });
                self.fit_dropdowns = outer;
            }
            Item::Cols(cols) => {
                ui.columns(cols.len(), |uis| {
                    for (ui, col) in uis.iter_mut().zip(cols.iter()) {
                        self.items(ui, col);
                    }
                });
            }
            Item::Group(title, list) => {
                dialog::enabled_ui(ui, !Item::unsupported(list), |ui| {
                    let left = ui.max_rect().left();
                    let outer = self.column;
                    dialog::group(ui, tr(title), |ui| {
                        self.column = (outer - (ui.max_rect().left() - left)).max(0.0);
                        self.items(ui, list);
                    });
                    self.column = outer;
                });
                ui.add_space(8.0);
            }
            Item::Fold(title, list) => {
                let mut open = self.open_folds.contains(title);
                let shut = !open;
                ui.horizontal(|ui| {
                    let text = ui.label(tr(title));
                    let text = ui.interact(text.rect, text.id.with("open"), egui::Sense::click());
                    widgets::disclosure(ui, &mut open);
                    open ^= text.clicked();
                });
                match (shut, open) {
                    (true, true) => self.open_folds.push(*title),
                    (false, false) => self.open_folds.retain(|open| open != title),
                    _ => {}
                }
                if open == shut && self.details_motion.is_none() {
                    self.details_motion = Some(crate::motion::Fold::from(self.details_height));
                }
                let y = ui.cursor().top();
                if let Some(slide) = &mut self.details_motion {
                    slide.begin(ui, y);
                }
                if open {
                    self.items(ui, list);
                }
                self.details_height = ui.cursor().top() - y;
                if let Some(slide) = &mut self.details_motion {
                    slide.to(self.details_height);
                }
            }
            Item::Button(id, _) if self.left_out.iter().any(|out| out == id) => {}
            Item::Button(id, label) => {
                if *id == "scripting_expressions.expr_save_theme" {
                    if dialog::button(ui, tr(label), 0.0).clicked() {
                        self.save_theme_name = Some(String::new());
                    }
                    return;
                }
                if *id == "scripting_expressions.expr_delete_theme" {
                    let saved = self.draft.selected_expression_theme().is_some();
                    if button_enabled(ui, saved, tr(label)) {
                        self.draft.delete_selected_expression_theme();
                    }
                    return;
                }
                if *id == "startup_repair.reset_all_preferences" {
                    if dialog::button(ui, tr(label), 0.0).clicked() {
                        self.confirm_reset = true;
                    }
                    return;
                }
                if button_enabled(ui, self.handles(id), tr(label)) {
                    self.requests.push((*id).to_owned());
                }
            }
            Item::Info(note, "") => {
                ui.add(egui::Label::new(tr(note)).wrap());
            }
            Item::Info(label, value) => {
                ui.horizontal(|ui| {
                    self.label(ui, tr(label));
                    if *label == "Sample Rate:" && self.page() == "audio" {
                        let rate = if self.audio_rate == 0 {
                            "—".to_owned()
                        } else {
                            format!("{} Hz", self.audio_rate)
                        };
                        ui.label(RichText::new(rate).color(color::TEXT_DIM));
                        return;
                    }
                    let bytes = match *value {
                        "<InstalledRAM> GB" => self.installed_ram,
                        "<InstalledRAM - ReservedRAM> GB" => self.installed_ram.map(|n| {
                            n.saturating_sub(
                                (self.draft.int("memory_cpu.ram_reserved_for_other_apps_gb")
                                    as u64)
                                    << 30,
                            )
                        }),
                        _ => None,
                    };
                    let formatted;
                    let host = self.infos.iter().find(|(p, _)| p == value);
                    let shown: &str = if let Some((_, text)) = host {
                        text
                    } else if let Some(n) = bytes {
                        formatted = format!("{:.1} GB", n as f64 / (1_u64 << 30) as f64);
                        &formatted
                    } else if value.contains('<') {
                        "—"
                    } else {
                        value
                    };
                    if !shown.is_empty() {
                        ui.label(RichText::new(shown).color(color::TEXT_DIM));
                    }
                });
            }
            Item::Table(label @ "Video Device:", columns) => {
                ui.label(tr(label));
                self.video_table(ui, columns);
            }
            Item::Table(label, columns) if self.tables.iter().any(|(l, _)| l == label) => {
                ui.label(tr(label));
                self.table(ui, label, columns);
            }
            Item::Table(label, columns) => {
                ui.label(tr(label));
                egui::Frame::new()
                    .fill(color::FIELD)
                    .inner_margin(4)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 4.0);
                        ui.horizontal(|ui| {
                            for c in *columns {
                                ui.label(RichText::new(tr(c)).color(color::TEXT_DIM));
                                ui.add_space(24.0);
                            }
                        });
                        ui.add_space(40.0);
                    });
            }
            Item::Notes(title) => {
                let notes = self.notes.iter().find(|(of, _)| of == title);
                let notes = notes.map(|(_, notes)| &notes[..]).unwrap_or_default();
                if notes.is_empty() {
                    return;
                }
                ui.label(tr(title));
                for note in notes {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&note.name).color(color::TEXT_STRONG));
                        let path = RichText::new(&note.path).color(color::TEXT_DIM);
                        let shown = ui.add(egui::Label::new(path).truncate());
                        shown.on_hover_text(&note.path);
                    });
                    ui.add(egui::Label::new(&note.text).wrap());
                }
                ui.add_space(8.0);
            }
            Item::Preview("path.pen") => {
                let mut selected = self.pen_index;
                let names: Vec<_> = std::iter::once(tr("BAE's Pen"))
                    .chain(self.pen_choices.iter().map(|(_, name)| tr(name)))
                    .collect();
                line(ui, true, |ui| {
                    self.label(ui, tr("Pen Tool:"));
                    tall(ui, |ui| {
                        widgets::dropdown(ui, "path.pen", &mut selected, &names, CHOICE_W)
                    })
                    .on_hover_text(tr("Choose which tool draws mask and shape paths."));
                });
                self.pen_index = selected;
            }
            Item::Preview("about") => {
                let pressed = self.about.as_mut().and_then(|draw| draw(ui));
                self.requests.extend(pressed.map(str::to_owned));
            }
            Item::Preview("graphics_memory") => {
                memory_bar::row(ui, self.column, &self.memory_bar);
            }
            Item::Preview(_) => expression_preview::show(ui, &self.draft),
            Item::When(w, item) => {
                let on = self.draft.holds(w);
                dialog::enabled_ui(ui, on, |ui| self.item(ui, item));
            }
            Item::Only(os, item) => {
                if os.current() {
                    self.item(ui, item);
                }
            }
        }
    }

    fn video_table(&mut self, ui: &mut Ui, columns: &[&str]) {
        let stream = tr(columns[1]);
        egui::Frame::new()
            .fill(color::FIELD)
            .inner_margin(6)
            .show(ui, |ui| {
                let check = ui.available_width() - dialog::widest(ui, &[stream]).max(88.0);
                dialog::line(ui, 22.0, |ui| {
                    ui.label(RichText::new(tr(columns[0])).color(color::TEXT_DIM));
                    dialog::at_x(ui, check);
                    ui.label(RichText::new(stream).color(color::TEXT_DIM));
                });
                for device in &self.video_devices {
                    let [w, h] = device.size;
                    let mut on = self.draft.video_devices().any(|id| id == device.id);
                    dialog::line(ui, 24.0, |ui| {
                        let name = if device.main {
                            format!("{} · {}", device.name, tr("Main window"))
                        } else {
                            device.name.clone()
                        };
                        ui.allocate_ui(vec2(check - 122.0, 22.0), |ui| {
                            ui.add(egui::Label::new(&name).truncate())
                        })
                        .inner
                        .on_hover_text(name);
                        dialog::at_x(ui, check - 114.0);
                        ui.label(format!("{w} × {h}"));
                        dialog::at_x(ui, check);
                        // Never cover the editor. A saved main screen can still be deselected.
                        dialog::enabled_ui(ui, !device.main || on, |ui| {
                            let label = format!("{stream} · {}", device.name);
                            if widgets::checkbox_named(ui, &mut on, "", &label, 0.0).changed() {
                                self.draft.set_video_device(&device.id, on);
                                self.display_changed = true;
                            }
                        });
                    });
                }
                if self.video_devices.iter().all(|d| d.main) {
                    ui.label(tr("No second display"));
                }
            });
    }

    /// A table with the host's rows; a click chooses one. The first column takes what the
    /// others leave.
    fn table(&mut self, ui: &mut Ui, label: &'static str, columns: &[&str]) {
        const ROW: f32 = 20.0;
        const LINES: f32 = 13.0;
        let font = crate::theme::body();
        let rows = self.tables.iter().find(|(l, _)| *l == label);
        let rows = rows.map(|(_, rows)| rows.clone()).unwrap_or_default();
        let wide = |ui: &Ui, text: &str| {
            let galley = (ui.painter()).layout_no_wrap(text.to_owned(), font.clone(), color::TEXT);
            galley.size().x.ceil()
        };
        let others: Vec<f32> = (1..columns.len())
            .map(|c| {
                let cells = rows.iter().filter_map(|r| r.cells.get(c));
                let widest = cells.fold(0.0_f32, |w, cell| w.max(wide(ui, cell)));
                widest.max(wide(ui, tr(columns[c]))) + 16.0
            })
            .collect();
        egui::Frame::new()
            .fill(color::FIELD)
            .inner_margin(4)
            .show(ui, |ui| {
                let width = ui.available_width() - 4.0;
                let first = (width - others.iter().sum::<f32>()).max(80.0);
                // Each cell's text in its column, cut where that ends.
                let line =
                    |ui: &Ui, rect: egui::Rect, cells: &mut dyn Iterator<Item = &str>, color| {
                        let mut x = rect.left() + 4.0;
                        for (cell, width) in cells.zip(std::iter::once(&first).chain(&others)) {
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                cell.to_owned(),
                                font.clone(),
                                color,
                            );
                            job.wrap = egui::text::TextWrapping::truncate_at_width(width - 12.0);
                            let galley = ui.painter().layout_job(job);
                            let y = rect.center().y - galley.size().y / 2.0;
                            ui.painter().galley(egui::pos2(x, y), galley, color);
                            x += width;
                        }
                    };
                let (head, _) = ui.allocate_exact_size(vec2(width, ROW), egui::Sense::hover());
                line(
                    ui,
                    head,
                    &mut columns.iter().map(|c| tr(c)),
                    color::TEXT_DIM,
                );
                let list = egui::ScrollArea::vertical().id_salt(label);
                list.max_height(ROW * LINES)
                    .min_scrolled_height(ROW * LINES)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, row) in rows.iter().enumerate() {
                            let size = vec2(width, ROW);
                            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
                            let on = self.chosen == Some((label, i));
                            let name = row.cells.join(", ");
                            let kind = egui::WidgetType::SelectableLabel;
                            let resp = resp.labeled_toggle(kind, &name, on);
                            if on || resp.hovered() {
                                let fill = if on { color::HOVER } else { color::PANEL };
                                ui.painter().rect_filled(rect, 0.0, fill);
                            }
                            line(
                                ui,
                                rect,
                                &mut row.cells.iter().map(String::as_str),
                                color::TEXT,
                            );
                            if resp.clicked() {
                                self.chosen = Some((label, i));
                            }
                            if let Some(whole) = row.cells.first() {
                                resp.on_hover_text(whole);
                            }
                        }
                    });
            });
    }

    /// Whether the host runs a button (others are drawn disabled).
    fn handles(&self, id: &str) -> bool {
        if self.row_buttons.contains(&id) {
            let row = self.chosen.and_then(|(label, _)| self.chosen_row(label));
            return row.is_some_and(|row| row.buttons.contains(&id));
        }
        let id = if id.starts_with("choose:") {
            "choose"
        } else {
            id
        };
        self.host_buttons.iter().any(|h| h == id) && !self.greyed_buttons.iter().any(|g| g == id)
    }

    fn pref(&mut self, ui: &mut Ui, p: &'static Pref) {
        if matches!(p.key, bae_prefs::keys::SKIN | bae_prefs::keys::MOTION_SKIN) {
            self.skin_control(ui, p.key);
            return;
        }
        // Color Theme is the Classic skin's (other skins have their own shades).
        let adobe = p.key != bae_prefs::keys::COLOR_THEME
            || self.draft.str(bae_prefs::keys::SKIN) == crate::skin::ADOBE;
        let enabled = !p.unsupported && self.draft.enabled(p) && adobe;
        let row = ui.scope(|ui| {
            dialog::enabled_ui(ui, enabled, |ui| {
                line(ui, tall_kind(&p.kind), |ui| self.control(ui, p));
            });
        });
        if !p.hint.is_empty() {
            row.response.on_hover_text(tr(p.hint));
        }
    }

    fn control(&mut self, ui: &mut Ui, p: &'static Pref) {
        let label = tr(p.label);
        let shown = if p.quiet { "" } else { label };
        let unit = tr(p.unit);
        let draft = &self.draft;
        match p.kind {
            Kind::Bool => {
                // An unsupported setting shows AE's default but retains the saved value.
                let mut v = if p.unsupported {
                    matches!(p.default, bae_prefs::DefaultValue::Bool(true))
                } else {
                    draft.bool(p.key)
                };
                // AE 26 draws Accessibility Color Contrast as a switch.
                let r = if p.key == "appearance.use_accessible_contrast" {
                    widgets::switch(ui, &mut v, label)
                } else {
                    widgets::checkbox(ui, &mut v, label)
                };
                if r.changed() && !p.unsupported {
                    self.set(p.key, v);
                }
            }
            Kind::Int { min, max } => {
                let max = if p.key == bae_prefs::keys::RAM_RESERVED_GB {
                    draft.ram_reserve_max()
                } else {
                    max
                };
                self.label(ui, shown);
                let mut v = draft.float(p.key);
                let digits = if v.fract() == 0. { 0 } else { 2 };
                let r = ui.add(
                    widgets::HotNumber::new(&mut v)
                        .flush_left()
                        .decimals(digits)
                        .range(min as f64..=max as f64)
                        .label(a11y_name(p))
                        .speed(if max - min > 1000 { 10.0 } else { 1.0 }),
                );
                if r.changed() {
                    self.set(p.key, v.round() as i64);
                }
                field_label(ui, unit);
            }
            Kind::Float { min, max, decimals } => {
                self.label(ui, shown);
                let mut v = draft.float(p.key);
                let r = ui.add(
                    widgets::HotNumber::new(&mut v)
                        .flush_left()
                        .range(min..=max)
                        .decimals(decimals as usize)
                        .label(a11y_name(p))
                        .speed(if decimals > 0 { 0.1 } else { 1.0 }),
                );
                if r.changed() {
                    self.set(p.key, v);
                }
                field_label(ui, unit);
            }
            Kind::Slider {
                min,
                max,
                left,
                right,
            } => {
                self.label(ui, shown);
                ui.label(RichText::new(tr(left)).color(color::TEXT_DIM));
                let mut v = draft.float(p.key);
                let (line, _) = ui.allocate_exact_size(vec2(236.0, 18.0), egui::Sense::hover());
                let r = widgets::ae_slider(ui, line, &mut v, min..=max, a11y_name(p));
                if r.on_hover_text(a11y_name(p)).changed() {
                    self.set(p.key, v.round());
                }
                ui.label(RichText::new(tr(right)).color(color::TEXT_DIM));
            }
            Kind::AudioOutput => {
                self.label(ui, shown);
                let device = if self.system_output.is_empty() {
                    "—"
                } else {
                    &self.system_output
                };
                let system = format!("{} - {device}", tr("System Default"));
                let mut choices = vec![("system_default", system.as_str())];
                choices.extend(
                    self.audio_outputs
                        .iter()
                        .map(|(id, name)| (id.as_str(), name.as_str())),
                );
                let available = choices.len();
                let current = draft.str(p.key);
                let mut selected = choices
                    .iter()
                    .position(|(id, _)| *id == current)
                    .unwrap_or_else(|| {
                        choices.push((current, tr("Output device unavailable")));
                        choices.len() - 1
                    });
                let labels: Vec<_> = choices.iter().map(|(_, name)| *name).collect();
                let source = |index| match index {
                    0 => Some(crate::a11y::SYSTEM_OUTPUT),
                    i if i < available => Some(crate::a11y::VERBATIM_VALUE),
                    _ => None, // The unavailable-device fallback is UI text.
                };
                if tall(ui, |ui| {
                    widgets::dropdown_with_source(ui, p.key, &mut selected, &labels, 260.0, source)
                })
                .changed()
                {
                    self.set(p.key, choices[selected].0.to_owned());
                }
            }
            Kind::GraphicsCard => {
                self.label(ui, shown);
                let current = draft.str(p.key);
                let automatic = if current.is_empty()
                    && (!cfg!(target_os = "linux") || !self.graphics_card.is_empty())
                {
                    format!("{} - {}", tr("Automatic"), self.graphics_card)
                } else {
                    tr("Automatic").to_owned()
                };
                let mut names = vec![""];
                names.extend(self.graphics_cards.iter().map(String::as_str));
                // (One that is not in the computer now.)
                if !names.contains(&current) {
                    names.push(current);
                }
                let mut selected = names.iter().position(|n| *n == current).unwrap_or(0);
                let mut labels = names.clone();
                labels[0] = &automatic;
                let response = tall(ui, |ui| {
                    widgets::dropdown_with_source(
                        ui,
                        p.key,
                        &mut selected,
                        &labels,
                        self.choice,
                        |_| Some(crate::a11y::VERBATIM_VALUE),
                    )
                });
                if response.hovered()
                    && crate::form::dropdown_width(ui, &labels[selected..=selected]) > self.choice
                {
                    response.clone().on_hover_text(labels[selected]);
                }
                if response.changed() {
                    self.set(p.key, names[selected].to_owned());
                }
            }
            Kind::Choice { options, style } => {
                let current = draft.str(p.key).to_owned();
                match style {
                    Style::Dropdown if p.key == bae_prefs::keys::LANGUAGE => {
                        self.label(ui, shown);
                        let entries = crate::data::installed();
                        let choices: Vec<_> = options
                            .iter()
                            .map(|o| (o.value, tr(o.label)))
                            .chain(
                                entries
                                    .iter()
                                    .filter(|e| e.kind == "language")
                                    .map(|e| (e.id.as_str(), e.name.as_str())),
                            )
                            .collect();
                        let mut selected = choices
                            .iter()
                            .position(|(id, _)| *id == current)
                            .unwrap_or(0);
                        let names: Vec<_> = choices.iter().map(|(_, label)| *label).collect();
                        let width = crate::form::dropdown_width(ui, &names).clamp(120.0, 300.0);
                        let r = tall(ui, |ui| {
                            widgets::dropdown(ui, p.key, &mut selected, &names, width)
                        });
                        if r.changed() {
                            self.set(p.key, choices[selected].0);
                        }
                    }
                    Style::Dropdown if p.key == bae_prefs::keys::EXPR_THEME => {
                        self.label(ui, shown);
                        let built_in = options.iter().map(|o| tr(o.label));
                        let names: Vec<_> =
                            built_in.chain(draft.saved_expression_themes()).collect();
                        let mut selected = draft
                            .selected_expression_theme()
                            .and_then(|name| names[options.len()..].iter().position(|&n| n == name))
                            .map(|i| i + options.len())
                            .or_else(|| options.iter().position(|o| o.value == current))
                            .unwrap_or(0);
                        let r = tall(ui, |ui| {
                            widgets::dropdown(ui, p.key, &mut selected, &names, 220.0)
                        });
                        if r.changed() {
                            if let Some(o) = options.get(selected) {
                                self.set(p.key, o.value);
                            } else {
                                let name = names[selected].to_owned();
                                self.draft.select_expression_theme(&name);
                            }
                        }
                    }
                    Style::Dropdown if p.key == bae_prefs::keys::PERFORMANCE_LEVEL => {
                        self.label(ui, shown);
                        let name = |key: &str| {
                            let option = options.iter().find(|option| option.value == key);
                            option.map_or("", |option| tr(option.label))
                        };
                        let automatic = match self.levels {
                            Some(levels) => format!(
                                "{} ({})",
                                name("auto"),
                                tr("now: {level}").replace("{level}", name(levels.automatic))
                            ),
                            None => name("auto").to_owned(),
                        };
                        // Preserve the actual level even when a wide desktop font leaves
                        // little room between the aligned labels and the preview note.
                        #[cfg(target_os = "linux")]
                        let automatic = match self.levels {
                            Some(levels)
                                if crate::form::dropdown_width(ui, &[&automatic]) > self.choice =>
                            {
                                format!("{} ({})", name("auto"), name(levels.automatic))
                            }
                            _ => automatic,
                        };
                        // (Custom is what it becomes, not what one chooses.)
                        let shown: Vec<_> = (options.iter())
                            .filter(|option| option.value != "custom" || current == "custom")
                            .collect();
                        let names: Vec<_> = (shown.iter())
                            .map(|option| match option.value {
                                "auto" => automatic.as_str(),
                                _ => tr(option.label),
                            })
                            .collect();
                        let selected = shown.iter().position(|option| option.value == current);
                        let mut selected = selected.unwrap_or(0);
                        let r = tall(ui, |ui| {
                            widgets::dropdown(ui, p.key, &mut selected, &names, self.choice)
                        });
                        #[cfg(target_os = "linux")]
                        if r.hovered()
                            && crate::form::dropdown_width(ui, &names[selected..=selected])
                                > self.choice
                        {
                            r.clone().on_hover_text(names[selected]);
                        }
                        if r.changed() {
                            self.set(p.key, shown[selected].value);
                        }
                    }
                    Style::Dropdown => {
                        self.label(ui, shown);
                        if matches!(p.key, "audio.audio_map_left" | "audio.audio_map_right") {
                            let device = if self.audio_device.is_empty() {
                                "—"
                            } else {
                                &self.audio_device
                            };
                            let mut selected =
                                options.iter().position(|o| o.value == current).unwrap_or(0);
                            let names = if self.audio_channels == 0 {
                                vec!["—".to_owned()]
                            } else {
                                (1..=self.audio_channels.clamp(1, 2))
                                    .map(|n| format!("{device} {n}"))
                                    .collect()
                            };
                            selected = selected.min(names.len() - 1);
                            let labels: Vec<_> = names.iter().map(String::as_str).collect();
                            dialog::enabled_ui(ui, self.audio_channels > 0, |ui| {
                                let r = tall(ui, |ui| {
                                    widgets::dropdown_with_source(
                                        ui,
                                        p.key,
                                        &mut selected,
                                        &labels,
                                        260.0,
                                        |_| Some(crate::a11y::VERBATIM_VALUE),
                                    )
                                });
                                if r.changed() {
                                    self.set(p.key, options[selected].value);
                                }
                            });
                            return;
                        }
                        let names: Vec<&str> = options.iter().map(|o| tr(o.label)).collect();
                        let mut i = options.iter().position(|o| o.value == current).unwrap_or(0);
                        // As wide as its longest choice (AE), not less than a
                        // short one unless several share the row.
                        let fit = crate::form::dropdown_width(ui, &names);
                        let width = if self.page() == "memory_cpu" {
                            self.choice
                        } else if self.fit_dropdowns {
                            fit
                        } else {
                            fit.clamp(120.0, 300.0)
                        };
                        let response =
                            tall(ui, |ui| widgets::dropdown(ui, p.key, &mut i, &names, width));
                        if p.key == "audio.audio_latency_ms"
                            && let Some(ms) = self.audio_buffer_ms
                        {
                            response.clone().on_hover_text(format!(
                                "{}: {ms:.1} ms",
                                tr("Current device buffer")
                            ));
                        }
                        if response.changed() {
                            self.set(p.key, options[i].value);
                        }
                    }
                    Style::Radio => {
                        ui.vertical(|ui| {
                            // The buttons are 24 pt apart (AE).
                            ui.spacing_mut().interact_size.y = 18.0;
                            field_label(ui, shown);
                            for o in options {
                                if crate::widgets::radio(ui, current == o.value, tr(o.label))
                                    .clicked()
                                {
                                    self.set(p.key, o.value);
                                }
                            }
                        });
                    }
                    Style::Theme => {
                        ui.vertical(|ui| {
                            field_label(ui, shown);
                            ui.horizontal(|ui| {
                                for o in options {
                                    if theme_card(ui, o.value, tr(o.label), current == o.value) {
                                        self.set(p.key, o.value);
                                    }
                                }
                            });
                        });
                    }
                }
            }
            Kind::Label => {
                self.label(ui, shown);
                let index = draft.int(p.key).clamp(0, 16) as usize;
                swatch(ui, crate::theme::label_color(index));
                let names: Vec<String> = (0..17).map(|i| label_name(draft, i)).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut i = index;
                let r = tall(ui, |ui| {
                    widgets::label_dropdown(ui, p.key, &mut i, &names, 120.0)
                });
                if r.changed() {
                    self.set(p.key, i as i64);
                }
            }
            Kind::Color => {
                self.label(ui, shown);
                let rgb = draft.color(p.key);
                let mut rgba = [rgb[0], rgb[1], rgb[2], 255].map(|v| f64::from(v) / 255.0);
                let id = ui.id().with(p.key);
                let size = vec2(38.0, 20.0);
                let name = a11y_name(p);
                let edit = color_picker::color_button(ui, id, &mut rgba, size, name, name);
                match edit {
                    ColorEdit::Live(c) | ColorEdit::Commit(c) => {
                        let before = draft.str(p.key).to_owned();
                        if matches!(edit, ColorEdit::Commit(_)) {
                            self.color_before = None;
                        } else if self.color_before.is_none() {
                            self.color_before = Some((p.key, before));
                        }
                        let rgb = [c[0], c[1], c[2]].map(|v| (v * 255.0).round() as u8);
                        self.set(p.key, bae_prefs::format_color(rgb));
                    }
                    ColorEdit::Cancel => {
                        if let Some((key, before)) = self.color_before.take() {
                            self.set(key, before);
                        }
                    }
                    ColorEdit::None => {}
                }
            }
            Kind::Text => {
                self.label(ui, shown);
                let mut s = draft.str(p.key).to_owned();
                if p.key.starts_with("labels.label_name_") {
                    s = label_name(draft, label_index(p.key));
                } else if let bae_prefs::DefaultValue::Str(d) = p.default
                    && s == d
                {
                    // An unchanged default name shows in the UI language
                    // ("Solids" → "纯色"), as BAE names the folder (#206).
                    s = tr(d).to_owned();
                }
                // The hint repeats the label in an empty field. Keep it legible
                // without resizing the editor when the user types.
                let width = self
                    .column
                    .max(144.0)
                    .min((ui.available_width() - 16.0).max(0.0));
                let r = ui.add(dialog::text_edit(&mut s, width).hint_text(a11y_name(p)));
                dialog::select_on_entry(&r, &s);
                if r.changed() {
                    self.set(p.key, s);
                }
            }
            Kind::Timecode => {
                self.label(ui, shown);
                // Edited as text; a well-formed timecode is stored when typed.
                let id = ui.id().with(p.key);
                let mut s = ui
                    .data(|d| d.get_temp::<String>(id))
                    .unwrap_or_else(|| draft.str(p.key).to_owned());
                let r = ui.add(dialog::text_edit(&mut s, 80.0));
                dialog::select_on_entry(&r, &s);
                if r.changed() && parse_timecode(&s).is_some() {
                    self.set(p.key, s.clone());
                }
                if r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, s));
                } else {
                    ui.data_mut(|d| d.remove::<String>(id));
                }
            }
            Kind::Path => {
                let value = draft.str(p.key);
                let resolved;
                let path = if p.key == "disk.disk_cache_folder"
                    && let Some(root) = &self.cache_root
                {
                    resolved = draft.preview_cache_dir(root);
                    resolved.to_string_lossy()
                } else if value.is_empty()
                    && matches!(
                        p.key,
                        "disk.media_cache_folder" | "disk.media_cache_database_folder"
                    )
                    && let Some(root) = &self.cache_root
                {
                    root.to_string_lossy()
                } else {
                    std::borrow::Cow::Borrowed(if value.is_empty() { "—" } else { value })
                };
                let response = ui
                    .label(RichText::new(path.as_ref()).color(color::TEXT_DIM))
                    .on_hover_text(label);
                crate::a11y::value_source(&response, crate::a11y::VERBATIM_VALUE);
            }
        }
    }
}

fn visual_setting(key: &str) -> bool {
    key.starts_with("video.")
        || key.starts_with("grids_guides.")
        || key.starts_with("appearance.")
        || key.starts_with("labels.")
        || key.starts_with("scripting_expressions.expr_")
}

/// A checkbox can itself label a number, as in Segment Output.
fn checkbox_label(item: &'static Item) -> Option<&'static str> {
    match item {
        Item::Row([Item::P(check), Item::P(value)]) if check.kind == Kind::Bool && value.quiet => {
            Some(tr(check.label))
        }
        _ => None,
    }
}

/// The label `item` puts in its group's label column.
fn column_label(item: &'static Item) -> Option<&'static str> {
    let label = match item {
        Item::P(p) if p.quiet => return None,
        Item::P(p) => match p.kind {
            Kind::Bool
            | Kind::Path
            | Kind::Choice {
                style: Style::Radio | Style::Theme,
                ..
            } => return None,
            _ => p.label,
        },
        Item::Preview("path.pen") => "Pen Tool:",
        Item::Preview("graphics_memory") => "GPU Memory:",
        Item::Info(_, "") => return None,
        Item::Info(label, _) => label,
        Item::Row(list) => return column_label(list.first()?),
        Item::When(_, item) => return column_label(item),
        Item::Only(os, item) if os.current() => return column_label(item),
        _ => return None,
    };
    (!label.is_empty()).then(|| tr(label))
}

/// The second label of a row of two labelled fields.
fn second_label(item: &'static Item) -> Option<&'static str> {
    match item {
        Item::Row([first, second]) => column_label(first).and(column_label(second)),
        Item::When(_, item) => second_label(item),
        Item::Only(os, item) if os.current() => second_label(item),
        _ => None,
    }
}

/// Whether the control is as tall as a dropdown.
fn tall_kind(kind: &Kind) -> bool {
    match kind {
        Kind::AudioOutput
        | Kind::GraphicsCard
        | Kind::Label
        | Kind::Color
        | Kind::Text
        | Kind::Timecode
        | Kind::Choice {
            style: Style::Dropdown,
            ..
        } => true,
        Kind::Choice { .. }
        | Kind::Bool
        | Kind::Int { .. }
        | Kind::Float { .. }
        | Kind::Slider { .. }
        | Kind::Path => false,
    }
}

fn is_tall(item: &'static Item) -> bool {
    match item {
        Item::P(p) => tall_kind(&p.kind),
        Item::Button(..) => true,
        Item::When(_, item) | Item::Only(_, item) => is_tall(item),
        _ => false,
    }
}

/// A row of controls, their middles on one line.
fn line(ui: &mut Ui, high: bool, add: impl FnOnce(&mut Ui)) {
    if high {
        tall(ui, |ui| ui.horizontal(add));
    } else {
        ui.horizontal(add);
    }
}

/// `add` with controls as tall as a dialog's (24 pt; the check boxes' rows
/// are lower).
fn tall<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let before = ui.spacing().interact_size.y;
    ui.spacing_mut().interact_size.y = dialog::CONTROL_H;
    let out = add(ui);
    ui.spacing_mut().interact_size.y = before;
    out
}

/// Whether the button was clicked, greyed unless `enabled`.
fn button_enabled(ui: &mut Ui, enabled: bool, label: &str) -> bool {
    dialog::enabled_ui(ui, enabled, |ui| dialog::button(ui, label, 0.0)).clicked()
}

fn field_label(ui: &mut Ui, label: &str) {
    if !label.is_empty() {
        ui.label(label);
    }
}

fn swatch(ui: &mut Ui, c: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 12.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 1.0, c);
}

/// A Color Theme card: a small picture of the theme above its name.
fn theme_card(ui: &mut Ui, id: &str, name: &str, selected: bool) -> bool {
    // The general "Light" translation names a light layer, not a brightness.
    let name = match (id, crate::i18n::lang()) {
        ("light", crate::Lang::Zh) => "浅色",
        _ => name,
    };
    let (bg, fg) = match id {
        "light" => (Color32::from_gray(0xe1), Color32::from_gray(0x50)),
        "dark" => (Color32::from_gray(0x32), Color32::from_gray(0xb8)),
        _ => (Color32::from_gray(0x1d), Color32::from_gray(0xb1)),
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 72.0), egui::Sense::click());
    let resp = resp.labeled_toggle(egui::WidgetType::RadioButton, name, selected);
    let p = ui.painter();
    let pic = egui::Rect::from_min_size(rect.min, vec2(rect.width(), 52.0));
    // The theme's own grays, whatever skin draws the dialog.
    crate::theme::paint_true_color(p, pic.shrink(1.0), bg);
    for (y, w) in [(10.0, 48.0), (20.0, 64.0)] {
        let bar = egui::Rect::from_min_size(pic.min + vec2(8.0, y), vec2(w, 4.0));
        crate::theme::paint_true_color(p, bar, fg);
    }
    let stroke = if selected {
        egui::Stroke::new(2.0, color::ACCENT)
    } else {
        egui::Stroke::new(1.0, color::DIVIDER)
    };
    p.rect_stroke(pic, 3.0, stroke, egui::StrokeKind::Inside);
    p.text(
        egui::pos2(rect.center().x, rect.bottom() - 8.0),
        egui::Align2::CENTER_CENTER,
        name,
        crate::theme::body(),
        color::TEXT,
    );
    resp.clicked()
}

/// Accessible name of a field: its label, or the key for unlabeled ones.
fn a11y_name(p: &Pref) -> &'static str {
    if p.label.is_empty() {
        p.key
    } else {
        tr(p.label)
    }
}

fn label_index(key: &str) -> usize {
    key.rsplit('_')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// A label's name as shown: the user's name, or the translated default.
pub fn label_name(p: &Preferences, i: usize) -> String {
    let name = p.label_name(i);
    if i == 0 || name.is_empty() || name == schema::LABEL_NAMES[i] {
        tr(schema::LABEL_NAMES[i]).to_owned()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests;
