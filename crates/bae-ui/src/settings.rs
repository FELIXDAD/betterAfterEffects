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
mod skins;

pub use skins::{EXPORT_SKIN, IMPORT_SKIN};

use bae_prefs::schema::{self, Item, Kind, PAGES, Pref, Style};
use bae_prefs::{Preferences, parse_timecode};
use egui::{Color32, Key, RichText, Ui, vec2};
use serde_json::Value;

use crate::a11y::Accessible as _;
use crate::theme::color;
use crate::widgets;

/// Action id that opens the dialog; parameter `{"page": "<page id>"}`.
pub const ACTION: &str = "app.settings";

/// Dialog size in points: AE 26's window at 96 DPI (948 × 801 px).
pub const SIZE: egui::Vec2 = vec2(948.0, 801.0);
/// Page list width and row height (R1: 210 px, 24 px rows).
const LIST_W: f32 = 210.0;
const LIST_ROW: f32 = 24.0;
/// Content column (593 px) and button column (60 × 24 px buttons, 8 px apart).
const CONTENT_W: f32 = 593.0;
const BUTTON: egui::Vec2 = vec2(60.0, 24.0);
const BUTTON_GAP: f32 = 8.0;

/// Several AE 26 group titles stay in English in the Chinese Preferences dialog.
fn tr(en: &str) -> &str {
    if crate::i18n::lang() == crate::Lang::En {
        return en;
    }
    if let Some(text) = bae_prefs::i18n::zh(en) {
        return text;
    }
    if bae_prefs::pages::SAME_IN_ZH.binary_search(&en).is_ok() {
        return en;
    }
    crate::i18n::tr(en)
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
    crate::i18n::register(&[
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
/// for it (the Adobe skin: as measured on screen in AE, `theme::LABELS`); a
/// changed one is drawn as chosen.
pub fn apply(prefs: &Preferences) {
    use bae_prefs::keys;
    crate::theme::set_skin(crate::skin::selected(prefs));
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

    /// Draws the safe margins (Title/Action Safe) in `stroke`.
    pub fn paint_safe(&self, painter: &egui::Painter, comp: egui::Rect, stroke: egui::Stroke) {
        let ([action, title], cc) = self.safe_rects(comp);
        for r in [action, title] {
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
        }
        // Center-cut: short vertical marks inside the title-safe band.
        for (xs, band) in cc.iter().zip([action, title]) {
            for x in xs {
                painter.line_segment(
                    [
                        egui::pos2(*x, band.top()),
                        egui::pos2(*x, band.top() + 12.0),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        egui::pos2(*x, band.bottom() - 12.0),
                        egui::pos2(*x, band.bottom()),
                    ],
                    stroke,
                );
            }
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

/// The Preferences window.
#[derive(Default)]
pub struct SettingsDialog {
    installed_ram: Option<u64>,
    /// The GPU memory budget the system gives BAE and the card's own memory
    /// (Memory & CPU ▸ GPU Memory).
    gpu_memory: Option<(u64, u64)>,
    cache_root: Option<std::path::PathBuf>,
    open: bool,
    confirm_reset: bool,
    save_theme_name: Option<String>,
    display_changed: bool,
    page: usize,
    draft: Preferences,
    requests: Vec<Request>,
    audio_device: String,
    system_output: String,
    audio_outputs: std::sync::Arc<[(String, String)]>,
    audio_channels: u16,
    audio_rate: u32,
    audio_buffer_ms: Option<f64>,
    /// Buttons the host implements (others are drawn disabled); `choose` stands
    /// for every Choose… button.
    host_buttons: Vec<String>,
    /// Host buttons the host greys for now ([`Self::set_button_enabled`]).
    greyed_buttons: Vec<String>,
    /// Values the host fills in for `<…>` placeholders ([`Self::set_info`]).
    infos: Vec<(String, String)>,
    /// The UI language when the window opened and the Language value shown: a
    /// new choice switches the UI at once, Cancel switches it back.
    lang_at_open: Option<(crate::i18n::Lang, String)>,
    /// Inside a line of several dropdowns: each fits its options instead of
    /// the usual 220 pt, so the line stays inside its box.
    fit_dropdowns: bool,
    /// A custom skin's color being picked: the skin before, for Cancel.
    skin_edit: Option<skins::SkinEdit>,
}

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

    /// Buttons the host handles from [`Self::take_requests`]; every other button
    /// is drawn disabled.
    pub fn with_host_buttons(mut self, ids: &[&str]) -> Self {
        self.host_buttons = ids.iter().map(|s| (*s).to_owned()).collect();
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

    pub fn with_cache_root(mut self, root: Option<std::path::PathBuf>) -> Self {
        self.cache_root = root;
        self
    }

    pub fn with_installed_ram(mut self, bytes: Option<u64>) -> Self {
        self.installed_ram = bytes;
        self
    }

    /// The GPU memory budget the system gives BAE and the graphics card's
    /// own memory, in bytes (known once the GPU is in use; set before
    /// [`Self::open`]).
    pub fn set_gpu_memory(&mut self, budget_and_total: Option<(u64, u64)>) {
        self.gpu_memory = budget_and_total;
    }

    /// Opens on `page` (an id like `grids_guides`; unknown or `None`: the first
    /// page, Startup & Repair) with a copy of `current`.
    pub fn open(&mut self, page: Option<&str>, current: &Preferences) {
        self.page = page
            .and_then(|id| PAGES.iter().position(|p| p.id == id))
            .unwrap_or(0);
        self.draft = current.clone();
        if let Some(total) = self.installed_ram {
            self.draft.set_installed_ram(total);
        }
        self.open = true;
        self.confirm_reset = false;
        self.save_theme_name = None;
        self.display_changed = false;
        self.skin_edit = None;
        self.lang_at_open = Some((
            crate::i18n::lang(),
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

    /// The edited, not yet stored values.
    pub fn draft(&self) -> &Preferences {
        &self.draft
    }

    /// Sets a draft value (host answers to Choose…, tests).
    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        if self.draft.set(key, value) {
            self.display_changed |= visual_setting(key);
            if key == "disk.disk_cache_folder" {
                self.request_disk_measurement();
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
        std::mem::take(&mut self.display_changed).then_some(&self.draft)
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
        let mut outcome = Outcome::None;
        // Clicks outside the window do nothing (modal), without dimming the app.
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::new("bae-settings-blocker"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_response(screen.size(), egui::Sense::click_and_drag());
            });
        let mut window_open = true;
        // Enter is OK even on a focused button or menu (AE); Space clicks it.
        let enter = crate::dialog::take_enter(ctx);
        egui::Window::new(tr(title()))
            .id(egui::Id::new("bae-settings"))
            .order(egui::Order::Foreground)
            .open(&mut window_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(SIZE)
            .default_pos(screen.center() - SIZE / 2.0)
            .show(ctx, |ui| outcome = self.contents(ui));
        if let Some(name) = &mut self.save_theme_name {
            let mut closed = false;
            egui::Modal::new(egui::Id::new("save-expression-theme")).show(ctx, |ui| {
                ui.heading(tr("Save Theme"));
                let label = ui.label(tr("Theme name"));
                let input = ui.text_edit_singleline(name).labelled_by(label.id);
                if !input.has_focus() && ui.ctx().memory(|m| m.focused().is_none()) {
                    input.request_focus();
                }
                ui.horizontal(|ui| {
                    let available = self.draft.can_save_expression_theme(name);
                    if ui
                        .add_enabled(available, egui::Button::new(tr("Save")))
                        .clicked()
                        || available && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        self.draft.save_expression_theme(name);
                        closed = true;
                    }
                    if ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                    {
                        closed = true;
                    }
                });
            });
            if closed {
                self.save_theme_name = None;
            }
            return Outcome::None;
        }
        if self.confirm_reset {
            egui::Modal::new(egui::Id::new("reset-all-preferences")).show(ctx, |ui| {
                ui.label(tr("Reset All Preferences to Default..."));
                ui.horizontal(|ui| {
                    if ui.button(tr("OK")).clicked() || enter {
                        self.draft = self.draft.factory_defaults();
                        self.request_disk_measurement();
                        self.display_changed = true;
                        self.confirm_reset = false;
                    }
                    if ui.button(tr("Cancel")).clicked()
                        || ctx.input(|i| i.key_pressed(Key::Escape))
                    {
                        self.confirm_reset = false;
                    }
                });
            });
            self.preview_language(false);
            return Outcome::None;
        }
        let typing = ctx.egui_wants_keyboard_input();
        if !window_open || (!typing && ctx.input(|i| i.key_pressed(Key::Escape))) {
            outcome = Outcome::Cancel;
        } else if enter || (!typing && ctx.input(|i| i.key_pressed(Key::Enter))) {
            outcome = Outcome::Ok(self.draft.clone());
        }
        self.preview_language(outcome == Outcome::Cancel);
        if outcome != Outcome::None {
            self.open = false;
        }
        outcome
    }

    /// Shows the UI in the Language chosen in the draft right away (no restart);
    /// `cancel` goes back to the language the window opened with.
    fn preview_language(&mut self, cancel: bool) {
        use crate::i18n;
        let Some((before, shown)) = &mut self.lang_at_open else {
            return;
        };
        let value = self.draft.str(bae_prefs::keys::LANGUAGE);
        if cancel {
            i18n::set_lang(*before);
        } else if value != shown.as_str() {
            *shown = value.to_owned();
            i18n::set_lang(i18n::lang_for_setting(value));
        }
    }

    /// Page list | current page | OK, Cancel, Previous, Next at the top right.
    fn contents(&mut self, ui: &mut Ui) -> Outcome {
        let mut outcome = Outcome::None;
        let body_h = SIZE.y - 24.0;
        ui.horizontal_top(|ui| {
            egui::Frame::new()
                .fill(color::FIELD)
                .inner_margin(2)
                .show(ui, |ui| {
                    ui.set_width(LIST_W);
                    ui.set_height(body_h);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.vertical(|ui| self.page_list(ui));
                });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(CONTENT_W);
                ui.set_height(body_h);
                egui::ScrollArea::vertical()
                    .id_salt(PAGES[self.page].id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.items(ui, PAGES[self.page].items));
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = BUTTON_GAP;
                let button = |text: &str| egui::Button::new(tr(text)).min_size(BUTTON);
                if ui.add(button("OK")).clicked() {
                    outcome = Outcome::Ok(self.draft.clone());
                }
                if ui.add(button("Cancel")).clicked() {
                    outcome = Outcome::Cancel;
                }
                // Previous / Next wrap around and are never disabled (AE 26).
                let n = PAGES.len();
                if ui.add(button("Previous")).clicked() {
                    self.page = (self.page + n - 1) % n;
                }
                if ui.add(button("Next")).clicked() {
                    self.page = (self.page + 1) % n;
                }
            });
        });
        outcome
    }

    fn page_list(&mut self, ui: &mut Ui) {
        for (i, page) in PAGES.iter().enumerate() {
            let selected = i == self.page;
            let text = RichText::new(tr(page.title)).color(if selected {
                color::TEXT_STRONG
            } else {
                color::TEXT
            });
            let button = egui::Button::selectable(selected, text).frame_when_inactive(false);
            if ui.add_sized(vec2(LIST_W, LIST_ROW), button).clicked() {
                self.page = i;
            }
        }
    }

    fn items(&mut self, ui: &mut Ui, items: &'static [Item]) {
        for item in items {
            self.item(ui, item);
        }
    }

    fn item(&mut self, ui: &mut Ui, item: &'static Item) {
        match item {
            Item::P(p) => self.pref(ui, p),
            Item::Row(list) => {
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
                ui.horizontal(|ui| {
                    for item in *list {
                        self.item(ui, item);
                        ui.add_space(10.0);
                    }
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
                ui.add_space(4.0);
                ui.add_enabled_ui(!Item::unsupported(list), |ui| {
                    ui.label(RichText::new(tr(title)).color(color::TEXT_STRONG));
                    egui::Frame::new()
                        .stroke(egui::Stroke::new(1.0, color::DIVIDER))
                        .corner_radius(3)
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width() - 4.0);
                            self.items(ui, list);
                        });
                });
                ui.add_space(4.0);
            }
            Item::Button(id, label) => {
                if *id == "scripting_expressions.expr_save_theme" {
                    if ui.button(tr(label)).clicked() {
                        self.save_theme_name = Some(String::new());
                    }
                    return;
                }
                if *id == "scripting_expressions.expr_delete_theme" {
                    if ui
                        .add_enabled(
                            self.draft.selected_expression_theme().is_some(),
                            egui::Button::new(tr(label)),
                        )
                        .clicked()
                    {
                        self.draft.delete_selected_expression_theme();
                    }
                    return;
                }
                if *id == "startup_repair.reset_all_preferences" {
                    if ui.button(tr(label)).clicked() {
                        self.confirm_reset = true;
                    }
                    return;
                }
                if ui
                    .add_enabled(self.handles(id), egui::Button::new(tr(label)))
                    .clicked()
                {
                    self.requests.push((*id).to_owned());
                }
            }
            Item::Info(label, value) => {
                ui.horizontal(|ui| {
                    if !label.is_empty() {
                        ui.label(tr(label));
                    }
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
                        "<GpuMemoryForBAE> GB" => self.gpu_memory.map(|(budget, _)| {
                            budget / 100
                                * self.draft.int("memory_cpu.max_gpu_memory_percent").max(0) as u64
                        }),
                        "<GpuMemoryTotal> GB" => self.gpu_memory.map(|(_, total)| total),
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
            Item::Preview(_) => expression_preview::show(ui, &self.draft),
            Item::When(w, item) => {
                let on = self.draft.holds(w);
                ui.add_enabled_ui(on, |ui| self.item(ui, item));
            }
            Item::Only(os, item) => {
                if os.current() {
                    self.item(ui, item);
                }
            }
        }
    }

    /// Whether the host runs a button (others are drawn disabled).
    fn handles(&self, id: &str) -> bool {
        let id = if id.starts_with("choose:") {
            "choose"
        } else {
            id
        };
        self.host_buttons.iter().any(|h| h == id) && !self.greyed_buttons.iter().any(|g| g == id)
    }

    fn pref(&mut self, ui: &mut Ui, p: &'static Pref) {
        if p.key == bae_prefs::keys::SKIN {
            self.skin_control(ui);
            return;
        }
        // Color Theme is the Adobe skin's (other skins have their own shades).
        let adobe = p.key != bae_prefs::keys::COLOR_THEME
            || self.draft.str(bae_prefs::keys::SKIN) == crate::skin::ADOBE;
        let enabled = !p.unsupported && self.draft.enabled(p) && adobe;
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                if p.indent {
                    ui.add_space(18.0);
                }
                self.control(ui, p)
            });
        });
    }

    fn control(&mut self, ui: &mut Ui, p: &'static Pref) {
        let label = tr(p.label);
        let shown = if p.quiet { "" } else { label };
        let unit = tr(p.unit);
        let draft = &self.draft;
        match p.kind {
            Kind::Bool => {
                // A setting BAE does not support shows AE's default (greyed;
                // Mercury Transmit: off), whatever a preferences file saved for
                // it; the saved value stays.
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
                field_label(ui, shown);
                let mut v = draft.int(p.key) as f64;
                let r = ui.add(
                    widgets::HotNumber::new(&mut v)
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
                field_label(ui, shown);
                let mut v = draft.float(p.key);
                let r = ui.add(
                    widgets::HotNumber::new(&mut v)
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
                field_label(ui, shown);
                ui.label(RichText::new(tr(left)).color(color::TEXT_DIM));
                let mut v = draft.float(p.key);
                let r = ui.add(
                    egui::Slider::new(&mut v, min..=max)
                        .step_by(1.0)
                        .show_value(false),
                );
                if r.on_hover_text(a11y_name(p)).changed() {
                    self.set(p.key, v);
                }
                ui.label(RichText::new(tr(right)).color(color::TEXT_DIM));
            }
            Kind::AudioOutput => {
                field_label(ui, shown);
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
                if widgets::dropdown_with_source(ui, p.key, &mut selected, &labels, 220.0, source)
                    .changed()
                {
                    self.set(p.key, choices[selected].0.to_owned());
                }
            }
            Kind::Choice { options, style } => {
                let current = draft.str(p.key).to_owned();
                match style {
                    Style::Dropdown if p.key == bae_prefs::keys::EXPR_THEME => {
                        field_label(ui, shown);
                        let built_in = options.iter().map(|o| tr(o.label));
                        let names: Vec<_> =
                            built_in.chain(draft.saved_expression_themes()).collect();
                        let mut selected = draft
                            .selected_expression_theme()
                            .and_then(|name| names[options.len()..].iter().position(|&n| n == name))
                            .map(|i| i + options.len())
                            .or_else(|| options.iter().position(|o| o.value == current))
                            .unwrap_or(0);
                        if widgets::dropdown(ui, p.key, &mut selected, &names, 220.0).changed() {
                            if let Some(o) = options.get(selected) {
                                self.set(p.key, o.value);
                            } else {
                                let name = names[selected].to_owned();
                                self.draft.select_expression_theme(&name);
                            }
                        }
                    }
                    Style::Dropdown => {
                        field_label(ui, shown);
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
                            ui.add_enabled_ui(self.audio_channels > 0, |ui| {
                                if widgets::dropdown_with_source(
                                    ui,
                                    p.key,
                                    &mut selected,
                                    &labels,
                                    220.0,
                                    |_| Some(crate::a11y::VERBATIM_VALUE),
                                )
                                .changed()
                                {
                                    self.set(p.key, options[selected].value);
                                }
                            });
                            return;
                        }
                        let names: Vec<&str> = options.iter().map(|o| tr(o.label)).collect();
                        let mut i = options.iter().position(|o| o.value == current).unwrap_or(0);
                        let width = if self.fit_dropdowns {
                            widgets::dropdown_fit_width(ui, &names)
                        } else {
                            220.0
                        };
                        let response = widgets::dropdown(ui, p.key, &mut i, &names, width);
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
                field_label(ui, shown);
                let index = draft.int(p.key).clamp(0, 16) as usize;
                swatch(ui, crate::theme::label_color(index));
                let names: Vec<String> = (0..17).map(|i| label_name(draft, i)).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut i = index;
                if widgets::dropdown(ui, p.key, &mut i, &names, 140.0).changed() {
                    self.set(p.key, i as i64);
                }
            }
            Kind::Color => {
                field_label(ui, shown);
                let mut rgb = draft.color(p.key);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.set(p.key, bae_prefs::format_color(rgb));
                }
            }
            Kind::Text => {
                field_label(ui, shown);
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
                let r = ui.add(
                    egui::TextEdit::singleline(&mut s)
                        .desired_width(160.0)
                        .hint_text(a11y_name(p)),
                );
                if r.changed() {
                    self.set(p.key, s);
                }
            }
            Kind::Timecode => {
                field_label(ui, shown);
                // Edited as text; a well-formed timecode is stored when typed.
                let id = ui.id().with(p.key);
                let mut s = ui
                    .data(|d| d.get_temp::<String>(id))
                    .unwrap_or_else(|| draft.str(p.key).to_owned());
                let r = ui.add(egui::TextEdit::singleline(&mut s).desired_width(90.0));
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
    key.starts_with("grids_guides.")
        || key.starts_with("appearance.")
        || key.starts_with("labels.")
        || key.starts_with("scripting_expressions.expr_")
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
