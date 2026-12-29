//! What a film has that the sequence has not (Effects, on the export page): a look, a picture, a
//! name and the time over all of it, and a sound as loud as it is wanted. It is put into the copy
//! of the project the film is made of: a look and the time on an adjustment layer, the others as
//! clips above it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_app::Registry;
use bae_edit::query;
use bae_media::level::Target;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, Value as Of};
use bae_motion::effect::ApplyEffect;
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use bae_ui_panels::table::Values;
use serde_json::{Value as Json, json};

use super::jobs::read;
use super::{Of as Sequence, number, on, text};
use crate::habits::Habits;

const LOOK: &str = "ADBE Apply Color LUT2";
const TIME: &str = "ADBE Timecode";
/// How far everything stays away from the edge, of the frame's height.
const MARGIN: f64 = 0.04;
/// A figure of the time is so wide, with what is between two; and its box is so much larger, in
/// parts of its size.
const FIGURE: f64 = 0.68;
const BOX: [f64; 2] = [0.13, 0.14];
/// `00:00:00:00`.
const FIGURES: f64 = 11.0;

/// Files that were chosen for it, with their names.
#[derive(Clone, Debug, Default)]
pub(super) struct Picked {
    pub look: Option<(String, Arc<Vec<u8>>)>,
    /// As `item.import` takes it.
    pub image: Option<(String, Json)>,
}

/// The controls of the page that say how each of them is.
pub(super) const OWN: [&str; 14] = [
    "image_at",
    "image_size",
    "image_opacity",
    "name_of",
    "name_before",
    "name_behind",
    "name_at",
    "name_size",
    "name_opacity",
    "time_at",
    "time_size",
    "time_opacity",
    "loudness_wanted",
    "loudness_most",
];

impl Picked {
    fn ask(cx: &PanelContext<'_>, kind: &str, known: &[&str]) -> Option<PathBuf> {
        let known = known.iter().map(|k| (*k).to_owned()).collect();
        let request = OpenRequest {
            title: tr("Browse...").to_owned(),
            filters: vec![(kind.to_owned(), known)],
            ..OpenRequest::default()
        };
        let chosen = SharedFilePicker::open(cx.resources, &request);
        chosen.into_iter().next()
    }

    /// Asks for a file with a table of colors.
    pub fn choose_look(&mut self, cx: &mut PanelContext<'_>) {
        let Some(path) = Self::ask(cx, "LUT", &["cube", "spi3d", "spi1d"]) else {
            return;
        };
        match bae_effects::prepare_lumetri_lut(&path, None) {
            Ok(bytes) => self.look = Some((name_of(&path), Arc::new(bytes))),
            Err(why) => cx.notice(format!("{}: {why}", path.display())),
        }
    }

    /// Asks for a picture.
    pub fn choose_image(&mut self, cx: &mut PanelContext<'_>, habits: &'static Habits) {
        let known = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "tga", "bmp"];
        let Some(path) = Self::ask(cx, tr("Image Overlay"), &known) else {
            return;
        };
        let defaults = crate::project::defaults(cx, habits);
        let library = bae_ui_panels::media_library::for_reading(cx.resources);
        match read(&path, &defaults, &library) {
            Some(file) => self.image = Some((name_of(&path), file)),
            None => cx.notice("This file cannot be read."),
        }
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Where one of them is: in which of nine places, row by row; how large, in parts of the frame;
/// and how much of what is behind it is covered.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    at: usize,
    size: f64,
    opacity: f64,
}

impl Laid {
    fn of(values: &Values, [at, size, opacity]: [&str; 3]) -> Self {
        let place = text(values, at).parse().unwrap_or(9_usize);
        Laid {
            at: place.clamp(1, 9) - 1,
            size: number(values, size) / 100.0,
            opacity: number(values, opacity),
        }
    }

    /// Where the left upper corner of something so large is.
    fn corner(self, frame: [f64; 2], size: [f64; 2]) -> [f64; 2] {
        let margin = MARGIN * frame[1];
        let along = |i: usize, which: usize| match which {
            0 => margin,
            1 => (frame[i] - size[i]) / 2.0,
            _ => frame[i] - size[i] - margin,
        };
        [along(0, self.at % 3), along(1, self.at / 3)]
    }
}

/// What is written over the picture.
#[derive(Clone, Debug, PartialEq)]
struct Named {
    before: String,
    /// The film's file, not the sequence.
    file: bool,
    behind: String,
    laid: Laid,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Extras {
    look: Option<Arc<Vec<u8>>>,
    image: Option<(Json, Laid)>,
    name: Option<Named>,
    time: Option<Laid>,
    pub level: Option<Target>,
}

impl Extras {
    pub fn of(values: &Values, picked: &Picked) -> Self {
        let wanted = |id: &str| on(values, "effects_on") && on(values, id);
        let laid = |all| Laid::of(values, all);
        let look = picked.look.as_ref().filter(|_| wanted("lut"));
        let image = picked.image.as_ref().filter(|_| wanted("image_overlay"));
        Extras {
            look: look.map(|(_, bytes)| bytes.clone()),
            image: image.map(|(_, file)| {
                let laid = laid(["image_at", "image_size", "image_opacity"]);
                (file.clone(), laid)
            }),
            name: wanted("name_overlay").then(|| Named {
                before: text(values, "name_before").to_owned(),
                file: text(values, "name_of") == "file",
                behind: text(values, "name_behind").to_owned(),
                laid: laid(["name_at", "name_size", "name_opacity"]),
            }),
            time: wanted("timecode_overlay")
                .then(|| laid(["time_at", "time_size", "time_opacity"])),
            level: wanted("loudness").then(|| Target {
                loudness: number(values, "loudness_wanted"),
                most: number(values, "loudness_most"),
            }),
        }
    }

    /// Whether something of it is to be seen.
    pub fn is_seen(&self) -> bool {
        self.look.is_some() || self.image.is_some() || self.name.is_some() || self.time.is_some()
    }

    /// Puts what is seen into a copy of the project, over the part of the sequence that is
    /// exported. `film`: its file.
    pub fn put(&self, stage: &mut Stage, of: &Sequence, film: &Path) -> Result<(), String> {
        if !self.is_seen() {
            return Ok(());
        }
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).map_err(|e| e.to_string())?;
        bae_motion::register_commands(&mut commands);
        let effects = ApplyEffect::new(Arc::new(Registry::new()));
        commands.register(effects).map_err(|e| e.to_string())?;
        let author = AuthorId::new("user:export").map_err(|e| e.to_string())?;
        let run = |stage: &mut Stage, id: &str, params: Json| {
            let done = commands.execute(stage, &author, id, params);
            done.map(|d| d.output).map_err(|e| format!("{id}: {e}"))
        };
        let zero = stage
            .prim(&of.path)
            .and_then(|v| v.value("start_timecode")?.as_time())
            .unwrap_or_default();
        let frame = of.size.map(f64::from);
        let (from, to) = (of.range.start, of.range.end);
        let place = |source: &Json, source_in: Time| {
            json!({
                "source": source, "sequence": of.path, "new_tracks": ["video"], "at": from,
                "source_in": source_in, "source_out": source_in + (to - from),
            })
        };
        if self.look.is_some() || self.time.is_some() {
            let new = json!({
                "kind": "adjustment", "name": "Export", "width": of.size[0],
                "height": of.size[1],
            });
            let made = run(stage, "item.new", new)?;
            // (Its own time is what is written.)
            let clip = run(stage, "clip.place", place(&made["item"], zero + from))?;
            let clip = clip["clips"][0].clone();
            let apply = |stage: &mut Stage, name: &str, values: Json| {
                let effect = bae_effects::get(name).map(|b| b.def().clone());
                let effect = effect.ok_or_else(|| format!("no {name}"))?;
                let params = json!({
                    "layers": [clip], "match_name": name, "definition": effect,
                    "values": values,
                });
                run(stage, "effect.apply", params)
            };
            if let Some(bytes) = &self.look {
                let bytes = Of::Bytes(bytes.to_vec());
                apply(stage, LOOK, json!({ "param:0001": bytes }))?;
            }
            if let Some(laid) = self.time {
                apply(stage, TIME, time_values(laid, frame))?;
            }
        }
        if let Some((file, laid)) = &self.image {
            let made = run(stage, "item.import", json!({ "files": [file] }))?;
            let item = made["items"][0].clone();
            let own = item.as_str().and_then(|p| PrimPath::new(p).ok());
            let own = own.and_then(|p| query::size(stage, &p));
            let own = own.map_or(frame, |(size, _)| size.map(f64::from));
            let clip = run(stage, "clip.place", place(&item, Time::ZERO))?;
            let by = laid.size * frame[0] / own[0].max(1.0);
            let size = own.map(|n| n * by);
            let [x, y] = laid.corner(frame, size);
            for (attr, value) in [
                (
                    "transform:position",
                    Of::Vec2([x + size[0] / 2.0, y + size[1] / 2.0]),
                ),
                ("transform:scale", Of::Vec2([by * 100.0; 2])),
                ("transform:opacity", Of::Float(laid.opacity)),
            ] {
                let params = json!({"path": clip["clips"][0], "attr": attr, "value": value});
                run(stage, "attr.set", params)?;
            }
        }
        if let Some(name) = &self.name {
            let own = match name.file {
                true => film.file_stem().unwrap_or_default().to_string_lossy(),
                false => of.name.as_str().into(),
            };
            let text = format!("{}{own}{}", name.before, name.behind);
            let (position, side) = written(name.laid, frame);
            let high = name.laid.size * frame[1];
            let params = json!({
                "sequence": of.path, "at": from, "duration": to - from, "text": text,
                "position": position, "size": high,
            });
            let made = run(stage, "graphic.add_text", params)?;
            // (Black around it: it can be read on everything.)
            let style = json!({
                "justification": side, "stroke": true, "stroke_color": [0.0, 0.0, 0.0, 1.0],
                "stroke_width": high * 0.12, "stroke_over_fill": false,
            });
            let params = json!({"layers": [made["layer"]], "style": style});
            run(stage, "text.set_style", params)?;
            let params = json!({
                "path": made["clip"], "attr": "transform:opacity",
                "value": Of::Float(name.laid.opacity),
            });
            run(stage, "attr.set", params)?;
        }
        Ok(())
    }
}

/// The parameters of the effect that writes the time, white in a black box.
fn time_values(laid: Laid, frame: [f64; 2]) -> Json {
    let size = (laid.size * frame[1]).clamp(8.0, 128.0);
    let wide = [FIGURES * FIGURE + BOX[0], 1.0 + 0.18 + BOX[1]].map(|n| n * size);
    let [x, y] = laid.corner(frame, wide);
    let at = [x + BOX[0] * size, y + BOX[1] * size];
    // (The time of the adjustment layer: with the frame rate of the sequence.)
    json!({
        "param:0009": Of::Int(1), "param:0005": Of::Vec2(at), "param:0006": Of::Float(size),
        "param:0012": Of::Float(laid.opacity),
    })
}

/// Where a line of text begins, on its baseline, and to which side it goes.
fn written(laid: Laid, frame: [f64; 2]) -> ([f64; 2], &'static str) {
    let high = laid.size * frame[1];
    let [_, y] = laid.corner(frame, [0.0, high]);
    let [x, _] = laid.corner(frame, [0.0, 0.0]);
    let side = ["left", "center", "right"][laid.at % 3];
    ([x, y + high * 0.8], side)
}

/// A copy of the project with what is seen in it, for the preview: made on another thread.
#[derive(Default)]
pub(super) struct Dressed {
    is: Option<(Key, Arc<Stage>)>,
    /// How many there were.
    count: u64,
    comes: Option<(Key, std::sync::mpsc::Receiver<Result<Stage, String>>)>,
}

/// Of what it was made.
type Key = (u64, PathBuf, Extras, PrimPath, [Time; 2]);

impl Dressed {
    /// The copy, once it is there, and which one it is; until then the one before it.
    pub fn stage(
        &mut self,
        stage: &Stage,
        (of, extras): (&Sequence, &Extras),
        film: &Path,
    ) -> Option<(Arc<Stage>, u64)> {
        if !extras.is_seen() {
            (self.is, self.comes) = (None, None);
            return None;
        }
        // (Only what is seen: how loud it is changes nothing.)
        let seen = Extras {
            level: None,
            ..extras.clone()
        };
        let range = [of.range.start, of.range.end];
        let key = (
            stage.revision(),
            film.to_owned(),
            seen,
            of.path.clone(),
            range,
        );
        if let Some((made, came)) = &self.comes {
            match came.try_recv() {
                Ok(Ok(stage)) => {
                    self.is = Some((made.clone(), Arc::new(stage)));
                    self.count += 1;
                }
                Ok(Err(why)) => {
                    tracing::warn!("the preview has no effects: {why}");
                    self.is = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return self.now(),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
            let made = made.clone();
            self.comes = None;
            if made == key {
                return self.now();
            }
        }
        if self.is.as_ref().is_some_and(|(made, _)| *made == key) {
            return self.now();
        }
        let (tell, came) = std::sync::mpsc::channel();
        let read = stage.snapshot_reader();
        let (extras, of, film) = (extras.clone(), of.clone(), film.to_owned());
        let work = move || {
            let copy = read().map_err(|e| e.to_string()).and_then(|mut stage| {
                extras.put(&mut stage, &of, &film)?;
                Ok(stage)
            });
            _ = tell.send(copy);
            bae_gpu::warm_up::request_redraw();
        };
        let thread = std::thread::Builder::new().name("export preview".into());
        if thread.spawn(work).is_ok() {
            self.comes = Some((key, came));
        }
        self.now()
    }

    fn now(&self) -> Option<(Arc<Stage>, u64)> {
        let now = self.is.as_ref();
        now.map(|(_, stage)| (stage.clone(), self.count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_edit::Timeline;
    use bae_edit::query::TrackKind;
    use bae_model::{FrameRate, TimeRange};
    use bae_ui_panels::table::Value;

    fn values(all: &[(&'static str, Value)]) -> Values {
        let window = crate::windows::table(super::super::PAGE);
        let mut values = Values::new();
        window.each(&mut |part| {
            values.extend(part.is.clone().map(|v| (part.id, v)));
        });
        values.extend(all.iter().cloned());
        values
    }

    #[test]
    fn nine_places() {
        let frame = [1000.0, 500.0];
        let at = |at: usize| {
            let laid = Laid {
                at,
                size: 0.1,
                opacity: 100.0,
            };
            laid.corner(frame, [200.0, 100.0])
        };
        assert_eq!(at(0), [20.0, 20.0]);
        assert_eq!(at(4), [400.0, 200.0]);
        assert_eq!(at(8), [780.0, 380.0]);
        assert_eq!(at(5), [780.0, 200.0]);
    }

    #[test]
    fn only_what_was_switched_on() {
        let on = || Value::On(true);
        let picked = Picked {
            look: Some(("warm.cube".into(), Arc::new(vec![1, 2, 3]))),
            image: None,
        };
        let is = |all: &[_]| Extras::of(&values(all), &picked);
        assert_eq!(is(&[]), Extras::default());
        // (No picture was chosen.)
        assert!(!is(&[("image_overlay", on())]).is_seen());
        assert!(is(&[("lut", on())]).is_seen());
        let loud = is(&[("loudness", on())]);
        assert!(!loud.is_seen());
        let wanted = loud.level.unwrap();
        assert_eq!((wanted.loudness, wanted.most), (-23.0, -1.0));
        let off = [("effects_on", Value::On(false)), ("lut", on())];
        assert_eq!(is(&off), Extras::default());
    }

    /// The time, a name and a look lie over the part that is exported, on tracks of their own.
    #[test]
    fn it_lies_over_the_sequence() {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let rate = json!({"num": 25, "den": 1});
        let new = json!({"name": "cut", "frame_rate": rate});
        let made = commands.execute(&mut stage, &author, "sequence.create", new);
        let path = made.unwrap().output["sequence"].clone();
        let path = PrimPath::new(path.as_str().unwrap()).unwrap();
        let s = |n: i64| Time(n * Time::FLICKS_PER_SECOND);
        let zero = json!({"path": path, "attr": "start_timecode", "value": Of::Time(s(3600))});
        let set = commands.execute(&mut stage, &author, "attr.set", zero);
        set.unwrap();
        let of = Sequence {
            path: path.clone(),
            name: "cut".into(),
            size: [1920, 1080],
            rate: FrameRate::FPS_25,
            range: TimeRange::new(s(2), s(5)),
            says: false,
        };
        let before = Timeline::read(&stage, &path).unwrap().tracks.len();
        let extras = Extras::of(
            &values(&[
                ("timecode_overlay", Value::On(true)),
                ("name_overlay", Value::On(true)),
                ("name_of", Value::Text("file".into())),
                ("name_before", Value::Text("> ".into())),
            ]),
            &Picked::default(),
        );
        extras
            .put(&mut stage, &of, Path::new("/films/final.mp4"))
            .unwrap();
        let t = Timeline::read(&stage, &path).unwrap();
        let there = |t: &&bae_edit::Track| t.info.kind == TrackKind::Video;
        let own = t.tracks.iter().filter(there).flat_map(|t| t.clips());
        let own: Vec<_> = own.collect();
        assert_eq!((t.tracks.len(), own.len()), (before + 2, 2));
        for clip in &own {
            assert_eq!((clip.place.start(), clip.place.end()), (s(2), s(5)));
        }
        // What the time is of is the sequence's own, from its first timecode on.
        assert_eq!(own[0].place.clip_time(s(2)), s(3602));
        let effects = bae_motion::effect::effects_of(&stage, &own[0].path);
        let name = stage.prim(&effects[0]).unwrap();
        let name = name.value("match_name").and_then(Of::as_str);
        assert_eq!(name, Some(TIME));
        let comp = own[1].source.clone().unwrap();
        let texts = bae_motion::graphics::texts(&stage, &comp);
        assert_eq!(texts[0].1, "> final");
    }
}
