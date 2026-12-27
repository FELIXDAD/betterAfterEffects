//! Text and shapes made in a sequence (Premiere's graphics): each is a comp of its own under the
//! sequence, `graphics/<name>`, and a clip that shows it. So it can be opened and animated as
//! every comp (`docs/spec/pr/edit-model.md`, 5.5).

use bae_edit::Timeline;
use bae_edit::commands::PlaceClip;
use bae_edit::query::{GRAPHICS, SequenceInfo, TrackKind};
use bae_model::{
    Command, CommandError, LineOrientation, PrimPath, PrimType, Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comp::CreateComp;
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
    let folder = comp.parent().filter(|f| f.name() == GRAPHICS);
    let sequence = folder.and_then(|f| f.parent());
    sequence.is_some_and(|s| bae_edit::query::is_sequence(stage, &s))
        && stage.prim(comp).is_some_and(|v| v.is_a(&PrimType::COMP))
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
        let t = Timeline::read(tx.stage(), &p.sequence)
            .filter(|_| bae_edit::query::is_sequence(tx.stage(), &p.sequence))
            .ok_or_else(|| fail(format!("{} is not a sequence", p.sequence)))?;
        let s = &t.sequence;
        let (comp, clip) = match &p.clip {
            Some(clip) => {
                let own = t.clip(clip).and_then(|(_, c)| c.source.clone());
                let own = own.filter(|comp| is_graphic(tx.stage(), comp));
                let comp = own.ok_or_else(|| fail(format!("{clip} shows no graphic")))?;
                (comp, clip.clone())
            }
            None => {
                let comp = new_comp(tx, s, &p.text)?;
                let at = bae_edit::nearest_frame(s.frame_rate, p.at.max(Time::ZERO));
                let (track, room) = above(&t, at);
                let long = p
                    .duration
                    .unwrap_or(USUAL)
                    .max(s.frame_rate.frame_duration());
                let long = room.map_or(long, |room| long.min(room));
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
                (comp, clip.ok_or_else(|| fail("there is no place for it"))?)
            }
        };
        let middle = [f64::from(s.size[0]) / 2.0, f64::from(s.size[1]) / 2.0];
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

fn params<T: serde::de::DeserializeOwned>(params: serde_json::Value) -> Result<T, CommandError> {
    serde_json::from_value(params).map_err(|e| fail(e.to_string()))
}

fn new_comp(
    tx: &mut Transaction<'_>,
    s: &SequenceInfo,
    says: &str,
) -> Result<PrimPath, CommandError> {
    let folder = child(&s.path, GRAPHICS)?;
    ensure_folder(tx, &folder)?;
    let first = says.lines().next().unwrap_or_default().trim();
    let name: String = first.chars().take(40).collect();
    let name = match name.is_empty() {
        true => crate::names::localized("Text").to_owned(),
        false => name,
    };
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
