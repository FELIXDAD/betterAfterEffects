//! Pre-comp layers with Collapse Transformations on (AE-CMP-051, AE-CMP-053,
//! AE-CMP-424; all measured in AE 26.2.1).
//!
//! * The pre-comp's layers take the layer's place in the stack, whether its 3D
//!   switch is on or not: the 3D ones are placed by its matrix (its 2D
//!   transform on the z = 0 plane), sort and intersect with the 3D layers
//!   around them, and are seen and lit by this comp's camera and lights; the
//!   pre-comp's own cameras and lights are ignored. The 2D ones stay 2D, also
//!   under a 3D pre-comp layer: placed like the 2D children of a 3D parent.
//!   Each is faded by the layer's opacity. Their blending modes, stencils and
//!   adjustment layers reach this comp's layers below; the pre-comp layer's
//!   own blending mode and Preserve Underlying Transparency are ignored. Their
//!   own Motion Blur switches count, with the motion of the pre-comp layer too.
//! * With an effect (switched off, too), a closed mask, a layer style or a
//!   track matte, the pre-comp is drawn on its own (a *group*): the same
//!   layers, camera and lights over a frame of this comp's size, then the
//!   masks where the layer is, then the effects in this comp's pixels.
//! * So is what another layer has for a matte, beside the layers seen here.
//!   Its layers are faded one by one, and their picture once more.
//!
//! Where that makes no difference ([`differs`]) a collapsed pre-comp is left as
//! it is: the graph draws it in its own pixels ([`crate::graph`]), and keeps
//! that picture while only the pre-comp layer moves.

use std::sync::Arc;

use glam::{DAffine2, DMat4, DVec2};

use crate::anim::affine_2d;
use crate::blend::{BlendMode, MaskMode};
use crate::geom::axis_scales;
use crate::input::{Dependency, LayerContent, RenderComp, RenderLayer};
use crate::light::Light;
use crate::motion::{CompMotionBlur, LayerSample};
use crate::three_d::Homography;

/// What a collapse tells its caller of a pre-comp whose layers moved into the
/// comp around it: the layer and its comp are no longer in the frame.
pub(crate) type Merged<'a> = dyn FnMut(Dependency, Dependency) + 'a;

/// Draws the collapsed pre-comps of `comp` as AE does. `sampled`: whether an
/// expression reads that layer's pixels (`sampleImage`).
pub(crate) fn collapse_precomps(
    comp: &mut RenderComp,
    sampled: &dyn Fn(&bae_model::PrimPath) -> bool,
    merged: &mut Merged<'_>,
) {
    let mut i = 0;
    while i < comp.layers.len() {
        let layer = &mut comp.layers[i];
        let shown = layer.visible && layer.active;
        let LayerContent::Comp(nested) = &mut layer.content else {
            i += 1;
            continue;
        };
        if !layer.continuous || nested.placed {
            i += 1;
            continue;
        }
        if layer.adjustment {
            // Its picture only says where its effects apply.
            collapse_precomps(Arc::make_mut(nested), sampled, merged);
            i += 1;
            continue;
        }
        let path = layer.path.clone();
        let matte = comp
            .layers
            .iter()
            .any(|l| l.active && l.track_matte.is_some_and(|m| m.layer == i));
        let environment = comp
            .lights
            .iter()
            .any(|l| l.environment.is_some_and(|e| e.layer == i));
        let read = sampled(&path)
            || comp.layers.iter().any(|l| {
                l.path != path
                    && l.effects.iter().any(|e| {
                        e.enabled && e.params.iter().any(|(_, v)| v.as_prim_ref() == Some(&path))
                    })
            });
        if !shown && !matte && !environment && !read {
            i += 1;
            continue;
        }
        let alone = alone(&comp.layers[i]);
        let own = environment || !shown || alone;
        let fades = matte && !alone && comp.layers[i].opacity < 1.0;
        if !fades && !differs(&comp.layers[i], own) {
            if !own {
                let layer = &mut comp.layers[i];
                layer.blend_mode = BlendMode::Normal;
                layer.preserve_transparency = false;
            }
            i += 1;
            continue;
        }
        if own {
            draw_alone(comp, i, fades, sampled, merged);
            i += 1;
            continue;
        }
        // Effects, expressions and mattes still find the layer, drawn on its own.
        if read {
            aside(comp, i, false, sampled, merged);
        }
        if matte {
            let copy = aside(comp, i, fades, sampled, merged);
            let mattes = comp
                .layers
                .iter_mut()
                .filter_map(|l| l.track_matte.as_mut());
            for m in mattes.filter(|m| m.layer == i) {
                m.layer = copy;
            }
        }
        // The layers brought here are looked at next: collapsed pre-comps too.
        let (layer, nested) = splice(comp, i);
        merged(layer, nested);
    }
}

/// Gives the pre-comp layer `i` a picture of its own ([`group`]).
fn draw_alone(
    comp: &mut RenderComp,
    i: usize,
    fades: bool,
    sampled: &dyn Fn(&bae_model::PrimPath) -> bool,
    merged: &mut Merged<'_>,
) {
    let mut group = group(comp, i, fades);
    collapse_precomps(&mut group, sampled, merged);
    comp.layers[i].content = LayerContent::Comp(Arc::new(group));
}

/// Puts a copy of the pre-comp layer `i` that is not seen, drawn on its own, under all the
/// layers of `comp`: which one that is.
fn aside(
    comp: &mut RenderComp,
    i: usize,
    fades: bool,
    sampled: &dyn Fn(&bae_model::PrimPath) -> bool,
    merged: &mut Merged<'_>,
) -> usize {
    let mut hidden = comp.layers[i].clone();
    hidden.visible = false;
    let differs = fades || differs(&hidden, true);
    comp.layers.push(hidden);
    let copy = comp.layers.len() - 1;
    if differs {
        draw_alone(comp, copy, fades, sampled, merged);
    }
    copy
}

/// Whether the layers of `comp`, or of the collapsed pre-comps in it, are 3D.
fn has_3d(comp: &RenderComp) -> bool {
    comp.layers.iter().any(|l| {
        l.matrix_3d.is_some()
            || matches!(&l.content, LayerContent::Comp(nested)
                if l.continuous && !nested.placed && has_3d(nested))
    })
}

/// Whether the collapsed pre-comp `layer`, drawn on its `own` or as layers of
/// its comp, looks other than its comp's picture placed by its transform.
fn differs(layer: &RenderLayer, own: bool) -> bool {
    let LayerContent::Comp(nested) = &layer.content else {
        return false;
    };
    let draws = |l: &&RenderLayer| {
        l.visible && l.active && (l.adjustment || !matches!(l.content, LayerContent::None))
    };
    // A collapsed pre-comp in it brings its layers here too.
    fn any(comp: &RenderComp, is: &dyn Fn(&RenderLayer) -> bool) -> bool {
        comp.layers.iter().any(|l| {
            is(l)
                || matches!(&l.content, LayerContent::Comp(nested)
                    if l.continuous && !nested.placed && any(nested, is))
        })
    }
    if layer.matrix_3d.is_some() || has_3d(nested) {
        return true;
    }
    // Which layers are blurred, and by which motion.
    if !layer.motion_samples.is_empty() || any(nested, &|l| !l.motion_samples.is_empty()) {
        return true;
    }
    // Magnified: vectors stay sharp, and so do pictures shown smaller there.
    if axis_scales(&layer.transform).max_element() > 1.0 + 1e-6 && any(nested, &magnifies) {
        return true;
    }
    if own {
        // Effects work in this comp's pixels.
        return layer.effects.iter().any(|e| e.enabled);
    }
    // One by one over what is below: fades, modes and adjustments.
    (layer.opacity < 1.0 && nested.layers.iter().filter(draws).count() > 1)
        || any(nested, &|l| {
            draws(&l)
                && (l.adjustment || l.blend_mode != BlendMode::Normal || l.preserve_transparency)
        })
}

/// Whether `layer` has more detail than its own comp shows of it at 100 %.
fn magnifies(layer: &RenderLayer) -> bool {
    match &layer.content {
        LayerContent::Custom(c) => {
            c.provider != crate::input::VECTOR_FOOTAGE_PROVIDER || layer.continuous
        }
        LayerContent::Footage(_) | LayerContent::Comp(_) => {
            axis_scales(&layer.transform).min_element() < 1.0 - 1e-6
        }
        _ => false,
    }
}

/// Whether a collapsed pre-comp layer is drawn on its own. Effects that are switched off
/// count, masks that do not mask (open ones, those of mode None) do not.
fn alone(layer: &RenderLayer) -> bool {
    let masks = |m: &crate::input::RenderMask| m.mode != MaskMode::None && m.shape.closed;
    !layer.effects.is_empty()
        || layer.effects_off
        || layer.masks.iter().any(masks)
        || layer.track_matte.is_some()
        || layer.layer_styles.as_ref().is_some_and(|s| s.enabled)
        // A Photoshop group's mask, drawn as a stencil in its comp.
        || matches!(&layer.content, LayerContent::Comp(nested)
            if nested.layers.iter().any(|l| {
                l.blend_mode.is_stencil() && l.path.ancestors().any(|p| p == layer.path)
            }))
}

/// A 2D layer's transform as a 3D placement on the z = 0 plane.
fn embed_2d(t: &DAffine2) -> DMat4 {
    DMat4::from_cols(
        glam::DVec4::new(t.matrix2.x_axis.x, t.matrix2.x_axis.y, 0.0, 0.0),
        glam::DVec4::new(t.matrix2.y_axis.x, t.matrix2.y_axis.y, 0.0, 0.0),
        glam::DVec4::Z,
        glam::DVec4::new(t.translation.x, t.translation.y, 0.0, 1.0),
    )
}

/// `layer`, a layer of the comp that the pre-comp layer `by` shows, placed in
/// the comp `by` is in. `samples`: how many motion-blur samples that comp has.
fn place(layer: &mut RenderLayer, by: &RenderLayer, samples: Option<usize>) {
    // A collapsed pre-comp keeps both placements: its 2D layers lie by the 2D
    // one, its 3D layers by the 3D one of the pre-comps around it.
    let precomp = layer.continuous && matches!(layer.content, LayerContent::Comp(_));
    let placed = |inner: LayerSample, outer: LayerSample| {
        let world = || {
            outer
                .matrix_3d
                .unwrap_or_else(|| embed_2d(&outer.transform))
        };
        let matrix_3d = match inner.matrix_3d {
            Some(m) => Some(world() * m),
            None if precomp && outer.matrix_3d.is_some() => {
                Some(world() * embed_2d(&inner.transform))
            }
            None => None,
        };
        LayerSample {
            transform: match &matrix_3d {
                Some(m) if !precomp => affine_2d(m),
                _ => outer.transform * inner.transform,
            },
            matrix_3d,
        }
    };
    let at = |l: &RenderLayer, k: usize, n: usize| match l.motion_samples.len() {
        0 => LayerSample {
            transform: l.transform,
            matrix_3d: l.matrix_3d,
        },
        own => l.motion_samples[k * own / n],
    };
    // Its own Motion Blur switch decides, with the motion of both. A collapsed
    // pre-comp passes the motion on to its layers.
    let own = layer.motion_samples.len();
    let blurred = if own > 0 || precomp {
        own.max(by.motion_samples.len())
    } else {
        0
    };
    if blurred > 0 {
        let n = samples.unwrap_or(blurred);
        layer.motion_samples = (0..n)
            .map(|k| placed(at(layer, k, n), at(by, k, n)))
            .collect();
    }
    let still = |l: &RenderLayer| LayerSample {
        transform: l.transform,
        matrix_3d: l.matrix_3d,
    };
    let s = placed(still(layer), still(by));
    layer.transform = s.transform;
    layer.matrix_3d = s.matrix_3d;
}

/// Puts the layers of the pre-comp layer `i` in its place.
fn splice(comp: &mut RenderComp, i: usize) -> (Dependency, Dependency) {
    let samples = comp.motion_blur.as_ref().map(|m| m.times.len());
    let now = comp.time;
    let mut outer = comp.layers[i].clone();
    let LayerContent::Comp(nested) = std::mem::replace(&mut outer.content, LayerContent::None)
    else {
        unreachable!("a pre-comp layer");
    };
    let mut inner = nested.layers.clone();
    let n = inner.len();
    for l in &mut inner {
        place(l, &outer, samples);
        l.opacity *= outer.opacity;
        if let Some(t) = &mut l.track_matte {
            t.layer += i;
        }
        // Its times were the pre-comp's.
        let here = |t: bae_model::Time| {
            let from_now = (t - nested.time).flicks() as f64 * outer.time_scale;
            now + bae_model::Time::from_flicks(from_now.round() as i64)
        };
        l.start_time = here(l.start_time);
        (l.in_point, l.out_point) = (here(l.in_point), here(l.out_point));
        if l.in_point > l.out_point {
            std::mem::swap(&mut l.in_point, &mut l.out_point);
        }
        l.time_scale *= outer.time_scale;
    }
    // Indices past the pre-comp move by the layers it adds.
    let shift = |index: &mut usize| {
        if *index > i {
            *index = *index + n - 1;
        }
    };
    let shift_lights = |lights: &mut [Light]| {
        for light in lights {
            if let Some(index) = &mut light.scope_below {
                shift(index);
            }
            if let Some(e) = &mut light.environment {
                shift(&mut e.layer);
            }
        }
    };
    for t in comp
        .layers
        .iter_mut()
        .filter_map(|l| l.track_matte.as_mut())
    {
        shift(&mut t.layer);
    }
    shift_lights(&mut comp.lights);
    if let Some(mb) = &mut comp.motion_blur
        && mb.lights.iter().any(|lights| {
            lights
                .iter()
                .any(|l| l.scope_below.is_some() || l.environment.is_some())
        })
    {
        for lights in &mut Arc::make_mut(mb).lights {
            let mut moved = lights.to_vec();
            shift_lights(&mut moved);
            *lights = moved.into();
        }
    }
    comp.layers.splice(i..=i, inner);
    let dependency = |path: &bae_model::PrimPath, time| Dependency {
        path: path.clone(),
        time,
    };
    let merged = (
        dependency(&outer.path, outer.time),
        dependency(&nested.path, nested.time),
    );
    comp.merged.extend([merged.0.clone(), merged.1.clone()]);
    merged
}

/// The pre-comp layer `i` drawn on its own: its layers where this comp shows
/// them, seen by this comp's camera. The layer itself then covers this comp,
/// with its masks where they were. `fades`: each layer has the opacity of the pre-comp's.
fn group(comp: &mut RenderComp, i: usize, fades: bool) -> RenderComp {
    let samples = comp.motion_blur.as_ref().map(|m| m.times.len());
    let outer = comp.layers[i].clone();
    let LayerContent::Comp(nested) = &outer.content else {
        unreachable!("a pre-comp layer");
    };
    let mut layers = nested.layers.clone();
    for l in &mut layers {
        place(l, &outer, samples);
        if fades {
            l.opacity *= outer.opacity;
        }
    }
    // Lights that light the layers below them only; an environment light's
    // picture comes along, unseen.
    let mut environment = Vec::new();
    let mut lights_for = |lights: &[Light]| -> Vec<Light> {
        lights
            .iter()
            .filter(|l| l.scope_below.is_none_or(|light| i > light))
            .map(|l| {
                let mut l = *l;
                l.scope_below = None;
                if let Some(e) = &mut l.environment {
                    let known = environment.iter().position(|&k| k == e.layer);
                    e.layer = layers.len()
                        + known.unwrap_or_else(|| {
                            environment.push(e.layer);
                            environment.len() - 1
                        });
                    e.background = None;
                }
                l
            })
            .collect()
    };
    let lights = lights_for(&comp.lights);
    let motion_blur = comp.motion_blur.as_ref().map(|mb| {
        Arc::new(CompMotionBlur {
            lights: mb.lights.iter().map(|l| lights_for(l).into()).collect(),
            ..(**mb).clone()
        })
    });
    for source in environment {
        if let Some(l) = comp.layers.get(source) {
            layers.push(RenderLayer {
                visible: false,
                track_matte: None,
                ..l.clone()
            });
        }
    }
    let size = DVec2::new(comp.width.into(), comp.height.into());
    let map = match &outer.matrix_3d {
        Some(world) => Homography(comp.view_camera().plane_homography(world, size)),
        None => Homography::from_affine(&outer.transform),
    };
    let layer = &mut comp.layers[i];
    crate::graph::project_masks(&map, layer.masks.iter_mut());
    crate::graph::project_masks(&map, layer.effect_masks.iter_mut().map(|(_, m)| m));
    layer.transform = DAffine2::IDENTITY;
    layer.matrix_3d = None;
    layer.motion_samples = Arc::new([]);
    RenderComp {
        path: nested.path.clone(),
        time: nested.time,
        width: comp.width,
        height: comp.height,
        pixel_aspect: comp.pixel_aspect,
        frame_rate: nested.frame_rate,
        background: nested.background,
        shutter: comp.shutter,
        layers,
        camera: comp.camera,
        default_camera: comp.default_camera,
        lights,
        motion_blur,
        working_space: comp.working_space.clone(),
        software: comp.software,
        placed: true,
        merged: Vec::new(),
    }
}
