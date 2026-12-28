//! Text and shapes made in a sequence (Premiere's graphics): each is a comp of its own under the
//! sequence, `graphics/<name>`, and a clip that shows it. So it can be opened and animated as
//! every comp (`docs/spec/pr/edit-model.md`, 5.5).

use std::sync::Arc;

use bae_app::Registry;
use bae_edit::Timeline;
use bae_edit::captions::Look;
use bae_edit::commands::{DeleteClips, PlaceClip};
use bae_edit::query::{Clip, GRAPHICS, SequenceInfo, TrackKind};
use bae_model::{
    Command, CommandError, EffectDef, LineOrientation, PrimPath, Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comp::CreateComp;
use crate::effect::{ApplyEffect, ApplyEffectParams};
use crate::query;
use crate::text::CreateText;
use crate::util::{child, ensure_folder, fail, set};

/// How long a new one is, and how large its letters are (PR-PROGRAM-MONITOR-401,
/// PR-PROPERTIES-108).
pub const USUAL: Time = Time(5 * Time::FLICKS_PER_SECOND);
pub const SIZE: f64 = 100.0;
/// As far as its clip can be made longer.
const MOST: Time = Time(3600 * Time::FLICKS_PER_SECOND);

/// Whether a comp is a graphic of a sequence.
pub fn is_graphic(stage: &Stage, comp: &PrimPath) -> bool {
    bae_edit::graphics::sequence_of(stage, comp).is_some()
}

/// The text layers of a comp from the top to the bottom, with what they say at first.
pub fn texts(stage: &Stage, comp: &PrimPath) -> Vec<(PrimPath, String)> {
    let layers = stage.children(&query::layers_folder(comp)).into_iter();
    let own = layers.filter_map(|layer| {
        let view = stage.prim(&layer)?;
        if view.value("kind").and_then(Value::as_str) != Some("text") {
            return None;
        }
        let spec = view.attr(crate::text::SOURCE)?;
        let first = spec.keyframes.values().next().map(|k| &k.value);
        let Some(Value::TextDocument(doc)) = first.or(spec.value.as_ref()) else {
            return None;
        };
        Some((layer, doc.text.clone()))
    });
    own.collect()
}

pub struct AddText;

#[derive(Deserialize, JsonSchema)]
pub struct AddTextParams {
    pub sequence: PrimPath,
    /// When it begins.
    pub at: Time,
    pub text: String,
    #[serde(default)]
    pub vertical: bool,
    /// A clip that shows a graphic already: another layer of that.
    pub clip: Option<PrimPath>,
    /// Five seconds when left out, never into the next clip.
    pub duration: Option<Time>,
    /// Where its first line begins, in the frame; its middle when left out.
    pub position: Option<[f64; 2]>,
    pub font: Option<String>,
    /// 100 when left out.
    pub size: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AddTextOutput {
    pub comp: PrimPath,
    pub clip: PrimPath,
    pub layer: PrimPath,
}

impl Command for AddText {
    type Params = AddTextParams;
    type Output = AddTextOutput;
    const ID: &'static str = "graphic.add_text";
    const TITLE: &'static str = "New Text Layer";
    const DESCRIPTION: &'static str = "Put text into a sequence as a graphic: a comp of its own that a clip shows on the first video track above all that is there. Or as another layer of the graphic that `clip` shows.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: AddTextParams,
    ) -> Result<AddTextOutput, CommandError> {
        let name = named(&p.text);
        let there = (&p.sequence, p.clip.as_ref(), p.at, p.duration);
        let Home { comp, clip, size } = home(tx, there, &name)?;
        let middle = size.map(|side| side / 2.0);
        let orientation = match p.vertical {
            true => LineOrientation::Vertical,
            false => LineOrientation::Horizontal,
        };
        let text = json!({
            "comp": comp, "text": p.text, "position": p.position.unwrap_or(middle),
            "font": p.font, "font_size": p.size.unwrap_or(SIZE),
            "line_orientation": orientation,
        });
        let layer = CreateText.run(tx, params(text)?)?.path;
        Ok(AddTextOutput { comp, clip, layer })
    }
}

/// A rectangle, an ellipse or a polygon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outline {
    #[default]
    Rectangle,
    Ellipse,
    Polygon,
}

pub struct AddOutline;

#[derive(Deserialize, JsonSchema)]
pub struct AddOutlineParams {
    pub sequence: PrimPath,
    /// When it begins.
    pub at: Time,
    #[serde(default)]
    pub kind: Outline,
    /// A clip that shows a graphic already: another layer of that.
    pub clip: Option<PrimPath>,
    /// Five seconds when left out, never into the next clip.
    pub duration: Option<Time>,
    /// Its left and upper edge, its width and its height in the frame; in the middle, a third
    /// of the frame high, when left out.
    pub place: Option<[f64; 4]>,
    /// Red, green, blue and how much of them, 0 to 1; a light grey when left out.
    pub color: Option<[f64; 4]>,
}

impl Command for AddOutline {
    type Params = AddOutlineParams;
    type Output = AddTextOutput;
    const ID: &'static str = "graphic.add_shape";
    const TITLE: &'static str = "New Shape Layer";
    const DESCRIPTION: &'static str = "Put a rectangle, an ellipse or a polygon into a sequence as a graphic: a comp of its own that a clip shows on the first video track above all that is there. Or as another layer of the graphic that `clip` shows.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: AddOutlineParams,
    ) -> Result<AddTextOutput, CommandError> {
        let name = crate::names::localized(match p.kind {
            Outline::Rectangle => "Rectangle",
            Outline::Ellipse => "Ellipse",
            Outline::Polygon => "Polygon",
        });
        let there = (&p.sequence, p.clip.as_ref(), p.at, p.duration);
        let Home { comp, clip, size } = home(tx, there, name)?;
        let usual = || {
            let side = size[1] / 3.0;
            let wide = match p.kind {
                Outline::Rectangle => side * 16.0 / 9.0,
                _ => side,
            };
            [(size[0] - wide) / 2.0, side, wide, side]
        };
        let [left, top, wide, high] = p.place.unwrap_or_else(usual);
        let (wide, high) = (wide.abs().max(1.0), high.abs().max(1.0));
        // (From the middle of the frame.)
        let middle = [left + (wide - size[0]) / 2.0, top + (high - size[1]) / 2.0];
        let mut shape = json!({
            "comp": comp, "name": name, "center_anchor": true, "position": middle,
            "kind": "rect", "size": [wide, high],
            "fill": { "color": p.color.unwrap_or([0.8, 0.8, 0.8, 1.0]) },
        });
        match p.kind {
            Outline::Rectangle => {}
            Outline::Ellipse => shape["kind"] = json!("ellipse"),
            Outline::Polygon => {
                shape["kind"] = json!("polygon");
                shape["points"] = json!(6.0);
                shape["outer_radius"] = json!(wide.min(high) / 2.0);
            }
        }
        let layer = crate::shape::AddShape.run(tx, params(shape)?)?.layer;
        Ok(AddTextOutput { comp, clip, layer })
    }
}

/// The comp something new goes into, its clip, and how large the frame is.
struct Home {
    comp: PrimPath,
    clip: PrimPath,
    size: [f64; 2],
}

/// The graphic `clip` shows, or a new one called `name` at a time of the sequence.
fn home(
    tx: &mut Transaction<'_>,
    (sequence, clip, at, duration): (&PrimPath, Option<&PrimPath>, Time, Option<Time>),
    name: &str,
) -> Result<Home, CommandError> {
    let t = timeline(tx.stage(), sequence)?;
    let s = &t.sequence;
    let size = s.size.map(f64::from);
    if let Some(clip) = clip {
        let own = t.clip(clip).and_then(|(_, c)| c.source.clone());
        let own = own.filter(|comp| is_graphic(tx.stage(), comp));
        let comp = own.ok_or_else(|| fail(format!("{clip} shows no graphic")))?;
        let clip = clip.clone();
        return Ok(Home { comp, clip, size });
    }
    let comp = new_comp(tx, s, name)?;
    let at = bae_edit::nearest_frame(s.frame_rate, at.max(Time::ZERO));
    let (track, room) = above(&t, at);
    let long = duration.unwrap_or(USUAL).max(s.frame_rate.frame_duration());
    let long = room.map_or(long, |room| long.min(room));
    let clip = put(tx, (s, track.as_ref()), &comp, (at, long))?;
    Ok(Home { comp, clip, size })
}

fn timeline(stage: &Stage, sequence: &PrimPath) -> Result<Timeline, CommandError> {
    Timeline::read(stage, sequence)
        .filter(|_| bae_edit::query::is_sequence(stage, sequence))
        .ok_or_else(|| fail(format!("{sequence} is not a sequence")))
}

/// A clip that shows `comp` on `track`, else on a new one.
fn put(
    tx: &mut Transaction<'_>,
    (s, track): (&SequenceInfo, Option<&PrimPath>),
    comp: &PrimPath,
    (at, long): (Time, Time),
) -> Result<PrimPath, CommandError> {
    let mut there = json!({
        "source": comp, "at": at, "source_in": Time::ZERO, "source_out": long,
        "sequence": s.path, "markers": false,
    });
    match track {
        Some(track) => there["video"] = json!(track),
        None => there["new_tracks"] = json!(["video"]),
    }
    let made = PlaceClip.run(tx, params(there)?)?;
    let clip = made.clips.into_iter().next();
    clip.ok_or_else(|| fail("there is no place for it"))
}

pub struct PlaceGraphic;

#[derive(Deserialize, JsonSchema)]
pub struct PlaceGraphicParams {
    pub sequence: PrimPath,
    /// What is shown: a comp, as a template has one, or anything else a clip can show.
    pub source: PrimPath,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PlaceGraphicOutput {
    pub clip: PrimPath,
}

impl Command for PlaceGraphic {
    type Params = PlaceGraphicParams;
    type Output = PlaceGraphicOutput;
    const ID: &'static str = "graphic.place";
    const TITLE: &'static str = "Place Graphic";
    const DESCRIPTION: &'static str = "Put a clip of a comp over everything that is at a time of a sequence: on the first video track above all that is there, as long as the comp is, never into the next clip.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: PlaceGraphicParams,
    ) -> Result<PlaceGraphicOutput, CommandError> {
        let t = timeline(tx.stage(), &p.sequence)?;
        let s = &t.sequence;
        let source = bae_edit::query::source(tx.stage(), &p.source);
        let source = source.ok_or_else(|| fail(format!("{} cannot be a clip", p.source)))?;
        let at = bae_edit::nearest_frame(s.frame_rate, p.at.max(Time::ZERO));
        let (track, room) = above(&t, at);
        let frame = s.frame_rate.frame_duration();
        let long = source.duration.unwrap_or(USUAL).max(frame);
        let long = room.map_or(long, |room| long.min(room));
        let clip = put(tx, (s, track.as_ref()), &p.source, (at, long))?;
        Ok(PlaceGraphicOutput { clip })
    }
}

/// What a graphic is called that says `text`.
fn named(text: &str) -> String {
    let first = text.lines().next().unwrap_or_default().trim();
    let name: String = first.chars().take(40).collect();
    match name.is_empty() {
        true => crate::names::localized("Text").to_owned(),
        false => name,
    }
}

/// What draws the shadow of a caption.
const SHADOW: &str = "ADBE Drop Shadow";

/// Captions as text of the sequence's own.
pub struct CaptionsToGraphics {
    defs: Arc<Registry<EffectDef>>,
}

impl CaptionsToGraphics {
    /// The command, reading what a shadow is from `defs`.
    pub fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self { defs }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct CaptionsToGraphicsParams {
    pub sequence: PrimPath,
    pub captions: Vec<PrimPath>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CaptionsToGraphicsOutput {
    pub clips: Vec<PrimPath>,
}

impl Command for CaptionsToGraphics {
    type Params = CaptionsToGraphicsParams;
    type Output = CaptionsToGraphicsOutput;
    const ID: &'static str = "graphic.from_captions";
    const TITLE: &'static str = "Upgrade Caption to Graphic";
    const DESCRIPTION: &'static str = "Make text layers out of captions: each becomes a graphic that looks the same at the same time, all on the lowest video track above everything that is there, and the captions are gone.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: CaptionsToGraphicsParams,
    ) -> Result<CaptionsToGraphicsOutput, CommandError> {
        let t = timeline(tx.stage(), &p.sequence)?;
        let s = &t.sequence;
        let mut own = Vec::new();
        for path in &p.captions {
            let clip = t.clip(path).map(|(_, c)| c);
            let says = clip.and_then(|c| Some((c, c.caption.clone()?)));
            own.push(says.ok_or_else(|| fail(format!("{path} is no caption")))?);
        }
        own.sort_by_key(|(c, _)| c.place.start());
        let video = t.tracks.iter().filter(|t| t.info.kind == TrackKind::Video);
        let video: Vec<&bae_edit::Track> = video.collect();
        let meets =
            |a: &Clip, b: &Clip| a.place.start() < b.place.end() && b.place.start() < a.place.end();
        let taken = |t: &&bae_edit::Track| {
            let mut all = t.clips().iter();
            all.any(|c| own.iter().any(|(o, _)| meets(c, o)))
        };
        let free = video.iter().rposition(taken).map_or(0, |taken| taken + 1);
        let track = video[free..].iter().find(|t| !t.info.locked);
        let mut track = track.map(|t| t.info.path.clone());
        let mut clips = Vec::new();
        for (caption, says) in &own {
            let look = Look::of(tx.stage(), &caption.path, s);
            let comp = new_comp(tx, s, &named(says))?;
            let (at, end) = (caption.place.start(), caption.place.end());
            let clip = put(tx, (s, track.as_ref()), &comp, (at, end - at))?;
            track = track.or_else(|| clip.parent());
            clips.push(clip);
            let text = json!({"comp": comp, "text": says, "position": [0.0, 0.0]});
            let layer = CreateText.run(tx, params(text)?)?.path;
            let doc = Value::TextDocument(Box::new(look.document(says, s)));
            set(tx, &layer, crate::text::SOURCE, doc)?;
            // (From the upper left corner of the frame, as every caption.)
            for attr in ["transform:position", "transform:anchor_point"] {
                set(tx, &layer, attr, Value::Vec3([0.0; 3]))?;
            }
            let order = bae_model::FillAndStroke::AllFillsOverAllStrokes;
            let order = Value::Enum(order.token().into());
            set(tx, &layer, crate::text::FILL_AND_STROKE, order)?;
            let known = crate::effect::find_def(&self.defs, SHADOW).is_some();
            if let Some(shadow) = look.shadow.filter(|_| known) {
                let own = [
                    (1, Value::Color(shadow.color)),
                    (2, Value::Float(shadow.opacity * 2.55)),
                    (3, Value::Float(shadow.angle)),
                    (4, Value::Float(shadow.distance)),
                    (5, Value::Float(shadow.blur)),
                ];
                let own = own.map(|(id, value)| (format!("param:{id:04}"), value));
                let effect = ApplyEffectParams {
                    layers: vec![layer],
                    match_name: SHADOW.to_owned(),
                    values: own.into_iter().collect(),
                    definition: None,
                    name: None,
                    index: None,
                };
                ApplyEffect::new(self.defs.clone()).run(tx, effect)?;
            }
        }
        let gone = json!({ "clips": p.captions });
        DeleteClips.run(tx, params(gone)?)?;
        Ok(CaptionsToGraphicsOutput { clips })
    }
}

fn params<T: serde::de::DeserializeOwned>(params: serde_json::Value) -> Result<T, CommandError> {
    serde_json::from_value(params).map_err(|e| fail(e.to_string()))
}

fn new_comp(
    tx: &mut Transaction<'_>,
    s: &SequenceInfo,
    name: &str,
) -> Result<PrimPath, CommandError> {
    let folder = child(&s.path, GRAPHICS)?;
    ensure_folder(tx, &folder)?;
    let comp = json!({
        "name": name, "parent": folder, "width": s.size[0], "height": s.size[1],
        "fps": s.frame_rate.as_f64(), "duration": MOST, "pixel_aspect": s.pixel_aspect,
    });
    let comp = CreateComp.run(tx, params(comp)?)?.path;
    set(tx, &comp, "frame_rate", Value::FrameRate(s.frame_rate))?;
    Ok(comp)
}

/// The lowest video track above all that is there at `at`, and how much room it has then until
/// its next clip (`None`: no end). No track: there has to be a new one.
fn above(t: &Timeline, at: Time) -> (Option<PrimPath>, Option<Time>) {
    let video = t.tracks.iter().filter(|t| t.info.kind == TrackKind::Video);
    let video: Vec<&bae_edit::Track> = video.collect();
    let here = |t: &&bae_edit::Track| t.clips().iter().any(|c| c.place.contains(at));
    let free = video.iter().rposition(here).map_or(0, |taken| taken + 1);
    let Some(track) = video[free..].iter().find(|t| !t.info.locked) else {
        return (None, None);
    };
    let next = track.clips().iter().map(|c| c.place.start());
    let next = { next }.find(|start| *start > at);
    (Some(track.info.path.clone()), next.map(|next| next - at))
}
