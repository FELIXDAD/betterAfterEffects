//! Edit ▸ Templates ▸ Render Settings… and Output Module…: which template new
//! render items of each kind begin with, and the user's own templates. Their
//! settings are edited in the dialogs of a render item, on an item of a queue
//! of the dialog's own. Nothing is kept before OK.

use bae_model::{FrameRate, PrimPath, Time, TimeRange};
use bae_motion::query::CompInfo;
use bae_ui::dialog::{self, Choice, GroupTitle, Outcome};
use bae_ui::files::{OpenRequest, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use std::path::Path;
use std::sync::Arc;

use super::render_output::{OutputModule, RenderSettings};
use crate::render_queue::templates::{self, Library};
use crate::render_queue::{Purpose, SharedRenderQueue, Store};

/// The defaults of each dialog in AE's order: its label, and what new items of the kind
/// begin with where nobody chose a template.
const RENDER: [(Purpose, &str, &str); 5] = [
    render(Purpose::Movie, "Movie Default:"),
    render(Purpose::Frame, "Frame Default:"),
    render(Purpose::PreRender, "Pre-Render Default:"),
    render(Purpose::MovieProxy, "Movie Proxy Default:"),
    render(Purpose::StillProxy, "Still Proxy Default:"),
];
const fn render(purpose: Purpose, label: &str) -> (Purpose, &str, &str) {
    (purpose, label, purpose.render_settings())
}
const OUTPUT: [(Purpose, &str, &str); 6] = [
    (
        Purpose::Movie,
        "Movie Default:",
        "H.264 - Match Render Settings - 15 Mbps",
    ),
    (Purpose::Frame, "Frame Default:", PNG),
    (
        Purpose::Preview,
        "Save Current Preview Default:",
        "H.264 - Match Render Settings - 15 Mbps",
    ),
    (Purpose::PreRender, "Pre-Render Default:", "Lossless"),
    (Purpose::MovieProxy, "Movie Proxy Default:", PNG_ALPHA),
    (Purpose::StillProxy, "Still Proxy Default:", PNG_ALPHA),
];
/// What BAE writes frames and proxies as; AE has no template of it.
const PNG: &str = "PNG";
const PNG_ALPHA: &str = "PNG with Alpha";

/// Right edge of the labels.
const LABELS: f32 = 170.0;
const MENU: f32 = 330.0;

/// The settings dialog over this one.
#[derive(Clone, Debug)]
enum Settings {
    Render(Box<RenderSettings>),
    Output(Box<OutputModule>),
}

#[derive(Clone, Debug)]
pub struct RenderTemplates {
    /// Output Module Templates, else Render Settings Templates.
    output: bool,
    library: Library,
    /// The template shown under Settings Name.
    selected: String,
    /// Its name as it is typed.
    name: String,
    /// A queue with one item, which the settings dialogs edit.
    scratch: SharedRenderQueue,
    item: u64,
    comp: CompInfo,
    /// The open settings dialog and the template it is for (`None`: a new one).
    settings: Option<(Settings, Option<String>)>,
    error: Option<String>,
}

/// The composition templates are shown on: they have none.
fn no_comp() -> CompInfo {
    let rate = FrameRate::FPS_30;
    let duration = rate.frame_to_time(300);
    CompInfo {
        path: PrimPath::new("/comps/template").expect("a path"),
        name: String::new(),
        width: 1920,
        height: 1080,
        pixel_aspect: 1.0,
        frame_rate: rate,
        duration,
        work_area: TimeRange::new(Time::ZERO, duration),
        bg_color: [0.0, 0.0, 0.0, 1.0],
        display_start: Time::ZERO,
    }
}

impl RenderTemplates {
    pub(crate) fn new(store: &Store, output: bool) -> Self {
        let scratch = SharedRenderQueue::default();
        let comp = no_comp();
        let item = scratch.lock().add(&comp, Path::new(""));
        let library = store.snapshot().as_deref().cloned().unwrap_or_default();
        let mut new = Self {
            output,
            library,
            selected: String::new(),
            name: String::new(),
            scratch,
            item,
            comp,
            settings: None,
            error: None,
        };
        let first = match output {
            true => new.default_of(Purpose::Movie, OUTPUT[0].2),
            false => new.default_of(Purpose::Movie, RENDER[0].2),
        };
        new.select(first);
        new
    }

    fn default_of(&self, purpose: Purpose, else_: &'static str) -> String {
        let chosen = match self.output {
            true => self.library.output_defaults.get(&purpose),
            false => self.library.render_defaults.get(&purpose),
        };
        let chosen = chosen.filter(|name| self.names().contains(name));
        chosen.cloned().unwrap_or_else(|| tr(else_).to_owned())
    }

    #[cfg(test)]
    pub(crate) fn library(&mut self) -> &mut Library {
        &mut self.library
    }

    /// The templates there are: the built-in ones, then the user's.
    fn names(&self) -> Vec<String> {
        let library = Some(&self.library);
        let names = match self.output {
            true => templates::output_names(library),
            false => templates::render_names(library),
        };
        let shown = names.into_iter().filter(|n| !n.starts_with("_HIDDEN"));
        shown.map(str::to_owned).collect()
    }

    fn own(&self, name: &str) -> bool {
        match self.output {
            true => self.library.outputs.contains_key(name),
            false => self.library.render.contains_key(name),
        }
    }

    /// Shows the template `name`, and has its settings on the item.
    fn select(&mut self, name: String) {
        let mut queue = self.scratch.lock();
        if let Some(item) = queue.item_mut(self.item) {
            let library = Some(&self.library);
            match self.output {
                true => templates::apply_output(&mut item.outputs[0], library, &name),
                false => templates::apply_render(item, &self.comp, library, &name),
            };
        }
        drop(queue);
        self.name.clone_from(&name);
        self.selected = name;
    }

    /// Keeps the item's settings as the template `name` and shows it.
    fn keep(&mut self, name: String) {
        let queue = self.scratch.lock();
        let Some(item) = queue.items().iter().find(|i| i.id == self.item) else {
            return;
        };
        match self.output {
            true => {
                let settings = templates::Output::capture(&item.outputs[0]);
                self.library.outputs.insert(name.clone(), settings);
            }
            false => {
                let settings = templates::Render::capture(item);
                self.library.render.insert(name.clone(), settings);
            }
        }
        drop(queue);
        self.select(name);
    }

    /// `base`, or with the first number nobody has.
    fn free_name(&self, base: &str) -> String {
        let taken = self.names();
        let free = |name: &String| !taken.iter().any(|t| t.eq_ignore_ascii_case(name));
        let numbered = (2..).map(|n| format!("{base} {n}"));
        let mut all = std::iter::once(base.to_owned()).chain(numbered);
        all.find(free).expect("a number nobody has")
    }

    fn delete(&mut self) {
        let name = self.selected.clone();
        self.library.forget(self.output, &name);
        let first = self.names().into_iter().next().unwrap_or_default();
        self.select(first);
    }

    /// Gives the user's template that is shown the name typed, if nobody has it.
    fn rename(&mut self) {
        let name = self.name.trim().to_owned();
        let taken = self.names();
        let other = |t: &String| *t != self.selected && t.eq_ignore_ascii_case(&name);
        if name.is_empty() || name == self.selected || taken.iter().any(other) {
            self.name.clone_from(&self.selected);
            return;
        }
        self.library.rename(self.output, &self.selected, &name);
        self.selected = name;
    }

    fn open_settings(&mut self, of: Option<String>) {
        let settings = match self.output {
            true => OutputModule::new(&self.scratch, self.item, 0)
                .map(|d| Settings::Output(Box::new(d.of_template(&self.comp)))),
            false => RenderSettings::of_template(&self.scratch, self.item, &self.comp)
                .map(|d| Settings::Render(Box::new(d))),
        };
        self.settings = settings.map(|s| (s, of));
    }

    /// Returns whether the dialog stays open.
    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
        session: &crate::SharedSession,
    ) -> bool {
        let id = Id::new("bae-ui-motion.render-templates");
        // The settings over this dialog are drawn first: they take Enter and Esc.
        let over = self.settings.is_some();
        if let Some((settings, of)) = &mut self.settings {
            let (stays, accepted) = match settings {
                Settings::Render(d) => (d.ui(ctx, cx), d.accepted),
                Settings::Output(d) => (d.ui(ctx, cx, session), d.accepted),
            };
            if !stays {
                let of = of.take();
                self.settings = None;
                if accepted {
                    let name = of.unwrap_or_else(|| self.free_name(tr("Untitled")));
                    self.keep(name);
                }
            }
        }
        let title = match self.output {
            true => tr("Output Module Templates"),
            false => tr("Render Settings Templates"),
        };
        let shown = dialog::window(ctx, id, title, |ui| self.body(ui, cx));
        if over {
            return true;
        }
        match shown {
            Some(Outcome::Ok) => {
                self.rename();
                let Some(store) = cx.resources.get::<Arc<Store>>() else {
                    return false;
                };
                match store.replace(self.library.clone()) {
                    Ok(()) => false,
                    Err(e) => {
                        self.error = Some(e);
                        true
                    }
                }
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    fn body(&mut self, ui: &mut Ui, cx: &PanelContext<'_>) -> Outcome {
        ui.set_width(580.0);
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let names = self.names();
        dialog::group_box(ui, GroupTitle::Text(tr("Defaults")), |ui| {
            let rows: &[_] = if self.output { &OUTPUT } else { &RENDER };
            for (purpose, label, else_) in rows {
                let now = self.default_of(*purpose, else_);
                // What has no template of its own is an entry before the others.
                let extra = Some(tr(else_)).filter(|e| !names.iter().any(|n| n == e));
                let entries = extra.into_iter().chain(names.iter().map(String::as_str));
                let entries: Vec<&str> = entries.collect();
                let choices: Vec<_> = entries.iter().map(|e| Choice::Item(e)).collect();
                let mut i = entries.iter().position(|e| *e == now).unwrap_or(0);
                dialog::line(ui, dialog::CONTROL_H + 6.0, |ui| {
                    dialog::label_to(ui, LABELS, tr(label));
                    dialog::at_x(ui, LABELS + 8.0);
                    if dialog::dropdown(ui, label, &mut i, &choices, MENU).changed() {
                        let picked = entries[i].to_owned();
                        let defaults = match self.output {
                            true => &mut self.library.output_defaults,
                            false => &mut self.library.render_defaults,
                        };
                        match picked == tr(else_) {
                            true => defaults.remove(purpose),
                            false => defaults.insert(*purpose, picked),
                        };
                    }
                });
            }
        });
        ui.add_space(13.0);
        let mut picked = None;
        dialog::group_box(ui, GroupTitle::Text(tr("Settings")), |ui| {
            dialog::line(ui, dialog::CONTROL_H + 6.0, |ui| {
                let label = tr("Settings Name:");
                dialog::label_to(ui, LABELS, label);
                dialog::at_x(ui, LABELS + 8.0);
                let choices: Vec<_> = names.iter().map(|n| Choice::Item(n)).collect();
                let mut i = names.iter().position(|n| *n == self.selected).unwrap_or(0);
                if dialog::dropdown(ui, "template", &mut i, &choices, MENU).changed() {
                    picked = Some(names[i].clone());
                }
            });
            let own = self.own(&self.selected);
            if own {
                dialog::line(ui, dialog::CONTROL_H + 6.0, |ui| {
                    let label = tr("Rename To:");
                    dialog::label_to(ui, LABELS, label);
                    dialog::at_x(ui, LABELS + 8.0);
                    let id = Id::new(("template-name", &self.selected));
                    let mut focused = true;
                    let name = &mut self.name;
                    let field = super::fields::name_field(ui, id, name, MENU, label, &mut focused);
                    if field.lost_focus() {
                        self.rename();
                    }
                });
            }
            ui.add_space(8.0);
            for line in self.summary() {
                dialog::line(ui, 18.0, |ui| {
                    dialog::at_x(ui, LABELS + 8.0);
                    ui.label(line);
                });
            }
            ui.add_space(10.0);
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, LABELS + 8.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                if dialog::button(ui, tr("New..."), 76.0).clicked() {
                    self.open_settings(None);
                }
                dialog::enabled_ui(ui, own, |ui| {
                    if dialog::button(ui, tr("Edit..."), 76.0).clicked() {
                        self.open_settings(Some(self.selected.clone()));
                    }
                });
                if dialog::button(ui, tr("Duplicate"), 76.0).clicked() {
                    let copy = tr("{name} copy").replace("{name}", &self.selected);
                    self.keep(self.free_name(&copy));
                }
                dialog::enabled_ui(ui, own, |ui| {
                    if dialog::button(ui, tr("Delete"), 76.0).clicked() {
                        self.delete();
                    }
                });
            });
        });
        if let Some(name) = picked {
            self.rename();
            self.select(name);
        }
        if let Some(error) = &self.error {
            ui.add_space(8.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(12.0);
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if dialog::button(ui, tr("Save All..."), 96.0).clicked() {
                self.save_all(cx);
            }
            if dialog::button(ui, tr("Load..."), 96.0).clicked() {
                self.load(cx);
            }
        });
        dialog::buttons(ui, true)
    }

    /// What the template that is shown sets.
    fn summary(&self) -> Vec<String> {
        let queue = self.scratch.lock();
        let item = queue.items().iter().find(|i| i.id == self.item);
        let line = |(label, value): (&'static str, String)| format!("{} {value}", tr(label));
        match item {
            Some(item) if self.output => crate::render_queue::output_summary(&item.outputs[0]),
            Some(item) => crate::render_queue::render_summary(item),
            None => Vec::new(),
        }
        .into_iter()
        .map(line)
        .collect()
    }

    /// Save All…: these templates to a file, for another computer.
    fn save_all(&mut self, cx: &PanelContext<'_>) {
        let request = SaveRequest {
            title: tr("Save All...").trim_end_matches("...").to_owned(),
            filters: vec![(tr("BAE Templates").to_owned(), vec!["json".to_owned()])],
            directory: None,
            file_name: match self.output {
                true => "Output Module Templates.json".to_owned(),
                false => "Render Settings Templates.json".to_owned(),
            },
        };
        let picker = cx.resources.get::<SharedFilePicker>();
        if let Some(file) = picker.and_then(|p| p.0.save(&request)) {
            self.error = self.library.only(self.output).write(&file).err();
        }
    }

    /// Load…: a file of Save All…. A template of the same name is replaced.
    fn load(&mut self, cx: &PanelContext<'_>) {
        let request = OpenRequest {
            title: tr("Load...").trim_end_matches("...").to_owned(),
            filters: vec![(tr("BAE Templates").to_owned(), vec!["json".to_owned()])],
            multiple: false,
            folders: false,
        };
        let picker = cx.resources.get::<SharedFilePicker>();
        let picked = picker.map(|p| p.0.open(&request)).unwrap_or_default();
        if let Some(file) = picked.first() {
            match Library::read(file) {
                Ok(loaded) => {
                    self.library.take_in(loaded.only(self.output));
                    self.error = None;
                    self.select(self.selected.clone());
                }
                Err(e) => self.error = Some(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_render::ExportFormat;

    /// New, Edit, Duplicate, Rename To and Delete, kept with OK alone; and new render
    /// items begin with the templates chosen for what they are for.
    #[test]
    fn templates_are_made_and_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("templates.json");
        let store = Arc::new(Store::new(Some(file.clone())));
        store.load();
        let mut render = RenderTemplates::new(&store, false);
        assert_eq!(render.selected, tr("Best Settings"));
        assert!(!render.own(&render.selected));
        // As the settings dialog leaves the item with OK.
        render
            .scratch
            .lock()
            .item_mut(render.item)
            .unwrap()
            .skip_existing = true;
        render.keep(render.free_name("Shot"));
        render.keep(render.free_name("Shot"));
        assert_eq!(render.selected, "Shot 2");
        render.name = " Shot ".into();
        render.rename();
        assert_eq!(
            (&*render.selected, &*render.name),
            ("Shot 2", "Shot 2"),
            "taken"
        );
        let frame = Purpose::Frame;
        render
            .library
            .render_defaults
            .insert(frame, "Shot 2".into());
        render.name = "Frames".into();
        render.rename();
        assert_eq!(render.library.render_defaults[&frame], "Frames");
        render.select("Shot".into());
        render.delete();
        assert!(!render.names().iter().any(|n| n == "Shot"));
        assert!(store.snapshot().unwrap().render.is_empty(), "before OK");
        store.replace(render.library.clone()).unwrap();

        let mut output = RenderTemplates::new(&store, true);
        let tiff = tr("TIFF Sequence with Alpha").to_owned();
        let defaults = &mut output.library.output_defaults;
        defaults.insert(Purpose::Frame, tiff.clone());
        defaults.insert(Purpose::Movie, tiff);
        store.replace(output.library.clone()).unwrap();

        // Another start of the app.
        let store = Arc::new(Store::new(Some(file)));
        store.load();
        let queue = SharedRenderQueue::default();
        queue.use_templates(&store);
        let mut queue = queue.lock();
        let comp = no_comp();
        let movie = queue.add(&comp, dir.path());
        let still = queue.add_frame(&comp, dir.path(), 12);
        let preview = queue.format_for(Purpose::Preview);
        assert_ne!(preview, ExportFormat::Tiff, "it has a default of its own");
        let item = queue.item_mut(movie).unwrap();
        assert!(!item.skip_existing);
        assert_eq!(item.outputs[0].format, ExportFormat::Tiff);
        assert!(
            item.outputs[0].output.ends_with("_[####].tif"),
            "{:?}",
            item.outputs
        );
        let item = queue.item_mut(still).unwrap();
        assert!(item.skip_existing, "the template Frames");
        assert_eq!((item.start, item.end), (12, 12), "still that frame");
        assert!(
            item.outputs[0].output.ends_with(".tif"),
            "{:?}",
            item.outputs
        );
    }

    /// Save All… and Load…: only of the dialog's kind, and nothing of another file.
    #[test]
    fn templates_go_to_a_file_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(None);
        let mut dialog = RenderTemplates::new(&store, true);
        dialog.keep("Mine".into());
        let file = dir.path().join("mine.json");
        dialog.library.only(true).write(&file).unwrap();
        let loaded = Library::read(&file).unwrap();
        assert!(loaded.outputs.contains_key("Mine") && loaded.render.is_empty());
        let other = dir.path().join("other.json");
        std::fs::write(&other, "{\"kind\": \"bae-preferences\"}").unwrap();
        assert!(Library::read(&other).is_err());
        assert!(other.exists(), "it stays where it is");
    }
}
