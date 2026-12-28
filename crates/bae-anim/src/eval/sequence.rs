//! A sequence at a time, as a comp: what its tracks show then, the top one
//! first, each clip a layer (`docs/spec/pr/edit-model.md`). However many
//! clips it has, only those on screen cost something.
//!
//! When a clip shows what is worked out in `bae-edit` alone; here a clip's
//! keys, effects and masks are evaluated at the time that says.

use bae_edit::captions::Look;
use bae_edit::matte::{TRACK_MATTE, TrackMatte as Matte};
use bae_edit::query::{Clip, SequenceInfo};
use bae_edit::{Timeline, source_frame};
use bae_model::{FrameRate, LayerKind, PrimPath, PrimType, Stage, Time, Value};
use rustc_hash::FxHashMap;

use super::*;
use crate::evaluated::Transition;

/// A sequence laid out, and those of its clips that were shown, compiled.
#[derive(Debug)]
pub(super) struct Laid {
    timeline: Timeline,
    clips: FxHashMap<PrimPath, Arc<CompiledLayer>>,
    /// The stage's when they were.
    revision: u64,
}

impl Laid {
    /// What they are compiled of is another. (There are few on screen: all are
    /// looked at again.)
    pub(super) fn changed(&mut self) {
        self.clips.clear();
    }
}

/// Clips kept compiled of one sequence.
const KEPT: usize = 512;

/// A sequence, or a footage item by itself: that is one of a single clip
/// ([`Timeline::read`]).
pub(super) fn is_laid_out(stage: &Stage, path: &PrimPath) -> bool {
    let is = |v: bae_model::PrimView<'_>| v.is_a(&PrimType::SEQUENCE) || v.is_a(&PrimType::ASSET);
    stage.prim(path).is_some_and(is)
}

impl Evaluator {
    /// The clips of a sequence at `time`; what comps and sequences among their
    /// sources are made of then is not looked at.
    pub(super) fn sequence_layers(
        &mut self,
        stage: &Stage,
        path: &PrimPath,
        time: Time,
    ) -> Result<EvaluatedComp, EvalError> {
        let kept = self.sequences.remove(path);
        // (What a step did so far is not in the stage's revision.)
        let kept = kept.filter(|_| !stage.in_step());
        let mut laid = match kept.map(|mut l| (l.timeline.refresh(stage), l)) {
            Some((true, laid)) => laid,
            _ => Laid {
                timeline: Timeline::read(stage, path)
                    .ok_or_else(|| EvalError::NotAComp(path.clone()))?,
                clips: FxHashMap::default(),
                revision: stage.revision(),
            },
        };
        if laid.clips.len() > KEPT || laid.revision != stage.revision() {
            laid.clips.clear();
            laid.revision = stage.revision();
        }
        let out = self.sequence_at(stage, &mut laid, time);
        self.sequences.insert(path.clone(), laid);
        Ok(out)
    }

    fn sequence_at(&mut self, stage: &Stage, laid: &mut Laid, time: Time) -> EvaluatedComp {
        let Laid {
            timeline, clips, ..
        } = laid;
        let s = &timeline.sequence;
        let frame = timeline.frame_at(time);
        // Of a transition the one that has it, then the one on its other side.
        let mut shown: Vec<(&Clip, Time)> = Vec::new();
        let mut mixes = Vec::new();
        // On which track of pictures each of them is.
        let mut on: Vec<(usize, usize)> = Vec::new();
        // (Captions have no transitions.)
        let captions = frame.captions.iter().rev();
        shown.extend(captions.map(|c| (c.clip, c.clip_time)));
        for item in frame.video.iter().rev() {
            let at = shown.len();
            on.push((at, timeline.tracks[item.track].info.number));
            shown.push((item.clip, item.clip_time));
            if let Some(mix) = item.mix {
                shown.extend(mix.other);
                mixes.push((at, mix));
            }
        }
        let size = (s.size[0], s.size[1]);
        let mut layers = Vec::with_capacity(shown.len());
        let mut timings = Vec::with_capacity(shown.len());
        for (clip, own) in &shown {
            let known = clips.get(&clip.path).cloned();
            layers.push(known.unwrap_or_else(|| {
                let layer = Arc::new(with_overrides(&self.overrides, || match &clip.caption {
                    Some(says) => compile_caption(stage, clip, says, s),
                    None => compile_clip(stage, clip, s),
                }));
                clips.insert(clip.path.clone(), layer.clone());
                layer
            }));
            // (In a transition a clip shows beyond its ends.)
            timings.push(LayerTiming {
                start_time: time - *own,
                stretch: 100.0,
                in_point: clip.place.start().min(time),
                out_point: clip.place.end().max(time + Time(1)),
            });
        }
        let (has_expressions, has_js_expressions) = expression_flags(&layers);
        let paths: Vec<PrimPath> = shown.iter().map(|(c, _)| c.path.clone()).collect();
        let compiled = Arc::new(CompiledComp {
            path: s.path.clone(),
            name: s.name.clone(),
            has_expressions,
            has_js_expressions,
            layer_names: Default::default(),
            epoch: next_epoch(),
            compiled_at: stage.revision(),
            right_at: stage.revision().into(),
            width: size.0,
            height: size.1,
            pixel_aspect: s.pixel_aspect,
            frame_rate: s.frame_rate,
            display_start: s.start_timecode,
            drop_frame: false,
            duration: timeline.duration(),
            bg_color: [0.0, 0.0, 0.0, 1.0],
            motion_blur: MotionBlur::default(),
            // (Each clip says it.)
            frame_blending: true,
            advanced_3d: false,
            places: Arc::new(places(&paths)),
            layers,
            timings,
            markers: Arc::from([]),
            deps: Deps::default(),
        });
        let mut out = self.evaluate_compiled(stage, &compiled, (time, time), None);
        let one = s.frame_rate.frame_duration();
        // Those of a transition that needs more than there is of them show the
        // frame at their end again.
        let mut held = vec![false; shown.len()];
        for (at, mix) in &mixes {
            held[*at..=at + usize::from(mix.other.is_some())].fill(true);
        }
        let clips = out.layers.iter_mut().zip(&shown).zip(held);
        for ((layer, (clip, _)), held) in clips {
            // (One frame has nothing to be mixed with.)
            let blends = layer.frame_blend_span.is_some() && clip.hold.is_none();
            if !blends {
                layer.frame_blend_span = None;
            } else {
                let span = one.0 as f64 * clip.place.speed / 100.0;
                layer.frame_blend_span = Some(Time(span.round() as i64));
            }
            // (Backwards and slower the last frame can come to a part of one
            // before the first.)
            let before = if clip.place.reverse { one } else { Time::ZERO };
            let held = held || clip.hold.is_some();
            if !on_its_frame(stage, &mut layer.source, before, held, blends) {
                (layer.active, layer.visible) = (false, false);
            }
        }
        for (at, mix) in mixes {
            let own = stage.prim(&mix.transition.path);
            let percent = |attr: &str, usual: f64| {
                let v = own.as_ref().and_then(|v| v.value(attr)?.as_f64());
                v.unwrap_or(usual) / 100.0
            };
            let (from, to) = (percent("start_percent", 0.0), percent("end_percent", 100.0));
            let mut progress = from + (to - from) * mix.progress;
            let mut step = (to - from) * one.0 as f64 / mix.duration.0 as f64;
            let other = mix.other.map(|_| at + 1);
            let mut sides = match mix.comes {
                true => (other, Some(at)),
                false => (Some(at), other),
            };
            // Backwards is what is there now in the place of what comes.
            let reverse = own.as_ref().and_then(|v| v.value("reverse")?.as_bool());
            if reverse == Some(true) {
                sides = (sides.1, sides.0);
                (progress, step) = (1.0 - progress, -step);
            }
            // (A transition's parameters have no keys.)
            let params = own.iter().flat_map(|v| {
                let names = v.attr_names().into_iter();
                names.filter_map(|n| {
                    let id = n.strip_prefix("param:")?;
                    Some((id.to_owned(), v.value(n)?.clone()))
                })
            });
            out.layers[at].transition = Some(Box::new(Transition {
                effect: EvaluatedEffect {
                    path: mix.transition.path.clone(),
                    match_name: mix.transition.match_name.clone(),
                    enabled: true,
                    params: Arc::new(params.collect()),
                    children: Vec::new(),
                    mask: None,
                },
                progress,
                step,
                from: sides.0,
                to: sides.1,
            }));
            if let Some(other) = other {
                // It is in the picture of the transition only.
                out.layers[other].visible = false;
            }
        }
        cut_out(&mut out.layers, &on);
        out
    }
}

/// Track Matte Key: what is on the track it names cuts a clip out and is not seen itself. Where
/// nothing is there nothing is left of the clip, or, the other way round, all. `on`: layers and
/// the numbers of their tracks. (Premiere cuts out before the other effects; here it is after
/// them, as a layer's matte is.)
fn cut_out(layers: &mut [EvaluatedLayer], on: &[(usize, usize)]) {
    for i in 0..layers.len() {
        let is = |e: &EvaluatedEffect| e.match_name == TRACK_MATTE;
        if !layers[i].effects.iter().any(is) {
            continue;
        }
        // (It is not drawn as an effect.)
        let own: Vec<_> = layers[i].effects.extract_if(.., |e| is(e)).collect();
        let mut own = own.iter().filter(|e| e.enabled);
        let Some(matte) = own.find_map(|e| Matte::read(|id| e.param(id).cloned())) else {
            continue;
        };
        let there = on.iter().find(|(_, track)| *track == matte.track);
        match there.map(|(at, _)| *at).filter(|at| *at != i) {
            Some(at) => {
                layers[i].track_matte = TrackMatte::from_token(matte.token());
                layers[i].track_matte_layer = Some(at);
                layers[at].visible = false;
            }
            None if matte.reverse => {}
            None => layers[i].visible = false,
        }
    }
}

/// The source's time where the frame begins that shows: whoever draws it finds
/// the frame. `false`: the source has not begun (by `before` at least) or is
/// over, and nothing shows; `held`: then its first or last frame does.
/// `blends`: frames are mixed, so it is the time between them.
fn on_its_frame(
    stage: &Stage,
    source: &mut LayerSource,
    before: Time,
    held: bool,
    blends: bool,
) -> bool {
    let (time, rate, long) = match source {
        LayerSource::Asset { time, info, .. } => {
            let Some((rate, long)) = info.frame_rate.zip(info.duration) else {
                return true;
            };
            (time, rate, long)
        }
        LayerSource::Comp { comp, time, .. } => {
            let Some(view) = stage.prim(comp) else {
                return false;
            };
            let of = view.prim_type().cloned().unwrap_or(PrimType::COMP);
            let rate = match setting(&view, &of, c::FRAME_RATE) {
                Some(Value::FrameRate(r)) => r,
                other => other
                    .and_then(|v| frame_rate_from_value(&v))
                    .unwrap_or(FrameRate::FPS_30),
            };
            // (After its last clip a sequence shows nothing by itself.)
            let long = match of == PrimType::SEQUENCE {
                true => Time::MAX,
                false => comp_duration(&view),
            };
            (time, rate, long)
        }
        LayerSource::None => return true,
    };
    let there = *time >= Time::ZERO - before && *time < long;
    if !(there || held) {
        return false;
    }
    // (Two: one flick before a frame is that frame already.)
    let last = source_frame(long - Time(2), rate).max(0);
    let frame = source_frame(*time, rate).clamp(0, last);
    *time = match blends {
        true => (*time).clamp(Time::ZERO, rate.frame_to_time(last)),
        false => rate.frame_to_time(frame),
    };
    true
}

/// A clip as a layer: it has a layer's names for what they have in common.
fn compile_clip(stage: &Stage, clip: &Clip, s: &SequenceInfo) -> CompiledLayer {
    let of = &PrimType::CLIP;
    let frame = (s.size[0], s.size[1]);
    let view = stage
        .prim(&clip.path)
        .expect("the timeline has just read it");
    let v = &view;
    let mut layer = compile_layer(stage, v, Time::MAX, None);
    let known = |(w, h): (u32, u32)| if w == 0 || h == 0 { frame } else { (w, h) };
    let (kind, size) = match &layer.source {
        CompiledSource::Comp { size, .. } => (LayerKind::PreComp, *size),
        CompiledSource::Asset(_, info) => {
            let kind = match info.kind.as_str() {
                "adjustment" => LayerKind::Adjustment,
                "solid" => LayerKind::Solid,
                _ => LayerKind::Footage,
            };
            (kind, known((info.width, info.height)))
        }
        CompiledSource::None => (LayerKind::Null, frame),
    };
    layer.kind = kind;
    layer.switches.adjustment = kind == LayerKind::Adjustment;
    layer.switches.enabled = clip.enabled;
    layer.switches.frame_blending = match setting_str(v, of, "frame_interp").as_deref() {
        Some("frame_blend") => FrameBlending::FrameMix,
        Some("optical_flow") => FrameBlending::PixelMotion,
        _ => FrameBlending::Off,
    };
    let p = |attr: &str, usual: Value| Prop::read(v, Some(of), attr, usual);
    let middle = |(w, h): (u32, u32)| Value::Vec2([f64::from(w) / 2.0, f64::from(h) / 2.0]);
    layer.transform.position = Position::Combined(p(tr::POSITION, middle(frame)));
    layer.transform.anchor = p(tr::ANCHOR_POINT, middle(size));
    layer.transform.scale = p(tr::SCALE, Value::Vec2([100.0; 2]));
    if setting_str(v, of, "fit").as_deref() == Some("scale_to_frame") {
        let own = ([size.0, size.1], layer.pixel_aspect.unwrap_or(1.0));
        layer.fit = bae_edit::query::fits(own, s, false);
    }
    let remap = clip.remapped.then(|| spec_of(v, "time:remap")).flatten();
    layer.time_remap = remap.and_then(|s| Prop::from_spec(&s, v, "time:remap"));
    // (Its keys and effects go on.)
    if let Some(at) = clip.held(s.frame_rate.frame_duration()) {
        layer.time_remap = Some(Prop::Static(Value::Time(at)));
    }
    layer.source_end = None;
    layer.audio_levels = None;
    // Premiere's Opacity, and the masks in it, come after the effects.
    layer.masks_last = true;
    let sides = ["crop:left", "crop:top", "crop:right", "crop:bottom"];
    if sides.iter().any(|s| spec_of(v, s).is_some()) {
        let sides = sides.map(|s| p(s, Value::Float(0.0)));
        layer.crop = Some(Box::new(Crop { sides, size }));
    }
    settle(&mut layer);
    layer
}

/// What draws the shadow of a caption.
const SHADOW: &str = "ADBE Drop Shadow";

/// A caption as a text layer that lies on the frame's upper left corner, with its shadow.
/// (Premiere's shadow has a size too: that is not here yet.)
fn compile_caption(stage: &Stage, clip: &Clip, says: &str, s: &SequenceInfo) -> CompiledLayer {
    let view = stage
        .prim(&clip.path)
        .expect("the timeline has just read it");
    let look = Look::of(stage, &clip.path, s);
    let mut layer = compile_layer(stage, &view, Time::MAX, None);
    let document = look.document(says, s);
    layer.kind = LayerKind::Text;
    layer.source = CompiledSource::None;
    layer.pixel_aspect = Some(1.0);
    layer.switches.enabled = clip.enabled;
    layer.switches.adjustment = false;
    layer.text = Some(Prop::Static(Value::TextDocument(Box::new(document))));
    // (An outline is behind the letters, also behind those beside it.)
    layer.text_fill_and_stroke = bae_model::FillAndStroke::AllFillsOverAllStrokes;
    let corner = || Prop::Static(Value::Vec2([0.0; 2]));
    layer.transform.position = Position::Combined(corner());
    layer.transform.anchor = corner();
    layer.time_remap = None;
    layer.source_end = None;
    layer.audio_levels = None;
    if let Some(shadow) = look.shadow {
        let usual = crate::effect_params::effect_params().map(|defs| defs.defaults(SHADOW));
        let own = [
            (1, Value::Color(shadow.color)),
            (2, Value::Float(shadow.opacity * 2.55)),
            (3, Value::Float(shadow.angle)),
            (4, Value::Float(shadow.distance)),
            (5, Value::Float(shadow.blur)),
        ];
        let all = usual.into_iter().flatten().chain(own);
        let params: BTreeMap<String, Value> = all.map(|(id, v)| (format!("{id:04}"), v)).collect();
        layer.effects.push(CompiledEffect {
            path: clip.path.clone(),
            name: String::new(),
            match_name: SHADOW.to_owned(),
            enabled: true,
            params: { params.iter() }
                .map(|(id, v)| (id.clone(), Prop::Static(v.clone())))
                .collect(),
            names: Default::default(),
            shares: Vec::new(),
            fixed_params: Some(Arc::new(params)),
            children: Vec::new(),
            mask: None,
            _recorded: None,
        });
    }
    settle(&mut layer);
    layer
}
