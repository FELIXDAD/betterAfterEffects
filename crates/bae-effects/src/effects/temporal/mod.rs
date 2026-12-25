//! Time effects ask the graph for the layer before the effect at other times.
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Time};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, Store,
    effect::LayerDependency,
};

use crate::{
    Builtin, EffectTarget, TargetEffect,
    catalog::DefBuilder,
    gpu::{self, Resource, UniformWriter},
    params::Params,
    rust_builtin,
};

use super::{image_grid, layer_input};
use bae_render::effect::{LayerStage, effect_short};

pub(crate) mod flow;
mod timewarp;

const LABEL: &str = "bae.effects.temporal";
const SHADER: bae_gpu::Wgsl = crate::wgsl!("time.wgsl");
const BYTES: u32 = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Echo,
    Posterize,
    Displacement,
    Difference,
    WideTime,
    ForceBlur,
    Timewarp,
    PixelMotionBlur,
    /// Pixel Motion frame blending (the library's frame interpolator).
    Interpolate,
}

struct Temporal {
    def: EffectDef,
    kind: Kind,
}

impl Temporal {
    /// Whether the `number`th of the frames it asks for, or what it does after that one
    /// and before the next, is of the part it draws now.
    fn in_part(&self, p: &EffectParams<'_>, number: usize) -> bool {
        let at_once = self.layers_at_once(p).unwrap_or(usize::MAX);
        p.part
            .is_none_or(|part| number.saturating_sub(1) / at_once == part.index)
    }
}

pub(crate) fn builtins() -> [Builtin; 8] {
    let echo = DefBuilder::new("ADBE Echo", "Echo", "Time")
        .slider(
            1,
            "Echo Time (seconds)",
            "残影时间（秒）",
            -0.033333,
            [-30000., 30000.],
            [-2., 2.],
            3,
            "seconds",
        )
        .int(2, "Number Of Echoes", "残影数量", 1, [0, 30000])
        .slider(
            3,
            "Starting Intensity",
            "起始强度",
            1.,
            [0., 1.],
            [0., 1.],
            2,
            "none",
        )
        .slider(4, "Decay", "衰减", 1., [0., 100.], [0., 1.], 2, "none")
        .popup(
            5,
            "Echo Operator",
            "残影运算符",
            1,
            &[
                "Add",
                "Maximum",
                "Minimum",
                "Screen",
                "Composite In Back",
                "Composite In Front",
                "Blend",
            ],
        );
    let posterize = DefBuilder::new("ADBE Posterize Time", "Posterize Time", "Time").slider(
        1,
        "Frame Rate",
        "帧速率",
        24.,
        [0.009995, 999.],
        [1., 99.],
        2,
        "none",
    );
    let displacement = DefBuilder::new("ADBE Time Displacement", "Time Displacement", "Time")
        .layer(1, "Time Displacement Layer", "时间置换图层")
        .layer_stage(1)
        .slider(
            2,
            "Max Displacement Time [sec]",
            "最大移位时间 [秒]",
            1.,
            [-3600., 3600.],
            [-10., 10.],
            2,
            "seconds",
        )
        .slider(
            3,
            "Time Resolution [fps]",
            "时间分辨率 [fps]",
            60.,
            [0.009995, 3600.],
            [1., 120.],
            2,
            "none",
        )
        .checkbox(4, "If Layer Sizes Differ", "如果图层大小不同", true);
    let difference = DefBuilder::new("ADBE Difference", "Time Difference", "Time")
        .layer(1, "Target", "目标")
        .slider(
            2,
            "Time Offset (sec)",
            "时间偏移量（秒）",
            0.,
            [-2000., 2000.],
            [-2., 2.],
            2,
            "seconds",
        )
        .slider(
            3,
            "Contrast",
            "对比度",
            50.,
            [-10000., 10000.],
            [0., 100.],
            1,
            "none",
        )
        .checkbox(4, "Absolute Difference", "绝对差值", false)
        .popup(
            5,
            "Alpha Channel",
            "Alpha 通道",
            1,
            &[
                "Original",
                "Target",
                "Blend",
                "Max",
                "Full On",
                "(-",
                "Lightness of Result",
                "Max of Result",
                "(-",
                "Alpha Difference",
                "Alpha Difference Only",
            ],
        );
    let wide_time = DefBuilder::new("CC Wide Time", "CC Wide Time", "Time")
        .int(1, "Forward Steps", "Forward Steps", 1, [0, 126])
        .int(2, "Backward Steps", "Backward Steps", 1, [0, 126])
        .popup(
            3,
            "Native Motion Blur",
            "Native Motion Blur",
            2,
            &["On", "Off"],
        );
    let force_blur = DefBuilder::new("CC Force Motion Blur", "CC Force Motion Blur", "Time")
        .int(1, "Motion Blur Samples", "Motion Blur Samples", 8, [1, 255])
        .checkbox(
            2,
            "Override Shutter Settings",
            "Override Shutter Settings",
            true,
        )
        .slider(
            3,
            "Shutter Angle",
            "Shutter Angle",
            180.,
            [0., 3600.],
            [0., 360.],
            1,
            "degrees",
        )
        .slider(
            5,
            "Shutter Phase",
            "Shutter Phase",
            0.,
            [-360., 360.],
            [-360., 360.],
            1,
            "degrees",
        )
        .popup(
            4,
            "Native Motion Blur",
            "Native Motion Blur",
            2,
            &["On", "Off"],
        );
    let pixel_blur = DefBuilder::new("ADBE OFMotionBlur", "Pixel Motion Blur", "Time")
        .popup(
            1,
            "Shutter Control",
            "快门控制",
            1,
            &["Manual", "Automatic"],
        )
        .slider(
            2,
            "Shutter Angle",
            "快门角度",
            180.,
            [0., 5000.],
            [0., 360.],
            1,
            "degrees",
        )
        .int(3, "Shutter Samples", "快门采样", 5, [1, 256])
        .slider(
            4,
            "Vector Detail",
            "矢量详细信息",
            20.,
            [5., 100.],
            [5., 100.],
            1,
            "percent",
        );
    [
        (
            Kind::PixelMotionBlur,
            pixel_blur,
            "pixel-motion-blur",
            "像素运动模糊",
            "像素运动模糊",
        ),
        (Kind::Echo, echo, "echo", "残影", "残影"),
        (Kind::Posterize, posterize, "posterize-time", "抽帧", "抽帧"),
        (
            Kind::Displacement,
            displacement,
            "time-displacement",
            "时间置换",
            "时间置换",
        ),
        (
            Kind::Difference,
            difference,
            "time-difference",
            "时差",
            "时差",
        ),
        (
            Kind::WideTime,
            wide_time,
            "cc-wide-time",
            "CC Wide Time",
            "时间混合",
        ),
        (
            Kind::ForceBlur,
            force_blur,
            "cc-force-motion-blur",
            "CC Force Motion Blur",
            "强制运动模糊",
        ),
        (
            Kind::Timewarp,
            timewarp(),
            "timewarp",
            "时间扭曲",
            "时间扭曲",
        ),
    ]
    .map(|(kind, b, id, zh, keyword)| {
        let (def, names) = b.build();
        rust_builtin(
            (Arc::new(Temporal { def, kind }), names),
            id,
            zh,
            &[id, zh, keyword],
        )
    })
}

/// The frame interpolator for Pixel Motion frame blending (not a listed
/// effect): param 1 = phase, 2 = the next frame's comp time in flicks.
pub(crate) fn interpolator() -> Arc<dyn Effect> {
    let (def, _) = DefBuilder::new("BAE Pixel Motion", "Pixel Motion", "Time")
        .slider(1, "Phase", "相位", 0., [0., 1.], [0., 1.], 3, "none")
        .int(2, "Next Frame", "下一帧", 0, [i64::MIN, i64::MAX])
        .build();
    Arc::new(Temporal {
        def,
        kind: Kind::Interpolate,
    })
}

/// The next frame the interpolator blends towards.
fn next_frame(p: &EffectParams<'_>) -> Option<LayerDependency> {
    let Some(bae_model::Value::Int(flicks)) = p.value(2) else {
        return None;
    };
    Some(LayerDependency::source(
        layer_input::own_layer(p)?,
        Time::from_flicks(*flicks),
    ))
}

/// AE Timewarp's registered parameters.
fn timewarp() -> DefBuilder {
    let mut b = DefBuilder::new("ADBE Timewarp", "Timewarp", "Time")
        .popup(
            1,
            "Method",
            "方法",
            3,
            &["Whole Frames", "Frame Mix", "Pixel Motion"],
        )
        .popup(
            2,
            "Adjust Time By",
            "调整时间方式",
            1,
            &["Speed", "Source Frame"],
        )
        .slider(
            3,
            "Speed",
            "速度",
            50.,
            [-5000., 5000.],
            [0., 200.],
            1,
            "none",
        )
        .slider(
            4,
            "Source Frame",
            "源帧",
            0.,
            [-5000., 5000.],
            [0., 300.],
            2,
            "none",
        );
    let group = |b: &mut DefBuilder, id, name: &str, zh: &str, start: bool| {
        let kind = if start {
            ParamKind::GroupStart
        } else {
            ParamKind::GroupEnd
        };
        b.push(id, name, zh, kind, None);
    };
    group(&mut b, 5, "Tuning", "调节", true);
    b = b.slider(
        6,
        "Vector Detail",
        "矢量详细信息",
        20.,
        [5., 100.],
        [5., 100.],
        1,
        "percent",
    );
    group(&mut b, 7, "Smoothing", "平滑", true);
    b = b
        .slider(
            8,
            "Global Smoothness",
            "全局平滑度",
            500.,
            [-5000., 5000.],
            [0., 1000.],
            1,
            "none",
        )
        .slider(
            9,
            "Local Smoothness",
            "局部平滑度",
            500.,
            [-5000., 5000.],
            [0., 1000.],
            1,
            "none",
        )
        .int(10, "Smoothing Iterations", "平滑迭代", 5, [1, 300]);
    group(&mut b, 11, "Smoothing", "平滑", false);
    b = b
        .checkbox(12, "Build From One Image", "从一个图像开始构建", false)
        .checkbox(13, "Correct Luminance Changes", "适当明亮度更改", false)
        .popup(14, "Filtering", "过滤", 1, &["Normal", "Extreme"])
        .slider(
            15,
            "Error Threshold",
            "错误阈值",
            1.,
            [0., 100.],
            [0., 100.],
            2,
            "none",
        )
        .int(16, "Block Size", "块大小", 6, [4, 1000]);
    group(&mut b, 17, "Weighting", "权重", true);
    for (id, name, zh, default) in [
        (18, "Red Weight", "红色权重", 29.899994),
        (19, "Green Weight", "绿色权重", 58.699997),
        (20, "Blue Weight", "蓝色权重", 11.440002),
    ] {
        b = b.slider(id, name, zh, default, [0., 100.], [0., 100.], 2, "none");
    }
    group(&mut b, 277, "Weighting", "权重", false);
    group(&mut b, 278, "Tuning", "调节", false);
    group(&mut b, 23, "Motion Blur", "运动模糊", true);
    b = b
        .checkbox(24, "Enable Motion Blur", "启用运动模糊", false)
        .popup(
            25,
            "Shutter Control",
            "快门控制",
            2,
            &["Manual", "Automatic"],
        )
        .slider(
            26,
            "Shutter Angle",
            "快门角度",
            180.,
            [0., 5000.],
            [0., 360.],
            1,
            "degrees",
        )
        .int(27, "Shutter Samples", "快门采样", 5, [1, 1000]);
    group(&mut b, 28, "Motion Blur", "运动模糊", false);
    b = b
        .layer(29, "Matte Layer", "遮罩图层")
        .popup(
            30,
            "Matte Channel",
            "遮罩通道",
            3,
            &["Luminance", "Inverted Luminance", "Alpha", "Inverted Alpha"],
        )
        .layer(31, "Warp Layer", "变形图层")
        .popup(
            32,
            "Show",
            "显示",
            1,
            &["Normal", "Matte", "Foreground", "Background"],
        );
    group(&mut b, 33, "Source Crops", "源裁剪", true);
    for (id, name, zh, default) in [
        (34, "Left", "左侧", 0.),
        (35, "Right", "右侧", 100.),
        (36, "Bottom", "底部", 0.),
        (37, "Top", "顶部", 100.),
    ] {
        b = b.slider(id, name, zh, default, [0., 100.], [0., 100.], 2, "none");
    }
    group(&mut b, 38, "Source Crops", "源裁剪", false);
    b
}

/// Other frames of the same layer up to the effect's position in the stack.
pub(crate) fn before_effect(p: &EffectParams<'_>, time: Time) -> Option<LayerDependency> {
    Some(LayerDependency::before_effect(
        layer_input::own_layer(p)?,
        time,
        p.effect.path.clone(),
    ))
}

fn local_offset(p: &EffectParams<'_>, seconds: f64) -> Time {
    p.comp_time + Time::from_seconds(seconds * p.layer_time_scale)
}

fn held_time(p: &EffectParams<'_>, fps: f64) -> Time {
    let seconds = p.time.as_seconds();
    let held = (seconds * fps + 1e-9).floor() / fps;
    local_offset(p, held - seconds)
}

/// AE keeps Echo Time as an f32 (-2/30 reads back as -0.0666666701), yet
/// its echoes land on frames, the layer's first included: a time within a
/// thousandth of a frame of a frame is that frame.
fn echo_time(p: &EffectParams<'_>, v: Params<'_>, index: i32) -> Time {
    let time = local_offset(p, f64::from(index) * v.f(1));
    let step = p.time_step.as_seconds();
    let frames = time.as_seconds() / step;
    if (frames - frames.round()).abs() < 1e-3 {
        return Time::from_seconds(frames.round() * step);
    }
    time
}

/// Frames drawn with at a time ([`Effect::layers_at_once`]): a picture costs memory
/// however small it is.
const AT_ONCE: usize = 64;

/// The last echo there is something to see of. Of many ([`AT_ONCE`]) those are
/// left out whose decay left less of all of them together than a tenth of a level.
fn last_echo(p: &EffectParams<'_>, v: Params<'_>) -> i32 {
    let count = (v.f(2) as i32).max(0);
    let (first, decay) = (v.f(3), v.f(4));
    if count as usize <= AT_ONCE || decay >= 1. {
        return count;
    }
    let seen = if p.float || p.sixteen_bpc {
        1e-6
    } else {
        0.1 / 255.
    };
    // What comes after echo n adds up to first * decay^(n + 1) / (1 - decay).
    let after = (seen * (1. - decay) / first.max(1e-12)).ln() / decay.max(1e-12).ln();
    (after.ceil() as i32 - 1).clamp(AT_ONCE as i32, count)
}

/// One of the pictures Echo adds up.
struct Echoed {
    index: i32,
    /// When it is of; `None`: the current one.
    time: Option<Time>,
    /// How many different ones other than the current there are up to it.
    number: usize,
}

/// The current picture and its echoes, nearest first, without those before the layer's
/// first and after its last frame.
fn echoes(p: &EffectParams<'_>, v: Params<'_>) -> Vec<Echoed> {
    let (mut number, mut before) = (0, None);
    (0..=last_echo(p, v))
        .filter_map(|index| {
            let time = echo_time(p, v, index);
            if time == p.comp_time {
                let time = None;
                return Some(Echoed {
                    index,
                    time,
                    number,
                });
            }
            if !has_picture(p, time) {
                return None;
            }
            if before != Some(time) {
                before = Some(time);
                number += 1;
            }
            Some(Echoed {
                index,
                time: before,
                number,
            })
        })
        .collect()
}

/// The most frames these settings of effect `match_name` ask for at once
/// (`value`: a parameter's value now); `None` for an effect that never makes
/// do with fewer ([`effect_short`]).
pub fn frames_asked(match_name: &str, value: impl Fn(u32) -> Option<f64>) -> Option<usize> {
    match match_name {
        "ADBE Time Displacement" => {
            let steps = 2. * value(2)?.abs() * value(3)?.max(0.) + 2.;
            Some(steps.min(256.) as usize)
        }
        _ => None,
    }
}

/// Whether the layer at `time` is a picture of its own: not the effect's
/// input, and inside the layer's in and out points (AE lets them swap places).
fn has_picture(p: &EffectParams<'_>, time: Time) -> bool {
    time != p.comp_time && (p.layer_out <= p.layer_in || (p.layer_in..p.layer_out).contains(&time))
}

/// The frames (comp times) and weights that Wide Time, Force Motion Blur and
/// Timewarp average; times equal to the current one use the effect's input.
fn mixed_frames(kind: Kind, p: &EffectParams<'_>, v: Params<'_>) -> Vec<(Time, f32)> {
    let step = p.time_step.as_seconds();
    let mut out: Vec<(Time, f32)> = Vec::new();
    let mut add = |time: Time, w: f64| match out.iter_mut().find(|(t, _)| *t == time) {
        Some((_, acc)) => *acc += w as f32,
        None => out.push((time, w as f32)),
    };
    match kind {
        Kind::WideTime => {
            let (forward, backward) = (v.f(1).max(0.) as i64, v.f(2).max(0.) as i64);
            // The frames count less the further away they are, evenly down to
            // none one step past the last on their side (AE 26.2.1).
            let side = |k: i64| (if k < 0 { backward } else { forward } + 1) as f64;
            let weight = |k: i64| 1. - k.abs() as f64 / side(k);
            let sum: f64 = (-backward..=forward).map(weight).sum();
            for k in -backward..=forward {
                let time = p.comp_time + Time::from_seconds(k as f64 * step);
                add(time, weight(k) / sum);
            }
        }
        Kind::ForceBlur => {
            let n = v.f(1).max(1.) as i64;
            // The comp's shutter is open only for layers with motion blur on. The
            // first sample is where the shutter opens (AE 26.2.1).
            let (angle, phase) = match (v.b(2), p.motion_blur) {
                (true, _) => (v.f(3), v.f(5)),
                (false, true) => (p.shutter_angle, p.shutter_phase),
                (false, false) => (0., 0.),
            };
            for i in 0..n {
                let at = phase / 360. + angle / 360. * i as f64 / n as f64;
                add(p.comp_time + Time::from_seconds(at * step), 1. / n as f64);
            }
        }
        Kind::Timewarp => {
            let samples = timewarp_samples(p, v);
            let n = samples.len() as f64;
            for frame in samples {
                let f0 = frame.floor();
                let w = if v.popup(1) == 1 { 0. } else { frame - f0 };
                for (f, weight) in [(f0, 1. - w), (f0 + 1., w)] {
                    if weight > 1e-4 {
                        add(source_frame_time(p, f), weight / n);
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// Timewarp's source positions (fractional frames at the comp rate): one, or
/// one per motion-blur sample across what the shutter sees.
fn shutter_times(p: &EffectParams<'_>, v: Params<'_>) -> Vec<Time> {
    if !v.b(24) {
        return vec![p.time];
    }
    let (angle, phase) = if v.popup(25) == 2 {
        (p.shutter_angle, p.shutter_phase)
    } else {
        (v.f(26), -v.f(26) * 0.5)
    };
    if angle == 0. {
        return vec![p.time];
    }
    let n = v.f(27).max(1.) as usize;
    let step = p.time_step.as_seconds() / p.layer_time_scale;
    (0..n)
        .map(|i| {
            let offset = phase + angle * (i as f64 + 0.5) / n as f64;
            p.time + Time::from_seconds(step * offset / 360.)
        })
        .collect()
}

fn timewarp_samples(p: &EffectParams<'_>, v: Params<'_>) -> Vec<f64> {
    let fps = p.frame_rate.as_f64();
    let track = p.tracks.iter().find(|(id, _)| *id == 3);
    shutter_times(p, v)
        .into_iter()
        .map(|time| {
            let frame = if v.popup(2) == 2 {
                v.at_time(time).f(4)
            } else {
                let seconds = time.as_seconds();
                let integral =
                    track.map_or_else(|| seconds * v.f(3), |(_, t)| t.signed_integral(seconds));
                integral * fps / 100.
            };
            frame + 1e-9
        })
        .collect()
}

/// The comp time showing source frame `frame` of the layer.
fn source_frame_time(p: &EffectParams<'_>, frame: f64) -> Time {
    local_offset(p, frame / p.frame_rate.as_f64() - p.time.as_seconds())
}

/// Exposure offsets as fractions of the motion from the current to the next frame.
fn pixel_shutter(v: Params<'_>) -> (f32, f32, u32) {
    let (phase, angle) = if v.popup(1) == 2 {
        (v.p.shutter_phase, v.p.shutter_angle)
    } else {
        (-v.f(2) * 0.5, v.f(2))
    };
    (
        (phase / 360.) as f32,
        (angle / 360.) as f32,
        v.f(3).max(1.) as u32,
    )
}

fn stationary_shutter(v: Params<'_>) -> bool {
    let (start, span, samples) = pixel_shutter(v);
    span == 0. || (samples == 1 && start + span / 2. == 0.)
}

/// Adds `sample · weight` into `out` (Echo's Blend operator).
fn accumulate(
    target: &mut dyn EffectTarget,
    pass: &Pass,
    input: &GpuImage,
    out: Option<GpuImage>,
    sample: &GpuImage,
    weight: f32,
    how: Store,
) -> Result<GpuImage, RenderError> {
    let first = out.is_none();
    let previous = out.unwrap_or_else(|| input.clone());
    pass.dispatch(
        target,
        [sample, input, &previous],
        [0, 7, u32::from(first), how as u32],
        [weight, 0., 0., 0.],
    )
}

/// The layer before this effect at `time` (the input itself now).
fn frame_at(
    target: &dyn EffectTarget,
    p: &EffectParams<'_>,
    input: &GpuImage,
    time: Time,
) -> Option<GpuImage> {
    if time == p.comp_time {
        return Some(input.clone());
    }
    before_effect(p, time)
        .and_then(|d| target.effect_layer(&d))
        .cloned()
}

fn mixed_dependency(kind: Kind, v: Params<'_>, time: Time) -> Option<LayerDependency> {
    let native_motion_blur = match kind {
        Kind::WideTime => v.popup(3) == 1,
        Kind::ForceBlur => v.popup(4) == 1,
        _ => true,
    };
    if native_motion_blur && time == v.p.comp_time {
        return None;
    }
    Some(LayerDependency {
        layer: layer_input::own_layer(v.p)?,
        time,
        stage: LayerStage::BeforeEffect {
            effect: v.p.effect.path.clone(),
            native_motion_blur,
        },
    })
}

fn difference_target(p: &EffectParams<'_>, v: Params<'_>) -> Option<LayerDependency> {
    let mut dep = layer_input::dependency(p, 1, true)?;
    dep.time = local_offset(p, v.f(2));
    Some(dep)
}

/// The steps of Time Displacement ([`displaced_steps`]) and how many frames
/// they show and would show. Without room for all ([`EffectParams::pictures`])
/// neighbouring steps show one frame, so every pixel still has a picture.
struct Displaced {
    steps: Vec<(Time, [u32; 2])>,
    used: usize,
    asked: usize,
}

fn displaced(p: &EffectParams<'_>, v: Params<'_>) -> Displaced {
    let mut steps = displaced_steps(p, v);
    let mut own: Vec<_> = steps
        .iter_mut()
        .filter(|(time, _)| has_picture(p, *time))
        .collect();
    let asked = own.len();
    let used = asked.min(p.pictures);
    if used < asked {
        let times: Vec<_> = own.iter().map(|(time, _)| *time).collect();
        for (i, step) in own.iter_mut().enumerate() {
            // The middle one of the steps that share a frame.
            let first = (i * used / asked * asked).div_ceil(used);
            let end = ((i * used / asked + 1) * asked).div_ceil(used);
            step.0 = times[(first + end - 1) / 2];
        }
    }
    Displaced { steps, used, asked }
}

/// The time each map level shows, neighbouring levels of the same time
/// together.
fn displaced_steps(p: &EffectParams<'_>, v: Params<'_>) -> Vec<(Time, [u32; 2])> {
    let interval = 1. / v.f(3).max(0.009995);
    let max = v.f(2);
    let mut steps: Vec<(Time, [u32; 2])> = Vec::new();
    // All pixels in one time bin can share the same upstream frame.
    let seconds = p.time.as_seconds();
    for level in 0..256 {
        let shifted = seconds + (f64::from(level) - 127.) * max / 128.;
        let bucket = shifted - shifted.rem_euclid(interval);
        // The sampled time has 16 fractional bits in seconds. Rounding can
        // put it just before an input frame boundary.
        let sample = (bucket * 65536.).round() / 65536.;
        let time = local_offset(p, sample - seconds);
        match steps.last_mut() {
            Some((last, range)) if *last == time => range[1] = level,
            _ => steps.push((time, [level, level])),
        }
    }
    steps
}

impl Effect for Temporal {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn integrated_parameters(&self) -> &'static [u32] {
        if self.kind == Kind::Timewarp {
            &[3]
        } else {
            &[]
        }
    }

    fn parameter_ids(&self) -> &'static [u32] {
        if self.kind == Kind::Timewarp {
            &[4]
        } else {
            &[]
        }
    }

    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        let v = Params::new(&self.def, p);
        if self.kind != Kind::Timewarp || v.popup(2) != 2 || !v.b(24) {
            return Vec::new();
        }
        let mut times = shutter_times(p, v);
        times.sort_unstable();
        times.dedup();
        times
    }

    fn full_surface(&self) -> bool {
        // Estimate one layer-aligned motion field for every preview tile.
        matches!(self.kind, Kind::PixelMotionBlur | Kind::Timewarp)
    }

    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        let v = Params::new(&self.def, p);
        match self.kind {
            Kind::Echo if v.f(1) != 0. => {
                let mut echoes = echoes(p, v);
                echoes.dedup_by_key(|echo| echo.number);
                echoes
                    .into_iter()
                    .filter(|echo| echo.number > 0)
                    .filter_map(|echo| before_effect(p, echo.time?))
                    .collect()
            }
            Kind::Echo => Vec::new(),
            Kind::Posterize => {
                let time = held_time(p, v.f(1).max(0.009995));
                (time != p.comp_time)
                    .then(|| before_effect(p, time))
                    .flatten()
                    .into_iter()
                    .collect()
            }
            Kind::Difference => difference_target(p, v).into_iter().collect(),
            Kind::PixelMotionBlur if stationary_shutter(v) => Vec::new(),
            Kind::PixelMotionBlur => [p.comp_time + p.time_step, p.comp_time - p.time_step]
                .into_iter()
                .filter_map(|time| before_effect(p, time))
                .collect(),
            Kind::Interpolate => next_frame(p).into_iter().collect(),
            Kind::Timewarp => timewarp::dependencies(p, v),
            Kind::WideTime | Kind::ForceBlur => mixed_frames(self.kind, p, v)
                .into_iter()
                .filter_map(|(time, _)| mixed_dependency(self.kind, v, time))
                .collect(),
            Kind::Displacement => {
                let Some(map) = layer_input::dependency(p, 1, true) else {
                    return Vec::new();
                };
                let mut times: Vec<_> = displaced(p, v)
                    .steps
                    .into_iter()
                    .map(|(time, _)| time)
                    .filter(|&time| time != p.comp_time)
                    .collect();
                times.dedup();
                std::iter::once(map)
                    .chain(times.into_iter().filter_map(|time| before_effect(p, time)))
                    .collect()
            }
        }
    }

    fn layers_at_once(&self, p: &EffectParams<'_>) -> Option<usize> {
        matches!(self.kind, Kind::Echo | Kind::WideTime | Kind::ForceBlur)
            .then(|| p.pictures.clamp(1, AT_ONCE))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl TargetEffect for Temporal {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let v = Params::new(&self.def, p);
        let grid = image_grid::grid_scale(p, input);
        let layer = if p.layer_bounds.is_empty() {
            image_grid::pixel_rect(input.rect, 1. / grid)
        } else {
            image_grid::layer_rect(p)
        };
        let pass = Pass { roi, layer, grid };
        match self.kind {
            Kind::Echo => {
                let echoes = echoes(p, v).into_iter();
                let echoes = echoes.filter(|echo| self.in_part(p, echo.number));
                echo(target, p, v, input, &pass, echoes.collect())
            }
            Kind::Difference => {
                let Some(other) = difference_target(p, v)
                    .and_then(|d| target.effect_layer(&d))
                    .cloned()
                else {
                    return Ok(input.clone());
                };
                pass.dispatch(
                    target,
                    [input, &other, input],
                    [4, v.popup(5) as u32, u32::from(v.b(4)), p.store() as u32],
                    [(v.f(3) / 50.) as f32, 0., 0., 0.],
                )
            }
            Kind::Timewarp => timewarp::render(target, p, v, input, &pass),
            Kind::WideTime | Kind::ForceBlur => {
                let mut number = 0;
                let frames: Vec<_> = mixed_frames(self.kind, p, v)
                    .into_iter()
                    .filter_map(|(time, weight)| {
                        let dep = mixed_dependency(self.kind, v, time);
                        number += usize::from(dep.is_some());
                        if !self.in_part(p, number) {
                            return None;
                        }
                        let sample = match dep {
                            Some(dep) => target.effect_layer(&dep)?,
                            None => input,
                        };
                        Some((sample.clone(), weight))
                    })
                    .collect();
                let mut out = p.part.and_then(|part| part.before).cloned();
                let last = p.part.is_none_or(|part| part.last);
                let count = frames.len();
                for (i, (sample, weight)) in frames.into_iter().enumerate() {
                    let how = if last && i + 1 == count {
                        p.store()
                    } else {
                        p.step()
                    };
                    out = Some(accumulate(target, &pass, input, out, &sample, weight, how)?);
                }
                Ok(out.unwrap_or_else(|| input.clone()))
            }
            Kind::PixelMotionBlur => {
                if stationary_shutter(v) {
                    return Ok(input.clone());
                }
                let other = [p.comp_time + p.time_step, p.comp_time - p.time_step]
                    .into_iter()
                    .find_map(|time| Some((time, frame_at(&*target, p, input, time)?)));
                let Some((time, other)) = other else {
                    return Ok(input.clone());
                };
                let (start, span, samples) = pixel_shutter(v);
                let direction = if time < p.comp_time { 1. } else { -1. };
                let field = flow::Pair {
                    images: [input, &other],
                    times: [p.comp_time, time],
                    layer: &layer_input::own_layer(p).unwrap_or_else(|| p.effect.path.clone()),
                    roi,
                    grid,
                    detail: v.f(4),
                    analysis: flow::Analysis::default(),
                }
                .forward(target)?;
                flow::vector_blur(
                    target,
                    input,
                    &field,
                    roi,
                    grid,
                    start * direction,
                    span * direction,
                    samples,
                )
            }
            Kind::Interpolate => {
                let next = next_frame(p).and_then(|d| target.effect_layer(&d)).cloned();
                let Some(next) = next else {
                    return Ok(input.clone());
                };
                let phase = v.f(1) as f32;
                let pair = flow::Pair {
                    images: [input, &next],
                    times: [
                        p.comp_time,
                        next_frame(p).expect("resolved next frame").time,
                    ],
                    layer: &layer_input::own_layer(p).unwrap_or_else(|| p.effect.path.clone()),
                    roi,
                    grid,
                    detail: 50.,
                    analysis: flow::Analysis::default(),
                };
                let [ab, ba] = pair.both(target)?;
                pair.interpolate(target, [input, &next], [&ab, &ba], phase, false, false)
            }
            Kind::Posterize => {
                let time = held_time(p, v.f(1).max(0.009995));
                Ok(before_effect(p, time)
                    .and_then(|d| target.effect_layer(&d))
                    .unwrap_or(input)
                    .clone())
            }
            Kind::Displacement => {
                let map = layer_input::dependency(p, 1, true)
                    .and_then(|d| target.effect_layer(&d))
                    .cloned();
                let Some(map) = map else {
                    return Ok(input.clone());
                };
                let Displaced { steps, used, asked } = displaced(p, v);
                effect_short(p, &self.def.name, used, asked);
                if let [(time, _)] = steps.as_slice() {
                    return Ok(before_effect(p, *time)
                        .and_then(|dep| target.effect_layer(&dep))
                        .unwrap_or(input)
                        .clone());
                }
                let rect = image_grid::pixel_rect(roi, grid);
                let levels = target.allocate(rect, grid)?;
                pass.write(
                    target,
                    [input, &map, input],
                    [3, 0, 0, u32::from(v.b(4))],
                    [0.; 4],
                    &levels,
                )?;
                let out = target.allocate(rect, grid)?;
                pass.write(target, [input; 3], [2, 0, 0, 0], [0.; 4], &out)?;
                for (time, range) in steps {
                    if time == p.comp_time {
                        continue;
                    }
                    let sample = before_effect(p, time)
                        .and_then(|d| target.effect_layer(&d))
                        .cloned();
                    if let Some(sample) = sample {
                        pass.write(
                            target,
                            [&sample, &levels, input],
                            [1, range[0], range[1], 0],
                            [0.; 4],
                            &out,
                        )?;
                    }
                }
                Ok(out)
            }
        }
    }
}

fn echo(
    target: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    v: Params<'_>,
    input: &GpuImage,
    pass: &Pass,
    echoes: Vec<Echoed>,
) -> Result<GpuImage, RenderError> {
    let operation = v.popup(5) as u32;
    let part = p.part;
    let mut out = part.and_then(|part| part.before).unwrap_or(input).clone();
    let base = v.f(3);
    // Those there are: the layer may have no picture at some of the times.
    let frames: Vec<_> = echoes
        .into_iter()
        .filter_map(|echo| {
            let frame = match echo.time {
                None => input,
                Some(time) => target.effect_layer(&before_effect(p, time)?)?,
            };
            Some((echo.index, frame.clone()))
        })
        .collect();
    let count = frames.len();
    let last = part.is_none_or(|part| part.last);
    for (i, (index, sampled)) in frames.into_iter().enumerate() {
        let gain = base * v.f(4).powi(index);
        let how = if last && i + 1 == count {
            p.store()
        } else {
            p.step()
        };
        let levels = if p.float {
            0.
        } else if p.sixteen_bpc {
            32768.
        } else {
            255.
        };
        out = pass.dispatch(
            target,
            [&sampled, input, &out],
            [0, operation, u32::from(index == 0), how as u32],
            [gain as f32, levels, 0., 0.],
        )?;
    }
    Ok(out)
}

struct Pass {
    roi: IRect,
    layer: IRect,
    grid: f64,
}

impl Pass {
    fn dispatch(
        &self,
        target: &mut dyn EffectTarget,
        images: [&GpuImage; 3],
        flags: [u32; 4],
        data: [f32; 4],
    ) -> Result<GpuImage, RenderError> {
        let out = target.allocate(image_grid::pixel_rect(self.roi, self.grid), self.grid)?;
        self.write(target, images, flags, data, &out)?;
        Ok(out)
    }

    fn write(
        &self,
        target: &mut dyn EffectTarget,
        images: [&GpuImage; 3],
        flags: [u32; 4],
        data: [f32; 4],
        out: &GpuImage,
    ) -> Result<(), RenderError> {
        let rt = gpu::runtime(target.gpu());
        let kernel = image_grid::kernel_with_inputs(&rt, target.format(), LABEL, SHADER, BYTES, 3)?;
        let mut u = UniformWriter::with_size(BYTES as usize);
        for (i, image) in images.into_iter().enumerate() {
            image_grid::image_coords(&mut u, i * 32, image, self.grid);
        }
        u.i32s(96, &image_grid::rect4(self.roi))
            .i32s(112, &image_grid::rect4(self.layer))
            .f32s(144, &data);
        for (i, flag) in flags.into_iter().enumerate() {
            u.u32(128 + 4 * i, flag);
        }
        let group = rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&images[0].view),
                Resource::View(&images[1].view),
                Resource::View(&images[2].view),
                Resource::View(&out.view),
            ],
        );
        let offset = gpu::push_uniform(&rt, &u);
        let mut pass = target
            .encoder()
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(LABEL),
                timestamp_writes: None,
            });
        gpu::dispatch(&mut pass, &kernel, &group, &[offset], self.roi.size());
        Ok(())
    }
}

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    image_grid::kernel_with_inputs(rt, format, LABEL, SHADER, BYTES, 3)?;
    flow::prewarm(rt, format)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{PrimPath, Value};
    use bae_render::{IRect, RenderEffect};

    /// The frames an effect asks for, in seconds.
    fn frames(match_name: &str, params: Vec<(u32, Value)>, pictures: usize) -> Vec<f64> {
        let effect = RenderEffect {
            path: PrimPath::new("/comps/c/layers/l/effects/e").unwrap(),
            effect: match_name.into(),
            enabled: true,
            params,
        };
        let builtin = builtins()
            .into_iter()
            .find(|b| b.info.match_name == match_name);
        let p = EffectParams {
            comp_time: Time::from_seconds(2.),
            time: Time::from_seconds(2.),
            layer_in: Time::from_seconds(0.5),
            layer_out: Time::from_seconds(10.),
            layer_bounds: IRect::new(0, 0, 8, 8),
            pictures,
            ..EffectParams::new(&effect)
        };
        let asked = builtin.unwrap().effect().layer_dependencies(&p);
        let own = asked.iter().filter(|d| d.layer.as_str().ends_with("/l"));
        own.map(|d| d.time.as_seconds()).collect()
    }

    /// Echo asks for all its echoes, however few there is room for at once, but not for
    /// those outside of the layer's in and out points and, of many, not for those that
    /// decayed to nothing.
    #[test]
    fn echo_asks_for_what_there_is_to_see() {
        let echo = |count, decay, pictures| {
            let params = vec![
                (1, Value::Float(-0.1)),
                (2, Value::Int(count)),
                (4, Value::Float(decay)),
            ];
            frames("ADBE Echo", params, pictures)
        };
        assert_eq!(echo(4, 1., usize::MAX), [1.9, 1.8, 1.7, 1.6]);
        assert_eq!(echo(4, 1., 1), echo(4, 1., usize::MAX));
        // The layer begins at 0.5 s.
        assert_eq!(echo(20, 1., 4).len(), 15);
        assert_eq!(echo(30000, 1., 4), echo(20, 1., 4));
        // Few are all drawn; of many those after the 64th and before what is left adds up
        // to a tenth of a level.
        let fine = |count, decay: f64| {
            let params = vec![
                (1, Value::Float(-0.001)),
                (2, Value::Int(count)),
                (4, Value::Float(decay)),
            ];
            frames("ADBE Echo", params, 8).len()
        };
        assert_eq!((fine(60, 0.5), fine(1000, 0.5)), (60, 64));
        let kept = fine(1000, 0.95);
        let left = |n: usize| 0.95_f64.powi(n as i32 + 1) / 0.05;
        assert!((65..1000).contains(&kept), "{kept}");
        assert!(
            left(kept) < 0.1 / 255. && left(kept - 1) > 0.09 / 255.,
            "{kept}"
        );
        assert_eq!(fine(1000, 1.), 1000);
    }

    /// Time Displacement spreads the frames there is room for over its range:
    /// every step still shows one.
    #[test]
    fn time_displacement_shares_the_frames_that_fit() {
        let displace = |pictures| {
            let map = PrimPath::new("/comps/c/layers/map").unwrap();
            let params = vec![
                (1, Value::PrimRef(map)),
                (2, Value::Float(1.)),
                (3, Value::Float(20.)),
            ];
            frames("ADBE Time Displacement", params, pictures)
        };
        let all = displace(usize::MAX);
        assert!(all.len() > 30, "{}", all.len());
        assert_eq!(displace(all.len()), all);
        let few = displace(5);
        assert_eq!(few.len(), 5);
        assert!(few.iter().all(|t| all.contains(t)));
        assert!(few[0] < 1.3 && few[4] > 2.7, "{few:?}");
    }
}
