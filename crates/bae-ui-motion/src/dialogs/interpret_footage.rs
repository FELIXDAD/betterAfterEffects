//! Interpret Footage: AE's File ▸ Interpret Footage ▸ Main (Cmd/Ctrl+Alt+G,
//! the Project panel's Interpret Footage button) for the selected footage.
//! Main Options: Alpha, Frame Rate, Start Timecode, Fields and Pulldown, Other
//! Options; Color. Alpha (Invert Alpha, Guess), frame rate, pixel aspect
//! ratio, loop, Interpret As Linear Light and, with OCIO, the color space of the
//! file are editable and go to
//! `footage.interpret` (one undo step); AE's other settings are shown at
//! their defaults, greyed.

use bae_model::{PrimPath, Stage, Value};
use bae_ui::dialog::{self, Outcome};
use bae_ui::widgets::menu_dropdown;
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields::{self, PIXEL_ASPECTS};
use super::project_settings;

const ALPHA: [(&str, &str); 3] = [
    ("ignore", "Ignore"),
    ("straight", "Straight - Unmatted"),
    ("premultiplied", "Premultiplied - Matted With Color:"),
];

/// Interpret As Linear Light, in AE's order.
const LINEAR_LIGHT: [(&str, &str); 3] =
    [("off", "Off"), ("on", "On"), ("on_32bpc", "On for 32 bpc")];

/// The open Interpret Footage dialog.
#[derive(Clone, Debug)]
pub struct InterpretFootage {
    pub(crate) items: Vec<PrimPath>,
    name: String,
    tab: usize,
    alpha: String,
    matte: [f64; 4],
    invert: bool,
    /// Interpret As Linear Light ([`LINEAR_LIGHT`]).
    linear: String,
    /// In a project OCIO manages the colors of.
    ocio: Option<Ocio>,
    /// The file's rate, and whether an assumed one is in use.
    file_fps: f64,
    assume: bool,
    fps: f64,
    pixel_aspect: f64,
    loops: f64,
    /// AE greys Loop out for still pictures.
    can_loop: bool,
    /// Guess: the first frame's answer, read off the UI thread (`Some(None)`:
    /// the pixels did not tell).
    guess: Option<Guess>,
}

/// The color space of a file in a project OCIO manages the colors of.
#[derive(Clone, Debug)]
struct Ocio {
    configuration: String,
    working: String,
    /// The one the configuration gives it.
    own: String,
    /// The one it is taken for.
    space: String,
    /// Show All.
    all: bool,
}

impl Ocio {
    fn of(stage: &Stage, item: &bae_model::PrimView<'_>) -> Option<Self> {
        let colors = bae_motion::project_settings::management(stage);
        if !colors.is_ocio() {
            return None;
        }
        let configuration = colors.configuration().to_owned();
        let config = bae_color::ocio::config(&configuration).ok()?;
        let file = bae_model::asset::AssetFile::from_prim(item);
        let own = file.and_then(|f| config.label_of_file(&f.original));
        let own = own.unwrap_or_default();
        let chosen = item.value("color_space").and_then(Value::as_str);
        let chosen = chosen.filter(|c| config.labelled(c).is_some());
        let working = bae_render::project_working_space(stage).space;
        Some(Ocio {
            space: chosen.unwrap_or(&own).to_owned(),
            working: working.map_or_else(String::new, |s| s.name.into_owned()),
            configuration,
            own,
            all: false,
        })
    }
}

type Guess = std::sync::Arc<std::sync::Mutex<Option<Option<bae_media::AlphaMode>>>>;

impl InterpretFootage {
    /// The dialog for the selected footage items (`None` when none is footage).
    pub(crate) fn new(stage: &Stage, selected: &[PrimPath]) -> Option<Self> {
        let items: Vec<PrimPath> = selected
            .iter()
            .filter(|p| {
                stage.prim(p).is_some_and(|v| {
                    matches!(
                        v.value("kind").and_then(Value::as_str),
                        Some("footage" | "sequence") | None
                    ) && v.is_a(&bae_model::PrimType::ASSET)
                })
            })
            .cloned()
            .collect();
        let first = items.first()?;
        let view = stage.prim(first)?;
        let get = |attr: &str| bae_motion::query::static_value(&view, attr);
        let fps_of = |v: Option<Value>| match v {
            Some(Value::FrameRate(r)) => Some(r.as_f64()),
            Some(v) => v.as_f64(),
            None => None,
        };
        let fps = fps_of(get("frame_rate")).unwrap_or(30.0);
        let file_fps = fps_of(get(bae_motion::interpret::FILE_FRAME_RATE));
        Some(InterpretFootage {
            name: bae_motion::query::display_name_of(stage, first),
            items,
            tab: 0,
            alpha: match get("alpha_mode") {
                Some(Value::Enum(a) | Value::String(a)) => a,
                _ => "straight".into(),
            },
            matte: match get("premultiply_color") {
                Some(Value::Color(c)) => c,
                _ => [0.0, 0.0, 0.0, 1.0],
            },
            invert: get("invert_alpha").and_then(|v| v.as_bool()) == Some(true),
            linear: match get("linear_light") {
                Some(Value::Enum(l) | Value::String(l)) => l,
                _ => "on_32bpc".into(),
            },
            ocio: Ocio::of(stage, &view),
            assume: file_fps.is_some_and(|f| (f - fps).abs() > 1e-6),
            file_fps: file_fps.unwrap_or(fps),
            fps,
            pixel_aspect: get("pixel_aspect").and_then(|v| v.as_f64()).unwrap_or(1.0),
            loops: get("loop").and_then(|v| v.as_f64()).unwrap_or(1.0),
            can_loop: bae_model::asset::can_loop(&view),
            guess: None,
        })
    }

    /// The interpretation as `footage.interpret` parameters, without `items`
    /// (also what Remember Interpretation keeps).
    pub(crate) fn settings(&self) -> serde_json::Value {
        let mut params = json!({
            "alpha_mode": self.alpha,
            "premultiply_color": self.matte,
            "invert_alpha": self.invert && self.alpha != "ignore",
            "linear_light": self.linear,
            "pixel_aspect": self.pixel_aspect,
            "loop_count": self.loops.round().max(1.0) as i64,
        });
        if let Some(ocio) = &self.ocio {
            params["color_space"] = json!(ocio.space);
        }
        if self.assume {
            params["frame_rate"] = json!(self.fps);
        } else {
            params["use_file_frame_rate"] = json!(true);
        }
        params
    }

    /// The footage items of `selected` the interpretation applies to.
    pub(crate) fn items(&self) -> &[PrimPath] {
        &self.items
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.interpret-footage");
        self.take_guess();
        if ctx.data_mut(|d| d.remove_temp::<()>(id.with("guess")).is_some()) {
            self.start_guess(ctx, cx);
        }
        let title = format!("{}: {}", tr("Interpret Footage"), self.name);
        let shown = dialog::window(ctx, id, &title, |ui| self.body(ui, id));
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => true,
            Outcome::Cancel => false,
            Outcome::Ok => {
                let mut params = self.settings();
                params["items"] = json!(self.items);
                cx.invoke_with("footage.interpret", params);
                false
            }
        }
    }

    /// Guess: decodes the first item's first frame as stored (straight, as
    /// the file holds it) on a worker thread and asks its pixels.
    fn start_guess(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) {
        let Some(file) = cx
            .stage
            .prim(&self.items[0])
            .and_then(|p| bae_model::asset::AssetFile::from_prim(&p))
        else {
            return;
        };
        let library = crate::media_library::for_reading(cx.resources);
        let project = cx
            .resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.get());
        let guess: Guess = Default::default();
        self.guess = Some(guess.clone());
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-alpha-guess".into())
            .spawn(move || {
                let assets = bae_render::AssetFiles::open(project.as_deref());
                let answer = assets
                    .resolve_file(&file)
                    .ok()
                    .flatten()
                    .and_then(|path| crate::import::guess_alpha(&library, &path));
                *guess.lock().unwrap() = Some(answer);
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.guess = None;
        }
    }

    /// Applies a finished Guess: Straight or Premultiplied as the pixels
    /// say; unchanged when they cannot tell.
    fn take_guess(&mut self) {
        let Some(answer) = self.guess.as_ref().and_then(|g| *g.lock().unwrap()) else {
            return;
        };
        self.guess = None;
        match answer {
            Some(bae_media::AlphaMode::Premultiplied) => self.alpha = "premultiplied".into(),
            Some(bae_media::AlphaMode::Straight) => self.alpha = "straight".into(),
            _ => {}
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        fields::rows(ui);
        ui.set_width(500.0);
        dialog::tabs(ui, &mut self.tab, &["Main Options", "Color"].map(tr));
        ui.add_space(-4.0);
        if self.tab == 0 {
            self.main_options(ui, id);
        } else {
            dialog::fixed_check(
                ui,
                false,
                tr("Preserve RGB (Disable Color Management Conversions for This Item)"),
            );
            let label = tr("Interpret As Linear Light:");
            let spaces = ["Media Color Space:", "Override Media Color Space:"];
            let column = dialog::widest(ui, &[label, tr(spaces[0]), tr(spaces[1])]);
            self.space(ui, column, spaces);
            // (OCIO goes by the file's space alone.)
            let adobe = self.ocio.is_none();
            dialog::enabled_ui(ui, adobe, |ui| {
                dialog::row(ui, column, label, |ui| {
                    let items = LINEAR_LIGHT.map(|(_, name)| Some(tr(name)));
                    let current = LINEAR_LIGHT.iter().position(|(l, _)| *l == self.linear);
                    let shown = tr(LINEAR_LIGHT[current.unwrap_or(2)].1);
                    let menu = menu_dropdown(ui, id.with("linear"), shown, &items, 160.0, label);
                    if let Some(i) = menu {
                        self.linear = LINEAR_LIGHT[i].0.to_owned();
                    }
                })
            });
        }
        fields::buttons(ui, true)
    }

    /// The file's color space and the one it is taken for.
    fn space(&mut self, ui: &mut Ui, column: f32, [own, chosen]: [&str; 2]) {
        let Some(ocio) = &mut self.ocio else {
            dialog::row(ui, column, tr(own), |ui| ui.label(tr("None")));
            dialog::row(ui, column, tr(chosen), |ui| {
                let working = tr("Working Color Space");
                dialog::fixed_dropdown(ui, chosen, working, 260.0);
            });
            return;
        };
        dialog::row(ui, column, tr(own), |ui| ui.label(&ocio.own));
        let Ok(config) = bae_color::ocio::config(&ocio.configuration) else {
            return;
        };
        let offers = project_settings::offered(&config, ocio.all, &ocio.working);
        let picked = dialog::row(ui, column, tr(chosen), |ui| {
            project_settings::menu(ui, chosen, &offers.files, &ocio.space, 260.0)
        });
        if let Some(space) = picked {
            ocio.space = space;
        }
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::at_x(ui, column + dialog::LABEL_GAP);
            bae_ui::widgets::checkbox(ui, &mut ocio.all, tr("Show All"));
        });
    }

    /// AE's boxes: Alpha, Frame Rate, Start Timecode, Fields and Pulldown,
    /// Other Options.
    fn main_options(&mut self, ui: &mut Ui, id: Id) {
        dialog::group(ui, tr("Alpha"), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let button = dialog::widest(ui, &[tr("Guess")]) + 32.0;
            let right = ui.available_width() - button;
            for (value, label) in ALPHA {
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    if bae_ui::widgets::radio(ui, self.alpha == value, tr(label)).clicked() {
                        self.alpha = value.to_owned();
                    }
                    if value == "premultiplied" {
                        let [r, g, b, _] = self.matte.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
                        ui.add_space(dialog::LABEL_GAP);
                        let color = egui::Color32::from_rgb(r, g, b);
                        bae_ui::widgets::color_swatch(ui, color, egui::vec2(40.0, 20.0));
                    }
                });
            }
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                // AE: nothing to invert while the alpha is ignored.
                dialog::enabled_ui(ui, self.alpha != "ignore", |ui| {
                    bae_ui::widgets::checkbox(ui, &mut self.invert, tr("Invert Alpha"));
                });
                dialog::at_x(ui, right);
                // AE: Guess reads the footage's pixels for its alpha kind.
                dialog::enabled_ui(ui, self.guess.is_none(), |ui| {
                    if dialog::button(ui, tr("Guess"), button).clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(id.with("guess"), ()));
                    }
                });
            });
        });
        dialog::group(ui, tr("Frame Rate"), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let fps = fields::trimmed(self.file_fps, 3);
            let file = format!("{} ({fps} {})", tr("Use frame rate from file:"), tr("fps"));
            if bae_ui::widgets::radio(ui, !self.assume, &file).clicked() {
                self.assume = false;
            }
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                let label = tr("Assume this frame rate:");
                if bae_ui::widgets::radio(ui, self.assume, label).clicked() {
                    self.assume = true;
                }
                ui.add_space(dialog::LABEL_GAP);
                dialog::enabled_ui(ui, self.assume, |ui| {
                    let (fps, unit) = (&mut self.fps, format!(" {}", tr("fps")));
                    let (range, name) = (0.001..=999.0, tr("Frame Rate"));
                    fields::value(ui, fps, range, 3, &unit, name, &mut false, 82.0);
                });
            });
        });
        let labels = [
            "Separate Fields:",
            "Remove Pulldown:",
            "Pixel Aspect Ratio:",
            "Loop:",
        ]
        .map(tr);
        let column = dialog::widest(ui, &labels);
        dialog::enabled_ui(ui, false, |ui| {
            dialog::group(ui, tr("Start Timecode"), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let _ = bae_ui::widgets::radio(ui, true, tr("Use Source Timecode from File:"));
                let _ = bae_ui::widgets::radio(ui, false, tr("Override Start Timecode:"));
            });
            dialog::group(ui, tr("Fields and Pulldown"), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                dialog::row(ui, column, labels[0], |ui| {
                    dialog::fixed_dropdown(ui, "fields", tr("Off"), 160.0);
                });
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    dialog::at_x(ui, column + dialog::LABEL_GAP);
                    dialog::fixed_check(ui, false, tr("Preserve Edges (Best Quality Only)"));
                });
                dialog::row(ui, column, labels[1], |ui| {
                    dialog::fixed_dropdown(ui, "pulldown", tr("Off"), 160.0);
                });
            });
        });
        dialog::group(ui, tr("Other Options"), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            dialog::row(ui, column, labels[2], |ui| {
                let items: Vec<Option<&str>> =
                    PIXEL_ASPECTS.iter().map(|(n, _)| Some(tr(n))).collect();
                let current = PIXEL_ASPECTS
                    .iter()
                    .position(|(_, a)| (a - self.pixel_aspect).abs() < 1e-3)
                    .unwrap_or(0);
                let (id, shown) = (id.with("par"), tr(PIXEL_ASPECTS[current].0));
                if let Some(i) = menu_dropdown(ui, id, shown, &items, 227.0, labels[2]) {
                    self.pixel_aspect = PIXEL_ASPECTS[i].1;
                }
            });
            dialog::enabled_ui(ui, self.can_loop, |ui| {
                dialog::row(ui, column, labels[3], |ui| {
                    let (loops, unit) = (&mut self.loops, format!(" {}", tr("Times")));
                    let (range, name) = (1.0..=9999.0, tr("Loop"));
                    fields::value(ui, loops, range, 0, &unit, name, &mut false, 82.0);
                });
            });
        });
    }
}

/// English strings of Interpret Footage (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Interpret Footage",
    "Main Options",
    "Color",
    "Alpha",
    "Ignore",
    "Straight - Unmatted",
    "Premultiplied - Matted With Color:",
    "Invert Alpha",
    "Guess",
    "Frame Rate",
    "Use frame rate from file:",
    "Assume this frame rate:",
    "Start Timecode",
    "Use Source Timecode from File:",
    "Override Start Timecode:",
    "Fields and Pulldown",
    "Separate Fields:",
    "Preserve Edges (Best Quality Only)",
    "Remove Pulldown:",
    "Other Options",
    "Pixel Aspect Ratio:",
    "Loop:",
    "Times",
    "Loop",
    "Preserve RGB (Disable Color Management Conversions for This Item)",
    "Interpret As Linear Light:",
    "Media Color Space:",
    "Override Media Color Space:",
    "Working Color Space",
    "Show All",
    "None",
    "On for 32 bpc",
    "On",
    "Off",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A two-pixel PNG with straight alpha imported into a new project: the
    /// stage, the commands, the author and the footage item.
    fn imported(
        dir: &std::path::Path,
    ) -> (
        Stage,
        bae_model::CommandRegistry,
        bae_model::AuthorId,
        PrimPath,
    ) {
        let path = dir.join("straight.png");
        let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), 2, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0, 128, 0, 0, 0, 0])
            .unwrap();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let out = reg
            .execute(
                &mut stage,
                &author,
                "item.import",
                json!({"files": [{"path": path}]}),
            )
            .unwrap()
            .output;
        let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
        (stage, reg, author, item)
    }

    /// Invert Alpha shows the item's setting and goes to the command; with
    /// the alpha ignored there is nothing to invert (AE greys it out).
    #[test]
    fn invert_alpha_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let (mut stage, reg, author, item) = imported(dir.path());
        reg.execute(
            &mut stage,
            &author,
            "footage.interpret",
            json!({"items": [item], "alpha_mode": "straight", "invert_alpha": true}),
        )
        .unwrap();
        let mut dialog = InterpretFootage::new(&stage, &[item]).unwrap();
        assert!(dialog.invert);
        assert_eq!(dialog.settings()["invert_alpha"], json!(true));
        dialog.alpha = "ignore".into();
        assert_eq!(dialog.settings()["invert_alpha"], json!(false));
    }

    /// Interpret As Linear Light: "On for 32 bpc" unless the item says so.
    #[test]
    fn linear_light_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let (mut stage, reg, author, item) = imported(dir.path());
        let mut dialog = InterpretFootage::new(&stage, std::slice::from_ref(&item)).unwrap();
        assert_eq!(dialog.linear, "on_32bpc");
        dialog.linear = "off".into();
        let mut params = dialog.settings();
        params["items"] = json!([item]);
        reg.execute(&mut stage, &author, "footage.interpret", params)
            .unwrap();
        let dialog = InterpretFootage::new(&stage, std::slice::from_ref(&item)).unwrap();
        assert_eq!(dialog.linear, "off");
        let color = bae_render::input::FootageColor::of(&stage, &item);
        assert_eq!(
            color.interpretation.linear_light,
            bae_color::LinearLight::Off
        );
    }

    /// AE: Guess reads the footage's pixels. A colour brighter than its alpha
    /// cannot be premultiplied, so this PNG's alpha is straight.
    #[test]
    fn guess_reads_the_alpha_kind_from_the_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let (stage, _, author, item) = imported(dir.path());
        let mut dialog = InterpretFootage::new(&stage, &[item]).unwrap();
        dialog.alpha = "premultiplied".into();
        let mut resources = bae_app::Resources::new();
        resources.insert(std::sync::Arc::new(bae_media::MediaLibrary::new(
            bae_media::MediaFormats::builtin(),
            std::sync::Arc::new(bae_media::FrameCache::new(1 << 20)),
        )));
        let mut requests = bae_ui::PanelRequests::default();
        let id = bae_ui::PanelId::new("project");
        let cx = PanelContext::new(&id, "Project", &stage, &author, &resources, &mut requests);
        dialog.start_guess(&egui::Context::default(), &cx);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while dialog.guess.is_some() {
            assert!(std::time::Instant::now() < deadline, "no answer");
            std::thread::sleep(std::time::Duration::from_millis(5));
            dialog.take_guess();
        }
        assert_eq!(dialog.alpha, "straight");
    }
}
