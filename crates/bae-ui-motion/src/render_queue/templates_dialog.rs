//! Edit ▸ Templates ▸ Render Settings… / Output Module… (and a Render Queue
//! item's Make Template…): AE 26's template dialogs. Defaults: the template
//! each use starts from (Composition ▸ Add to Render Queue, Save Frame As,
//! Create Proxy …). Settings: the template shown — Settings Name renames it
//! (a name in use keeps the old one), its arrow shows another — New… (an
//! "Untitled N" copy, then its settings), Edit…, Duplicate ("Best Settings
//! 1", "Untitled 3" after "Untitled 2"), Delete (not a default's), and a
//! summary of its settings. Save All… / Load… write and read BAE's template
//! files. Nothing is kept until OK.

use super::templates::{self, Entry, Kind, Library, Store, Value, roles};
use super::*;
use crate::dialogs::{OutputModule, RenderSettings, RenderSpan};
use bae_ui::dialog::{self, Alert, AlertKind, Choice, GroupTitle, Outcome};
use bae_ui::{ActionHandler, ActionInfo, Invocation, theme};
use egui::{Align2, Id, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Edit ▸ Templates ▸ Render Settings… / Output Module….
pub(crate) const RENDER_SETTINGS: &str = "motion.edit.templates_render_settings";
pub(crate) const OUTPUT_MODULE: &str = "motion.edit.templates_output_module";
/// Save All… / Load… (`{"save": bool}`), run after the frame: file panels
/// block.
const FILE: &str = "motion.render_queue.templates_file";

/// The Defaults' dropdowns and the Settings Name box are 250 pt wide.
const FIELD_W: f32 = 250.0;
/// Settings Name's text part (its arrow takes the rest).
const NAME_W: f32 = 227.0;
/// The summary under the buttons.
const SUMMARY_H: f32 = 150.0;
const WELL: egui::Color32 = egui::Color32::from_rgb(0x0e, 0x0e, 0x0e);
const WELL_BORDER: egui::Color32 = egui::Color32::from_rgb(0x30, 0x30, 0x30);
const FOCUS_RING: egui::Color32 = egui::Color32::from_rgb(0x37, 0x8e, 0xf0);

/// Where AE 26 puts things (Render Settings Templates 760 × 574 pt, Output
/// Module Templates 860 × 526; x from the group boxes' insides).
struct Layout {
    width: f32,
    /// The Defaults' and Settings Name's labels end here, their fields
    /// start 9 pt later.
    label_right: f32,
    /// Space between the Defaults' rows.
    row_gap: f32,
    /// Summary rows: the first one's center and the step.
    first_row: f32,
}

impl Layout {
    fn of(kind: Kind) -> Self {
        match kind {
            Kind::Render => Self {
                width: 720.0,
                label_right: 271.0,
                row_gap: 12.0,
                first_row: 48.0,
            },
            Kind::Output => Self {
                width: 820.0,
                label_right: 342.0,
                row_gap: 0.0,
                first_row: 40.5,
            },
        }
    }
}

/// The open Render Settings or Output Module Templates dialog.
#[derive(Debug)]
pub(crate) struct TemplatesDialog {
    kind: Kind,
    /// By name, as AE lists them.
    entries: Vec<Entry>,
    /// The template per Defaults role ([`roles`]).
    defaults: Vec<String>,
    current: usize,
    /// Settings Name: the shown template's name as typed.
    name: String,
    /// Select the name's text when it is next drawn (AE after New…,
    /// Duplicate, a pick).
    select_name: bool,
    /// Make Template…: the queue item (and output module) and the template
    /// made for it, which it shows once OK keeps it.
    made: Option<(u64, Option<usize>, String)>,
    editor: Option<(usize, Editor)>,
    alert: Option<String>,
}

/// The settings dialog New… and Edit… open over the templates.
#[derive(Debug)]
enum Editor {
    Render(Box<RenderSettings>),
    /// The output module edited (OK writes the settings into it).
    Output(Box<OutputModule>, Box<QueueOutput>),
}

impl TemplatesDialog {
    pub(crate) fn new(kind: Kind, library: &Library) -> Self {
        let defaults = roles(kind)
            .iter()
            .map(|(id, ..)| library.role(kind, id))
            .collect::<Vec<_>>();
        let mut d = Self {
            kind,
            entries: library.list(kind),
            defaults,
            current: 0,
            name: String::new(),
            select_name: true,
            made: None,
            editor: None,
            alert: None,
        };
        d.sort();
        // AE opens on the Movie Default.
        let movie = d.position(&d.defaults[0]).unwrap_or(0);
        d.show(movie);
        d
    }

    /// The dialog for `kind` on the loaded templates (`None` until they are).
    pub(crate) fn open(resources: &Resources, kind: Kind) -> Option<Self> {
        let library = resources.get::<Arc<Store>>()?.snapshot()?;
        Some(Self::new(kind, &library))
    }

    /// Make Template… of queue item `item` (output module `module`): the
    /// dialog with a new "Untitled N" holding `value`, shown.
    pub(super) fn make(
        resources: &Resources,
        item: u64,
        module: Option<usize>,
        value: Value,
    ) -> Option<Self> {
        let kind = match value {
            Value::Render(_) => Kind::Render,
            Value::Output(_) => Kind::Output,
        };
        let mut d = Self::open(resources, kind)?;
        let name = d.next_name(tr("Untitled"));
        d.add(name.clone(), Some(value));
        d.made = Some((item, module, name));
        Some(d)
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|(n, _)| n == name)
    }

    /// AE sorts the names as they are shown, by their bytes.
    fn sort(&mut self) {
        self.entries.sort_by(|a, b| tr(&a.0).cmp(tr(&b.0)));
    }

    /// Shows template `i` in Settings Name, its text selected.
    fn show(&mut self, i: usize) {
        self.current = i.min(self.entries.len().saturating_sub(1));
        self.name = self
            .entries
            .get(self.current)
            .map_or_else(String::new, |(n, _)| tr(n).to_owned());
        self.select_name = true;
    }

    /// Another template than `except` is called `name` (in any case, in
    /// English or as shown).
    fn taken(&self, name: &str, except: Option<usize>) -> bool {
        self.entries.iter().enumerate().any(|(i, (n, _))| {
            Some(i) != except && (n.eq_ignore_ascii_case(name) || tr(n).eq_ignore_ascii_case(name))
        })
    }

    /// AE's name for a copy of `name`: a name ending in a number counts on
    /// from it ("Untitled 2" → "Untitled 3"), another gets " 1" ("Best
    /// Settings 1"); the first one free.
    fn next_name(&self, name: &str) -> String {
        let base = match name.rsplit_once(' ') {
            Some((base, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => base,
            _ => name,
        };
        (1..)
            .map(|n| format!("{base} {n}"))
            .find(|c| !self.taken(c, None))
            .unwrap_or_default()
    }

    /// Adds a template and shows it.
    fn add(&mut self, name: String, value: Option<Value>) -> usize {
        self.entries.push((name.clone(), value));
        self.sort();
        let i = self.position(&name).unwrap_or(0);
        self.show(i);
        i
    }

    /// Settings Name's text as the shown template's name. AE keeps the old
    /// name for an empty one or one in use; BAE also for its templates it
    /// does not write.
    fn rename(&mut self) {
        let Some((old, value)) = self.entries.get(self.current).cloned() else {
            return;
        };
        let typed = self.name.trim().to_owned();
        if typed.is_empty()
            || typed == tr(&old)
            || value.is_none()
            || self.taken(&typed, Some(self.current))
        {
            self.name = tr(&old).to_owned();
            return;
        }
        for d in &mut self.defaults {
            if *d == old {
                d.clone_from(&typed);
            }
        }
        if let Some((.., made)) = &mut self.made
            && *made == old
        {
            made.clone_from(&typed);
        }
        self.entries[self.current].0.clone_from(&typed);
        self.sort();
        self.current = self.position(&typed).unwrap_or(0);
        self.name = typed;
    }

    /// New…: an "Untitled N" copy of the template shown (AE's Movie Default
    /// for one BAE does not write), then its settings dialog. Its Cancel
    /// keeps the copy (AE).
    fn new_template(&mut self) {
        let value = self
            .entries
            .get(self.current)
            .and_then(|(_, v)| v.clone())
            .or_else(|| {
                let ae = roles(self.kind)[0].2;
                templates::builtins(self.kind)
                    .into_iter()
                    .find(|(n, _)| *n == ae)
                    .and_then(|(_, v)| v)
            });
        let name = self.next_name(tr("Untitled"));
        let i = self.add(name, value);
        self.edit(i);
    }

    /// Edit…: the template's Render Settings or Output Module Settings.
    fn edit(&mut self, i: usize) {
        let Some((name, Some(value))) = self.entries.get(i) else {
            return;
        };
        let shown = tr(name);
        let editor = match value {
            Value::Render(r) => {
                let span = match r.span {
                    Span::WorkArea => RenderSpan::WorkArea,
                    Span::Composition => RenderSpan::Comp,
                    Span::Custom(..) => RenderSpan::Custom,
                };
                Editor::Render(Box::new(RenderSettings::for_template(
                    shown,
                    span,
                    r.resolution,
                    r.proxy_use,
                )))
            }
            Value::Output(o) => {
                let mut module =
                    QueueOutput::new(ExportFormat::Png, String::new(), Default::default());
                o.apply(&mut module);
                Editor::Output(
                    Box::new(OutputModule::for_template(shown, &module)),
                    Box::new(module),
                )
            }
        };
        self.editor = Some((i, editor));
    }

    /// Duplicate: a copy named after it, shown.
    fn duplicate(&mut self) {
        let Some((name, Some(value))) = self.entries.get(self.current).cloned() else {
            return;
        };
        let copy = self.next_name(tr(&name));
        self.add(copy, Some(value));
    }

    /// Delete: not a default's (AE's alert); then the last template shows.
    fn delete(&mut self) {
        let Some((name, _)) = self.entries.get(self.current) else {
            return;
        };
        if self.defaults.contains(name) {
            self.alert = Some(
                tr("You cannot delete a settings template that is used as a default.").to_owned(),
            );
            return;
        }
        if self.made.as_ref().is_some_and(|(.., made)| made == name) {
            self.made = None;
        }
        self.entries.remove(self.current);
        self.show(self.entries.len().saturating_sub(1));
    }

    /// The settings dialog over this one, drawn first (it takes Enter and
    /// Esc); its OK sets the template's settings.
    fn editor_ui(&mut self, ctx: &egui::Context) {
        let Some((i, mut editor)) = self.editor.take() else {
            return;
        };
        let done = match &mut editor {
            Editor::Render(r) => r.template_ui(ctx),
            Editor::Output(o, _) => o.template_ui(ctx),
        };
        let Some(ok) = done else {
            self.editor = Some((i, editor));
            return;
        };
        let Some((_, value)) = self.entries.get_mut(i).filter(|_| ok) else {
            return;
        };
        match editor {
            Editor::Render(r) => {
                let (span, resolution, proxy_use) = r.template_values();
                // A custom span keeps its times (a template has no comp to
                // pick others in).
                let custom = value
                    .as_ref()
                    .and_then(Value::render)
                    .map(|r| r.span.clone())
                    .filter(|s| matches!(s, Span::Custom(..)));
                let span = match span {
                    RenderSpan::WorkArea => Span::WorkArea,
                    RenderSpan::Comp => Span::Composition,
                    RenderSpan::Custom => custom.unwrap_or(Span::WorkArea),
                };
                *value = Some(Value::Render(templates::Render {
                    span,
                    resolution,
                    proxy_use,
                }));
            }
            Editor::Output(o, mut module) => {
                o.write(&mut module);
                *value = Some(Value::Output(templates::Output::capture(&module)));
            }
        }
    }

    /// Draws the dialog; `false` once it is closed.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new(("bae-ui-motion.templates", self.kind == Kind::Render));
        // A dialog over this one takes this frame's keys and clicks.
        let over = self.editor.is_some() || self.alert.is_some();
        self.editor_ui(ctx);
        if let Some(message) = &self.alert {
            let alert = Alert::ok(AlertKind::Warning, message.clone());
            if dialog::alert(ctx, id.with("alert"), &alert).is_some() {
                self.alert = None;
            }
        }
        let title = match self.kind {
            Kind::Render => tr("Render Settings Templates"),
            Kind::Output => tr("Output Module Templates"),
        };
        let shown = dialog::window(ctx, id, title, |ui| self.body(ui, cx));
        if over {
            return true;
        }
        match shown {
            Some(Outcome::Ok) => self.ok(cx),
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// OK: the templates and Defaults are kept; Make Template…'s item
    /// shows its new template.
    fn ok(&mut self, cx: &PanelContext<'_>) -> bool {
        if self.name != self.entries.get(self.current).map_or("", |(n, _)| tr(n)) {
            self.rename();
        }
        let Some(store) = cx.resources.get::<Arc<Store>>() else {
            return false;
        };
        let (kind, entries, defaults) = (self.kind, &self.entries, &self.defaults);
        if let Err(e) = store.change(|library| library.set_kind(kind, entries, defaults)) {
            self.alert = Some(e);
            return true;
        }
        if let Some((item, module, name)) = self.made.take() {
            let queue = shared(cx.resources);
            let mut q = queue.lock();
            if let Some(item) = q.item_mut(item) {
                match module {
                    Some(i) => {
                        if let Some(output) = item.outputs.get_mut(i) {
                            output.template = Some(name);
                        }
                    }
                    None => item.render_template = Some(name),
                }
            }
        }
        false
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) -> Outcome {
        let l = Layout::of(self.kind);
        ui.set_width(l.width);
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        ui.add_space(1.0);
        let names: Vec<String> = self.entries.iter().map(|(n, _)| tr(n).to_owned()).collect();
        let field_x = l.label_right + 9.0;
        dialog::group_box(ui, GroupTitle::Text(tr("Defaults")), |ui| {
            for (r, (_, label, _)) in roles(self.kind).iter().enumerate() {
                if r > 0 {
                    ui.add_space(l.row_gap);
                }
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    dialog::label_to(ui, l.label_right, tr(label));
                    dialog::at_x(ui, field_x);
                    let choices: Vec<Choice<'_>> =
                        names.iter().map(|n| Choice::Item(n.as_str())).collect();
                    let mut i = self.position(&self.defaults[r]).unwrap_or(0);
                    if dialog::dropdown(ui, ("tmpl-default", r), &mut i, &choices, FIELD_W)
                        .changed()
                        && let Some((name, _)) = self.entries.get(i)
                    {
                        self.defaults[r].clone_from(name);
                    }
                });
            }
        });
        ui.add_space(13.0);
        dialog::group_box(ui, GroupTitle::Text(tr("Settings")), |ui| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::label_to(ui, l.label_right, tr("Settings Name:"));
                dialog::at_x(ui, field_x);
                self.name_box(ui, &names);
            });
            ui.add_space(11.0);
            self.buttons(ui);
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), SUMMARY_H), egui::Sense::hover());
            self.summary(ui, rect, &l);
        });
        ui.add_space(12.0);
        self.bottom_row(ui, cx)
    }

    /// Settings Name: the name being typed (renames on Enter or when it
    /// loses the focus) and the arrow with every template.
    fn name_box(&mut self, ui: &mut Ui, names: &[String]) {
        let choices: Vec<Choice<'_>> = names.iter().map(|n| Choice::Item(n.as_str())).collect();
        let mut i = self.current;
        let arrow = dialog::dropdown(ui, "tmpl-settings-name", &mut i, &choices, FIELD_W);
        if arrow.changed() {
            self.show(i);
        }
        let text = egui::Rect::from_min_size(arrow.rect.min, vec2(NAME_W, arrow.rect.height()));
        let field = egui::TextEdit::singleline(&mut self.name)
            .id(ui.id().with("tmpl-name"))
            .frame(
                egui::Frame::new()
                    .fill(WELL)
                    .stroke(egui::Stroke::new(1.0, WELL_BORDER))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .text_color(bae_ui::theme::color::TEXT_STRONG);
        let r = ui
            .put(text, field)
            .labeled(egui::WidgetType::TextEdit, tr("Settings Name:"));
        if self.select_name {
            self.select_name = false;
            r.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                let end = egui::text::CCursor::new(self.name.chars().count());
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        end,
                    )));
                state.store(ui.ctx(), r.id);
            }
        }
        if r.has_focus() {
            ui.painter().rect_stroke(
                arrow.rect.expand(1.0),
                5.0,
                egui::Stroke::new(2.0, FOCUS_RING),
                egui::StrokeKind::Outside,
            );
        }
        if r.lost_focus() {
            self.rename();
        }
    }

    /// New…, Edit…, Duplicate, Delete: centered under the name.
    fn buttons(&mut self, ui: &mut Ui) {
        let writable = self
            .entries
            .get(self.current)
            .is_some_and(|(_, v)| v.is_some());
        let buttons = [
            (tr("New..."), true),
            (tr("Edit..."), writable),
            (tr("Duplicate"), writable),
            (tr("Delete"), self.entries.len() > 1),
        ];
        const GAP: f32 = 13.0;
        let total: f32 = buttons
            .iter()
            .map(|(label, _)| pill_width(ui, label))
            .sum::<f32>()
            + GAP * 3.0;
        let mut clicked = None;
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::at_x(ui, ((ui.available_width() - total) / 2.0).round());
            for (i, (label, enabled)) in buttons.iter().enumerate() {
                if i > 0 {
                    ui.add_space(GAP);
                }
                if dialog::pill(ui, label, false, *enabled).clicked() {
                    clicked = Some(i);
                }
            }
        });
        match clicked {
            Some(0) => self.new_template(),
            Some(1) => self.edit(self.current),
            Some(2) => self.duplicate(),
            Some(3) => self.delete(),
            _ => {}
        }
    }

    /// AE's summary of the template shown, in `rect` (none for one BAE does
    /// not write).
    fn summary(&self, ui: &Ui, rect: egui::Rect, l: &Layout) {
        let Some((_, Some(value))) = self.entries.get(self.current) else {
            return;
        };
        let rows = match value {
            Value::Render(r) => render_summary(r),
            Value::Output(o) => output_summary(o),
        };
        let ink = bae_ui::theme::color::TEXT;
        let font = theme::small();
        for (i, (label_right, row, label, value)) in rows.iter().enumerate() {
            let y = rect.top()
                + match row {
                    Row::At(n) => l.first_row + 11.0 * *n as f32,
                    Row::Below(y) => *y,
                };
            let p = ui.painter();
            let label_rect = p.text(
                pos2(rect.left() + label_right, y),
                Align2::RIGHT_CENTER,
                tr(label),
                font.clone(),
                ink,
            );
            p.text(
                pos2(rect.left() + label_right + 6.0, y),
                Align2::LEFT_CENTER,
                value,
                font.clone(),
                ink,
            );
            let text = format!("{} {value}", tr(label));
            ui.interact(label_rect, ui.id().with(("tmpl-summary", i)), egui::Sense::hover())
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &text));
        }
    }

    /// Save All… and Load… at the left, Cancel and OK at the right.
    fn bottom_row(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) -> Outcome {
        let mut out = Outcome::None;
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            for (i, (label, save)) in [(tr("Save All..."), true), (tr("Load..."), false)]
                .into_iter()
                .enumerate()
            {
                if i > 0 {
                    ui.add_space(13.0);
                }
                if dialog::pill(ui, label, false, true).clicked() {
                    cx.invoke_with(FILE, serde_json::json!({ "save": save }));
                }
            }
            let row = vec2(ui.available_width(), dialog::CONTROL_H);
            ui.allocate_ui_with_layout(
                row,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let order = if cfg!(target_os = "macos") {
                        [true, false]
                    } else {
                        [false, true]
                    };
                    for ok in order {
                        let label = if ok { tr("OK") } else { tr("Cancel") };
                        if dialog::pill(ui, label, ok, true).clicked() {
                            out = if ok { Outcome::Ok } else { Outcome::Cancel };
                        }
                    }
                },
            );
        });
        if out == Outcome::None {
            out = dialog::keys(ui.ctx(), true);
        }
        out
    }

    /// Load…'s templates: those with a name not in use are added (AE tells
    /// how many were not).
    fn load(&mut self, loaded: Vec<(String, Value)>) {
        let mut skipped = 0;
        for (name, value) in loaded {
            if self.taken(&name, None) {
                skipped += 1;
            } else {
                self.entries.push((name, Some(value)));
            }
        }
        let shown = self.entries.get(self.current).map(|(n, _)| n.clone());
        self.sort();
        if let Some(i) = shown.and_then(|n| self.position(&n)) {
            self.current = i;
        }
        if skipped > 0 {
            self.alert = Some(
                tr("There were {n} templates that were not loaded because each had the same name as one already loaded.")
                    .replace("{n}", &skipped.to_string()),
            );
        }
    }
}

/// A [`dialog::pill`]'s width for `label`.
fn pill_width(ui: &Ui, label: &str) -> f32 {
    let font = theme::bold(ui.ctx(), theme::metrics::FONT_SIZE).unwrap_or_else(theme::body);
    let w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x;
    (w + 26.0).max(53.0).round()
}

/// A summary line's place: a row of the columns, or `y` pt down.
#[derive(Clone, Copy)]
enum Row {
    At(usize),
    Below(f32),
}

type SummaryLine = (f32, Row, &'static str, String);

/// AE's Render Settings summary: BAE's fixed settings as its Render
/// Settings dialog shows them.
fn render_summary(r: &templates::Render) -> Vec<SummaryLine> {
    let s = |v: &str| tr(v).to_owned();
    let proxies = PROXY_USES
        .iter()
        .find(|(p, _)| *p == r.proxy_use)
        .map_or("", |(_, label)| label);
    let span = match r.span {
        Span::WorkArea => "Work Area",
        Span::Composition => "Length of Comp",
        Span::Custom(..) => "Custom",
    };
    let (a, b, c) = (91.0, 333.0, 566.0);
    vec![
        (a, Row::At(0), "Quality:", s("Best")),
        (a, Row::At(1), "Resolution:", s(r.resolution.label())),
        (a, Row::At(2), "Size:", "-".to_owned()),
        (a, Row::At(3), "Proxy Use:", s(proxies)),
        (a, Row::At(4), "Effects:", s("Current Settings")),
        (a, Row::At(5), "Disk Cache:", s("Read Only")),
        (a, Row::At(6), "Color Depth:", s("Current Settings")),
        (b, Row::At(0), "Frame Blending:", s("On for Checked Layers")),
        (b, Row::At(1), "Field Render:", s("Off")),
        (b, Row::At(2), "Pulldown:", s("Off")),
        (b, Row::At(3), "Motion Blur:", s("On for Checked Layers")),
        (b, Row::At(5), "Solos:", s("Current Settings")),
        (c, Row::At(0), "Time Span:", s(span)),
        (c, Row::At(4), "Frame Rate:", s("(From Comp)")),
        (c, Row::At(5), "Guide Layers:", s("All Off")),
        (543.0, Row::Below(129.0), "Skip Existing Files:", s("Off")),
    ]
}

/// AE's Output Module summary.
fn output_summary(o: &templates::Output) -> Vec<SummaryLine> {
    let mut module = QueueOutput::new(ExportFormat::Png, String::new(), Default::default());
    o.apply(&mut module);
    let s = |v: &str| tr(v).to_owned();
    let format = module.format;
    let (format_name, info) = crate::dialogs::format_info(format, module.bit_rate_mbps);
    let audio = if format.is_image() || module.audio.output == OutputAudio::Off {
        s("Off")
    } else {
        let a = module.audio;
        let line = tr("{rate} kHz / {bits} bit / {channels}")
            .replace("{rate}", &format!("{:.3}", f64::from(a.rate) / 1000.0))
            .replace("{bits}", &a.bits.to_string())
            .replace("{channels}", tr(if a.stereo { "Stereo" } else { "Mono" }));
        if a.output == OutputAudio::Auto {
            format!("{line} {}", tr("(if comp has audio)"))
        } else {
            line
        }
    };
    let g = &module.geometry;
    let resize = g
        .size
        .filter(|_| g.resize)
        .map_or_else(|| "-".to_owned(), |[w, h]| format!("{w} x {h}"));
    let crop = if g.crop {
        let [t, l, b, r] = g.edges;
        format!("{t}, {l}, {b}, {r}")
    } else {
        "-".to_owned()
    };
    let final_size = match (g.size.filter(|_| g.resize), g.crop) {
        (Some([w, h]), crop) => {
            let [t, l, b, r] = if crop { g.edges } else { [0; 4] };
            let w = (i64::from(w) - i64::from(l) - i64::from(r)).max(0);
            let h = (i64::from(h) - i64::from(t) - i64::from(b)).max(0);
            format!("{w} x {h}")
        }
        (None, _) => "-".to_owned(),
    };
    let (a, b) = (124.0, 578.0);
    vec![
        (a, Row::At(0), "Format:", format_name.to_owned()),
        (a, Row::At(1), "Output Info:", info),
        (
            a,
            Row::At(5),
            "Include:",
            if format.is_image() {
                "-".to_owned()
            } else {
                s("Project Link")
            },
        ),
        (a, Row::At(6), "Output Audio:", audio),
        (98.0, Row::Below(133.0), "Post-Render Action:", s("None")),
        (b, Row::At(0), "Channels:", s(channels_label(module.channels))),
        (
            b,
            Row::At(1),
            "Depth:",
            s(crate::dialogs::depth_label(
                format,
                module.channels,
                module.bits,
            )),
        ),
        (
            b,
            Row::At(2),
            "Color:",
            s(if module.straight {
                "Straight"
            } else {
                "Premultiplied"
            }),
        ),
        (b, Row::At(3), "Resize:", resize),
        (b, Row::At(4), "Crop:", crop),
        (b, Row::At(5), "Final Size:", final_size),
        (b, Row::At(6), "Profile:", s("Working Space")),
        (b, Row::At(7), "Embed Profile:", s("Off")),
    ]
}

/// What Save All… writes: BAE's template file (the settings BAE renders).
#[derive(Default, Serialize, Deserialize)]
struct TemplateFile {
    format: String,
    #[serde(default)]
    render: BTreeMap<String, templates::Render>,
    #[serde(default)]
    outputs: BTreeMap<String, templates::Output>,
}

const FILE_FORMAT: &str = "bae-render-templates";

/// AE's extension for `kind`'s template files.
fn extension(kind: Kind) -> &'static str {
    match kind {
        Kind::Render => "ars",
        Kind::Output => "aom",
    }
}

/// Save All… / Load…: the file panel (blocking, so after the frame and with
/// the dialog unlocked), then the file.
fn file(inv: &Invocation, cx: &mut PanelContext<'_>) {
    let save = inv.params["save"].as_bool().unwrap_or(false);
    let Some((kind, entries)) =
        crate::dialogs::with_templates(cx.resources, |d| (d.kind, d.entries.clone()))
    else {
        return;
    };
    let ext = extension(kind);
    let filter = match kind {
        Kind::Render => tr("Render Settings Templates"),
        Kind::Output => tr("Output Module Templates"),
    }
    .to_owned();
    let filters = vec![(filter, vec![ext.to_owned()])];
    if save {
        let request = bae_ui::files::SaveRequest {
            title: match kind {
                Kind::Render => tr("Save Render Settings Templates as:"),
                Kind::Output => tr("Save Output Module Templates as:"),
            }
            .to_owned(),
            filters,
            directory: None,
            file_name: format!("{}.{ext}", tr("Untitled")),
        };
        let Some(path) = bae_ui::files::SharedFilePicker::save(cx.resources, &request) else {
            return;
        };
        let mut out = TemplateFile {
            format: FILE_FORMAT.to_owned(),
            ..Default::default()
        };
        for (name, value) in entries {
            match value {
                Some(Value::Render(r)) => {
                    out.render.insert(name, r);
                }
                Some(Value::Output(o)) => {
                    out.outputs.insert(name, o);
                }
                None => {}
            }
        }
        let written = serde_json::to_vec_pretty(&out)
            .map_err(std::io::Error::other)
            .and_then(|data| std::fs::write(&path, data));
        if let Err(e) = written {
            crate::dialogs::with_templates(cx.resources, |d| d.alert = Some(e.to_string()));
        }
        return;
    }
    let request = bae_ui::files::OpenRequest {
        title: filters[0].0.clone(),
        filters,
        multiple: false,
        folders: false,
    };
    let Some(path) = bae_ui::files::SharedFilePicker::open(cx.resources, &request)
        .into_iter()
        .next()
    else {
        return;
    };
    let read = std::fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice::<TemplateFile>(&data).ok())
        .filter(|f| f.format == FILE_FORMAT);
    crate::dialogs::with_templates(cx.resources, |d| match read {
        Some(file) => {
            let loaded = match kind {
                Kind::Render => file
                    .render
                    .into_iter()
                    .map(|(n, r)| (n, Value::Render(r)))
                    .collect(),
                Kind::Output => file
                    .outputs
                    .into_iter()
                    .map(|(n, o)| (n, Value::Output(o)))
                    .collect(),
            };
            d.load(loaded);
        }
        None => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            d.alert = Some(
                tr("“{name}” is not a template file BAE can read.").replace("{name}", &name),
            );
        }
    });
}

/// Opens the dialogs of Edit ▸ Templates and runs Save All… / Load….
struct Actions;

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        vec![RENDER_SETTINGS.into(), OUTPUT_MODULE.into(), FILE.into()]
    }

    fn workspace(&self) -> Option<&str> {
        Some(crate::menus::WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        match inv.id.as_str() {
            RENDER_SETTINGS => crate::dialogs::templates(cx, Kind::Render),
            OUTPUT_MODULE => crate::dialogs::templates(cx, Kind::Output),
            FILE => file(inv, cx),
            _ => return false,
        }
        true
    }
}

pub(super) fn register(app: &mut bae_app::AppBuilder) {
    let owner = app.current_owner();
    app.registry::<ActionInfo>().batch(|tx| {
        for (id, title) in [
            (RENDER_SETTINGS, "Templates: Render Settings..."),
            (OUTPUT_MODULE, "Templates: Output Module..."),
        ] {
            if !tx.contains(id) {
                let _ = tx.register(owner.clone(), id, ActionInfo::new(title));
            }
        }
    });
    let _ = app.register_arc::<dyn ActionHandler>(
        "bae-ui-motion.render-templates",
        Arc::new(Actions),
    );
}

/// Chinese strings (AE 26's 渲染设置模板 / 输出模块模板 dialogs).
pub(super) const ZH: &[(&str, &str)] = &[
    ("Templates: Render Settings...", "模板：渲染设置..."),
    ("Templates: Output Module...", "模板：输出模块..."),
    ("Defaults", "默认"),
    ("Settings", "设置"),
    ("Movie Default:", "影片默认值:"),
    ("Frame Default:", "帧默认值:"),
    ("Pre-Render Default:", "预渲染默认值:"),
    ("Movie Proxy Default:", "影片代理默认值:"),
    ("Still Proxy Default:", "静止代理默认值:"),
    ("Save Current Preview Default:", "保存当前预览默认值:"),
    ("Settings Name:", "设置名称:"),
    ("New...", "新建..."),
    ("Edit...", "编辑..."),
    ("Duplicate", "复制"),
    ("Delete", "删除"),
    ("Save All...", "全部保存..."),
    ("Load...", "加载..."),
    ("Untitled", "未命名"),
    (
        "You cannot delete a settings template that is used as a default.",
        "您无法删除用作默认值的设置模板。",
    ),
    (
        "There were {n} templates that were not loaded because each had the same name as one already loaded.",
        "有 {n} 个未加载的模板，因为每个具有与已加载模板相同的名称。",
    ),
    ("Save Render Settings Templates as:", "渲染设置模板另存为:"),
    ("Save Output Module Templates as:", "输出模块模板另存为:"),
    (
        "“{name}” is not a template file BAE can read.",
        "“{name}”不是 BAE 能读取的模板文件。",
    ),
    ("Render Settings \"{name}\"", "渲染设置“{name}”"),
    ("Output Module \"{name}\"", "输出模块“{name}”"),
    // The summaries.
    ("Pulldown:", "Pulldown:"),
    ("Solos:", "独奏:"),
    ("Frame Rate:", "帧速率:"),
    ("(From Comp)", "（从合成）"),
    ("Skip Existing Files:", "跳过现有文件:"),
    ("Work Area", "工作区"),
    ("Output Info:", "输出信息:"),
    ("Include:", "包括:"),
    ("Output Audio:", "输出音频:"),
    ("{rate} kHz / {bits} bit / {channels}", "{rate} kHz/{bits} 位/{channels}"),
    ("(if comp has audio)", "（如果合成有音频）"),
    ("Project Link", "项目链接"),
    ("Post-Render Action:", "渲染后动作:"),
    ("Premultiplied", "预乘"),
    ("Straight", "直接"),
    ("Resize:", "调整大小:"),
    ("Crop:", "裁剪:"),
    ("Final Size:", "最终大小:"),
    ("Profile:", "配置文件:"),
    ("Embed Profile:", "嵌入配置文件:"),
    ("Working Space", "工作空间"),
];
