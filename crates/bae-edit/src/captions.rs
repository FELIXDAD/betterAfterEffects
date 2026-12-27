//! Captions: clips without a source on tracks of their own, over all of the picture. What one
//! says is `caption:text`; how it looks a track says for all of its captions, and each can say it
//! for itself. Moving, trimming, cutting and deleting them is what it is for every clip.

use bae_model::{
    AttrSpec, AuthorId, BoxAlign, Command, CommandError, Op, PrimPath, PrimSpec, PrimTree,
    PrimType, PrimView, Specifier, Stage, TextBox, TextDocument, Time, TimeRange, Transaction,
    Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{Edited, add_tracks, child, edit, first, free_name, sequence_with};
use crate::draft::{Draft, refuse};
use crate::place::Place;
use crate::query::{self, SequenceInfo, TrackKind};
use crate::srt::{self, Cue};
use crate::timeline::Timeline;
use crate::write::{clear, set};

/// How long a new one is (PR-TIMELINE-011).
pub const USUAL: Time = Time(3 * Time::FLICKS_PER_SECOND);
/// BAE's font for new text: what it has no letters for comes from the system's fonts.
const FONT: &str = "ArialMT";
/// The size of the letters (PR-PROPERTIES-115), on a frame whose shorter side is 1080 or less;
/// on a larger one they grow along (that was not measured).
const SIZE: f64 = 48.0;
/// How far from the edges captions stay, in parts of the frame, and where the last line's
/// baseline is.
const MARGIN: f64 = 0.05;
const BASELINE: f64 = 0.947;

const STYLE: &str = "caption:style";
const AREA: &str = "caption:area";
const OFFSET: &str = "caption:offset";
/// What a look is made of, but for the text's own style.
const OTHERS: [&str; 8] = [
    AREA,
    OFFSET,
    "caption:shadow",
    "caption:shadow_color",
    "caption:shadow_opacity",
    "caption:shadow_angle",
    "caption:shadow_distance",
    "caption:shadow_blur",
];

/// How a caption looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Its first style is that of all of it. The text is empty.
    pub text: TextDocument,
    /// Which ninth of the frame it is in: `bottom`, `top_left` …
    pub area: String,
    pub offset: [f64; 2],
    pub shadow: Option<Shadow>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: [f64; 4],
    /// Percent.
    pub opacity: f64,
    /// Degrees, 0 is up, clockwise.
    pub angle: f64,
    pub distance: f64,
    pub blur: f64,
}

impl Look {
    /// That of a caption or of a caption track.
    pub fn of(stage: &Stage, path: &PrimPath, s: &SequenceInfo) -> Self {
        let own = stage.prim(path);
        let track = path.parent().and_then(|p| stage.prim(&p));
        let track = track.filter(|v| v.is_a(&PrimType::TRACK));
        let of = |attr: &str| {
            let there = |v: &Option<PrimView<'_>>| v.as_ref()?.value(attr).cloned();
            there(&own).or_else(|| there(&track)).or_else(|| {
                let def = bae_model::schema::attr_def(&PrimType::TRACK, attr)?;
                def.default.to_value()
            })
        };
        let number = |attr: &str| of(attr).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let text = match of(STYLE) {
            Some(Value::TextDocument(doc)) => TextDocument {
                text: String::new(),
                runs: Vec::new(),
                paragraphs: Vec::new(),
                ..*doc
            },
            _ => usual(s),
        };
        let shadow = of("caption:shadow").and_then(|v| v.as_bool()) != Some(false);
        Look {
            text,
            area: of(AREA)
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| "bottom".into()),
            offset: match of(OFFSET) {
                Some(Value::Vec2(by)) => by,
                _ => [0.0; 2],
            },
            shadow: shadow.then(|| Shadow {
                color: match of("caption:shadow_color") {
                    Some(Value::Color(c)) => c,
                    _ => [0.0, 0.0, 0.0, 1.0],
                },
                opacity: number("caption:shadow_opacity"),
                angle: number("caption:shadow_angle"),
                distance: number("caption:shadow_distance"),
                blur: number("caption:shadow_blur"),
            }),
        }
    }

    /// The text as it is on the sequence's frame, from its upper left corner, in square pixels.
    /// Lines that are too long for it are broken.
    pub fn document(&self, says: &str, s: &SequenceInfo) -> TextDocument {
        let mut doc = self.text.clone();
        doc.text = says.to_owned();
        let area = self.area.as_str();
        let side = |a: &str, b: &str| area.starts_with(a) || area.ends_with(b);
        doc.paragraph.justification = match () {
            () if side("left", "_left") => "left",
            () if side("right", "_right") => "right",
            () => "center",
        }
        .to_owned();
        let align = match () {
            () if area.starts_with("top") => BoxAlign::Top,
            () if area.starts_with("bottom") => BoxAlign::Bottom,
            () => BoxAlign::Center,
        };
        let [w, h] = [f64::from(s.size[0]) * s.pixel_aspect, f64::from(s.size[1])];
        let top = h * MARGIN;
        doc.box_size = Some([w * (1.0 - 2.0 * MARGIN), h * BASELINE - top]);
        doc.box_position = Some([w * MARGIN + self.offset[0], top + self.offset[1]]);
        doc.text_box = TextBox {
            align,
            ..TextBox::default()
        };
        doc
    }
}

fn usual(s: &SequenceInfo) -> TextDocument {
    let short = f64::from(s.size[0].min(s.size[1]));
    TextDocument::new("", FONT, SIZE * (short / 1080.0).max(1.0))
}

/// What a caption track says, one after the other; what is turned off is not said.
pub fn cues(timeline: &Timeline, track: &PrimPath) -> Vec<Cue> {
    let own = timeline.tracks.iter().find(|t| t.info.path == *track);
    let shown = own.into_iter().flat_map(|t| t.stretches());
    let mut out: Vec<Cue> = Vec::new();
    for s in shown {
        let Some(text) = s.clip.caption.as_deref().filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        out.push(Cue {
            from: s.from,
            to: s.to,
            text: text.to_owned(),
        });
    }
    out
}

/// Those within `range`, as a file says them that begins with it.
pub fn within(cues: Vec<Cue>, range: TimeRange) -> Vec<Cue> {
    let inside = |c: Cue| Cue {
        from: c.from.max(range.start) - range.start,
        to: c.to.min(range.end) - range.start,
        text: c.text,
    };
    let all = cues.into_iter().map(inside);
    all.filter(|c| c.from < c.to).collect()
}

/// Turns every caption track of a project off that is about to be made into a film without them.
pub fn hide(stage: &mut Stage) -> Result<(), CommandError> {
    let all = stage.prims_of(&PrimType::TRACK).to_vec();
    let is = |t: &&PrimPath| {
        let kind = stage
            .prim(t)
            .and_then(|v| Some(v.value("track_kind")?.as_str()? == "caption"));
        kind == Some(true)
    };
    let own: Vec<PrimPath> = all.iter().filter(is).cloned().collect();
    let done = stage.transact(&AuthorId::system(), "Export", |tx| {
        own.iter()
            .try_for_each(|track| set(tx, track, "enabled", Value::Bool(false)))
    });
    done.map(|_| ())
}

fn failed(e: impl Into<String>) -> CommandError {
    CommandError::Failed(e.into())
}

/// The caption track that is meant: `track`, the first there is, or a new one.
fn track_for(
    tx: &mut Transaction<'_>,
    sequence: &PrimPath,
    track: Option<PrimPath>,
) -> Result<PrimPath, CommandError> {
    let all = query::tracks(tx.stage(), sequence);
    let mut own = all.into_iter().filter(|t| t.kind == TrackKind::Caption);
    if let Some(track) = track {
        let there = own.any(|t| t.path == track);
        return there
            .then(|| track.clone())
            .ok_or_else(|| failed(format!("{track} is not a caption track of the sequence")));
    }
    match own.next() {
        Some(first) => Ok(first.path),
        None => new_track(tx, sequence),
    }
}

fn new_track(tx: &mut Transaction<'_>, sequence: &PrimPath) -> Result<PrimPath, CommandError> {
    let new = add_tracks(tx, sequence, TrackKind::Caption, 1, None)?.pop();
    new.ok_or_else(|| failed("no caption track"))
}

#[derive(Debug, Serialize)]
pub struct Captioned {
    pub track: PrimPath,
    pub clips: Vec<PrimPath>,
}

pub struct AddCaption;

#[derive(Deserialize, JsonSchema)]
pub struct AddCaptionParams {
    pub sequence: PrimPath,
    /// A caption track; the first one when left out, a new one where there is none.
    pub track: Option<PrimPath>,
    pub at: Time,
    /// Three seconds when left out; never into the next caption.
    pub duration: Option<Time>,
    pub text: String,
}

impl Command for AddCaption {
    type Params = AddCaptionParams;
    type Output = Captioned;
    const ID: &'static str = "caption.add";
    const TITLE: &'static str = "Add Caption";
    const DESCRIPTION: &'static str = "Put a caption on a caption track of a sequence, from a time on until its end or the next caption. Refused where there is one already.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: AddCaptionParams,
    ) -> Result<Captioned, CommandError> {
        if !query::is_sequence(tx.stage(), &p.sequence) {
            return Err(failed(format!("{} is not a sequence", p.sequence)));
        }
        let track = track_for(tx, &p.sequence, p.track)?;
        let clip = edit(tx, &track, |draft| {
            let own = draft.track(&track)?;
            draft.unlocked(own)?;
            let at = draft.snap(p.at).max(Time::ZERO);
            let clips = draft.timeline().tracks[own].clips();
            if clips
                .iter()
                .any(|c| c.place.start() <= at && at < c.place.end())
            {
                return refuse("there is a caption already");
            }
            let next = clips.iter().map(|c| c.place.start()).find(|t| *t > at);
            let frame = draft.timeline().sequence.frame_rate.frame_duration();
            let long = p.duration.unwrap_or(USUAL);
            let to = draft.snap(at + long).max(draft.snap(at + frame));
            let to = next.map_or(to, |next| to.min(next));
            let piece = draft.new_clip(None, Place::new(at, Time::ZERO, to - at), None);
            let path = draft.path(own, &piece);
            draft.put(own, piece);
            Ok(path)
        })?;
        set(tx, &clip, "caption:text", Value::String(p.text))?;
        Ok(Captioned {
            track,
            clips: vec![clip],
        })
    }
}

pub struct ImportCaptions;

#[derive(Deserialize, JsonSchema)]
pub struct ImportParams {
    pub sequence: PrimPath,
    /// What the file says: SubRip (.srt) or WebVTT (.vtt).
    pub file: String,
    /// The caption track they replace; a new one when left out.
    pub track: Option<PrimPath>,
    /// When the file begins in the sequence.
    #[serde(default)]
    pub at: Time,
}

impl Command for ImportCaptions {
    type Params = ImportParams;
    type Output = Captioned;
    const ID: &'static str = "caption.import";
    const TITLE: &'static str = "Import Captions";
    const DESCRIPTION: &'static str =
        "Make a caption track of a subtitle file, each line a caption, on whole frames.";

    fn run(&self, tx: &mut Transaction<'_>, p: ImportParams) -> Result<Captioned, CommandError> {
        let Some(s) = query::sequence(tx.stage(), &p.sequence) else {
            return Err(failed(format!("{} is not a sequence", p.sequence)));
        };
        let cues = on_frames(srt::read(&p.file), &s, p.at);
        if cues.is_empty() {
            return Err(failed("no captions in the file"));
        }
        let timeline = sequence_with(tx.stage(), &p.sequence)?;
        let mut draft = Draft::new(tx.stage(), &timeline);
        let new: Vec<PrimTree> = cues.into_iter().map(|c| tree(draft.name(), c)).collect();
        let track = match p.track {
            None => child(
                &p.sequence,
                &free_name(tx, &p.sequence, TrackKind::Caption.as_str()),
            )?,
            Some(track) => {
                let track = track_for(tx, &p.sequence, Some(track))?;
                edit(tx, &track, |draft| {
                    let own = draft.track(&track)?;
                    draft.unlocked(own)?;
                    draft.pieces(own).clear();
                    Ok(())
                })?;
                track
            }
        };
        let clips = new.iter().map(|c| child(&track, &c.name));
        let clips = clips.collect::<Result<Vec<_>, _>>()?;
        if tx.stage().has_prim(&track) {
            for (clip, tree) in clips.iter().zip(new) {
                restore(tx, clip, tree)?;
            }
        } else {
            // (All of it at once: a long film has thousands.)
            let mut own = PrimTree {
                name: track.name().to_owned(),
                spec: spec(PrimType::TRACK),
                children: new,
            };
            let kind = Value::Enum(TrackKind::Caption.as_str().to_owned());
            say(&mut own.spec, "track_kind", kind);
            restore(tx, &track, own)?;
        }
        Ok(Captioned { track, clips })
    }
}

fn spec(prim_type: PrimType) -> PrimSpec {
    PrimSpec {
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        ..PrimSpec::default()
    }
}

fn say(spec: &mut PrimSpec, attr: &str, value: Value) {
    let own = AttrSpec {
        value: Some(value),
        ..AttrSpec::default()
    };
    spec.attrs.insert(attr.into(), own);
}

/// A caption as a prim called `name`.
fn tree(name: String, cue: Cue) -> PrimTree {
    let mut own = spec(PrimType::CLIP);
    say(&mut own, "anchor", Value::Time(cue.from));
    say(&mut own, "tail", Value::Time(cue.to - cue.from));
    say(&mut own, "caption:text", Value::String(cue.text));
    PrimTree {
        name,
        spec: own,
        children: Vec::new(),
    }
}

fn restore(tx: &mut Transaction<'_>, path: &PrimPath, tree: PrimTree) -> Result<(), CommandError> {
    let path = path.clone();
    let index = None;
    tx.apply(Op::RestorePrim { path, tree, index })?;
    Ok(())
}

/// On whole frames of the sequence, one at a time: where the next one begins one ends, and what
/// begins together is said together.
fn on_frames(cues: Vec<Cue>, s: &SequenceInfo, at: Time) -> Vec<Cue> {
    let frame = |t: Time| crate::nearest_frame(s.frame_rate, (t + at).max(Time::ZERO));
    let mut out: Vec<Cue> = Vec::with_capacity(cues.len());
    for c in cues {
        let from = frame(c.from);
        let to = frame(c.to).max(frame(c.from + s.frame_rate.frame_duration()));
        if let Some(last) = out.last_mut() {
            if last.from == from {
                last.text += "\n";
                last.text += &c.text;
                last.to = last.to.max(to);
                continue;
            }
            last.to = last.to.min(from);
        }
        out.push(Cue {
            from,
            to,
            text: c.text,
        });
    }
    out
}

pub struct WriteCaptions;

#[derive(Deserialize, JsonSchema)]
pub struct WriteParams {
    pub captions: Vec<Said>,
}

#[derive(Deserialize, JsonSchema)]
pub struct Said {
    pub clip: PrimPath,
    pub text: String,
}

impl Command for WriteCaptions {
    type Params = WriteParams;
    type Output = ();
    const ID: &'static str = "caption.write";
    const TITLE: &'static str = "Edit Captions";
    const DESCRIPTION: &'static str =
        "Set what captions say. A line break in the text is one in the picture.";

    fn run(&self, tx: &mut Transaction<'_>, p: WriteParams) -> Result<(), CommandError> {
        for c in p.captions {
            caption(tx.stage(), &c.clip)?;
            unlocked(tx.stage(), &c.clip)?;
            let text = c.text.replace("\r\n", "\n").replace('\r', "\n");
            set(tx, &c.clip, "caption:text", Value::String(text))?;
        }
        Ok(())
    }
}

/// What the caption says; an error where `clip` is none.
fn caption(stage: &Stage, clip: &PrimPath) -> Result<String, CommandError> {
    let track = clip.parent().and_then(|t| stage.prim(&t));
    let on = track.and_then(|v| Some(v.value("track_kind")?.as_str()? == "caption"));
    let known = query::clip(stage, clip, 0).filter(|_| on == Some(true));
    let known = known.ok_or_else(|| failed(format!("{clip} is not a caption")))?;
    Ok(known.caption.as_deref().unwrap_or_default().to_owned())
}

fn unlocked(stage: &Stage, clip: &PrimPath) -> Result<(), CommandError> {
    let track = clip.parent().and_then(|t| stage.prim(&t));
    let locked = track.and_then(|v| v.value("locked")?.as_bool());
    match locked {
        Some(true) => Err(failed("the track is locked")),
        _ => Ok(()),
    }
}

pub struct SplitCaption;

#[derive(Deserialize, JsonSchema)]
pub struct SplitParams {
    pub clip: PrimPath,
    /// A time within it; its middle when left out.
    pub at: Option<Time>,
    /// What the first and the second half say; both all of it when left out.
    pub texts: Option<[String; 2]>,
}

impl Command for SplitCaption {
    type Params = SplitParams;
    type Output = Edited;
    const ID: &'static str = "caption.split";
    const TITLE: &'static str = "Split Caption";
    const DESCRIPTION: &'static str = "Cut a caption in two that follow each other.";

    fn run(&self, tx: &mut Transaction<'_>, p: SplitParams) -> Result<Edited, CommandError> {
        caption(tx.stage(), &p.clip)?;
        let track = p.clip.parent().ok_or_else(|| failed("not a caption"))?;
        let own = query::clip(tx.stage(), &p.clip, 0).ok_or_else(|| failed("not a caption"))?;
        let (from, to) = (own.place.start(), own.place.end());
        let at = p.at.unwrap_or(Time(from.0.midpoint(to.0)));
        let rest = edit(tx, &track, |draft| {
            let own = draft.track(&track)?;
            draft.unlocked(own)?;
            let at = draft.snap(at);
            if at <= from || at >= to || !draft.split(own, at) {
                return refuse("it is too short to be split there");
            }
            let mut pieces = draft.pieces(own).iter();
            let rest = pieces.find(|p| p.place.start() == at).cloned();
            Ok(rest.map(|rest| draft.path(own, &rest)))
        })?;
        let mut clips = vec![p.clip];
        clips.extend(rest);
        if let Some(texts) = p.texts {
            for (clip, text) in clips.iter().zip(texts) {
                set(tx, clip, "caption:text", Value::String(text))?;
            }
        }
        Ok(Edited { clips, by: None })
    }
}

pub struct MergeCaptions;

#[derive(Deserialize, JsonSchema)]
pub struct MergeParams {
    /// Two or more of the same track with none in between.
    pub clips: Vec<PrimPath>,
}

impl Command for MergeCaptions {
    type Params = MergeParams;
    type Output = Edited;
    const ID: &'static str = "caption.merge";
    const TITLE: &'static str = "Merge Captions";
    const DESCRIPTION: &'static str = "Make one caption of several that follow each other: from where the first begins to where the last ends, saying all of it. It looks as the first one does.";

    fn run(&self, tx: &mut Transaction<'_>, p: MergeParams) -> Result<Edited, CommandError> {
        for clip in &p.clips {
            caption(tx.stage(), clip)?;
        }
        let timeline = sequence_with(tx.stage(), first(&p.clips)?)?;
        let places = p.clips.iter().filter_map(|c| timeline.place_of(c));
        let mut places: Vec<(usize, usize)> = places.collect();
        places.sort_unstable();
        places.dedup();
        let follow = |w: &[(usize, usize)]| w[0].0 == w[1].0 && w[0].1 + 1 == w[1].1;
        if places.len() < 2 || !places.windows(2).all(follow) {
            return Err(failed("those are not captions that follow each other"));
        }
        let said = places.iter().filter_map(|at| {
            let text = timeline.clip_at(*at).caption.as_deref()?.trim();
            (!text.is_empty()).then_some(text)
        });
        let text = said.collect::<Vec<_>>().join(" ");
        let (one, last) = (places[0], places[places.len() - 1]);
        let clip = timeline.clip_at(one).path.clone();
        edit(tx, &clip, |draft| {
            draft.unlocked(one.0)?;
            let place = draft.timeline().clip_at(one).place;
            let to = draft.timeline().clip_at(last).place.end();
            draft.take(&places[1..]);
            if let Some((track, i)) = draft.find(one) {
                draft.pieces(track)[i].place.tail = to - place.anchor;
            }
            Ok(())
        })?;
        set(tx, &clip, "caption:text", Value::String(text))?;
        Ok(Edited {
            clips: vec![clip],
            by: None,
        })
    }
}

pub struct StyleCaptions;

/// What is left out stays as it is.
#[derive(Default, Deserialize, JsonSchema)]
pub struct StyleParams {
    /// Captions; or caption tracks, for all captions that do not say it themselves.
    pub of: Vec<PrimPath>,
    /// Everything as it is for a new track, or as the caption's track has it, before the rest.
    #[serde(default)]
    pub reset: bool,
    /// All captions of the tracks look so, those too that had a look of their own.
    #[serde(default)]
    pub all: bool,
    /// PostScript name.
    pub font: Option<String>,
    pub size: Option<f64>,
    pub color: Option<[f64; 4]>,
    /// The width of the outline in pixels; 0: none.
    pub stroke: Option<f64>,
    pub stroke_color: Option<[f64; 4]>,
    /// 1/1000 em.
    pub tracking: Option<f64>,
    /// Pixels; 0: by the size.
    pub leading: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// top_left, top, top_right, left, center, right, bottom_left, bottom or bottom_right.
    pub area: Option<String>,
    pub offset: Option<[f64; 2]>,
    pub shadow: Option<bool>,
    pub shadow_color: Option<[f64; 4]>,
    pub shadow_opacity: Option<f64>,
    pub shadow_angle: Option<f64>,
    pub shadow_distance: Option<f64>,
    pub shadow_blur: Option<f64>,
}

impl StyleParams {
    /// The style of the text; `None`: nothing of it is asked for.
    fn text(&self, was: &TextDocument) -> Option<TextDocument> {
        let mut doc = was.clone();
        let s = &mut doc.style;
        if let Some(font) = &self.font {
            s.font.clone_from(font);
        }
        if let Some(size) = self.size {
            s.font_size = size.clamp(1.0, 1296.0);
        }
        if let Some(color) = self.color {
            s.fill_color = color;
        }
        if let Some(wide) = self.stroke {
            s.stroke_width = wide.clamp(0.0, 1000.0);
        }
        if let Some(color) = self.stroke_color {
            s.stroke_off_color = Some(color);
        }
        if self.stroke.is_some() || self.stroke_color.is_some() {
            let color = s.stroke_off_color.or(s.stroke_color);
            let color = color.unwrap_or([0.0, 0.0, 0.0, 1.0]);
            (s.stroke_off_color, s.stroke_color) = match s.stroke_width > 0.0 {
                true => (None, Some(color)),
                false => (Some(color), None),
            };
        }
        if let Some(tracking) = self.tracking {
            s.tracking = tracking;
        }
        if let Some(leading) = self.leading {
            s.leading = (leading > 0.0).then_some(leading);
        }
        if let Some(bold) = self.bold {
            s.faux_bold = bold;
        }
        if let Some(italic) = self.italic {
            s.faux_italic = italic;
        }
        (doc != *was).then_some(doc)
    }

    fn others(&self) -> Vec<(&'static str, Value)> {
        let number = |v: Option<f64>| v.map(Value::Float);
        let all = [
            (AREA, self.area.clone().map(Value::Enum)),
            (OFFSET, self.offset.map(Value::Vec2)),
            (OTHERS[2], self.shadow.map(Value::Bool)),
            (OTHERS[3], self.shadow_color.map(Value::Color)),
            (OTHERS[4], number(self.shadow_opacity)),
            (OTHERS[5], number(self.shadow_angle)),
            (OTHERS[6], number(self.shadow_distance)),
            (OTHERS[7], number(self.shadow_blur)),
        ];
        let said = all.into_iter().filter_map(|(attr, v)| Some((attr, v?)));
        said.collect()
    }
}

impl Command for StyleCaptions {
    type Params = StyleParams;
    type Output = ();
    const ID: &'static str = "caption.style";
    const TITLE: &'static str = "Caption Style";
    const DESCRIPTION: &'static str = "Set how captions look: font, size, color, outline, shadow and where they are. For a caption track it is how all of its captions look.";

    fn run(&self, tx: &mut Transaction<'_>, p: StyleParams) -> Result<(), CommandError> {
        for path in &p.of {
            let timeline = sequence_with(tx.stage(), path)?;
            let mut tracks = timeline.tracks.iter();
            let track = tracks.find(|t| t.info.path == *path);
            match track {
                Some(t) if t.info.kind == TrackKind::Caption => {
                    for clip in t.clips().iter().filter(|_| p.all) {
                        plain(tx, &clip.path)?;
                    }
                }
                Some(_) => return Err(failed(format!("{path} is not a caption track"))),
                None => {
                    caption(tx.stage(), path)?;
                    unlocked(tx.stage(), path)?;
                }
            }
            if p.reset {
                plain(tx, path)?;
            }
            let was = Look::of(tx.stage(), path, &timeline.sequence).text;
            if let Some(doc) = p.text(&was) {
                set(tx, path, STYLE, Value::TextDocument(Box::new(doc)))?;
            }
            for (attr, value) in p.others() {
                set(tx, path, attr, value)?;
            }
        }
        Ok(())
    }
}

/// Without a look of its own.
fn plain(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    for attr in OTHERS.iter().chain([&STYLE]) {
        clear(tx, path, attr)?;
    }
    Ok(())
}
