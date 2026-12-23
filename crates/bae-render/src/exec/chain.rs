//! Effects that change each pixel by itself (Levels, Tint, Exposure …), one
//! after another on a layer: drawn in one pass. In 4K a pass is a good
//! millisecond of reading and writing pictures whatever it computes.

use super::{EncodeContext, NodeKind, RenderError, RenderGraph, effect_params};
use crate::graph::EffectNode;
use crate::source::GpuImage;

/// As many as one shader takes.
const LONGEST: usize = 12;

fn effect(graph: &RenderGraph, index: usize) -> Option<&EffectNode> {
    match &graph.nodes[index].kind {
        NodeKind::Effect(fx) => Some(fx),
        _ => None,
    }
}

/// The chains of a frame, each at its last node.
#[derive(Debug, Default)]
pub(super) struct Chains(Vec<Vec<usize>>);

impl Chains {
    /// The nodes drawn with `node`, in order, itself included; none if that is
    /// drawn by itself.
    pub fn of(&self, node: usize) -> &[usize] {
        self.0.get(node).map_or(&[], Vec::as_slice)
    }

    /// The node whose inputs are read to draw `node`: the first of its chain.
    pub fn reads_for<'g>(&self, graph: &'g RenderGraph, node: usize) -> &'g NodeKind {
        let first = self.of(node).first().copied().unwrap_or(node);
        &graph.nodes[first].kind
    }
}

/// The chains of `graph`. `needed` is cleared for the nodes a later one draws.
/// `probed` reads its input, which stays a picture of its own.
pub(super) fn find(
    graph: &RenderGraph,
    needed: &mut [bool],
    hits: &[Option<GpuImage>],
    probed: Option<usize>,
) -> Chains {
    let mut chains = vec![Vec::new(); graph.nodes.len()];
    let mut alone = vec![false; graph.nodes.len()];
    let uses = graph.use_counts();
    for (index, node) in graph.nodes.iter().enumerate() {
        let Some(fx) = effect(graph, index) else {
            continue;
        };
        alone[index] = needed[index]
            && hits[index].is_none()
            && fx.layers.is_empty()
            && fx.masks.is_empty()
            && fx.feedback.is_none()
            && !fx.effect.full_surface()
            && fx.effect.per_pixel(&effect_params(fx, graph)).is_some();
        let before = fx.input.index();
        if !alone[index] || !alone[before] || uses[before] != 1 || probed == Some(index) {
            continue;
        }
        let input = &graph.nodes[before];
        if fx.input == graph.output
            || input.rect != node.rect
            || input.pixel_scale != node.pixel_scale
            || effect(graph, before).is_none_or(|b| !b.frame.same_but_range(&fx.frame))
            || chains[before].len() >= LONGEST
        {
            continue;
        }
        let mut chain = std::mem::take(&mut chains[before]);
        if chain.is_empty() {
            chain.push(before);
        }
        chain.push(index);
        chains[index] = chain;
        needed[before] = false;
    }
    Chains(chains)
}

pub(super) struct Drawn {
    pub image: GpuImage,
    /// An effect was left out: its pipeline is still being compiled.
    pub incomplete: bool,
    pub unfinished: bool,
}

/// Draws the effects `chain` on `input`: in one pass, or one after another
/// while its shader is not ready.
pub(super) fn render(
    ctx: &mut EncodeContext<'_>,
    graph: &RenderGraph,
    chain: &[usize],
    input: GpuImage,
) -> Result<Drawn, RenderError> {
    let effects: Vec<_> = chain.iter().filter_map(|&i| effect(graph, i)).collect();
    let params: Vec<_> = effects.iter().map(|fx| effect_params(fx, graph)).collect();
    let known: Option<Vec<_>> = effects
        .iter()
        .zip(&params)
        .map(|(fx, p)| Some((fx.effect.per_pixel(p)?, *p)))
        .collect();
    let last = effects.last().expect("chains have nodes");
    let rect = graph.nodes[chain[0]].rect;
    let mut drawn = Drawn {
        image: input,
        incomplete: false,
        unfinished: false,
    };
    if let Some(known) = known
        && let Some(image) = last.effect.render_chain(ctx, &known, &drawn.image, rect)?
    {
        crate::testing::count_chain();
        drawn.image = image;
        return Ok(drawn);
    }
    for (fx, params) in effects.iter().zip(&params) {
        match fx.effect.render(ctx, params, &drawn.image, rect) {
            Ok(image) => drawn.image = image,
            Err(e) if e.is_warming_up() => {
                drawn.incomplete = true;
                drawn.unfinished |= matches!(e, RenderError::Unfinished(_));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(drawn)
}
