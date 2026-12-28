//! Project Settings: AE's File ▸ Project Settings (Cmd/Ctrl+Alt+Shift+K) with
//! its tabs — Video Rendering and Effects, Time Display Style, Color, Audio,
//! Expressions. What the project stores (GPU acceleration or software only,
//! time display style, color depth, working space, linearize, 1.0 gamma
//! blending, expression engine) is editable; OK runs one
//! `project.set_settings`. AE's other settings are shown at their values,
//! greyed.

use std::sync::{Arc, Mutex};

use bae_color::ocio::{self, Config, Management};
use bae_model::{PrimPath, Stage, Value};
use bae_motion::project_settings::WORKING_SPACES as SPACES;
use bae_ui::dialog::{self, Alert, AlertButton, AlertKind, Outcome};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;

const TABS: [&str; 5] = [
    "Video Rendering and Effects",
    "Time Display Style",
    "Color",
    "Audio",
    "Expressions",
];

const DEPTHS: [(&str, &str); 3] = [
    ("8", "8 bits per channel"),
    ("16", "16 bits per channel"),
    ("32", "32 bits per channel (float)"),
];

const ENGINES: [(&str, &str); 2] = [
    ("extendscript", "Legacy ExtendScript"),
    ("javascript", "JavaScript"),
];

const GAMMAS: [(f64, &str); 2] = [(2.2, "2.2 (sRGB)"), (2.4, "2.4 (Rec. 709)")];

/// The open Project Settings dialog.
#[derive(Clone, Debug)]
pub struct ProjectSettings {
    tab: usize,
    software: bool,
    frames: bool,
    depth: String,
    space: String,
    linearize: bool,
    gamma_1: bool,
    gamma: f64,
    engine: String,
    colors: Management,
    /// The configuration is a file, chosen or not yet.
    custom: bool,
    /// What the composition is seen through with OCIO.
    view: String,
    show_all: bool,
    /// The question before another color engine.
    asks: bool,
    /// The file that is no configuration.
    refused: Option<String>,
}

/// What a menu offers.
pub(super) struct Entry {
    /// `None`: as [`Self::name`].
    shown: Option<String>,
    /// What a project calls it; empty: None.
    name: String,
    /// BAE can do it.
    can: bool,
}

impl Entry {
    fn shown(&self) -> &str {
        match &self.shown {
            Some(shown) => shown,
            None if self.name.is_empty() => tr("None"),
            None => &self.name,
        }
    }
}

/// What the menus of a configuration's spaces offer.
pub(super) struct Offers {
    /// Working spaces.
    spaces: Vec<Entry>,
    /// Displays with their views.
    views: Vec<Entry>,
    /// Spaces of files.
    pub(super) files: Vec<Entry>,
    /// What an output module writes: the working space, displays with their views, spaces.
    pub(super) outputs: Vec<Entry>,
}

type Offered = Arc<Offers>;

/// What `config` offers a project that works in `working`; `all`: Show All.
pub(super) fn offered(config: &Config, all: bool, working: &str) -> Offered {
    type Asked = (String, u64, bool, String);
    static LAST: Mutex<Vec<(Asked, Offered)>> = Mutex::new(Vec::new());
    let asked = (
        config.id.clone(),
        ocio::times_read(),
        all,
        working.to_owned(),
    );
    let mut last = LAST.lock().unwrap();
    if let Some((_, offered)) = last.iter().find(|(of, _)| *of == asked) {
        return offered.clone();
    }
    // (The dialog's and the viewer's.)
    last.truncate(1);
    let offered = Arc::new(Offers {
        spaces: spaces(config, all, |s| config.can_work_in(s)),
        views: views(config, working),
        files: spaces(config, all, |s| config.can_read(s)).split_off(1),
        outputs: outputs(config, all, working),
    });
    last.insert(0, (asked, offered.clone()));
    offered
}

impl ProjectSettings {
    pub(crate) fn new(stage: &Stage) -> Self {
        let path = PrimPath::new(bae_motion::project_settings::PROJECT).ok();
        let view = path.as_ref().and_then(|p| stage.prim(p));
        let get = |attr: &str| {
            view.as_ref()
                .and_then(|v| bae_motion::query::static_value(v, attr))
        };
        let text = |attr: &str, default: &str| match get(attr) {
            Some(Value::Enum(s) | Value::String(s)) => s,
            _ => default.to_owned(),
        };
        let flag = |attr: &str| matches!(get(attr), Some(Value::Bool(true)));
        let colors = bae_motion::project_settings::management(stage);
        ProjectSettings {
            tab: 0,
            software: bae_motion::project_settings::software_only(stage),
            frames: text("time_display", "timecode") == "frames",
            depth: text("bit_depth", "16"),
            space: text("working_space", ""),
            linearize: flag("linearize"),
            gamma_1: flag("blend_colors_using_gamma_1"),
            engine: text("expression_engine", "javascript"),
            gamma: bae_motion::project_settings::working_gamma(stage),
            custom: !ocio::names().any(|n| n == colors.configuration()),
            view: bae_motion::project_settings::display_color_space(stage),
            colors,
            show_all: false,
            asks: false,
            refused: None,
        }
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.project-settings");
        // Over the dialog: drawn first, it takes Enter and Esc before the dialog does.
        let answer = self.asked(ctx, id);
        let shown = dialog::window(ctx, id, tr("Project Settings"), |ui| self.body(ui, cx));
        if answer {
            return true;
        }
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => true,
            Outcome::Cancel => false,
            Outcome::Ok => {
                let mut settings = json!({
                    "gpu_acceleration": !self.software,
                    "time_display": if self.frames { "frames" } else { "timecode" },
                    "bit_depth": self.depth,
                    "color_engine": if self.colors.is_ocio() { "ocio" } else { "adobe" },
                    "working_space": self.space,
                    "expression_engine": self.engine,
                });
                if self.colors.is_ocio() {
                    settings["ocio_configuration"] = json!(self.colors.configuration());
                    settings["display_color_space"] = json!(self.view);
                } else {
                    settings["working_gamma"] = json!(self.gamma);
                    settings["linearize"] = json!(self.linearize);
                    settings["blend_colors_using_gamma_1"] = json!(self.gamma_1);
                }
                cx.invoke_with("project.set_settings", settings);
                false
            }
        }
    }

    fn body(&mut self, ui: &mut Ui, cx: &PanelContext<'_>) -> Outcome {
        fields::rows(ui);
        ui.set_width(630.0);
        dialog::tabs(ui, &mut self.tab, &TABS.map(tr));
        ui.scope(|ui| {
            ui.set_min_height(300.0);
            ui.add_space(5.0);
            match self.tab {
                0 => {
                    let gpu = if cfg!(target_os = "macos") {
                        "Mercury GPU Acceleration (Metal)"
                    } else {
                        "Mercury GPU Acceleration (DirectX)"
                    };
                    let names = [gpu, "Mercury Software Only"].map(tr);
                    let current = usize::from(self.software);
                    if let Some(i) = choose(ui, 71.0, "Use:", Some(current), &names) {
                        self.software = i == 1;
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(71.0 + 8.0);
                        let note = egui::RichText::new(tr(RENDERS_WITH))
                            .color(bae_ui::theme::color::TEXT_DIM);
                        ui.add(egui::Label::new(note).wrap());
                    });
                }
                1 => self.time_display(ui),
                2 => self.color(ui, cx),
                3 => fixed(ui, 71.0, "Sample Rate:", "48.000 kHz"),
                _ => {
                    let current = ENGINES.iter().position(|(v, _)| *v == self.engine);
                    let names = ENGINES.map(|(_, n)| tr(n));
                    if let Some(i) = choose(ui, 71.0, "Expressions Engine:", current, &names) {
                        self.engine = ENGINES[i].0.to_owned();
                    }
                }
            }
        });
        // (A custom configuration is not chosen yet.)
        let chosen = self.colors.configuration() != NO_FILE;
        fields::buttons(ui, !self.colors.is_ocio() || chosen)
    }

    fn time_display(&mut self, ui: &mut Ui) {
        let labels = ["Footage Start Time:", "Default Base:", "Frame Count:"].map(tr);
        let column = 42.0 + dialog::widest(ui, &labels);
        let mut choice = |ui: &mut Ui, frames: bool, label: &str| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, 20.0);
                if bae_ui::widgets::radio(ui, self.frames == frames, tr(label)).clicked() {
                    self.frames = frames;
                }
            });
        };
        choice(ui, false, "Timecode");
        fixed(ui, column, "Footage Start Time:", "Use Media Source");
        fixed(ui, column, "Default Base:", "30");
        choice(ui, true, "Frames");
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::at_x(ui, 42.0);
            dialog::fixed_check(ui, false, tr("Use Feet + Frames:"));
        });
        fixed(ui, column, "Frame Count:", "Timecode Conversion");
    }

    /// The configuration, where OCIO manages the colors and there is one.
    fn config(&self) -> Option<Arc<Config>> {
        let is = self.colors.is_ocio();
        is.then(|| ocio::config(self.colors.configuration()).ok())?
    }

    /// Draws the question or the message over the dialog; whether there is one.
    fn asked(&mut self, ctx: &egui::Context, id: Id) -> bool {
        if let Some(file) = &self.refused {
            let text = tr("BAE cannot read this OCIO configuration:").to_owned() + "\n" + file;
            let alert = Alert::ok(AlertKind::Warning, text);
            if dialog::alert(ctx, id.with("refused"), &alert).is_some() {
                self.refused = None;
            }
            return true;
        }
        if !self.asks {
            return false;
        }
        let text = tr(
            "Another color engine changes the look of the whole project: its working color space is set to the engine's own, and color spaces chosen for footage are no longer used.",
        );
        let buttons = vec![
            AlertButton::new(tr("OK")).default(),
            AlertButton::new(tr("Cancel")).cancel(),
        ];
        let mut alert = Alert::new(AlertKind::Warning, text, buttons);
        alert.title = tr("Change of Color Engine").to_owned();
        match dialog::alert(ctx, id.with("engine"), &alert) {
            Some(0) => {
                self.asks = false;
                self.colors.set_ocio(!self.colors.is_ocio());
                self.start();
            }
            Some(_) => self.asks = false,
            None => {}
        }
        true
    }

    /// The working space and the display a project begins with.
    fn start(&mut self) {
        let config = self.config();
        let space = config.as_ref().and_then(|c| c.start_working_space());
        self.space = space.unwrap_or_default().to_owned();
        let view = config.as_ref().and_then(|c| c.start_view());
        self.view = view.map_or_else(String::new, |(display, view)| format!("{display}/{view}"));
    }

    fn color(&mut self, ui: &mut Ui, cx: &PanelContext<'_>) {
        let labels = [
            "Color Engine:",
            "OCIO Configuration:",
            "Custom OCIO Configuration:",
            "Bit Depth:",
            "3D LUT Interpolation:",
            "Working Color Space:",
            "Assume Working Gamma:",
            "Display Color Space:",
        ];
        let column = 20.0 + dialog::widest(ui, &labels.map(tr));
        let ocio = self.colors.is_ocio();
        let names = ["Adobe color managed", "OCIO color managed"].map(tr);
        let engine = choose(ui, column, "Color Engine:", Some(usize::from(ocio)), &names);
        self.asks |= engine.is_some_and(|i| (i == 1) != ocio);
        dialog::enabled_ui(ui, ocio, |ui| self.configuration(ui, column));
        let enabled = ocio && self.custom;
        dialog::enabled_ui(ui, enabled, |ui| self.custom(ui, column, cx));
        let current = DEPTHS.iter().position(|(v, _)| *v == self.depth);
        let names = DEPTHS.map(|(_, n)| tr(n));
        if let Some(i) = choose(ui, column, "Bit Depth:", current, &names) {
            self.depth = DEPTHS[i].0.to_owned();
        }
        let tetrahedral = "Tetrahedral (requires GPU acceleration)";
        fixed(ui, column, "3D LUT Interpolation:", tetrahedral);
        let config = self.config();
        let offered = config.map(|c| offered(&c, self.show_all, &self.space));
        let none: &[Entry] = &[];
        let spaces = offered.as_ref().map_or(none, |o| &o.spaces);
        let views = offered.as_ref().map_or(none, |o| &o.views);
        if ocio {
            pick(ui, column, "Working Color Space:", spaces, &mut self.space);
        } else {
            let current = SPACES.iter().position(|s| *s == self.space);
            let names = SPACES.map(|s| if s.is_empty() { tr("None") } else { s });
            if let Some(i) = choose(ui, column, "Working Color Space:", current, &names) {
                self.space = SPACES[i].to_owned();
            }
        }
        let check = |ui: &mut Ui, x: f32, on: &mut bool, label: &str| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, x);
                bae_ui::widgets::checkbox(ui, on, tr(label));
            });
        };
        dialog::enabled_ui(ui, ocio, |ui| {
            let x = column + dialog::LABEL_GAP;
            check(ui, x, &mut self.show_all, "Show All");
        });
        let none = self.space.is_empty();
        dialog::enabled_ui(ui, !ocio && none, |ui| {
            let current = GAMMAS.iter().position(|(g, _)| *g == self.gamma);
            let names = GAMMAS.map(|(_, n)| tr(n));
            if let Some(i) = choose(ui, column, "Assume Working Gamma:", current, &names) {
                self.gamma = GAMMAS[i].0;
            }
        });
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            dialog::enabled_ui(ui, !ocio && !none, |ui| {
                check(ui, 20.0, &mut self.linearize, "Linearize Working Space");
            });
            dialog::enabled_ui(ui, !ocio && (none || !self.linearize), |ui| {
                check(ui, 20.0, &mut self.gamma_1, "Blend Colors Using 1.0 Gamma");
            });
            dialog::enabled_ui(ui, false, |ui| {
                check(
                    ui,
                    20.0,
                    &mut true,
                    "Compensate for Scene-referred Profiles",
                );
            });
        });
        dialog::enabled_ui(ui, ocio, |ui| {
            pick(ui, column, "Display Color Space:", views, &mut self.view);
        });
        let state = match (ocio, none) {
            (true, _) => "Color management is on, by OCIO.",
            (false, false) => "Color management is on.",
            (false, true) => "Color management is off.",
        };
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::at_x(ui, 20.0);
            ui.label(egui::RichText::new(tr(state)).color(bae_ui::theme::color::TEXT_DIM));
        });
    }

    fn configuration(&mut self, ui: &mut Ui, column: f32) {
        let known: Vec<&str> = ocio::names().collect();
        let names: Vec<&str> = known.iter().copied().chain([tr("Custom")]).collect();
        let is = |n: &&str| *n == self.colors.configuration();
        let current = match self.custom {
            true => known.len(),
            false => known.iter().position(is).unwrap_or(known.len()),
        };
        let chosen = choose(ui, column, "OCIO Configuration:", Some(current), &names);
        let Some(i) = chosen.filter(|i| *i != current) else {
            return;
        };
        self.custom = i == known.len();
        self.colors
            .set_configuration(known.get(i).unwrap_or(&NO_FILE));
        self.start();
    }

    fn custom(&mut self, ui: &mut Ui, column: f32, cx: &PanelContext<'_>) {
        let label = tr("Custom OCIO Configuration:");
        let file = match self.colors.configuration() {
            NO_FILE => "",
            file if self.custom => file,
            _ => "",
        };
        let (mut choose, mut reload) = (false, false);
        dialog::row(ui, column, label, |ui| {
            let mut shown = file.to_owned();
            let field = dialog::text_edit(&mut shown, MENU_W).interactive(false);
            ui.add(field).on_hover_text(file);
            choose = dialog::pill(ui, tr("Choose"), false, ui.is_enabled()).clicked();
            reload = dialog::pill(ui, tr("Reload"), false, !file.is_empty()).clicked();
        });
        if reload {
            ocio::forget(file);
        }
        if choose {
            let request = OpenRequest {
                title: label.trim_end_matches([':', '：']).to_owned(),
                filters: vec![("OpenColorIO".to_owned(), vec!["ocio".to_owned()])],
                multiple: false,
                folders: false,
            };
            let files = SharedFilePicker::open(cx.resources, &request);
            let Some(file) = files.first().map(|f| f.to_string_lossy().into_owned()) else {
                return;
            };
            ocio::forget(&file);
            match ocio::config(&file) {
                Ok(_) => {
                    self.colors.set_configuration(&file);
                    self.start();
                }
                Err(e) => self.refused = Some(format!("{file}\n{e}")),
            }
        }
    }
}

/// What is written for the custom configuration until a file is chosen.
const NO_FILE: &str = " ";

/// The working spaces After Effects lists: the configuration's roles and its family ACES, or
/// (`all`) every space.
fn spaces(config: &Config, all: bool, can: impl Fn(&str) -> bool) -> Vec<Entry> {
    let mut out = vec![Entry {
        shown: None,
        name: String::new(),
        can: true,
    }];
    out.extend(config.roles.iter().map(|(role, space)| Entry {
        shown: Some(format!("{role}: {space}")),
        name: space.clone(),
        can: can(space),
    }));
    let listed = config.colorspaces.iter();
    let listed = listed.filter(|space| all || space.family == "ACES");
    out.extend(listed.map(|space| Entry {
        shown: None,
        name: config.label(&space.name),
        can: can(&space.name),
    }));
    out
}

/// What an output module can write of `working`.
fn outputs(config: &Config, all: bool, working: &str) -> Vec<Entry> {
    let mut out = views(config, working);
    let from = config.labelled(working).map(|s| s.name.as_str());
    let can = |to: &str| from.is_some_and(|from| config.can_output(from, to));
    out.extend(spaces(config, all, can).split_off(1));
    out[0].shown = Some(format!("{} - {working}", tr("Working Color Space")));
    out
}

/// The displays and views to see `working` through.
fn views(config: &Config, working: &str) -> Vec<Entry> {
    let working = config.labelled(working).map(|s| s.name.as_str());
    let entry = |name: String| Entry {
        can: name.is_empty() || working.is_some_and(|w| config.can_show(w, &name)),
        shown: None,
        name,
    };
    let views = config.views().into_iter();
    let views = views.map(|(display, view)| format!("{display}/{view}"));
    std::iter::once(String::new())
        .chain(views)
        .map(entry)
        .collect()
}

/// A menu of `entries`; what was chosen. One the menu does not have is shown all the same.
pub(super) fn menu(
    ui: &mut Ui,
    label: &str,
    entries: &[Entry],
    chosen: &str,
    width: f32,
) -> Option<String> {
    let current = entries.iter().position(|e| e.name == chosen);
    let shown = current.map_or(chosen, |i| entries[i].shown());
    let items: Vec<Option<&str>> = entries.iter().map(|e| Some(e.shown())).collect();
    let can = |i: usize| entries[i].can;
    let id = ui.id().with(label);
    let label = tr(label);
    let picked = bae_ui::widgets::long_dropdown(ui, id, shown, current, &items, can, width, label)?;
    can(picked).then(|| entries[picked].name.clone())
}

/// A row with a [`menu`].
fn pick(ui: &mut Ui, column: f32, label: &str, entries: &[Entry], chosen: &mut String) {
    let picked = dialog::row(ui, column, tr(label), |ui| {
        menu(ui, label, entries, chosen, MENU_W)
    });
    if let Some(name) = picked {
        *chosen = name;
    }
}

/// The Composition panel's menu of what the composition is seen through, in a project OCIO
/// manages the colors of.
pub(crate) fn display_menu(ui: &mut Ui, cx: &mut PanelContext<'_>, width: f32) {
    let colors = bae_motion::project_settings::management(cx.stage);
    if !colors.is_ocio() {
        return;
    }
    let name = colors.configuration();
    let config = match ocio::config(name) {
        Ok(config) => config,
        Err(e) => return lost(ui, cx, name, &e.to_string()),
    };
    let settings = ProjectSettings::new(cx.stage);
    let offered = offered(&config, false, &settings.space);
    let picked = menu(
        ui,
        "Display Color Space:",
        &offered.views,
        &settings.view,
        width,
    );
    if let Some(view) = picked.filter(|v| *v != settings.view) {
        cx.invoke_with("project.set_settings", json!({"display_color_space": view}));
    }
}

/// Says that the project's configuration `name` cannot be read: once in a box, then in the bar.
fn lost(ui: &mut Ui, cx: &PanelContext<'_>, name: &str, why: &str) {
    static SAID: Mutex<Option<String>> = Mutex::new(None);
    let text = tr(
        "The OCIO configuration of this project cannot be read. Colors are shown as they are in the files until it is there again, or another is chosen in Project Settings.",
    );
    let mut said = SAID.lock().unwrap();
    if said.as_deref() != Some(name) {
        *said = Some(name.to_owned());
        super::alert(cx, tr("OCIO color managed"), format!("{text}\n{name}"));
    }
    drop(said);
    const WARNING: egui::Color32 = egui::Color32::from_rgb(0xf2, 0xc2, 0x2e);
    let warning = egui::RichText::new(tr("No OCIO configuration")).color(WARNING);
    let button = ui.add(egui::Label::new(warning).sense(egui::Sense::click()));
    if button.on_hover_text(format!("{name}\n{why}")).clicked() {
        super::project_settings(cx);
    }
}

/// A setting BAE does not have, its label ending at `column` or as the label
/// needs.
fn fixed(ui: &mut Ui, column: f32, label: &str, value: &str) {
    let column = column.max(20.0 + dialog::widest(ui, &[tr(label)]));
    dialog::row(ui, column, tr(label), |ui| {
        dialog::fixed_dropdown(ui, label, tr(value), MENU_W);
    });
}

/// A row with a menu of `names`; what was chosen.
fn choose(
    ui: &mut Ui,
    column: f32,
    label: &str,
    current: Option<usize>,
    names: &[&str],
) -> Option<usize> {
    let column = column.max(20.0 + dialog::widest(ui, &[tr(label)]));
    let items: Vec<Option<&str>> = names.iter().copied().map(Some).collect();
    let shown = current.map_or("", |i| names[i]);
    dialog::row(ui, column, tr(label), |ui| {
        let id = ui.id().with(label);
        bae_ui::widgets::menu_dropdown(ui, id, shown, &items, MENU_W, tr(label))
    })
}

const MENU_W: f32 = 260.0;

/// Under the choice of the GPU: many take the second for rendering with the processor (#2658).
const RENDERS_WITH: &str = "BAE always renders with the graphics card. In 8 and 16 bits per channel, Mercury Software Only rounds the result of every effect, as After Effects does.";

/// English strings of Project Settings (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Project Settings",
    "Video Rendering and Effects",
    "Time Display Style",
    "Color",
    "Audio",
    "Expressions",
    "Use:",
    "Timecode",
    "Frames",
    "Footage Start Time:",
    "Use Media Source",
    "Default Base:",
    "Use Feet + Frames:",
    "Frame Count:",
    "Timecode Conversion",
    "Color Engine:",
    "Bit Depth:",
    "8 bits per channel",
    "16 bits per channel",
    "32 bits per channel (float)",
    "Working Color Space:",
    "Linearize Working Space",
    "Blend Colors Using 1.0 Gamma",
    "Compensate for Scene-referred Profiles",
    "Sample Rate:",
    "Expressions Engine:",
    "Adobe color managed",
    "OCIO color managed",
    "OCIO Configuration:",
    "Custom OCIO Configuration:",
    "Custom",
    "Choose",
    "Reload",
    "None",
    "3D LUT Interpolation:",
    "Tetrahedral (requires GPU acceleration)",
    "Show All",
    "Assume Working Gamma:",
    "2.2 (sRGB)",
    "2.4 (Rec. 709)",
    "Display Color Space:",
    "Color management is on, by OCIO.",
    "Color management is on.",
    "Working Color Space",
    "Color management is off.",
    "Change of Color Engine",
    "Another color engine changes the look of the whole project: its working color space is set to the engine's own, and color spaces chosen for footage are no longer used.",
    "BAE cannot read this OCIO configuration:",
    "No OCIO configuration",
    "The OCIO configuration of this project cannot be read. Colors are shown as they are in the files until it is there again, or another is chosen in Project Settings.",
    "Legacy ExtendScript",
    "Mercury GPU Acceleration (Metal)",
    "Mercury GPU Acceleration (DirectX)",
    "Mercury Software Only",
    RENDERS_WITH,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The menus of ACES 1.2 as After Effects 26 has them, entry by entry
    /// (docs/reference/ae/ui/dialogs/project-settings.json).
    #[test]
    fn menus_of_aces_12_are_after_effects() {
        let config = ocio::config("ACES 1.2").unwrap();
        let working = [
            "None",
            "color_picking: Output - sRGB",
            "color_timing: ACES - ACEScc",
            "compositing_linear: ACES - ACEScg",
            "compositing_log: Input - ADX - ADX10",
            "data: Utility - Raw",
            "default: ACES - ACES2065-1",
            "matte_paint: Utility - sRGB - Texture",
            "reference: Utility - Raw",
            "rendering: ACES - ACEScg",
            "scene_linear: ACES - ACEScg",
            "texture_paint: ACES - ACEScc",
            "ACES/ACES - ACES2065-1",
            "ACES/ACES - ACEScc",
            "ACES/ACES - ACEScct",
            "ACES/ACES - ACESproxy",
            "ACES/ACES - ACEScg",
        ];
        let shown = |entries: &[Entry]| -> Vec<String> {
            entries.iter().map(|e| e.shown().to_owned()).collect()
        };
        let spaces = |all| spaces(&config, all, |s| config.can_work_in(s));
        assert_eq!(shown(&spaces(false)), working);
        let seen = [
            "None",
            "ACES/sRGB",
            "ACES/DCDM",
            "ACES/DCDM P3D60 Limited",
            "ACES/DCDM P3D65 Limited",
            "ACES/P3-D60",
            "ACES/P3-D65 ST2084 1000 nits",
            "ACES/P3-D65 ST2084 2000 nits",
            "ACES/P3-D65 ST2084 4000 nits",
            "ACES/P3-DCI D60 simulation",
            "ACES/P3-DCI D65 simulation",
            "ACES/P3D65",
            "ACES/P3D65 D60 simulation",
            "ACES/P3D65 Rec.709 Limited",
            "ACES/P3D65 ST2084 108 nits",
            "ACES/Rec.2020",
            "ACES/Rec.2020 P3D65 Limited",
            "ACES/Rec.2020 Rec.709 Limited",
            "ACES/Rec.2020 HLG 1000 nits",
            "ACES/Rec.2020 ST2084 1000 nits",
            "ACES/Rec.2020 ST2084 2000 nits",
            "ACES/Rec.2020 ST2084 4000 nits",
            "ACES/Rec.709",
            "ACES/Rec.709 D60 sim.",
            "ACES/sRGB D60 sim.",
            "ACES/Raw",
            "ACES/Log",
        ];
        assert_eq!(shown(&views(&config, "ACES - ACEScg")), seen);
        // Show All: every space of the configuration besides.
        assert_eq!(spaces(true).len(), 12 + config.colorspaces.len());
        // What a new project has is in the menus, and BAE can do it.
        for (entries, name) in [
            (spaces(false), "ACES - ACEScg"),
            (views(&config, "ACES - ACEScg"), "ACES/sRGB"),
        ] {
            assert!(entries.iter().any(|e| e.name == name && e.can), "{name}");
        }
    }
}
