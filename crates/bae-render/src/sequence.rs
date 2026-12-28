//! What is particular to the clips of a sequence once each is a layer: a
//! transition makes one picture of two, and masks come after the effects.

use std::sync::Arc;

use bae_anim::EvaluatedComp;
use glam::DAffine2;

use crate::blend::BlendMode;
use crate::effect::{TransitionAt, TransitionSides};
use crate::input::{
    LayerContent, RenderComp, RenderEffect, RenderLayer, RenderTransition, TrackMatte,
};

/// `rc`: `ec`, converted layer by layer. The layers of a comp stay as they are.
pub(crate) fn assemble(rc: &mut RenderComp, ec: &EvaluatedComp) {
    let transitions = ec.layers.iter().any(|l| l.transition.is_some());
    if !transitions && !ec.layers.iter().any(|l| l.masks_last) {
        return;
    }
    for (layer, own) in rc.layers.iter_mut().zip(&ec.layers) {
        if own.masks_last {
            masks_last(
                layer,
                (rc.frame_rate, rc.working_space.clone(), rc.software),
            );
        }
    }
    if !transitions {
        return;
    }
    let mut empty = rc.clone();
    empty.layers = Vec::new();
    // What a clip looks like by itself in the frame.
    let alone = |i: usize| {
        let mut picture = empty.clone();
        let mut layer = RenderLayer {
            visible: true,
            blend_mode: BlendMode::Normal,
            ..rc.layers[i].clone()
        };
        // (What cuts it out comes along, and is not seen there either.)
        layer.track_matte = layer.track_matte.and_then(|matte| {
            let own = rc.layers.get(matte.layer)?;
            picture.layers.push(RenderLayer {
                visible: false,
                track_matte: None,
                ..own.clone()
            });
            Some(TrackMatte { layer: 0, ..matte })
        });
        picture.layers.push(layer);
        Arc::new(picture)
    };
    let mut layers = Vec::with_capacity(rc.layers.len());
    let mut used = vec![false; rc.layers.len()];
    for (i, own) in ec.layers.iter().enumerate() {
        let Some(t) = own.transition.as_deref() else {
            continue;
        };
        used[i] = true;
        t.from.into_iter().chain(t.to).for_each(|i| used[i] = true);
        let goes = t.from.map_or_else(|| Arc::new(empty.clone()), alone);
        let sides = match (t.from, t.to) {
            (Some(_), None) => TransitionSides::Goes,
            (None, _) => TransitionSides::Comes,
            _ => TransitionSides::Both,
        };
        let params = t.effect.params.iter();
        let params = params.filter_map(|(id, v)| Some((id.parse().ok()?, v.clone())));
        let clip = &rc.layers[i];
        let mut layer = RenderLayer::new(clip.path.clone(), LayerContent::Comp(goes));
        layer.time = clip.time;
        layer.start_time = clip.start_time;
        layer.in_point = clip.in_point;
        layer.out_point = clip.out_point;
        layer.transform = DAffine2::IDENTITY;
        layer.pixel_aspect = rc.pixel_aspect;
        layer.duration = clip.duration;
        // (Unless it cuts another one out.)
        layer.visible = clip.visible;
        // All along that of the one that goes (Premiere 26.0.2).
        layer.blend_mode = rc.layers[t.from.unwrap_or(i)].blend_mode;
        layer.effects = vec![RenderEffect {
            path: t.effect.path.clone(),
            effect: t.effect.match_name.clone(),
            enabled: true,
            params: params.collect(),
        }];
        layer.transition = Some(Arc::new(RenderTransition {
            at: TransitionAt {
                progress: t.progress,
                step: t.step,
                sides,
            },
            comes: t.to.map(alone),
        }));
        layers.push((i, layer));
    }
    let mut mixed = layers.into_iter().peekable();
    let clips = std::mem::take(&mut rc.layers).into_iter().enumerate();
    // Where each of them is now.
    let mut now = vec![None; used.len()];
    for (i, clip) in clips {
        now[i] = Some(rc.layers.len());
        match mixed.next_if(|(at, _)| *at == i) {
            Some((_, layer)) => rc.layers.push(layer),
            None if used[i] => now[i] = None,
            None => rc.layers.push(clip),
        }
    }
    for layer in &mut rc.layers {
        layer.track_matte = layer.track_matte.and_then(|matte| {
            let at = now.get(matte.layer).copied().flatten()?;
            Some(TrackMatte { layer: at, ..matte })
        });
    }
}

/// The effects draw in a picture of the clip's own; its masks cut that.
fn masks_last(
    layer: &mut RenderLayer,
    (frame_rate, working_space, software): (bae_model::FrameRate, bae_color::WorkingSpace, bool),
) {
    if layer.masks.is_empty() || layer.effects.is_empty() || layer.adjustment {
        return;
    }
    let size = match &layer.content {
        LayerContent::Comp(nested) => Some([nested.width, nested.height]),
        LayerContent::Solid { width, height, .. } => Some([*width, *height]),
        LayerContent::Footage(footage) => footage.size,
        LayerContent::Custom(custom) => custom.size,
        _ => None,
    };
    let Some([width, height]) = size.filter(|[w, h]| *w > 0 && *h > 0) else {
        return;
    };
    let mut inner = RenderLayer::new(layer.path.clone(), std::mem::take(&mut layer.content));
    inner.time = layer.time;
    inner.start_time = layer.start_time;
    inner.in_point = layer.in_point;
    inner.out_point = layer.out_point;
    inner.quality = layer.quality;
    inner.pixel_aspect = layer.pixel_aspect;
    inner.duration = layer.duration;
    inner.active = layer.active;
    inner.effects = std::mem::take(&mut layer.effects);
    let mut picture = RenderComp::new(layer.path.clone(), width, height);
    picture.time = layer.time;
    picture.pixel_aspect = layer.pixel_aspect;
    picture.frame_rate = frame_rate;
    picture.working_space = working_space;
    picture.software = software;
    picture.layers.push(inner);
    layer.content = LayerContent::Comp(Arc::new(picture));
}
