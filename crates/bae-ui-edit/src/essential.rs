//! Essential Sound: what kind of sound the selected clips are, and what is usually done to that.
//! Loud as its kind usually is, cleaned and cleared by effects that come and go with their
//! switches (`bae_motion::sound_parts`), and quieter while another kind is heard. What the
//! switches do to a sound is our own, it was not measured what Premiere's do.

use std::path::PathBuf;
use std::sync::Arc;

use bae_edit::Place;
use bae_edit::query::{self, Clip, TrackKind};
use bae_media::conform::ConformedAudio;
use bae_media::{AudioSource as _, ItemSound, MediaError, lufs};
use bae_model::{AssetFile, PrimPath, Stage, Time, Value as Of};
use bae_motion::effect::effects_of;
use bae_motion::sound_parts::{AMOUNT, PART, PRESET};
use bae_render::AssetFiles;
use bae_ui::action::ids::NOTICE;
use bae_ui::files::ProjectFile;
use bae_ui::theme::{self, color as colors};
use bae_ui::{Actions, Invocation, PanelContext, tr};
use bae_ui_panels::table::{Is, Part, Row, Side, Step, Value};
use egui::{Align2, Ui};
use serde_json::json;

use crate::monitor::handles::{self, Change};
use crate::session::SharedEdit;
use crate::still;

pub(crate) const PANEL: &str = "pr.essential_sound";

const KIND: &str = "audio:kind";
const LEVEL: &str = "audio:level";
const GAIN: &str = "audio:gain";
/// What is silent, in dB, on a control that has to end somewhere.
const SILENT: f64 = -96.0;
/// A line this panel writes itself.
const LINE: f32 = 20.0;
/// The kinds, what they are called, and how loud each of them is made, in LUFS.
const KINDS: [(&str, &str, f64); 4] = [
    ("dialogue", "Dialogue", -23.0),
    ("music", "Music", -25.0),
    ("sfx", "SFX", -21.0),
    ("ambience", "Ambience", -30.0),
];
/// The switches that do something: their control, what the command calls them, and the control
/// that says how much of it there is or which kind.
const SWITCHES: [(&str, &str, &str); 9] = [
    ("noise", "noise", "noise_by"),
    ("ess", "ess", "ess_by"),
    ("reverb", "echo", "reverb_by"),
    ("rumble", "rumble", "rumble_by"),
    ("hum", "hum", "hum_by"),
    ("dynamics", "dynamics", "dynamics_by"),
    ("eq", "eq", "eq_preset"),
    ("vocal", "vocal", "vocal_as"),
    ("creative_reverb", "reverb", "reverb_preset"),
];
/// Which preset one is at first.
const FIRST: [(&str, &str); 3] = [("eq", "podcast"), ("vocal", "low"), ("reverb", "small")];

/// How finely it is listened to for ducking.
const FINE: Time = Time(Time::FLICKS_PER_SECOND / 20);

/// How ducking is done, for what is generated next.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Duck {
    on: bool,
    against: &'static str,
    /// 0 to 10.
    sensitivity: f64,
    by: f64,
    /// Milliseconds.
    fades: f64,
}

impl Default for Duck {
    fn default() -> Self {
        Duck {
            on: false,
            against: "dialogue",
            sensitivity: 6.0,
            by: -18.0,
            fades: 800.0,
        }
    }
}

pub(crate) struct Essential {
    session: SharedEdit,
    duck: Duck,
    /// What is dragged and not in the project yet.
    going: Option<(&'static str, Value)>,
}

/// The switch of a clip: how much of it there is, and which preset.
type Switched = (f64, String);

fn kind_of(stage: &Stage, clip: &PrimPath) -> String {
    let view = stage.prim(clip);
    let own = view.as_ref().and_then(|v| v.value(KIND)?.as_str());
    own.unwrap_or("none").to_owned()
}

fn switched(stage: &Stage, clip: &PrimPath, part: &str) -> Option<Switched> {
    effects_of(stage, clip).iter().find_map(|effect| {
        let view = stage.prim(effect)?;
        let own = view.value(PART)?.as_str()?;
        if own != part {
            return None;
        }
        let amount = view.value(AMOUNT).and_then(Of::as_f64);
        let preset = view.value(PRESET).and_then(Of::as_str);
        let first = FIRST.iter().find(|(own, _)| *own == part);
        let first = first.map_or("", |(_, preset)| *preset);
        let preset = preset.filter(|p| !p.is_empty()).unwrap_or(first);
        Some((amount.unwrap_or(5.0), preset.to_owned()))
    })
}

/// A clip with its file, to be listened to on another thread.
struct Sound {
    clip: PrimPath,
    file: AssetFile,
    of: ItemSound,
    place: Place,
    /// How much louder than its file it is, in dB, apart from keyframes.
    louder: f64,
}

impl Sound {
    fn of(stage: &Stage, clip: &Clip) -> Option<Self> {
        let source = clip.source.as_ref()?;
        let file = stage.prim(&query::whole(stage, source))?;
        let view = stage.prim(&clip.path)?;
        let number = |attr: &str| view.value(attr).and_then(Of::as_f64).unwrap_or(0.0);
        Some(Sound {
            clip: clip.path.clone(),
            file: AssetFile::from_prim(&file)?,
            of: ItemSound::of(&file),
            place: clip.place,
            louder: number(GAIN) + number(LEVEL),
        })
    }

    /// From when to when of its source two times of the sequence are.
    fn within(&self, from: Time, to: Time) -> (Time, Time) {
        let [a, b] = [from, to].map(|t| self.place.clip_time(t));
        (a.min(b), a.max(b))
    }
}

/// What reads the files.
struct Ears {
    project: Option<PathBuf>,
    cache: Option<Arc<ConformedAudio>>,
}

impl Ears {
    fn new(cx: &PanelContext<'_>) -> Self {
        Ears {
            project: cx.resources.get::<ProjectFile>().and_then(|p| p.get()),
            cache: cx.resources.get::<Arc<ConformedAudio>>().cloned(),
        }
    }

    fn path(&self, assets: &AssetFiles, sound: &Sound) -> PathBuf {
        let path = assets.resolve_file(&sound.file).ok().flatten();
        path.unwrap_or_else(|| PathBuf::from(&sound.file.original))
    }

    /// How loud each of them is, with nothing done to it.
    fn loudness(&self, all: &[Sound]) -> Result<Vec<Option<f64>>, MediaError> {
        let assets = AssetFiles::open(self.project.as_deref());
        let one = |s: &Sound| {
            let path = self.path(&assets, s);
            let mut file = ConformedAudio::open_source(self.cache.as_deref(), &path)?;
            let rate = f64::from(file.info().sample_rate);
            let (from, to) = s.within(s.place.start(), s.place.end());
            let parts =
                s.of.times(from, to)
                    .map(|(a, b)| [a, b].map(|t| (t.as_seconds().max(0.0) * rate).round() as u64));
            let parts: Vec<_> = parts.map(|[a, b]| (a, b)).into();
            lufs::integrated(&mut file, &parts)
        };
        all.iter().map(one).collect()
    }

    /// When something of them is heard that is louder than `least`, in dB: times of the sequence.
    fn heard(&self, all: &[Sound], least: f64) -> Result<Vec<(Time, Time)>, MediaError> {
        let assets = AssetFiles::open(self.project.as_deref());
        let mut out = Vec::new();
        for s in all {
            let path = self.path(&assets, s);
            let peaks = ConformedAudio::peaks(self.cache.as_deref(), &path)?;
            let level = peaks.level(FINE);
            let least = 10_f64.powf((least - s.louder) / 20.0) as f32;
            let loud = |at: Time| {
                let (from, to) = s.within(at, at + FINE);
                let parts = s.of.times(from, to).into_iter().filter(|(a, b)| a < b);
                parts.fold(0.0, |most: f32, (a, b)| most.max(level.loudest(a, b))) > least
            };
            out.extend(parts((s.place.start(), s.place.end()), loud));
        }
        Ok(out)
    }
}

/// Where `loud` is so, from one time to another.
fn parts((from, to): (Time, Time), loud: impl Fn(Time) -> bool) -> Vec<(Time, Time)> {
    let mut out: Vec<(Time, Time)> = Vec::new();
    let mut at = from;
    while at < to {
        let next = (at + FINE).min(to);
        if loud(at) {
            match out.last_mut() {
                Some((_, end)) if *end == at => *end = next,
                _ => out.push((at, next)),
            }
        }
        at = next;
    }
    out
}

impl Essential {
    pub fn new(session: SharedEdit) -> Self {
        Essential {
            session,
            duck: Duck::default(),
            going: None,
        }
    }

    /// The sounds that are selected.
    fn chosen(&self) -> Vec<Clip> {
        let session = self.session.lock();
        let Some(t) = session.timeline() else {
            return Vec::new();
        };
        let own = session.chosen().into_iter().filter_map(|c| {
            let (track, clip) = t.clip(&c)?;
            let is = t.tracks[track].info.kind == TrackKind::Audio;
            is.then(|| clip.clone())
        });
        own.collect()
    }

    /// `none`, one of the four, `mixed`, or `nothing`.
    fn kind(&self, stage: &Stage) -> String {
        let all = self.chosen();
        let mut kinds = all.iter().map(|c| kind_of(stage, &c.path));
        let Some(first) = kinds.next() else {
            return "nothing".to_owned();
        };
        match kinds.all(|k| k == first) {
            true => first,
            false => "mixed".to_owned(),
        }
    }

    fn paths(&self) -> Vec<PrimPath> {
        self.chosen().into_iter().map(|c| c.path).collect()
    }

    /// Gives something of all of them the same value.
    fn set_all(&self, cx: &mut PanelContext<'_>, attr: &'static str, value: &Of) {
        let one = |clip| (clip, attr, Time::ZERO, value.clone());
        let all: Vec<Change> = self.paths().into_iter().map(one).collect();
        if let Some((id, params)) = handles::written(&all) {
            cx.invoke_with(id, params);
        }
    }

    /// The level of a clip where the playhead is, or at the nearest end of it.
    fn level(&self, stage: &Stage, clip: &Clip) -> (Time, f64) {
        let now = self.session.lock().playhead();
        let now = now.clamp(clip.place.start(), clip.place.end());
        let own = clip.place.clip_time(now);
        let view = stage.prim(&clip.path);
        let level = view.and_then(|v| {
            let fixed = v.value(LEVEL).and_then(Of::as_f64);
            bae_media::mix::level_at(&v, LEVEL, own).or(fixed)
        });
        (own, level.unwrap_or(0.0).max(SILENT))
    }

    fn volumes(&self, stage: &Stage, to: f64) -> Vec<Change> {
        let to = if to <= SILENT { f64::NEG_INFINITY } else { to };
        let all = self.chosen();
        let one = |c: &Clip| {
            let (at, _) = self.level(stage, c);
            (c.path.clone(), LEVEL, at, Of::Float(to))
        };
        all.iter().map(one).collect()
    }

    /// Does `work` on a thread of its own, and then what it says.
    fn listen(
        &self,
        cx: &mut PanelContext<'_>,
        work: impl FnOnce(Ears) -> Result<Vec<Invocation>, MediaError> + Send + 'static,
    ) {
        let Some(actions) = cx.resources.get::<Actions>().cloned() else {
            return;
        };
        let ears = Ears::new(cx);
        let work = move || match work(ears) {
            Ok(all) => all.into_iter().for_each(|inv| actions.send(inv)),
            Err(why) => {
                let text = json!({ "text": why.to_string() });
                actions.send(Invocation::with_params(NOTICE, text));
            }
        };
        cx.notice("Listening to the clips…");
        let thread = std::thread::Builder::new().name("essential-sound".into());
        if let Err(why) = thread.spawn(work) {
            cx.notice(why.to_string());
        }
    }

    /// Each as loud as its kind usually is.
    fn match_loudness(&self, cx: &mut PanelContext<'_>) {
        let own = self.chosen();
        let own = own.iter().filter_map(|c| {
            let kind = kind_of(cx.stage, &c.path);
            let wanted = KINDS.iter().find(|(own, ..)| *own == kind)?.2;
            Some((Sound::of(cx.stage, c)?, wanted))
        });
        let (sounds, wanted): (Vec<Sound>, Vec<f64>) = own.unzip();
        if sounds.is_empty() {
            return cx.notice("No sound of a file is selected.");
        }
        self.listen(cx, move |ears| {
            let loud = ears.loudness(&sounds)?;
            let all = sounds.iter().zip(wanted).zip(loud);
            let changes = all.filter_map(|((s, wanted), loud)| {
                let gain = ((wanted - loud?) * 10.0).round() / 10.0;
                Some((s.clip.clone(), GAIN, Time::ZERO, Of::Float(gain)))
            });
            let changes: Vec<Change> = changes.collect();
            let done = handles::written(&changes);
            let done = done.map(|(id, params)| Invocation::with_params(id, params));
            let silent = || {
                let text = tr("There is nothing to be heard in them.");
                Invocation::with_params(NOTICE, json!({ "text": text }))
            };
            Ok(vec![done.unwrap_or_else(silent)])
        });
    }

    /// Keyframes that make them quieter while another kind is heard.
    fn generate(&self, cx: &mut PanelContext<'_>) {
        let own = self.paths();
        let duck = self.duck;
        let others = {
            let session = self.session.lock();
            let Some(t) = session.timeline() else { return };
            // (What is not heard makes nothing quieter.)
            let heard = |track: usize| {
                let info = &t.tracks[track].info;
                info.kind == TrackKind::Audio && !info.muted
            };
            let all = t.clips().filter(|(track, c)| heard(*track) && c.enabled);
            let all = all.filter(|(_, c)| !own.contains(&c.path));
            let all = all.filter(|(_, c)| kind_of(cx.stage, &c.path) == duck.against);
            let all = all.filter_map(|(_, c)| Sound::of(cx.stage, c));
            all.collect::<Vec<_>>()
        };
        if own.is_empty() || others.is_empty() {
            return cx.notice("There is no clip of the kind that is to be heard over it.");
        }
        let least = -16.0 - 2.4 * duck.sensitivity.clamp(0.0, 10.0);
        self.listen(cx, move |ears| {
            let parts = ears.heard(&others, least)?;
            let clips = own.iter().map(|clip| json!({"clip": clip, "parts": parts}));
            let clips: Vec<_> = clips.collect();
            let fade = Time::from_seconds(duck.fades.max(0.0) / 1000.0);
            let params = json!({"clips": clips, "by": duck.by, "fade": fade});
            Ok(vec![Invocation::with_params("clip.duck", params)])
        });
    }

    /// What a control says that is the same for all of the clips.
    fn same(&self, one: impl Fn(&Clip) -> Value) -> Is {
        let all = self.chosen();
        let mut all = all.iter().map(one);
        let Some(first) = all.next() else {
            return Is::NotDone;
        };
        match all.all(|v| v == first) {
            true => Is::Now(first),
            false => Is::Mixed,
        }
    }
}

impl Side for Essential {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        if let Some((id, value)) = &self.going
            && *id == control.id
        {
            return Is::Now(value.clone());
        }
        let id = control.id;
        let text = |v: &str| Is::Now(Value::Text(v.to_owned()));
        let kind = self.kind(cx.stage);
        if id == "kind" {
            return text(&kind);
        }
        if kind == "nothing" {
            return Is::NotDone;
        }
        for (switch, part, more) in SWITCHES {
            if id == switch {
                return self.same(|c| Value::On(switched(cx.stage, &c.path, part).is_some()));
            }
            if id == more {
                let first = FIRST.iter().find(|(own, _)| *own == part);
                return self.same(|c| {
                    let own = switched(cx.stage, &c.path, part);
                    match (first, own) {
                        (None, own) => Value::Number(own.map_or(5.0, |(amount, _)| amount)),
                        (Some((_, first)), own) => {
                            let own = own.map(|(_, preset)| preset);
                            Value::Text(own.unwrap_or_else(|| (*first).to_owned()))
                        }
                    }
                });
            }
        }
        if KINDS.iter().any(|(own, ..)| *own == id) {
            return Is::Now(Value::On(false));
        }
        match id {
            "clear_kind" | "auto_match" | "keyframes" => Is::Now(Value::On(false)),
            "ducking" => Is::Now(Value::On(self.duck.on)),
            "duck_against" => text(self.duck.against),
            "sensitivity" => Is::Now(Value::Number(self.duck.sensitivity)),
            "duck_by" => Is::Now(Value::Number(self.duck.by)),
            "fades" => Is::Now(Value::Number(self.duck.fades)),
            "volume" => self.same(|c| Value::Number(self.level(cx.stage, c).1)),
            "mute" => self.same(|c| Value::On(!c.enabled)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, step: Step) {
        let id = control.id;
        self.going = None;
        if id == "volume" {
            let to = value.number().filter(|_| step != Step::Back);
            let changes = to.map_or(Vec::new(), |to| self.volumes(cx.stage, to));
            if let Some((id, params)) = handles::written(&changes).filter(|_| step == Step::Done) {
                cx.invoke_with(id, params);
            }
            let mut session = self.session.lock();
            match step {
                Step::Going => {
                    for (of, _, _, value) in &changes {
                        let Some(value) = value.as_f64() else {
                            continue;
                        };
                        let (of, knob) = (of.clone(), bae_media::mix::Knob::Level);
                        session
                            .transport
                            .hold(bae_media::mix::Held { of, knob, value });
                    }
                    self.going = Some((id, value));
                }
                Step::Done => session.transport.let_go(),
                Step::Back => session.transport.take_back(),
            }
            return;
        }
        match step {
            Step::Going => return self.going = Some((id, value)),
            Step::Back => return,
            Step::Done => {}
        }
        let number = value.number();
        match (id, number) {
            ("ducking", _) => return self.duck.on = value == Value::On(true),
            ("duck_against", _) => {
                let own = KINDS.iter().find(|(own, ..)| value.text() == Some(*own));
                self.duck.against = own.map_or(self.duck.against, |(own, ..)| *own);
                return;
            }
            ("sensitivity", Some(to)) => return self.duck.sensitivity = to,
            ("duck_by", Some(to)) => return self.duck.by = to,
            ("fades", Some(to)) => return self.duck.fades = to,
            ("mute", _) => {
                let on = Of::Bool(value != Value::On(true));
                return self.set_all(cx, "enabled", &on);
            }
            _ => {}
        }
        for (switch, part, more) in SWITCHES {
            let mut params = json!({"clips": self.paths(), "part": part});
            match &value {
                Value::On(on) if id == switch => params["on"] = json!(on),
                Value::Number(amount) if id == more => params["amount"] = json!(amount),
                Value::Text(preset) if id == more => params["preset"] = json!(preset),
                _ => continue,
            }
            // (After Effects has none of these three.)
            let own = match part {
                "noise" => "BAE DeNoise",
                "ess" => "BAE DeEsser",
                "echo" => "BAE DeReverb",
                _ => "",
            };
            if let Some(own) = bae_effects::premiere::sound(own) {
                params["definition"] = json!(own.definition());
            }
            return cx.invoke_with("clip.sound_part", params);
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "clear_kind" => self.set_all(cx, KIND, &Of::Enum("none".to_owned())),
            "auto_match" => self.match_loudness(cx),
            "keyframes" => self.generate(cx),
            kind if KINDS.iter().any(|(own, ..)| *own == kind) => {
                self.set_all(cx, KIND, &Of::Enum(kind.to_owned()));
            }
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        // (One line, as high as the table has it.)
        let mut write = |text: &str, ink| {
            let size = egui::vec2(ui.available_width(), LINE);
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let (at, font) = (rect.left_center(), theme::body());
            ui.painter().text(at, Align2::LEFT_CENTER, text, font, ink);
        };
        match part.id {
            "clip" => {
                let all = self.chosen();
                let text = match &all[..] {
                    [] => tr("No clip is selected").to_owned(),
                    [one] => {
                        let of = one.source.as_ref().unwrap_or(&one.path);
                        crate::name_of(cx.stage, of)
                    }
                    all => format!("{} ×{}", tr("Clip"), all.len()),
                };
                write(&text, colors::TEXT_DIM);
            }
            "kind" => {
                let kind = self.kind(cx.stage);
                let name = KINDS.iter().find(|(own, ..)| *own == kind);
                write(
                    tr(name.map_or("", |(_, name, _)| *name)),
                    colors::TEXT_STRONG,
                );
            }
            _ => {
                let habits = self.session.lock().habits;
                return still::own(ui, habits, part);
            }
        }
        true
    }

    fn rows(&self, _: &PanelContext<'_>, part: &Part) -> usize {
        still::rows(part).len()
    }

    fn row(&self, _: &PanelContext<'_>, part: &Part, i: usize) -> Row {
        still::rows(part).swap_remove(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_is_loud() {
        let at = |n: i64| Time(FINE.0 * n);
        let loud = |t: Time| [2, 3, 7].contains(&(t.0 / FINE.0));
        let end = at(7) + Time(5);
        let all = parts((Time::ZERO, end), loud);
        assert_eq!(all, [(at(2), at(4)), (at(7), end)]);
    }
}
