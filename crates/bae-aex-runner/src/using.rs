//! `bae-aex-runner use`, in development builds: plug-ins used as a person uses them,
//! without a window.
//! Every parameter is set to a few of its values, some get keyframes, the effect is
//! saved and opened again, copied, stacked and undone, drawn at every depth, at half
//! resolution, on layers of other sizes and at times back and forth, and its own
//! controls are drawn, clicked and dragged. A window it may open itself (a button, its
//! options) is only counted.
//!
//! Each effect runs in a process of its own (`use --one`), which says on a line of its
//! own what it is about to do and how that went: when it crashes or hangs, the next one
//! goes on after that step.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use bae_aex_host::ipc::{
    Animation, CompInfo, CompLayer, Depth, Dialog, DialogAction, FrameContext, FrameTime, IDENTITY,
    Kept, LayerFacts, LayerInfo, LayerKind, LayerTime, MaskPath, ParamControls, ParamCurve,
    ParamKey, ParamKeys, Rect, SourceItem,
};
use bae_aex_host::params::{ParamDescriptor, ParamKind, ParamValue, PopupChoice};
use bae_aex_host::ui::{
    HANDLES, Interface, Modifiers, Over, UiAnswer, UiEvent, UiEventKind, Window,
};

use crate::host::{Asks, Editors, Error, Instance, Module, When, World};

#[cfg(windows)]
mod unseen;

/// What a line for the parent begins with (plug-ins write to the same output).
const TAG: &str = "@use\t";
/// The layer the effect is on, in full resolution, and the other one there is.
const SIZE: [u32; 2] = [200, 120];
const OTHER: u32 = 9;
/// Seconds: how long the layer is; ticks a second, as AE counts at 25 frames.
const LONG: f64 = 10.0;
const SCALE: u32 = 25_600;
/// CREATE_NO_WINDOW, IDLE_PRIORITY_CLASS.
#[cfg(windows)]
const UNSEEN_AND_IDLE: u32 = 0x0800_0000 | 0x40;
/// How often a quiet one is looked at.
const LOOK: Duration = Duration::from_secs(4);
/// A step that takes longer than this hangs.
const HANGS: Duration = Duration::from_secs(60);
/// So many times an effect goes on after a crash or a hang.
const AGAIN: usize = 8;
/// Values of one parameter, and of all, that are drawn at most.
const CHOICES: usize = 80;
const CHANGES: usize = 1200;

fn say(line: std::fmt::Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "\n{TAG}{line}");
    let _ = out.flush();
}

/// A text without what ends a cell.
fn cell(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

/// The same numbers every time.
struct Chance(u64);

impl Chance {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }

    fn part(&mut self) -> f64 {
        self.below(1 << 20) as f64 / f64::from(1 << 20)
    }
}

/// A drawn frame.
#[derive(Clone, PartialEq)]
struct Picture {
    rect: Rect,
    depth: Depth,
    pixels: Vec<u8>,
}

impl Picture {
    /// Nothing can be seen of it.
    fn empty(&self) -> bool {
        let row = self.depth.row_bytes(self.rect.width());
        let wide = self.rect.width() as usize * self.depth.pixel_bytes();
        let one = self.depth.pixel_bytes();
        self.pixels.chunks(row.max(1)).all(|row| {
            row[..wide.min(row.len())]
                .chunks(one)
                .all(|pixel| pixel[..one / 4].iter().all(|b| *b == 0))
        })
    }

    /// How far the pixels are from those of `other`, where most: of 255.
    fn off(&self, other: &Picture) -> f64 {
        if self.rect != other.rect || self.depth != other.depth {
            return 255.0;
        }
        let one = self.depth.pixel_bytes() / 4;
        let value = |bytes: &[u8]| match one {
            4 => f64::from(f32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])) * 255.0,
            2 => f64::from(u16::from_ne_bytes([bytes[0], bytes[1]])) / 32768.0 * 255.0,
            _ => f64::from(bytes[0]),
        };
        let both = self.pixels.chunks_exact(one);
        both.zip(other.pixels.chunks_exact(one))
            .filter(|(a, b)| a != b)
            .map(|(a, b)| (value(a) - value(b)).abs())
            .fold(0.0, f64::max)
    }

    /// [`Self::off`], said.
    fn apart(&self, other: &Picture) -> String {
        format!("by up to {:.1} of 255", self.off(other))
    }
}

/// How the effect is used at a moment.
#[derive(Clone)]
struct State {
    values: Vec<ParamValue>,
    kept: Kept,
    controls: ParamControls,
    animation: Animation,
}

/// How a frame is drawn.
#[derive(Clone, Copy)]
struct Shot {
    /// Seconds.
    time: f64,
    depth: Depth,
    /// 1 or a half.
    scale: f64,
    /// The layer in full resolution.
    size: [u32; 2],
}

const USUAL: Shot = Shot {
    time: 1.0,
    depth: Depth::Eight,
    scale: 1.0,
    size: SIZE,
};

fn at(time: f64) -> FrameTime {
    FrameTime {
        time: (time * f64::from(SCALE)).round() as i32,
        step: SCALE as i32 / 25,
        scale: SCALE,
    }
}

fn layer(size: [u32; 2]) -> LayerInfo {
    LayerInfo {
        solid: false,
        start: 0.0,
        in_point: 0.0,
        out_point: LONG,
        stretch: 1.0,
        draft: false,
        pixel_aspect: 1.0,
        duration: LONG,
        adjustment: false,
        three_d: false,
        bounds: [0.0, 0.0, f64::from(size[0]), f64::from(size[1])],
        comp_background: [0.0; 3],
        to_world: Some(IDENTITY),
        kind: LayerKind::Av,
        id: 1,
    }
}

fn when(shot: Shot) -> When {
    When {
        at: at(shot.time),
        scale: shot.scale,
        layer: layer(shot.size),
        linear: false,
        asked: None,
    }
}

/// How large a world of the layer is.
fn world_size(shot: Shot) -> [u32; 2] {
    shot.size
        .map(|v| ((f64::from(v) * shot.scale).ceil() as u32).max(1))
}

/// A disc that goes across the layer over a slope of colours, with clear corners:
/// something at every time that is not the same as at another.
fn drawn([w, h]: [u32; 2], depth: Depth, time: f64, other: bool) -> Vec<u8> {
    let mut out = vec![0; depth.world_bytes(w, h)];
    let (fw, fh) = (f64::from(w), f64::from(h));
    let (cx, cy) = ((0.2 + 0.06 * time) * fw, 0.45 * fh);
    let row = depth.row_bytes(w);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let disc = (fx - cx).hypot(fy - cy) < 0.3 * fh;
            let corner = fx / fw + fy / fh < 0.25;
            let alpha = if corner { 0.0 } else { 1.0 };
            let rgb = match (disc, other) {
                (true, false) => [1.0, 0.55, 0.15],
                (true, true) => [0.1, 0.9, 0.7],
                (false, false) => [0.15 + 0.6 * fx / fw, 0.3, 0.75 - 0.5 * fy / fh],
                (false, true) => [0.5 * fy / fh, 0.2 + 0.7 * fx / fw, 0.35],
            };
            let at = y as usize * row + x as usize * depth.pixel_bytes();
            for (k, v) in [alpha, rgb[0], rgb[1], rgb[2]].into_iter().enumerate() {
                match depth {
                    Depth::Eight => out[at + k] = (v * 255.0).round() as u8,
                    Depth::Sixteen => {
                        let v = ((v * 32768.0).round() as u16).to_ne_bytes();
                        out[at + 2 * k..at + 2 * k + 2].copy_from_slice(&v);
                    }
                    Depth::Float => {
                        out[at + 4 * k..at + 4 * k + 4].copy_from_slice(&(v as f32).to_ne_bytes());
                    }
                }
            }
        }
    }
    out
}

/// The two layers of the comp, as AEGP's suites see them.
pub(crate) fn comp_layers(match_name: &str) -> Vec<CompLayer> {
    let of = |id: u32, name: &str| CompLayer {
        id,
        start: 0.0,
        in_point: 0.0,
        out_point: LONG,
        stretch: 1.0,
        adjustment: false,
        three_d: false,
        kind: LayerKind::Av,
        to_world: Some(IDENTITY),
        effects: match id {
            1 => vec![match_name.to_owned()],
            _ => Vec::new(),
        },
        streams: Vec::new(),
        facts: Some(LayerFacts {
            name: name.to_owned(),
            blend: "normal".into(),
            enabled: true,
            active: true,
            effects: true,
            frame_blending: "off".into(),
            auto_orient: "off".into(),
            quality: "best".into(),
            source: Some(SourceItem {
                id: 100 + id,
                kind: "solid".into(),
                name: name.to_owned(),
                size: SIZE,
                frame_rate: [25, 1],
                pixel_aspect: 1.0,
                has_video: true,
                ..SourceItem::default()
            }),
            ..LayerFacts::default()
        }),
        tree: Some(Default::default()),
        text_outlines: Vec::new(),
        nested: None,
        definitions: Vec::new(),
        keys: None,
    };
    vec![of(1, "layer"), of(OTHER, "other")]
}

fn comp_info(downsample: u32) -> CompInfo {
    CompInfo {
        preserve_frame_rate: false,
        label: 0,
        comment: String::new(),
        default_camera: None,
        id: 50,
        name: "comp".into(),
        width: SIZE[0],
        height: SIZE[1],
        pixel_aspect: 1.0,
        frame_rate: [25, 1],
        duration: LONG,
        background: [0.0; 3],
        work_area: [0.0, LONG],
        display_start: 0.0,
        shutter: [180.0, -90.0],
        motion_blur: false,
        motion_blur_samples: 16,
        motion_blur_adaptive_limit: 128,
        frame_blending: false,
        draft_3d: false,
        hide_shy_layers: false,
        preserve_resolution: false,
        downsample,
        ..CompInfo::default()
    }
}

/// One effect in use.
struct Use {
    module: Module,
    params: Vec<ParamDescriptor>,
    comp: Vec<CompLayer>,
    /// The step there is now, and the first that is to be done.
    step: usize,
    from: usize,
    only: Option<Only>,
    /// Ends the process at once (a usual exit waits for the plug-in, for good).
    end: fn(u8) -> !,
}

/// One step alone, where many parameters are changed at once: which of them, if not all.
pub struct Only {
    step: usize,
    keep: Option<HashSet<usize>>,
    /// Nothing is drawn: it says what is changed at once in each of those steps.
    list: bool,
}

impl Only {
    /// `step`, or `step:1,5,8`: parameters by their place; or `list`.
    pub fn read(text: &str) -> Option<Only> {
        if text == "list" {
            return Some(Only {
                step: usize::MAX,
                keep: None,
                list: true,
            });
        }
        let (step, keep) = match text.split_once(':') {
            Some((step, keep)) => (step, Some(keep.split(',').flat_map(str::parse).collect())),
            None => (text, None),
        };
        Some(Only {
            step: step.parse().ok()?,
            keep,
            list: false,
        })
    }
}

impl Use {
    fn context(&self, state: &State, scale: f64) -> FrameContext {
        let triangle = [[60.0, 20.0], [150.0, 40.0], [90.0, 100.0]];
        FrameContext {
            animation: state.animation.clone(),
            comp: Some(comp_info((1.0 / scale).round() as u32)),
            masks: vec![MaskPath {
                id: 1,
                name: "mask".into(),
                closed: true,
                inverted: false,
                mode: 1,
                vertices: triangle.map(|[x, y]| [x, y, 0.0, 0.0, 0.0, 0.0]).to_vec(),
                opacity: 100.0,
                feather: [0.0; 2],
                expansion: 0.0,
                linear_falloff: false,
                feathers: Vec::new(),
            }],
            kept: state.kept.clone(),
            ..FrameContext::default()
        }
    }

    /// An instance that renders what `state` has kept.
    fn instance(&self, id: u64, state: &State, shot: Shot) -> Result<Instance, Error> {
        let [w, h] = world_size(shot).map(|v| v as i32);
        self.module
            .render_instance(id, &when(shot), [w, h], &state.kept)
    }

    /// Draws `state`; `on`: over this picture, not over the layer.
    fn draw_on(
        &self,
        instance: &mut Instance,
        state: &State,
        shot: Shot,
        on: Option<&Picture>,
    ) -> Result<Picture, Error> {
        let when = when(shot);
        // Points are in the pixels there are.
        let mut values = state.values.clone();
        for value in &mut values {
            match value {
                ParamValue::Point(p) => *p = p.map(|v| v * shot.scale),
                ParamValue::Point3(p) => *p = p.map(|v| v * shot.scale),
                _ => {}
            }
        }
        let context = self.context(state, shot.scale);
        let [w, h] = world_size(shot);
        let rect = on.map_or(Rect::sized(w, h), |p| p.rect);
        let mut pixels = match on {
            Some(p) => p.pixels.clone(),
            None => drawn([w, h], shot.depth, shot.time, false),
        };
        // Known from now on, as BAE draws it again.
        for _ in 0..3 {
            let pre = self.module.bounds(
                instance, &when, &values, rect, None, shot.depth, &self.comp, &context,
            )?;
            // The layers its parameters are set to, now and at the times it asks for.
            let set = values.iter().enumerate();
            let set = set.filter(|(_, v)| **v == ParamValue::Layer(OTHER));
            let now = LayerTime {
                time: when.at.time,
                scale: when.at.scale,
            };
            let mut wanted: Vec<(u32, LayerTime)> = set.map(|(i, _)| (i as u32 + 1, now)).collect();
            wanted.extend(pre.times.iter().copied());
            let mut others: Vec<_> = wanted
                .iter()
                .map(|(param, t)| {
                    let seconds = f64::from(t.time) / f64::from(t.scale.max(1));
                    drawn([w, h], shot.depth, seconds, *param != 0)
                })
                .collect();
            let mut others: Vec<_> = wanted
                .iter()
                .zip(&mut others)
                .map(|((param, t), pixels)| (*param, *t, world([w, h], shot.depth, [0, 0], pixels)))
                .collect();
            let mut renders: Vec<_> = pre
                .renders
                .iter()
                .map(|r| {
                    let seconds = f64::from(r.time.time) / f64::from(r.time.scale.max(1));
                    drawn([w, h], shot.depth, seconds, r.layer == OTHER)
                })
                .collect();
            let mut renders: Vec<_> = pre
                .renders
                .iter()
                .zip(&mut renders)
                .map(|(r, pixels)| (*r, world([w, h], shot.depth, [0, 0], pixels)))
                .collect();
            let b = pre.bounds;
            let mut out = vec![0; shot.depth.world_bytes(b.width(), b.height())];
            let mut input = pixels.clone();
            let done = self.module.render(
                instance,
                &when,
                &values,
                &mut world(
                    [rect.width(), rect.height()],
                    shot.depth,
                    [rect.left, rect.top],
                    &mut input,
                ),
                &mut others,
                &mut renders,
                &self.comp,
                &context,
                &mut world(
                    [b.width(), b.height()],
                    shot.depth,
                    [b.left, b.top],
                    &mut out,
                ),
            );
            match done {
                Err(Error::NeedsTimes) => continue,
                Err(e) => return Err(e),
                Ok(()) => {
                    // What a plug-in leaves behind the end of a row is nobody's.
                    let wide = b.width() as usize * shot.depth.pixel_bytes();
                    let row = shot.depth.row_bytes(b.width()).max(1);
                    for row in out.chunks_mut(row) {
                        let wide = wide.min(row.len());
                        row[wide..].fill(0);
                    }
                    return Ok(Picture {
                        rect: b,
                        depth: shot.depth,
                        pixels: out,
                    });
                }
            }
        }
        pixels.clear();
        Err(Error::NeedsTimes)
    }

    /// Draws `state` with an instance of its own.
    fn draw(&self, state: &State, shot: Shot) -> Result<Picture, Error> {
        let mut instance = self.instance(1, state, shot)?;
        let picture = self.draw_on(&mut instance, state, shot, None);
        self.module.forget(instance);
        picture
    }

    fn dialog(&self, action: DialogAction, state: &State) -> Dialog {
        Dialog {
            action,
            instance: 1,
            owner: 0,
            at: at(USUAL.time),
            layer: layer(SIZE),
            values: state.values.clone(),
            controls: state.controls.clone(),
            comp: self.comp.clone(),
            context: self.context(state, 1.0),
        }
    }

    /// What the plug-in changed goes into `state`.
    fn take(&self, state: &mut State, result: bae_aex_host::ipc::DialogResult) {
        for (index, value) in result.values {
            let i = (index as usize).wrapping_sub(1);
            if let (Some(p), Some(slot)) = (self.params.get(i), state.values.get_mut(i))
                && let Some(value) = ParamValue::of(&p.kind, &value, 1.0)
            {
                *slot = value;
            }
        }
        state.controls.extend(result.controls);
        if let Some(kept) = result.kept {
            state.kept = Kept::new(kept.0);
        }
    }

    /// The user set parameter `i` (from 0): the plug-in hears of it as AE tells it, and
    /// may change others and which controls there are.
    fn changed(&self, state: &mut State, i: usize) -> Result<(), Error> {
        let index = self.params[i].index;
        let action = if self.params[i].flags.supervise {
            DialogAction::Changed(index)
        } else if self.module.caps().send_update_params_ui {
            DialogAction::Update
        } else {
            return Ok(());
        };
        let dialog = self.dialog(action, state);
        let result = self.module.answer(dialog, Asks::none())?;
        self.take(state, result);
        Ok(())
    }

    /// Does `what` as the next step, unless one before did it already.
    fn step<T>(
        &mut self,
        group: &str,
        what: &str,
        run: impl FnOnce(&Self) -> Result<T, Error>,
        seen: impl FnOnce(&T) -> &'static str,
    ) -> Option<T> {
        self.step += 1;
        if self.step < self.from {
            // (How it is when new is what the others begin with; not what went wrong.)
            let list = self.only.as_ref().is_some_and(|only| only.list);
            let needed = group == "new" && self.step + 1 != self.from;
            let needed = needed && !(list && what.starts_with("drawn"));
            return needed.then(|| run(self).ok()).flatten();
        }
        let n = self.step;
        say(format_args!("begin\t{n}\t{group}\t{}", cell(what)));
        let began = Instant::now();
        let done = run(self);
        let ms = began.elapsed().as_secs_f64() * 1000.0;
        let (how, seen, text) = match &done {
            Ok(value) => ("ok", seen(value), String::new()),
            Err(e) => ("error", "", cell(&e.to_string())),
        };
        say(format_args!("end\t{n}\t{how}\t{ms:.1}\t{seen}\t{text}"));
        if self.only.as_ref().is_some_and(|only| only.step == n) {
            say(format_args!("done"));
            (self.end)(0);
        }
        done.ok()
    }

    /// [`Self::step`] of a frame.
    fn shoot(
        &mut self,
        group: &str,
        what: &str,
        run: impl FnOnce(&Self) -> Result<Picture, Error>,
    ) -> Option<Picture> {
        self.step(group, what, run, |p| if p.empty() { "empty" } else { "" })
    }
}

fn world(size: [u32; 2], depth: Depth, origin: [i32; 2], pixels: &mut [u8]) -> World<'_> {
    World {
        width: size[0],
        height: size[1],
        depth,
        origin,
        pixels,
    }
}

fn fixed(v: bae_aex_host::geometry::Fixed) -> f64 {
    f64::from(v.0) / 65536.0
}

/// A new effect's value of `p`.
pub fn default_of(p: &ParamDescriptor) -> ParamValue {
    let [w, h] = SIZE.map(f64::from);
    match &p.kind {
        ParamKind::Layer { default_self: true } => ParamValue::Layer(1),
        ParamKind::Path { .. } => ParamValue::Mask(0),
        ParamKind::IntSlider { default, .. } => ParamValue::Int(*default),
        ParamKind::FixedSlider { default, .. } | ParamKind::Angle { default } => {
            ParamValue::Float(fixed(*default))
        }
        ParamKind::FloatSlider { default, .. } => ParamValue::Float(*default),
        ParamKind::Checkbox { default, .. } => ParamValue::Bool(*default),
        ParamKind::Color { default_rgb8 } => {
            let [r, g, b] = default_rgb8.map(|v| f64::from(v) / 255.0);
            ParamValue::Color([r, g, b, 1.0])
        }
        ParamKind::Popup { default, .. } => ParamValue::Choice(*default),
        ParamKind::ArbitraryData { default_flat, .. } if !default_flat.is_empty() => {
            ParamValue::Arbitrary(default_flat.clone())
        }
        kind => ParamValue::default_point(kind, [0.0, 0.0, w, h], 1.0).unwrap_or(ParamValue::None),
    }
}

/// The values of `p` that are tried, with what each is.
fn values_of(p: &ParamDescriptor, chance: &mut Chance) -> Vec<(String, ParamValue)> {
    let [w, h] = SIZE.map(f64::from);
    let ends = |(low, high): (f64, f64)| [low, low + (high - low) * 0.5, high];
    let floats = |range| {
        ends(range)
            .map(|v| (format!("{v}"), ParamValue::Float(v)))
            .to_vec()
    };
    let all: Vec<(String, ParamValue)> = match &p.kind {
        ParamKind::Layer { .. } => vec![
            ("another layer".into(), ParamValue::Layer(OTHER)),
            ("its own layer".into(), ParamValue::Layer(1)),
            ("none".into(), ParamValue::None),
        ],
        ParamKind::Path { .. } => vec![("the mask".into(), ParamValue::Mask(1))],
        ParamKind::IntSlider { slider, .. } => {
            let range = (f64::from(slider.0), f64::from(slider.1));
            ends(range)
                .map(|v| v.round() as i32)
                .map(|v| (v.to_string(), ParamValue::Int(v)))
                .to_vec()
        }
        ParamKind::FixedSlider { slider, .. } => floats((fixed(slider.0), fixed(slider.1))),
        ParamKind::FloatSlider { slider, .. } => floats(*slider),
        ParamKind::Angle { .. } => [0.0, 45.0, 270.0, -725.5]
            .map(|v| (format!("{v}"), ParamValue::Float(v)))
            .to_vec(),
        ParamKind::Checkbox { .. } => [false, true]
            .map(|v| (v.to_string(), ParamValue::Bool(v)))
            .to_vec(),
        ParamKind::Color { .. } => [
            ("black", [0.0, 0.0, 0.0, 1.0]),
            ("white", [1.0; 4]),
            ("a colour", [0.9, 0.35, 0.05, 1.0]),
        ]
        .map(|(name, c)| (name.to_owned(), ParamValue::Color(c)))
        .to_vec(),
        ParamKind::Point { .. } => {
            let any = [chance.part() * w, chance.part() * h];
            [[0.0, 0.0], [w, h], any, [-w, 2.0 * h]]
                .map(|p| (format!("{:.0}, {:.0}", p[0], p[1]), ParamValue::Point(p)))
                .to_vec()
        }
        ParamKind::Point3D { .. } => {
            let any = [chance.part() * w, chance.part() * h, -150.0];
            [[0.0; 3], [w, h, 200.0], any]
                .map(|p| {
                    let name = format!("{:.0}, {:.0}, {:.0}", p[0], p[1], p[2]);
                    (name, ParamValue::Point3(p))
                })
                .to_vec()
        }
        ParamKind::Popup { choices, .. } => {
            let items = choices.iter().enumerate();
            let items = items.filter_map(|(i, c)| match c {
                PopupChoice::Item(name) => Some((name.clone(), ParamValue::Choice(i as u32 + 1))),
                PopupChoice::Separator => None,
            });
            items.take(CHOICES).collect()
        }
        _ => Vec::new(),
    };
    let mut seen: Vec<ParamValue> = vec![default_of(p)];
    all.into_iter()
        .filter(|(_, v)| {
            let new = !seen.contains(v);
            seen.push(v.clone());
            new
        })
        .collect()
}

/// `value` as BAE has it, for a keyframe; none for what has nothing between two.
fn in_bae(value: &ParamValue) -> Option<bae_model::Value> {
    use bae_model::Value;
    Some(match value {
        ParamValue::Int(v) => Value::Int((*v).into()),
        ParamValue::Float(v) => Value::Float(*v),
        ParamValue::Color(c) => Value::Color(*c),
        ParamValue::Point(p) => Value::Vec2(*p),
        ParamValue::Point3(p) => Value::Vec3(*p),
        _ => return None,
    })
}

/// `part` of the way from `a` to `b`.
fn between(a: &ParamValue, b: &ParamValue, part: f64) -> ParamValue {
    let mix = |a: f64, b: f64| a + (b - a) * part;
    match (a, b) {
        (ParamValue::Int(a), ParamValue::Int(b)) => {
            ParamValue::Int(mix((*a).into(), (*b).into()).round() as i32)
        }
        (ParamValue::Float(a), ParamValue::Float(b)) => ParamValue::Float(mix(*a, *b)),
        (ParamValue::Color(a), ParamValue::Color(b)) => {
            ParamValue::Color(std::array::from_fn(|i| mix(a[i], b[i])))
        }
        (ParamValue::Point(a), ParamValue::Point(b)) => {
            ParamValue::Point(std::array::from_fn(|i| mix(a[i], b[i])))
        }
        (ParamValue::Point3(a), ParamValue::Point3(b)) => {
            ParamValue::Point3(std::array::from_fn(|i| mix(a[i], b[i])))
        }
        _ => a.clone(),
    }
}

/// Uses effect `effect` of the plug-in file `path`, from step `from` on, or does `only`
/// one step and is over with `end`; 0: all of it was done.
pub fn one(path: &Path, effect: usize, from: usize, only: Option<Only>, end: fn(u8) -> !) -> u8 {
    let from = only.as_ref().map_or(from, |only| only.step);
    say(format_args!("begin\t0\tload\tload"));
    let began = Instant::now();
    let module = match Module::load(path, effect) {
        Ok(module) => module,
        Err(e) => {
            say(format_args!("end\t0\terror\t0\t\t{}", cell(&e.to_string())));
            say(format_args!("done"));
            return 0;
        }
    };
    let ms = began.elapsed().as_secs_f64() * 1000.0;
    say(format_args!("end\t0\tok\t{ms:.1}\t\t"));
    let (params, caps) = (module.params(), module.caps());
    let count = |f: &dyn Fn(&ParamDescriptor) -> bool| params.iter().filter(|p| f(p)).count();
    say(format_args!(
        "effect\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        cell(module.descriptor.match_name.as_str()),
        cell(&module.descriptor.name),
        count(&|p| !matches!(p.kind, ParamKind::GroupStart | ParamKind::GroupEnd)),
        count(&|p| matches!(p.kind, ParamKind::Button { .. })),
        u8::from(caps.has_dialog),
        count(&|p| p.ui.control || p.ui.topic),
        count(&|p| matches!(p.kind, ParamKind::Path { .. })),
    ));
    let mut it = Use {
        comp: comp_layers(module.descriptor.match_name.as_str()),
        module,
        params,
        step: 0,
        from,
        only,
        end,
    };
    it.all();
    say(format_args!("begin\t{}\tquit\tquit", it.step + 1));
    drop(it);
    say(format_args!("done"));
    0
}

impl Use {
    fn all(&mut self) {
        let mut chance = Chance(0x9E37_79B9_7F4A_7C15);
        let values: Vec<_> = self.params.iter().map(default_of).collect();
        let mut base = State {
            values,
            kept: Kept::default(),
            controls: ParamControls::new(),
            animation: Animation::default(),
        };
        // A new effect: what it keeps, and which controls it shows.
        self.step(
            "new",
            "applied",
            |it| {
                let result = it
                    .module
                    .answer(it.dialog(DialogAction::New, &base), Asks::none())?;
                Ok(result)
            },
            |_| "",
        )
        .into_iter()
        .for_each(|result| self.take(&mut base, result));
        if self.module.caps().send_update_params_ui {
            let result = self.step(
                "new",
                "which controls it shows",
                |it| {
                    let dialog = it.dialog(DialogAction::Update, &base);
                    it.module.answer(dialog, Asks::none())
                },
                |_| "",
            );
            if let Some(result) = result {
                self.take(&mut base, result);
            }
        }
        let first = self.shoot("new", "drawn", |it| it.draw(&base, USUAL));
        let again = self.shoot("new", "drawn again", |it| it.draw(&base, USUAL));
        let still = match (&first, &again) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if let (Some(a), Some(b), false) = (&first, &again, still) {
            say(format_args!(
                "note\tnew\teach time another picture, {}",
                a.apart(b)
            ));
        }
        let tried: Vec<_> = (self.params.clone().iter())
            .map(|p| values_of(p, &mut chance))
            .collect();
        let moves = self.parameters(&base, first.as_ref(), &tried);
        self.keyframes(&base, &tried, None);
        // (A step has one number, whatever came of those before it.)
        let start = self.step;
        if let Some(moves) = moves {
            self.keyframes(&base, &tried, Some(moves));
        }
        self.step = start + 3;
        self.saved(&base, &tried, still, &mut chance);
        self.copies(&base, first.as_ref(), &tried, still);
        self.shots(&base, still);
        self.controls(&base);
    }

    /// Every parameter at a few of its values, the others as they are when new.
    fn parameters(
        &mut self,
        base: &State,
        first: Option<&Picture>,
        tried: &[Vec<(String, ParamValue)>],
    ) -> Option<usize> {
        let mut left = CHANGES;
        let mut moves = None;
        for (i, values) in tried.iter().enumerate() {
            let name = self.params[i].name.as_str().to_owned();
            let mut acts = false;
            let mut done = 0;
            for (what, value) in values {
                if left == 0 {
                    say(format_args!("note\tparam\tnot all values were tried"));
                    return moves;
                }
                left -= 1;
                let drawn = self.shoot("param", &format!("{name} = {what}"), |it| {
                    let mut state = base.clone();
                    state.values[i] = value.clone();
                    it.changed(&mut state, i)?;
                    it.draw(&state, USUAL)
                });
                if let Some(drawn) = drawn {
                    done += 1;
                    acts |= first.is_some_and(|first| *first != drawn);
                }
            }
            let keys = in_bae(&base.values[i]).is_some() && !self.params[i].flags.cannot_time_vary;
            if acts && keys && moves.is_none() {
                moves = Some(i);
            }
            if done > 0 {
                let how = if acts { "acts" } else { "idle" };
                say(format_args!("{how}\t{}", cell(&name)));
            }
        }
        moves
    }

    /// Two keyframes on everything that can have them, or only on `one` that is known to
    /// change the picture, and three times between.
    fn keyframes(&mut self, base: &State, tried: &[Vec<(String, ParamValue)>], one: Option<usize>) {
        const APART: f64 = 2.0;
        let mut moving: Vec<(usize, ParamValue, ParamValue)> = Vec::new();
        for (i, values) in tried.iter().enumerate() {
            if one.is_some_and(|one| one != i) {
                continue;
            }
            let from = &base.values[i];
            let to = values.iter().map(|(_, v)| v).find(|v| {
                in_bae(v).is_some()
                    && in_bae(from).is_some()
                    && !self.params[i].flags.cannot_time_vary
            });
            if let Some(to) = to {
                // Half of the way: every parameter at its end is often nothing at all.
                moving.push((i, from.clone(), between(from, to, 0.5)));
            }
        }
        if moving.is_empty() {
            return;
        }
        let keys = moving.iter().map(|(i, from, to)| {
            let pair = [(0.0, from), (APART, to)];
            ParamKeys {
                param: *i as u32,
                keys: pair
                    .map(|(time, value)| ParamKey {
                        time,
                        value: value.clone(),
                        hold: false,
                    })
                    .to_vec(),
                expression: None,
                samples: Vec::new(),
                curve: Some(ParamCurve {
                    keys: pair
                        .into_iter()
                        .filter_map(|(time, value)| {
                            let key = bae_model::Keyframe::linear(in_bae(value)?);
                            Some((bae_model::Time::from_seconds(time), key))
                        })
                        .collect(),
                    spatial: false,
                    s: 1.0,
                }),
            }
        });
        let animation = Animation {
            document: 2,
            params: keys.collect(),
        };
        let mut seen = Vec::new();
        for time in [0.5, 1.0, 1.52] {
            let what = match one {
                Some(one) => format!("{} at {time} s", self.params[one].name.as_str()),
                None => format!("{} parameters at {time} s", moving.len()),
            };
            let drawn = self.shoot("keys", &what, |it| {
                let mut state = base.clone();
                state.animation = animation.clone();
                for (i, from, to) in &moving {
                    state.values[*i] = between(from, to, time / APART);
                }
                it.draw(&state, Shot { time, ..USUAL })
            });
            seen.extend(drawn);
        }
        let same = seen.len() == 3 && seen[0] == seen[1] && seen[1] == seen[2];
        if one.is_some() && same {
            say(format_args!("note\tkeys\tkeyframes change nothing"));
        }
    }

    /// Some values of everything at once, `n` of them the same every time.
    fn mixed(
        &self,
        base: &State,
        tried: &[Vec<(String, ParamValue)>],
        chance: &mut Chance,
    ) -> State {
        let mut state = base.clone();
        for (i, values) in tried.iter().enumerate() {
            if values.is_empty() || chance.below(3) == 0 {
                continue;
            }
            let value = &values[chance.below(values.len())].1;
            // Not only the ends.
            state.values[i] = match in_bae(value) {
                Some(_) => between(&base.values[i], value, chance.part()),
                None => value.clone(),
            };
            // (Only now: the numbers that come after are the same.)
            let keep = self.only.as_ref().and_then(|only| only.keep.as_ref());
            if keep.is_some_and(|keep| !keep.contains(&i)) {
                state.values[i] = base.values[i].clone();
            }
        }
        state
    }

    /// Says which parameters are not as in `base`.
    fn say_changed(&self, base: &State, state: &State) {
        for (i, (now, then)) in state.values.iter().zip(&base.values).enumerate() {
            if now != then {
                let mut value = cell(&format!("{now:?}"));
                value.truncate(
                    value
                        .char_indices()
                        .nth(60)
                        .map_or(value.len(), |(at, _)| at),
                );
                let name = cell(self.params[i].name.as_str());
                say(format_args!("changed\t{i}\t{name}\t{value}"));
            }
        }
    }

    /// Saved, and opened again: what it keeps and data of its own packed up and
    /// unpacked, and the same picture.
    fn saved(
        &mut self,
        base: &State,
        tried: &[Vec<(String, ParamValue)>],
        still: bool,
        chance: &mut Chance,
    ) {
        let start = self.step;
        for n in 1..=5 {
            self.step = start + 3 * (n - 1);
            let mut state = self.mixed(base, tried, chance);
            // (The next step is the one with them.)
            if let Some(only) = &self.only
                && (only.list || only.step == self.step + 1)
            {
                say(format_args!("mix\t{n}"));
                self.say_changed(base, &state);
            }
            // It hears of the last one that was set.
            let last = (0..state.values.len())
                .rev()
                .find(|i| state.values[*i] != base.values[*i]);
            let before = self.shoot("mix", &format!("many parameters at once, {n}"), |it| {
                let mut told = state.clone();
                if let Some(last) = last {
                    it.changed(&mut told, last)?;
                }
                it.draw(&told, USUAL)
            });
            if n > 2 {
                continue;
            }
            if let Some(last) = last
                && self.step > self.from
            {
                let _ = self.changed(&mut state, last);
            }
            let opened = self.step(
                "save",
                "saved",
                |it| {
                    let size = SIZE.map(|v| v as i32);
                    let mut made = it.module.instance(1, &when(USUAL), size, &state.kept)?;
                    let flat = it.module.flattened(&mut made);
                    it.module.forget(made);
                    let mut opened = state.clone();
                    if let Some(flat) = flat? {
                        opened.kept = Kept::new(flat);
                    }
                    for (i, value) in opened.values.iter_mut().enumerate() {
                        if let ParamValue::Arbitrary(flat) = value {
                            *flat = it.module.packed_again(i + 1, flat)?;
                        }
                    }
                    Ok(opened)
                },
                |_| "",
            );
            let Some(opened) = opened else { continue };
            if opened.values != state.values {
                say(format_args!(
                    "note\tsave\tits own data is packed up another way each time"
                ));
            }
            let after = self.shoot("save", "opened again", |it| it.draw(&opened, USUAL));
            if let (true, Some(before), Some(after)) = (still, before, after)
                && before != after
                // (With these values it may draw another one each time.)
                && self.draw(&state, USUAL).is_ok_and(|again| again == before)
                && self.draw(&opened, USUAL).is_ok_and(|again| again == after)
            {
                say(format_args!(
                    "note\tsave\tanother picture once opened again, {}",
                    before.apart(&after)
                ));
            }
        }
    }

    /// A second one of the effect, one on top of the other, and an undo.
    fn copies(
        &mut self,
        base: &State,
        first: Option<&Picture>,
        tried: &[Vec<(String, ParamValue)>],
        still: bool,
    ) {
        let differs = |what: &str, a: Option<&Picture>, b: Option<&Picture>| {
            if let (true, Some(a), Some(b)) = (still, a, b)
                && a != b
            {
                say(format_args!("note\tcopy\t{what}, {}", a.apart(b)));
            }
        };
        let mut other = tried.iter().enumerate();
        let other = other.find_map(|(i, v)| Some((i, v.first()?.1.clone())));
        let pictures = self.step(
            "copy",
            "two of it, one changed",
            |it| {
                let mut one = it.instance(1, base, USUAL)?;
                let mut two = it.instance(2, base, USUAL)?;
                let mut changed = base.clone();
                if let Some((i, value)) = &other {
                    changed.values[*i] = value.clone();
                }
                let a = it.draw_on(&mut one, base, USUAL, None);
                let b = it.draw_on(&mut two, base, USUAL, None);
                let _ = it.draw_on(&mut two, &changed, USUAL, None);
                let c = it.draw_on(&mut one, base, USUAL, None);
                let d = it.draw_on(&mut two, base, USUAL, None);
                it.module.forget(one);
                it.module.forget(two);
                Ok([a?, b?, c?, d?])
            },
            |_| "",
        );
        if let Some([a, b, c, d]) = &pictures {
            differs("the copy draws another picture", Some(a), Some(b));
            differs("changing the copy changes the first", Some(a), Some(c));
            differs("another picture once undone", Some(b), Some(d));
        }
        if let Some(first) = first.filter(|p| p.rect.width() > 0 && p.rect.height() > 0) {
            self.shoot("copy", "one on top of the other", |it| {
                let mut two = it.instance(2, base, USUAL)?;
                let picture = it.draw_on(&mut two, base, USUAL, Some(first));
                it.module.forget(two);
                picture
            });
        } else {
            self.step += 1;
        }
    }

    /// Every depth, full and half resolution, layers of other sizes, and times back
    /// and forth.
    fn shots(&mut self, base: &State, still: bool) {
        let caps = self.module.caps();
        let mut depths = vec![Depth::Eight];
        if caps.deep_color {
            depths.push(Depth::Sixteen);
        }
        if caps.float_color && caps.smart_render {
            depths.push(Depth::Float);
        }
        for depth in depths {
            for scale in [1.0, 0.5] {
                self.shoot("shot", &format!("{depth:?} at {scale}"), |it| {
                    let shot = Shot {
                        depth,
                        scale,
                        ..USUAL
                    };
                    it.draw(base, shot)
                });
            }
        }
        for size in [[16, 16], [333, 77], [1280, 720]] {
            let what = format!("a layer of {} x {}", size[0], size[1]);
            self.shoot("shot", &what, |it| it.draw(base, Shot { size, ..USUAL }));
        }
        let times = [0.0, 5.0, LONG - 0.04, 2.0, 0.0];
        let drawn = self.step(
            "time",
            "the start, the middle, the end, and back",
            |it| {
                let mut one = it.instance(1, base, USUAL)?;
                let all =
                    times.map(|time| it.draw_on(&mut one, base, Shot { time, ..USUAL }, None));
                it.module.forget(one);
                all.into_iter().collect::<Result<Vec<_>, _>>()
            },
            |all| {
                if all.iter().all(Picture::empty) {
                    "empty"
                } else {
                    ""
                }
            },
        );
        if let (true, Some(all)) = (still, drawn)
            && all[0] != all[4]
        {
            say(format_args!(
                "note\ttime\tanother picture after going back, {}",
                all[0].apart(&all[4])
            ));
        }
    }

    /// The controls and handles it draws itself, clicked and dragged.
    fn controls(&mut self, base: &State) {
        let mut places: Vec<(String, UiEvent)> = Vec::new();
        let event = |param, over, [w, h]: [i32; 2]| UiEvent {
            param,
            panel: 1,
            over,
            kind: UiEventKind::Draw,
            frame: [0, 0, w, h],
            scale: 1.0,
            interface: Interface::DARK,
            point: [w / 2, h / 2],
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        for p in &self.params {
            if p.ui.control || p.ui.topic {
                let (w, h) = p.custom_ui_size.unwrap_or((200, 24));
                let size = [i32::from(w).clamp(20, 600), i32::from(h).clamp(10, 600)];
                places.push((p.name.as_str().to_owned(), event(p.index, None, size)));
            }
        }
        if self.module.caps().custom_ui {
            let size = SIZE.map(|v| v as i32);
            let over = Over {
                window: Window::Comp,
                to_comp: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                middle: SIZE.map(|v| f64::from(v) / 2.0),
                to_frame: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            };
            places.push(("over the picture".into(), event(HANDLES, Some(over), size)));
        }
        for (name, event) in places {
            let mut editors = Editors::default();
            let mut state = base.clone();
            let [_, _, w, h] = event.frame;
            let mut never = false;
            for (what, kind, point) in [
                ("drawn", UiEventKind::Draw, [0, 0]),
                ("pointer over it", UiEventKind::Hover, [w / 2, h / 2]),
                ("clicked", UiEventKind::Click, [w / 2, h / 2]),
                (
                    "dragged",
                    UiEventKind::Drag { last: false },
                    [w / 2 + 6, h / 2 + 3],
                ),
                (
                    "let go",
                    UiEventKind::Drag { last: true },
                    [w / 2 + 9, h / 2 + 4],
                ),
                ("drawn after that", UiEventKind::Draw, [0, 0]),
            ] {
                if never {
                    break;
                }
                let event = UiEvent {
                    kind,
                    point,
                    ..event
                };
                let answer = self.step(
                    "ui",
                    &format!("{name}: {what}"),
                    |it| {
                        let dialog = it.dialog(DialogAction::Event(event), &state);
                        let asks = Asks::none();
                        it.module.event(&mut editors, dialog, event, asks)
                    },
                    |r| match &r.ui {
                        Some(UiAnswer { never: true, .. }) => "no handles",
                        Some(ui) if kind == UiEventKind::Draw && ui.drawing.is_empty() => "bare",
                        _ => "",
                    },
                );
                let Some(result) = answer else { continue };
                never = result.ui.as_ref().is_some_and(|ui| ui.never);
                let set = !result.values.is_empty() || result.kept.is_some();
                self.take(&mut state, result);
                if set && kind != UiEventKind::Draw {
                    let what = format!("{name}: the picture once {what}");
                    self.shoot("ui", &what, |it| it.draw(&state, USUAL));
                }
            }
            self.module.close_all(editors);
        }
    }
}

/// What came of an effect.
#[derive(Default)]
struct Outcome {
    name: String,
    match_name: String,
    /// Parameters, buttons, options, own controls, mask parameters.
    counts: Vec<String>,
    steps: usize,
    fine: usize,
    empty: usize,
    /// The first picture is empty.
    bare: bool,
    acts: usize,
    idle: Vec<String>,
    /// What went wrong, in which steps.
    wrong: BTreeMap<String, Vec<String>>,
    notes: Vec<String>,
    slowest: (f64, String),
    seconds: f64,
    given_up: bool,
    /// How often it was looked for what a crash needs.
    narrowed: usize,
}

/// The plug-in files' effects that are used, and how.
struct Plan {
    effects: Vec<(PathBuf, usize)>,
    out: PathBuf,
    jobs: usize,
    /// Looks for the parameters a crash needs.
    narrow: bool,
}

/// `bae-aex-runner use [--jobs N] [--out FOLDER] [--only TEXT] [--narrow] [PLUGIN...]`: the
/// plug-ins given, or all that BAE finds in AE's folders. A line for each effect goes to
/// `effects.tsv` in the folder, what went wrong to `steps.tsv`, and what the plug-in
/// or the runner said to `logs`.
pub fn every(args: &[String]) -> u8 {
    #[cfg(windows)]
    if let Some(code) = unseen::run_there() {
        return code;
    }
    let mut plan = Plan {
        effects: Vec::new(),
        out: PathBuf::from("plug-ins-used"),
        jobs: std::thread::available_parallelism()
            .map_or(2, |n| n.get() / 2)
            .max(1),
        narrow: false,
    };
    let (mut only, mut files) = (String::new(), Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--narrow" => plan.narrow = true,
            "--jobs" => plan.jobs = args.next().and_then(|n| n.parse().ok()).unwrap_or(1).max(1),
            "--out" => plan.out = args.next().map(PathBuf::from).unwrap_or_default(),
            "--only" => only = args.next().cloned().unwrap_or_default().to_lowercase(),
            file => files.push(PathBuf::from(file)),
        }
    }
    if files.is_empty() {
        let found = bae_aex_host::scan::scan(&bae_aex_host::scan::ae_folders()).effects;
        for e in found {
            let name = format!("{} {}", e.descriptor.name, e.descriptor.match_name.as_str());
            if name.to_lowercase().contains(&only) {
                plan.effects.push((e.path.clone(), e.effect as usize));
            }
        }
    }
    for file in files {
        match crate::host::read_plugin(&file) {
            Ok(plugin) => {
                let all = 0..plugin.effects.len();
                plan.effects
                    .extend(all.map(|effect| (file.clone(), effect)));
            }
            Err(e) => eprintln!("{e}"),
        }
    }
    let made = std::fs::create_dir_all(plan.out.join("logs")).and_then(|()| {
        let create = |name: &str| std::fs::File::create(plan.out.join(name));
        Ok((create("effects.tsv")?, create("steps.tsv")?))
    });
    let (mut effects, mut steps) = match made {
        Ok(files) => files,
        Err(e) => {
            eprintln!("{}: {e}", plan.out.display());
            return 1;
        }
    };
    let _ = writeln!(
        effects,
        "result\tname\tmatch name\tparameters\tbuttons\toptions\town controls\tmask \
         parameters\tsteps\tfine\tempty pictures\tfirst is empty\tparameters that act\tthat do \
         not\tseconds\tslowest ms\tslowest step\twent wrong\tnotes\tfile"
    );
    let _ = writeln!(steps, "name\twhat went wrong\ttimes\tsteps");
    let files = Mutex::new((effects, steps));
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let began = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..plan.jobs {
            scope.spawn(|| {
                while !LEFT.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((path, effect)) = plan.effects.get(i) else {
                        return;
                    };
                    let outcome = used(path, *effect, &plan.out.join("logs"), i, plan.narrow);
                    let line = outcome.line(path);
                    let mut files = files.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = writeln!(files.0, "{line}");
                    for (what, at) in &outcome.wrong {
                        let some: Vec<_> = at.iter().take(12).cloned().collect();
                        let (n, some) = (at.len(), some.join("; "));
                        let _ = writeln!(files.1, "{}\t{what}\t{n}\t{some}", outcome.name);
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    println!(
                        "{n}/{} {:.0} s: {} {}: {} of {} steps fine{}",
                        plan.effects.len(),
                        began.elapsed().as_secs_f64(),
                        outcome.result(),
                        outcome.name,
                        outcome.fine,
                        outcome.steps,
                        outcome
                            .wrong
                            .keys()
                            .next()
                            .map_or(String::new(), |w| format!("; {w}")),
                    );
                }
            });
        }
    });
    0
}

impl Outcome {
    fn result(&self) -> &'static str {
        let crashed = |w: &String| w.starts_with("crashed") || w.starts_with("hangs");
        if self.wrong.keys().any(crashed) {
            "BROKEN"
        } else if !self.wrong.is_empty() {
            "ERRORS"
        } else if !self.notes.is_empty() {
            "NOTES"
        } else {
            "FINE"
        }
    }

    fn line(&self, path: &Path) -> String {
        let wrong = self.wrong.iter();
        let wrong: Vec<_> = wrong.map(|(w, at)| format!("{w} ({})", at.len())).collect();
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        [
            self.result().to_owned(),
            self.name.clone(),
            self.match_name.clone(),
            self.counts.join("\t"),
            self.steps.to_string(),
            self.fine.to_string(),
            self.empty.to_string(),
            u8::from(self.bare).to_string(),
            self.acts.to_string(),
            self.idle.join("; "),
            format!("{:.1}", self.seconds),
            format!("{:.0}", self.slowest.0),
            self.slowest.1.clone(),
            wrong.join("; "),
            self.notes.join("; "),
            file.into_owned(),
        ]
        .join("\t")
    }
}

/// Uses an effect in processes of its own, on after each crash and hang.
fn used(path: &Path, effect: usize, logs: &Path, number: usize, narrows: bool) -> Outcome {
    let mut outcome = Outcome {
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        counts: vec!["?".into(); 5],
        ..Outcome::default()
    };
    let began = Instant::now();
    let mut from = 0;
    for _ in 0..=AGAIN {
        wait_for_memory();
        let log = logs.join(format!("{number:04} {}.txt", outcome.name));
        let Ok(program) = std::env::current_exe() else {
            break;
        };
        let mut command = Command::new(program);
        command
            .args(["use", "--one"])
            .arg(path)
            .args([effect.to_string(), from.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            Ok(file) => command.stderr(file),
            Err(_) => command.stderr(Stdio::null()),
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(UNSEEN_AND_IDLE);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                outcome.wrong.insert(format!("not started: {e}"), vec![]);
                break;
            }
        };
        // SAFETY: the child just started.
        #[cfg(windows)]
        let all = unsafe {
            unseen::Together::with(std::os::windows::io::AsRawHandle::as_raw_handle(&child))
        };
        let (send, lines) = channel::<String>();
        let output = child.stdout.take().expect("piped");
        let reader = std::thread::spawn(move || {
            let mut output = std::io::BufReader::new(output);
            let mut line = Vec::new();
            while output.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line);
                if let Some(at) = text.find(TAG)
                    && send
                        .send(
                            text[at + TAG.len()..]
                                .trim_end_matches(['\n', '\r'])
                                .to_owned(),
                        )
                        .is_err()
                {
                    return;
                }
                line.clear();
            }
        });
        // The step it is in: its number and what it is; and the last one.
        let mut now: Option<(usize, String)> = None;
        let mut last = (0, String::new());
        let mut done = false;
        let mut opened: Option<String> = None;
        let mut quiet = Instant::now();
        let hangs = loop {
            let heard = lines.recv_timeout(LOOK);
            if heard.is_ok() {
                quiet = Instant::now();
            }
            match heard {
                Ok(line) => {
                    let cells: Vec<&str> = line.split('\t').collect();
                    match cells[..] {
                        ["begin", n, group, what] => {
                            last = (n.parse().unwrap_or(0), format!("{group}: {what}"));
                            now = Some(last.clone());
                        }
                        ["done"] => done = true,
                        _ => outcome.take(&cells, &mut now),
                    }
                }
                // (A window waits for somebody: nobody comes.)
                #[cfg(windows)]
                Err(RecvTimeoutError::Timeout)
                    if let Some(said) = unseen::windows_of(child.id()) =>
                {
                    opened = Some(said);
                    break true;
                }
                Err(RecvTimeoutError::Timeout) if quiet.elapsed() < HANGS => {}
                Err(RecvTimeoutError::Timeout) => break true,
                Err(RecvTimeoutError::Disconnected) => break false,
            }
        };
        if hangs {
            let _ = child.kill();
        }
        let status = child.wait();
        // (What it started may still hold the other end of its output.)
        #[cfg(windows)]
        {
            drop(all);
            gone(child.id());
        }
        let _ = reader.join();
        if done {
            outcome.seconds = began.elapsed().as_secs_f64();
            return outcome;
        }
        let (n, what) = now.unwrap_or_else(|| (last.0, format!("after {}", last.1)));
        if let Some(said) = opened.take() {
            outcome.steps += 1;
            outcome.fine += 1;
            outcome.once(format!("{what}: opens a window: {said}"));
            from = n + 1;
            continue;
        }
        let how = match (hangs, status) {
            (true, _) => format!("hangs for {} s", HANGS.as_secs()),
            (_, Ok(status)) => format!("crashed ({status})"),
            (_, Err(e)) => format!("crashed ({e})"),
        };
        if narrows && !hangs && outcome.narrowed < 2 {
            outcome.narrowed += 1;
            let calls = logs.join(format!("{number:04} {} step {n}.txt", outcome.name));
            if let Some(few) = narrow(path, effect, n, &calls) {
                outcome.once(format!("{what}: crashes with {few}"));
            }
        }
        outcome.steps += 1;
        outcome.wrong.entry(how).or_default().push(what.clone());
        // Nothing comes after these.
        if n == 0 || what.starts_with("quit") {
            outcome.seconds = began.elapsed().as_secs_f64();
            return outcome;
        }
        from = n + 1;
    }
    outcome.given_up = true;
    outcome.notes.push("given up".into());
    outcome.seconds = began.elapsed().as_secs_f64();
    outcome
}

/// A process that ended is still there: nothing more is started.
static LEFT: AtomicBool = AtomicBool::new(false);

/// Sees that process `id`, which has ended, is gone. One that is stuck in a driver keeps
/// the graphics memory it had, and nothing but a restart of the machine gives it back:
/// after the first, everything stops.
#[cfg(windows)]
fn gone(id: u32) {
    let since = Instant::now();
    while unseen::is_there(id) {
        if since.elapsed() > Duration::from_secs(10) {
            LEFT.store(true, Ordering::Relaxed);
            println!("STOPPED: process {id} has ended and does not go away");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A parameter that is changed: its place, and what it is set to.
type Changed = (usize, String);

/// Step `step` alone, with only the parameters `keep` changed: which are, and whether it
/// crashed.
fn alone(
    path: &Path,
    effect: usize,
    step: usize,
    keep: Option<&[Changed]>,
    calls: Option<&Path>,
) -> Option<(Vec<Changed>, bool)> {
    let mut only = step.to_string();
    if let Some(keep) = keep {
        let keep: Vec<_> = keep.iter().map(|(i, _)| i.to_string()).collect();
        only = format!("{only}:{}", keep.join(","));
    }
    let mut command = Command::new(std::env::current_exe().ok()?);
    command
        .args(["use", "--one"])
        .arg(path)
        .args([effect.to_string(), "0".into(), only])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, UNSEEN_AND_IDLE);
    if calls.is_some() {
        command.env("BAE_AEX_TRACE", "calls").stderr(Stdio::piped());
    }
    let mut child = command.spawn().ok()?;
    // SAFETY: the child just started.
    #[cfg(windows)]
    let _all =
        unsafe { unseen::Together::with(std::os::windows::io::AsRawHandle::as_raw_handle(&child)) };
    let said = child.stderr.take().map(|mut errors| {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = std::io::Read::read_to_end(&mut errors, &mut said);
            said
        })
    });
    let (mut changed, mut done) = (Vec::new(), false);
    for line in std::io::BufReader::new(child.stdout.take()?).split(b'\n') {
        let line = String::from_utf8_lossy(&line.ok()?).trim_end().to_owned();
        let Some((_, line)) = line.split_once(TAG) else {
            continue;
        };
        match line.split('\t').collect::<Vec<_>>()[..] {
            ["changed", i, name, value] => {
                changed.push((i.parse().ok()?, format!("{name} = {value}")));
            }
            ["done"] => {
                done = true;
                break;
            }
            _ => {}
        }
    }
    // (Some plug-ins do not let their process end.)
    let _ = child.kill();
    let _ = child.wait();
    #[cfg(windows)]
    gone(child.id());
    if let (Some(calls), Some(said)) = (calls, said) {
        // The end of it is what counts.
        let said = said.join().unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let lines: Vec<&str> = said.lines().collect();
        let last = lines[lines.len().saturating_sub(300)..].join("\n");
        let _ = std::fs::write(calls, last);
    }
    Some((changed, !done))
}

/// The few of the parameters changed in step `step` with which it still crashes: some
/// are left out as long as it does. What the plug-in called last goes to `calls`.
fn narrow(path: &Path, effect: usize, step: usize, calls: &Path) -> Option<String> {
    let began = Instant::now();
    let (mut left, crashed) = alone(path, effect, step, None, None)?;
    if !crashed {
        return Some("what came before it: alone it does not".into());
    }
    let mut size = left.len().div_ceil(2);
    while size > 0 && left.len() > 1 && began.elapsed() < Duration::from_secs(240) {
        let mut at = 0;
        let mut fewer = false;
        while at < left.len() {
            let mut rest = left.clone();
            rest.drain(at..(at + size).min(left.len()));
            if !rest.is_empty() && alone(path, effect, step, Some(&rest), None)?.1 {
                left = rest;
                fewer = true;
            } else {
                at += size;
            }
        }
        if size == 1 && !fewer {
            break;
        }
        size = if size == 1 { 1 } else { size.div_ceil(2) };
    }
    alone(path, effect, step, Some(&left), Some(calls))?;
    let few: Vec<_> = left.iter().take(6).map(|(_, said)| said.as_str()).collect();
    Some(format!("{} changed: {}", left.len(), few.join(", ")))
}

impl Outcome {
    /// A line of the process that uses it, in the step `now`.
    fn take(&mut self, cells: &[&str], now: &mut Option<(usize, String)>) {
        match cells {
            ["effect", match_name, name, counts @ ..] => {
                self.match_name = (*match_name).to_owned();
                self.name = (*name).to_owned();
                self.counts = counts.iter().map(|c| (*c).to_owned()).collect();
            }
            ["end", _, how, ms, seen, text] => {
                let what = now.take().map_or(String::new(), |(_, what)| what);
                self.steps += 1;
                if *how == "ok" {
                    self.fine += 1;
                } else {
                    let at = self.wrong.entry((*text).to_owned()).or_default();
                    at.push(what.clone());
                }
                if *seen == "empty" {
                    self.empty += 1;
                    self.bare |= what == "new: drawn";
                }
                if *seen == "bare" {
                    self.once(format!("{what}: nothing is drawn"));
                }
                let ms = ms.parse().unwrap_or(0.0);
                if ms > self.slowest.0 {
                    self.slowest = (ms, what);
                }
            }
            ["note", group, text] => self.once(format!("{group}: {text}")),
            ["acts", _] => self.acts += 1,
            ["idle", name] => self.idle.push((*name).to_owned()),
            _ => {}
        }
    }

    fn once(&mut self, note: String) {
        let known: HashSet<&String> = self.notes.iter().collect();
        if !known.contains(&note) {
            self.notes.push(note);
        }
    }
}

/// Waits while the computer is short of memory: somebody works on it.
fn wait_for_memory() {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Status {
            length: u32,
            load: u32,
            /// Physical, page file, address space: all of it and what is left; then
            /// what is left of the extended one.
            bytes: [u64; 7],
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
        }
        const LEAST: u64 = 15 << 30;
        loop {
            let mut status = Status {
                length: size_of::<Status>() as u32,
                load: 0,
                bytes: [0; 7],
            };
            // SAFETY: a MEMORYSTATUSEX with its length.
            let known = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
            if !known || status.bytes[3] >= LEAST {
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_as_far_apart_as_their_pixels() {
        let of = |depth: Depth, pixels: Vec<u8>| Picture {
            rect: Rect::default(),
            depth,
            pixels,
        };
        let bytes = |v: u8| of(Depth::Eight, vec![255, 10, 20, v]);
        assert_eq!(bytes(30).off(&bytes(30)), 0.0);
        assert_eq!(bytes(30).off(&bytes(37)), 7.0);
        let floats = |v: f32| {
            of(
                Depth::Float,
                [1.0, 0.5, v, 0.0].map(f32::to_ne_bytes).concat(),
            )
        };
        assert_eq!(floats(0.0).off(&floats(1.0)), 255.0);
        assert_eq!(bytes(0).off(&floats(0.0)), 255.0, "of another depth");
    }

    /// What the process of an effect says becomes its line.
    #[test]
    fn steps_become_a_line() {
        let mut outcome = Outcome::default();
        let lines = [
            "effect\tFX\tAn Effect\t3\t0\t0\t0\t0",
            "end\t1\tok\t12.5\tempty\t",
            "acts\tWidth",
            "idle\tHeight",
            "end\t2\terror\t3.0\t\tRENDER failed (4)",
            "note\tkeys\tkeyframes change nothing",
        ];
        for line in lines {
            let mut now = Some((1, String::from("new: drawn")));
            outcome.take(&line.split('\t').collect::<Vec<_>>(), &mut now);
        }
        let line = outcome.line(Path::new("/plug-ins/An Effect.plugin"));
        let cells: Vec<&str> = line.split('\t').collect();
        assert_eq!(cells[..4], ["ERRORS", "An Effect", "FX", "3"]);
        assert_eq!(cells[8..14], ["2", "1", "1", "1", "1", "Height"]);
        assert!(line.contains("RENDER failed (4) (1)") && line.contains("keyframes change"));
    }
}
