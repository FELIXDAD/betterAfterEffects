//! Interpret Footage: AE's File ▸ Interpret Footage ▸ Main (Cmd/Ctrl+Alt+G,
//! the Project panel's Interpret Footage button) for the selected footage.
//! Main Options: Alpha, Frame Rate, Start Timecode, Fields and Pulldown, Other
//! Options; Color. Alpha (Invert Alpha, Guess), frame rate, pixel aspect
//! ratio and loop are editable
//! and go to `footage.interpret` (one undo step); AE's other settings are
//! shown at their defaults, greyed.

use std::path::Path;

use bae_model::{PrimPath, Stage, Value};
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields::{self, PIXEL_ASPECTS};

const ALPHA: [(&str, &str); 3] = [
    ("ignore", "Ignore"),
    ("straight", "Straight - Unmatted"),
    ("premultiplied", "Premultiplied - Matted With Color:"),
];

/// The open Interpret Footage dialog.
#[derive(Clone, Debug)]
pub struct InterpretFootage {
    pub(crate) items: Vec<PrimPath>,
    name: String,
    tab: usize,
    alpha: String,
    matte: [f64; 4],
    invert: bool,
    /// The file's rate, and whether an assumed one is in use.
    file_fps: f64,
    assume: bool,
    fps: f64,
    pixel_aspect: f64,
    loops: f64,
    /// Guess: the first frame's answer, read off the UI thread (`Some(None)`:
    /// the pixels did not tell).
    guess: Option<Guess>,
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
            assume: file_fps.is_some_and(|f| (f - fps).abs() > 1e-6),
            file_fps: file_fps.unwrap_or(fps),
            fps,
            pixel_aspect: get("pixel_aspect").and_then(|v| v.as_f64()).unwrap_or(1.0),
            loops: get("loop").and_then(|v| v.as_f64()).unwrap_or(1.0),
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
            "pixel_aspect": self.pixel_aspect,
            "loop_count": self.loops.round().max(1.0) as i64,
        });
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
        let (Some(library), Some(file)) = (
            cx.resources
                .get::<std::sync::Arc<bae_media::MediaLibrary>>()
                .cloned(),
            cx.stage
                .prim(&self.items[0])
                .and_then(|p| bae_model::asset::AssetFile::from_prim(&p)),
        ) else {
            return;
        };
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
                let assets = match &project {
                    Some(path) => bae_render::AssetFiles::for_location(path, vec![]).ok(),
                    None => Some(bae_render::AssetFiles::new(None)),
                };
                let request = bae_media::FrameRequest {
                    alpha_output: bae_media::AlphaOutput::Straight,
                    alpha_override: Some(bae_media::AlphaMode::Straight),
                    ..bae_media::FrameRequest::new(0)
                };
                let answer = assets
                    .and_then(|a| a.locator().locate(&file).path().map(Path::to_path_buf))
                    .and_then(|path| {
                        library
                            .frame_cpu(&path, &bae_media::OpenOptions::default(), &request)
                            .ok()
                    })
                    .and_then(|frame| frame.guess_alpha());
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
        ui.set_width(420.0);
        ui.horizontal(|ui| {
            for (i, t) in ["Main Options", "Color"].into_iter().enumerate() {
                if ui.selectable_label(self.tab == i, tr(t)).clicked() {
                    self.tab = i;
                }
            }
        });
        ui.separator();
        if self.tab == 0 {
            self.main_options(ui, id);
        } else {
            ui.add_enabled_ui(false, |ui| {
                let mut off = false;
                bae_ui::widgets::checkbox(
                    ui,
                    &mut off,
                    tr("Preserve RGB (Disable Color Management Conversions for This Item)"),
                );
                dialog::row(ui, 190.0, tr("Interpret As Linear Light:"), |ui| {
                    let mut i = 0;
                    bae_ui::widgets::dropdown(ui, "linear", &mut i, &[tr("On for 32 bpc")], 140.0);
                });
            });
        }
        ui.add_space(6.0);
        dialog::buttons(ui, true)
    }

    fn main_options(&mut self, ui: &mut Ui, id: Id) {
        let group = |ui: &mut Ui, title: &str| {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tr(title)).strong());
        };
        group(ui, "Alpha");
        ui.indent(id.with("alpha"), |ui| {
            for (value, label) in ALPHA {
                ui.horizontal(|ui| {
                    if bae_ui::widgets::radio(ui, self.alpha == value, tr(label)).clicked() {
                        self.alpha = value.to_owned();
                    }
                    if value == "premultiplied" {
                        let [r, g, b, _] = self.matte.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
                        bae_ui::widgets::color_swatch(
                            ui,
                            egui::Color32::from_rgb(r, g, b),
                            egui::vec2(28.0, 14.0),
                        );
                    }
                });
            }
            ui.horizontal(|ui| {
                // AE: nothing to invert while the alpha is ignored.
                ui.add_enabled_ui(self.alpha != "ignore", |ui| {
                    bae_ui::widgets::checkbox(ui, &mut self.invert, tr("Invert Alpha"));
                });
                // AE: Guess reads the footage's pixels for its alpha kind.
                let guessing = self.guess.is_some();
                if ui
                    .add_enabled(!guessing, egui::Button::new(tr("Guess")))
                    .clicked()
                {
                    ui.ctx().data_mut(|d| d.insert_temp(id.with("guess"), ()));
                }
            });
        });
        group(ui, "Frame Rate");
        ui.indent(id.with("rate"), |ui| {
            let file = tr("Use frame rate from file:").to_owned()
                + &format!(" ({:.3} fps)", self.file_fps);
            if bae_ui::widgets::radio(ui, !self.assume, &file).clicked() {
                self.assume = false;
            }
            ui.horizontal(|ui| {
                if bae_ui::widgets::radio(ui, self.assume, tr("Assume this frame rate:")).clicked()
                {
                    self.assume = true;
                }
                ui.add_enabled_ui(self.assume, |ui| {
                    fields::number(ui, &mut self.fps, 0.001..=999.0, 3, "", tr("Frame Rate"));
                });
            });
        });
        ui.add_enabled_ui(false, |ui| {
            group(ui, "Start Timecode");
            ui.indent(id.with("tc"), |ui| {
                let _ = bae_ui::widgets::radio(ui, true, tr("Use Source Timecode from File:"));
                let _ = bae_ui::widgets::radio(ui, false, tr("Override Start Timecode:"));
            });
            group(ui, "Fields and Pulldown");
            ui.indent(id.with("fields"), |ui| {
                dialog::row(ui, 120.0, tr("Separate Fields:"), |ui| {
                    let mut i = 0;
                    bae_ui::widgets::dropdown(ui, "fields", &mut i, &[tr("Off")], 120.0);
                });
                let mut edges = false;
                bae_ui::widgets::checkbox(ui, &mut edges, tr("Preserve Edges (Best Quality Only)"));
                dialog::row(ui, 120.0, tr("Remove Pulldown:"), |ui| {
                    let mut i = 0;
                    bae_ui::widgets::dropdown(ui, "pulldown", &mut i, &[tr("Off")], 120.0);
                });
            });
        });
        group(ui, "Other Options");
        ui.indent(id.with("other"), |ui| {
            dialog::row(ui, 130.0, tr("Pixel Aspect Ratio:"), |ui| {
                let names: Vec<&str> = PIXEL_ASPECTS.iter().map(|(n, _)| tr(n)).collect();
                let mut i = PIXEL_ASPECTS
                    .iter()
                    .position(|(_, a)| (a - self.pixel_aspect).abs() < 1e-3)
                    .unwrap_or(0);
                if bae_ui::widgets::dropdown(ui, "par", &mut i, &names, 220.0).changed() {
                    self.pixel_aspect = PIXEL_ASPECTS[i].1;
                }
            });
            dialog::row(ui, 130.0, tr("Loop:"), |ui| {
                fields::number(
                    ui,
                    &mut self.loops,
                    1.0..=9999.0,
                    0,
                    tr("Times"),
                    tr("Loop"),
                );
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
    "On for 32 bpc",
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
