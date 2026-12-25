//! The colours a comp has under its transparent pixels.
//!
//! After Effects works with straight colours: what a mask, a matte or the opacity takes away
//! keeps its colour, and an effect on the comp's layer that makes it visible again, or looks
//! at the colours alone, sees it. In AE 26.2.1 these are the colours of the lowest layer that
//! is drawn, where it lies on whole pixels as it is. Scaled, turned and 3D layers, text and
//! shapes leave black, and so does a layer above that blends in another mode than Normal.

use super::*;
use crate::effect::LayerKind;

/// Deeper than this nested comps leave black.
const DEEPEST: usize = 8;

/// A comp that draws them, opaque; `None`: black. `above`: how many of the layers of `comp`
/// do not count, from the top (an adjustment layer sees those below it).
pub(super) fn colors_under(
    comp: &RenderComp,
    above: usize,
    effects: &EffectLibrary,
) -> Option<RenderComp> {
    under(comp, above, effects, 0)
}

fn under(
    comp: &RenderComp,
    above: usize,
    effects: &EffectLibrary,
    depth: usize,
) -> Option<RenderComp> {
    if depth > DEEPEST {
        return None;
    }
    let draws = |l: &&RenderLayer| {
        let there = l.active && l.visible && l.opacity > 0.0 && !l.adjustment;
        there && !matches!(l.content, LayerContent::None)
    };
    let mut drawn = comp.layers.get(above..)?.iter().filter(draws).rev();
    let lowest = drawn.next()?;
    if drawn.any(|l| l.blend_mode != BlendMode::Normal || l.preserve_transparency) {
        return None;
    }
    let at = lowest.transform;
    let as_it_is = at.matrix2 == glam::DMat2::IDENTITY && at.translation.fract() == DVec2::ZERO;
    if !as_it_is
        || lowest.matrix_3d.is_some()
        || !lowest.motion_samples.is_empty()
        || LayerKind::of(&lowest.content) != LayerKind::Av
        || lowest.layer_styles.as_ref().is_some_and(|s| s.enabled)
        || !lowest.effect_masks.is_empty()
    {
        return None;
    }
    // What its effects make of the colours alone.
    let mut kept = Vec::new();
    for instance in lowest.effects.iter().filter(|e| e.enabled) {
        let effect = effects.get(&instance.effect)?;
        let (effect, instance) = match effect.resolve_alias(instance) {
            Some(alias) => alias,
            None => (effect.clone(), instance.clone()),
        };
        match effect.transparency(&EffectParams::new(&instance)).colors {
            Colors::Kept => {}
            Colors::PerPixel => kept.push(instance),
            Colors::Lost => return None,
        }
    }
    let alone = |content| RenderLayer {
        content,
        opacity: 1.0,
        blend_mode: BlendMode::Normal,
        preserve_transparency: false,
        track_matte: None,
        masks: Vec::new(),
        effects: kept.clone(),
        ..lowest.clone()
    };
    let mut layers = vec![alone(lowest.content.clone())];
    if let LayerContent::Comp(nested) = &lowest.content
        && let Some(below) = under(nested, 0, effects, depth + 1)
    {
        layers.push(alone(LayerContent::Comp(Arc::new(below))));
    }
    Some(RenderComp {
        layers,
        camera: None,
        lights: Vec::new(),
        motion_blur: None,
        ..comp.clone()
    })
}

impl Builder<'_, '_> {
    /// Image `input` of `comp` (without the first `above` of its layers) with the colours it
    /// has under its transparent pixels, put there by `put_back`
    /// ([`crate::effect::Transparency::reveals`]). `layer` and `frame`: whose effect sees
    /// them.
    /// `opaque`: as in [`Self::with_colors`].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_colors_under(
        &mut self,
        comp: &RenderComp,
        above: usize,
        layer: &RenderLayer,
        put_back: Arc<dyn Effect>,
        frame: EffectFrame,
        input: NodeId,
        depth: usize,
        opaque: bool,
    ) -> Result<Option<NodeId>, RenderError> {
        let Some(under) = colors_under(comp, above, self.effects) else {
            return Ok(None);
        };
        let (rect, scale) = {
            let node = &self.nodes[input.index()];
            (node.rect, node.pixel_scale)
        };
        let frame_rect = units(&comp.rect(), scale);
        if self.filled(comp, above, rect.intersect(&frame_rect), scale) {
            return Ok(None);
        }
        // (All of it: a cut would leave what is seen of it to what is drawn over it.)
        let entire = std::mem::replace(&mut self.entire, true);
        let colors = self.composite(&under, rect, scale, depth + 1, true);
        self.entire = entire;
        Ok(Some(self.with_colors(
            layer, put_back, frame, input, colors?, scale, opaque,
        )))
    }
}
