//! The native Photoshop style pass reads the transformed layer, the composite
//! below it and the optional track matte in composition coordinates.
use super::*;
use bae_model::Value;

/// Graph-only inputs, outside the editable style parameter blocks.
pub const OPACITY: u32 = 100_000;
pub const MODE: u32 = 100_001;
pub const PRESERVE_ALPHA: u32 = 100_002;
pub const MATTE: u32 = 100_003;
pub const COMP_SIZE: u32 = 100_004;

pub fn backdrop_input(styles: &RenderEffect, time: Time) -> LayerDependency {
    LayerDependency::source(styles.path.clone(), time)
}

pub fn matte_input(styles: &RenderEffect, time: Time) -> LayerDependency {
    LayerDependency {
        stage: LayerStage::Masks,
        ..backdrop_input(styles, time)
    }
}

impl Builder<'_, '_> {
    /// Rasterize the transformed silhouette before applying styles. Only the
    /// final draw receives the track matte, layer opacity and blending mode.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn styled_layer(
        &mut self,
        comp: &RenderComp,
        index: usize,
        canvas: IRect,
        scale: f64,
        depth: usize,
        visiting: &mut Vec<usize>,
        effect: Arc<dyn Effect>,
        styles: &RenderEffect,
        below: &mut Vec<LayerOp>,
    ) -> Result<(), RenderError> {
        let layer = &comp.layers[index];
        let frame = EffectFrame {
            time: layer.time,
            comp_time: comp.time,
            layer_start_time: layer.start_time,
            layer_time_scale: layer.time_scale,
            layer_in: layer.in_point,
            layer_out: layer.out_point,
            layer_adjustment: layer.adjustment,
            asked: None,
            asked_then: None,
            layer_draft: layer.draft(),
            layer_pixel_aspect: layer.pixel_aspect,
            layer_duration: layer.duration,
            layer_3d: layer.matrix_3d.is_some(),
            first_of_solid: None,
            input_opaque: false,
            input_all: None,
            transition: None,
            hidden_colors: false,
            input_rect: None,
            layer_kind: crate::effect::LayerKind::of(&layer.content),
            comp_background: comp.background,
            scale: 1. / scale,
            layer_bounds: comp.rect().round_out(),
            frame_rate: comp.frame_rate,
            time_step: comp.frame_rate.frame_duration(),
            linear: self.linear,
            gamma_22: self.gamma_22,
            ocio: self.ocio,
            purpose: self.purpose,
            float: !self.clamp,
            input: crate::Store::Cut,
            whole: false,
            sixteen_bpc: self.sixteen_bpc,
            shutter: comp.shutter,
            motion_blur: !layer.motion_samples.is_empty(),
        };
        let params = frame.params(styles);
        let needed = effect.input_roi(&params, canvas);
        let source = self.gently(false, |b| {
            b.plan_layer(
                comp,
                index,
                needed,
                scale,
                depth,
                visiting,
                LayerPass::BeforeStyles,
            )
        });
        let Some(mut source) = source? else {
            return Ok(());
        };
        let bounds = effect
            .output_bounds(&params, source.bounds)
            .intersect(&canvas);
        if bounds.is_empty() {
            return Ok(());
        }
        let matte = match layer.track_matte {
            Some(tm) => match self.matte(comp, tm.layer, bounds, scale, depth, visiting)? {
                Some(node) => Some(MatteRef {
                    node,
                    mode: tm.mode,
                }),
                None if tm.mode.is_inverted() => None,
                None => return Ok(()),
            },
            None => None,
        };
        let through = matte.and_then(|m| self.shows_through(m));
        if through.is_some_and(|r| r.intersect(&bounds).is_empty()) {
            return Ok(());
        }
        let rect = source.bounds;
        let layer_bounds = source
            .content
            .transformed_bounds(&source.transform)
            .round_out();
        source.opacity = 1.;
        source.blend = BlendMode::Normal;
        source.dissolve_seed = 0;
        source.preserve_transparency = false;
        let mut key = FxHasher::default();
        ("style silhouette", rect, scale.to_bits(), self.clamp).hash(&mut key);
        let whole = source.hash_draw(|id| Some(self.nodes[id.index()].key), &mut key);
        debug_assert!(whole.is_some(), "styled layers are not in a 3D group");
        let input = self.push(Node {
            kind: NodeKind::Composite(CompositeNode {
                prim: layer.path.clone(),
                time: comp.time,
                ops: vec![source],
                clamp: self.clamp,
            }),
            rect,
            pixel_scale: scale,
            key: key.finish(),
            cacheable: false,
        });
        let frame = EffectFrame {
            layer_bounds,
            ..frame
        };
        // The native stack needs the actual backdrop for exterior blend modes.
        // Scene images and all intermediate shading stay on the GPU.
        let mut layers = Vec::new();
        let alone = below.is_empty();
        let output_rect = if alone {
            bounds
        } else {
            let mut key = FxHasher::default();
            ("style backdrop", canvas, scale.to_bits(), self.clamp).hash(&mut key);
            let node = |id: NodeId| Some(self.nodes[id.index()].key);
            for op in below.iter() {
                if op.hash_draw(node, &mut key).is_none() {
                    // Among 3D models.
                    comp.hash_content(&mut key, Some(self.effects));
                    index.hash(&mut key);
                }
            }
            let backdrop = self.push(Node {
                kind: NodeKind::Composite(CompositeNode {
                    prim: comp.path.clone(),
                    time: comp.time,
                    ops: std::mem::take(below),
                    clamp: self.clamp,
                }),
                rect: canvas,
                pixel_scale: scale,
                key: key.finish(),
                cacheable: false,
            });
            layers.push((backdrop_input(styles, comp.time), backdrop));
            canvas
        };
        if let Some(matte) = matte {
            layers.push((matte_input(styles, comp.time), matte.node));
        }
        let mut instance = styles.clone();
        instance.params.extend([
            (OPACITY, Value::Float(layer.opacity.into())),
            (MODE, Value::Int(layer.blend_mode as i64)),
            (PRESERVE_ALPHA, Value::Bool(layer.preserve_transparency)),
            (MATTE, Value::Int(matte.map_or(0, |m| m.mode as i64))),
            (
                COMP_SIZE,
                Value::Vec2([comp.width.into(), comp.height.into()]),
            ),
        ]);
        let mut key = FxHasher::default();
        ("layer styles", output_rect, layers.len()).hash(&mut key);
        instance.hash_into(&mut key);
        frame.hash_into(effect.varies_with_time(&frame.params(&instance)), &mut key);
        let settings = key.finish();
        self.nodes[input.index()].key.hash(&mut key);
        for (_, id) in &layers {
            self.nodes[id.index()].key.hash(&mut key);
        }
        let out = self.push(Node {
            kind: NodeKind::Effect(Box::new(EffectNode {
                settings,
                aligned_layer_roi: false,
                layer: layer.path.clone(),
                effect,
                instance,
                scene: None,
                comp_layers: None,
                comp_facts: None,
                frame,
                input,
                layers,
                masks: Vec::new(),
                samples: None,
                pictures: usize::MAX,
                part: None,
            })),
            rect: output_rect,
            pixel_scale: scale,
            key: key.finish(),
            cacheable: false,
        });
        let bounds = match through.filter(|_| alone) {
            Some(through) => output_rect.intersect(&through),
            None => output_rect,
        };
        below.push(LayerOp {
            layer: layer.path.clone(),
            input: OpInput::Image(out),
            transform: DAffine2::IDENTITY,
            opacity: 1.,
            blend: BlendMode::Normal,
            dissolve_seed: 0,
            quality: bae_anim::LayerQuality::Best,
            bicubic: false,
            preserve_transparency: false,
            matte: None,
            mask: None,
            hard_mask: false,
            bounds,
            content: Rect::new(
                f64::from(bounds.x0) * scale,
                f64::from(bounds.y0) * scale,
                f64::from(bounds.x1) * scale,
                f64::from(bounds.y1) * scale,
            ),
            projection: None,
            motion: None,
            clips: Vec::new(),
            lighting: None,
            occlusion: None,
        });
        Ok(())
    }
}
