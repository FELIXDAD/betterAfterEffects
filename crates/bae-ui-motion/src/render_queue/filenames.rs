//! File Name and Location Templates for a single Output Module.
use super::*;
use bae_ui::dialog::{self, Outcome};
use bae_ui::widgets::menu_dropdown;
use chrono::{Datelike, Local, Timelike};

const SIMPLE: &str = "[compName].[extension]";
/// AE 26's File Name and Location templates in its menu order.
const PRESETS: &[(&str, &str)] = &[
    ("Comp Name", SIMPLE),
    ("Comp Folder and Name", "[compName]/[compName].[extension]"),
    (
        "Comp and Output Module Name",
        "[compName]_[outputModule].[extension]",
    ),
    (
        "Project and Comp Name",
        "[projectName]_[compName].[extension]",
    ),
    (
        "Comp Name and Dimensions",
        "[compName]_[width]x[height].[extension]",
    ),
    (
        "Comp and Frame Range",
        "[compName]_[startFrame]-[endFrame].[extension]",
    ),
    (
        "Comp Name and Date/Time",
        "[compName]_[year]-[month]-[day]_[hour]-[minute]-[second].[extension]",
    ),
    (
        "Comp Name and Aspect Ratio",
        "[compName]_[aspectRatio].[extension]",
    ),
    (
        "Render Next to Project File",
        "[projectFolder]/[compName].[extension]",
    ),
];

const PROPERTIES: &[&str] = &[
    "compName",
    "projectName",
    "projectFolder",
    "outputModule",
    "extension",
    "width",
    "height",
    "aspectRatio",
    "startFrame",
    "endFrame",
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "second",
    "####",
];

pub(super) struct Context<'a> {
    pub comp: &'a CompInfo,
    pub start: i64,
    pub end: i64,
    /// [`bae_ui::files::ProjectFile::named`].
    pub project: Option<&'a Path>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Naming {
    pub(super) base: Option<PathBuf>,
    pub(super) pattern: Option<String>,
}

impl Naming {
    pub(super) fn in_comp_folder(base: &Path) -> Self {
        Self {
            base: Some(base.to_owned()),
            pattern: Some("[compName]/[compName].[extension]".into()),
        }
    }
}

impl Context<'_> {
    fn path(&self, module: &QueueOutput, pattern: &str) -> Option<PathBuf> {
        if pattern.trim().is_empty() {
            return None;
        }
        let mut result = String::new();
        let mut rest = pattern;
        let mut clock = None;
        while let Some(i) = rest.find('[') {
            result.push_str(&rest[..i]);
            let (key, tail) = rest[i + 1..].split_once(']')?;
            let part = match key {
                "compName" => sanitize(&self.comp.name),
                "projectName" => sanitize(
                    self.project
                        .and_then(Path::file_stem)
                        .and_then(|s| s.to_str())
                        .unwrap_or(tr("Untitled Project")),
                ),
                "projectFolder" if i == 0 && result.is_empty() => {
                    let folder = self.project?.parent()?;
                    // (A project without a file has a name alone.)
                    if folder.as_os_str().is_empty() {
                        return None;
                    }
                    folder.to_string_lossy().into_owned()
                }
                "outputModule" => sanitize(module.template.as_deref().unwrap_or_else(|| {
                    tr(om_template(module).unwrap_or_else(|| format_label(module.format)))
                })),
                "extension" => module.format.extension().to_owned(),
                "width" => self.comp.width.to_string(),
                "height" => self.comp.height.to_string(),
                "aspectRatio" => {
                    let (mut a, mut b) = (self.comp.width, self.comp.height);
                    while b != 0 {
                        (a, b) = (b, a % b);
                    }
                    format!(
                        "{}x{}",
                        self.comp.width / a.max(1),
                        self.comp.height / a.max(1)
                    )
                }
                "startFrame" => self.start.to_string(),
                "endFrame" => self.end.to_string(),
                "year" | "month" | "day" | "hour" | "minute" | "second" => {
                    let now = clock.get_or_insert_with(Local::now);
                    match key {
                        "year" => now.year().to_string(),
                        "month" => format!("{:02}", now.month()),
                        "day" => format!("{:02}", now.day()),
                        "hour" => format!("{:02}", now.hour()),
                        "minute" => format!("{:02}", now.minute()),
                        _ => format!("{:02}", now.second()),
                    }
                }
                n if !n.is_empty() && n.bytes().all(|c| c == b'#') => {
                    if module.format.is_image() {
                        format!("[{n}]")
                    } else {
                        String::new()
                    }
                }
                _ => return None,
            };
            result.push_str(&part);
            rest = tail;
        }
        result.push_str(rest);
        if result.ends_with(['/', '\u{5c}']) || result.contains('\0') {
            return None;
        }
        let path = PathBuf::from(result);
        let mut stem = path.file_stem()?.to_string_lossy().into_owned();
        if module.format.is_image() && !stem.contains('#') {
            stem.push_str("_[####]");
        }
        let path = path.with_file_name(format!("{stem}.{}", module.format.extension()));
        let base = module
            .naming
            .base
            .as_deref()
            .or_else(|| Path::new(&module.output).parent())
            .unwrap_or_else(|| Path::new(""));
        Some(base.join(path))
    }
    pub(super) fn apply(&self, module: &mut QueueOutput, pattern: &str) -> bool {
        let Some(path) = self.path(module, pattern) else {
            return false;
        };
        if module.naming.base.is_none() {
            module.naming.base = Path::new(&module.output).parent().map(Path::to_owned);
        }
        module.output = path.to_string_lossy().into_owned();
        module.naming.pattern = Some(pattern.to_owned());
        true
    }
}

#[derive(Debug)]
pub(super) struct Editor {
    item: u64,
    index: usize,
    pattern: String,
    name: String,
    error: Option<String>,
}

impl Editor {
    pub fn show(
        &mut self,
        ui: &egui::Ui,
        cx: &PanelContext<'_>,
        store: &Store,
        queue: &SharedRenderQueue,
    ) -> bool {
        let mut q = queue.lock();
        let Some(item) = q.item_mut(self.item) else {
            return true;
        };
        let Some(comp) = bae_motion::query::comp_info(cx.stage, &item.comp) else {
            return true;
        };
        let project = cx
            .resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.named());
        let context = Context {
            comp: &comp,
            start: item.start,
            end: item.end,
            project: project.as_deref(),
        };
        let Some(module) = item.outputs.get_mut(self.index) else {
            return true;
        };
        let (ctx, id) = (ui.ctx(), ui.id().with("filename_template"));
        let title = tr("File Name and Location Templates");
        let library = store.snapshot();
        let mut save = false;
        let shown = dialog::window(ctx, id, title, |ui| {
            dialog::tall(ui);
            ui.set_width(520.0);
            let labels = [tr("Preset:"), tr("Template:"), tr("Name:")];
            let column = dialog::widest(ui, &labels);
            let saved = library.iter().flat_map(|l| l.names.iter());
            let presets: Vec<(&str, &str)> = PRESETS
                .iter()
                .map(|(name, pattern)| (tr(name), *pattern))
                .chain(saved.map(|(name, pattern)| (name.as_str(), pattern.as_str())))
                .collect();
            dialog::row(ui, column, labels[0], |ui| {
                let current = presets.iter().position(|(_, p)| *p == self.pattern);
                let shown = current.map_or(tr("Custom"), |i| presets[i].0);
                let names: Vec<_> = presets.iter().map(|(name, _)| Some(*name)).collect();
                let width = ui.available_width();
                let menu = id.with("preset");
                if let Some(i) = menu_dropdown(ui, menu, shown, &names, width, labels[0]) {
                    self.pattern = presets[i].1.to_owned();
                }
            });
            let edit = dialog::row(ui, column, labels[1], |ui| {
                let width = ui.available_width();
                let r = ui
                    .add(dialog::text_edit(&mut self.pattern, width))
                    .labeled(egui::WidgetType::TextEdit, labels[1]);
                dialog::select_on_entry(&r, &self.pattern);
                r
            });
            dialog::row(ui, column, "", |ui| {
                let label = tr("Add Property...");
                let properties: Vec<_> =
                    PROPERTIES.iter().map(|p| Some(format!("[{p}]"))).collect();
                let menu = id.with("property");
                if let Some(i) = menu_dropdown(ui, menu, label, &properties, 180.0, label) {
                    let property = properties[i].as_deref().unwrap_or_default();
                    self.insert(ui.ctx(), edit.id, property);
                }
            });
            let path = context.path(module, &self.pattern);
            let example = path.as_ref().map(|p| p.display().to_string());
            dialog::row(ui, column, "", |ui| {
                let example = egui::RichText::new(example.unwrap_or_default());
                ui.add(egui::Label::new(example.color(color::TEXT_DIM)).truncate());
            });
            let name = self.name.trim();
            let free = !name.is_empty()
                && !PRESETS
                    .iter()
                    .any(|(n, _)| name.eq_ignore_ascii_case(n) || name.eq_ignore_ascii_case(tr(n)))
                && library
                    .as_ref()
                    .is_some_and(|l| !l.names.keys().any(|key| key.eq_ignore_ascii_case(name)));
            dialog::row(ui, column, labels[2], |ui| {
                let button = dialog::widest(ui, &[tr("Save")]) + 28.0;
                let width = ui.available_width() - button - ui.spacing().item_spacing.x;
                let r = ui
                    .add(dialog::text_edit(&mut self.name, width))
                    .labeled(egui::WidgetType::TextEdit, labels[2]);
                dialog::select_on_entry(&r, &self.name);
                let enabled = path.is_some() && free;
                let add = |ui: &mut egui::Ui| dialog::button(ui, tr("Save"), button);
                save = dialog::enabled_ui(ui, enabled, add).clicked();
            });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            dialog::buttons(ui, path.is_some())
        });
        if save {
            match store.save(self.name.trim(), &Template::Filename(self.pattern.clone())) {
                Ok(()) => {
                    context.apply(module, &self.pattern);
                    return true;
                }
                Err(e) => self.error = Some(e),
            }
        }
        match shown {
            Some(Outcome::Ok) => {
                context.apply(module, &self.pattern);
                true
            }
            Some(Outcome::Cancel) => true,
            None => dialog::closed_by_title_bar(ctx, id),
            _ => false,
        }
    }

    /// Puts `property` in the template: over what is selected in the field,
    /// else at the end.
    fn insert(&mut self, ctx: &egui::Context, field: egui::Id, property: &str) {
        let end = self.pattern.len();
        let at = |n: usize| {
            let mut chars = self.pattern.char_indices();
            chars.nth(n).map_or(end, |(i, _)| i)
        };
        let selected = egui::TextEdit::load_state(ctx, field).and_then(|s| s.cursor.char_range());
        let (from, to) = selected.map_or((end, end), |range| {
            let [from, to] = range.sorted_cursors();
            (at(from.index.into()), at(to.index.into()))
        });
        self.pattern.replace_range(from..to, property);
    }
}

pub(super) fn menu(
    button: &egui::Response,
    id: u64,
    index: usize,
    module: &mut QueueOutput,
    context: &Context<'_>,
    library: Option<&Library>,
    open: &mut Option<(u64, QueueLink)>,
) {
    // As AE lays it out: the current template first, a separator, the others
    // in AE's order (user templates after the built-ins), a separator and
    // Custom.... No check marks; all enabled, as in AE.
    bae_ui::native_menu::show_popup(egui::Popup::menu(button), &mut |ui| {
        let items: Vec<_> = PRESETS
            .iter()
            .map(|(n, p)| (tr(n), *p))
            .chain(
                library
                    .iter()
                    .flat_map(|l| l.names.iter().map(|(n, p)| (n.as_str(), p.as_str()))),
            )
            .collect();
        let current = module.naming.pattern.as_deref().unwrap_or(SIMPLE);
        let first = items.iter().position(|(_, p)| *p == current);
        let order = first
            .into_iter()
            .chain((0..items.len()).filter(|i| Some(*i) != first));
        for (n, i) in order.enumerate() {
            let (name, pattern) = items[i];
            if ui.button(name).clicked() {
                if context.apply(module, pattern) && ui.input(|i| i.modifiers.command) {
                    *open = Some((id, QueueLink::DefaultNaming(pattern.to_owned())));
                }
                ui.close();
            }
            if n == 0 && first.is_some() {
                ui.separator();
            }
        }
        ui.separator();
        if ui.button(tr("Custom...")).clicked() {
            *open = Some((
                id,
                QueueLink::NameFile(Editor {
                    item: id,
                    index,
                    pattern: module
                        .naming
                        .pattern
                        .clone()
                        .unwrap_or_else(|| SIMPLE.into()),
                    name: String::new(),
                    error: None,
                }),
            ));
            ui.close();
        }
    });
}

/// Composition > Add to Render Queue (`frame` None) or Save Frame As: the
/// new item's output follows Preferences > Output (default name and folder,
/// else "Not yet specified"), then the default file name template.
pub(crate) fn add(cx: &PanelContext<'_>, comp: &CompInfo, frame: Option<i64>) {
    let queue = shared(cx.resources);
    let mut q = queue.lock();
    let dir = default_output_dir();
    let id = match frame {
        Some(frame) => q.add_frame(comp, &dir, frame),
        None => q.add(comp, &dir),
    };
    // The item starts with the composition's label color (AE).
    if let Some(item) = q.item_mut(id) {
        item.label = crate::actions::label_of(cx.stage, &comp.path).max(0) as usize;
    }
    q.assign_output(
        crate::prefs::current(cx.resources).bool("export.use_default_filename_and_folder"),
    );
    let pattern = cx.resources.get::<Arc<Store>>().and_then(|s| s.snapshot());
    if let Some(p) = pattern.as_ref().and_then(|l| l.default_name.as_ref())
        && let Some(item) = q.item_mut(id)
        && !item.outputs[0].output.is_empty()
    {
        let project = cx
            .resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.named());
        Context {
            comp,
            start: item.start,
            end: item.end,
            project: project.as_deref(),
        }
        .apply(&mut item.outputs[0], p);
    }
}
