//! Layers nobody sees: under opaque pixels nothing shows, so nothing is decoded
//! or drawn there.

use rustc_hash::FxHashSet;

use super::*;

/// How deep pre-comps are looked into.
const DEEPEST: usize = 8;

/// Opaque parts at most that are looked at for every layer, and how much of the
/// region one has to fill (a part of 64): a thousand small layers hide little.
const PARTS: usize = 8;
const LEAST_PART: u64 = 64;

/// What nobody sees of a comp's layers ([`Builder::cover`]).
pub(super) struct Cover {
    /// Whether each layer is known to be hidden before it is planned.
    pub hidden: Vec<bool>,
    /// The layer under which nothing shows at all.
    pub all: Option<usize>,
    parts: Vec<Part>,
    /// The area of the smallest of [`PARTS`] parts, 0 while there are fewer.
    least: u64,
}

/// Texels that a layer fills with alpha 1.
struct Part {
    rect: IRect,
    /// The layer, and the first adjustment layer below it: it hides those
    /// between them.
    above: usize,
    until: usize,
}

impl Cover {
    fn add(&mut self, part: Part) {
        if self.parts.len() < PARTS {
            self.parts.push(part);
        } else if part.rect.area() > self.least
            && let Some(least) = self.parts.iter_mut().min_by_key(|p| p.rect.area())
        {
            *least = part;
        } else {
            return;
        }
        if self.parts.len() == PARTS {
            let least = self.parts.iter().map(|p| p.rect.area()).min();
            self.least = least.unwrap_or_default();
        }
    }

    /// Whether nothing shows of what layer `index` draws within `bounds`.
    pub fn hides(&self, index: usize, bounds: &IRect) -> bool {
        !bounds.is_empty()
            && (self.parts.iter())
                .any(|p| p.above < index && index < p.until && p.rect.contains(bounds))
    }
}

/// Layers of a comp and of the comps in it.
pub type Layers = FxHashSet<PrimPath>;

/// The layers that show in the next second ([`CompFrames::shown_soon`]).
#[derive(Debug)]
pub struct ShownSoon {
    layers: Vec<Arc<Layers>>,
    /// Not every frame was looked at yet.
    unsure: bool,
}

impl ShownSoon {
    fn contains(&self, layer: &PrimPath) -> bool {
        self.unsure || self.layers.iter().any(|l| l.contains(layer))
    }
}

/// What shows in the frames that were looked at ahead of playback.
#[derive(Default)]
pub struct Upcoming {
    /// The state of the project they are from, and the comp.
    of: Option<(u64, PrimPath)>,
    seen: Vec<(Time, Arc<Layers>)>,
}

impl Upcoming {
    /// What shows at `times` (nearest first) of `comp` in the project's state
    /// `document`. `look` evaluates the comp, which can take as long as a
    /// frame: it is called for one time at most, the next frame asks again.
    pub fn at(
        &mut self,
        document: u64,
        comp: &PrimPath,
        times: &[Time],
        look: impl FnOnce(Time) -> Option<Layers>,
    ) -> ShownSoon {
        if self
            .of
            .as_ref()
            .is_none_or(|(d, c)| *d != document || c != comp)
        {
            self.of = Some((document, comp.clone()));
            self.seen.clear();
        }
        self.seen.retain(|(time, _)| times.contains(time));
        let new = |t: &Time| !self.seen.iter().any(|(time, _)| time == t);
        if let Some(&time) = times.iter().find(|t| new(t))
            && let Some(layers) = look(time)
        {
            self.seen.push((time, Arc::new(layers)));
        }
        ShownSoon {
            unsure: self.seen.len() < times.len(),
            layers: self.seen.iter().map(|(_, l)| l.clone()).collect(),
        }
    }
}

impl Builder<'_, '_> {
    /// What hides layers of `comp` in `region` (composite texels at `scale`),
    /// from layer `first` down the stack. A layer it is not sure of hides nothing.
    pub(super) fn cover(
        &mut self,
        comp: &RenderComp,
        first: usize,
        region: IRect,
        scale: f64,
    ) -> Cover {
        let mut cover = Cover {
            hidden: vec![false; comp.layers.len()],
            all: None,
            parts: Vec::new(),
            least: 0,
        };
        // In other light than the buffers' every blend reads what is below.
        if self.blend_gamma.is_some() || region.is_empty() {
            return cover;
        }
        for (index, layer) in comp.layers.iter().enumerate().skip(first) {
            if !shows(layer) {
                continue;
            }
            if layer.adjustment {
                // It may move pixels out from under those above it.
                let open = cover.parts.iter_mut().filter(|p| p.until == usize::MAX);
                open.for_each(|p| p.until = index);
                continue;
            }
            // The last layer has none below it.
            let fills = index + 1 < comp.layers.len() && fills(layer);
            if !fills && cover.parts.is_empty() {
                continue;
            }
            let Some(placed) = self.placed(layer, scale) else {
                continue;
            };
            cover.hidden[index] = !cover.parts.is_empty()
                && (placed.extent(layer))
                    .is_some_and(|extent| cover.hides(index, &extent.intersect(&region)))
                && !self.draws_around(comp, layer, placed.size, scale);
            if !fills || cover.hidden[index] {
                continue;
            }
            let Some(rect) = self.opaque_part(layer, &placed, region, scale, 0) else {
                continue;
            };
            if rect == region {
                cover.hidden[index + 1..].fill(true);
                cover.all = Some(index);
                break;
            }
            #[cfg(test)]
            if tests::WHOLE_ONLY.get() {
                continue;
            }
            cover.add(Part {
                rect,
                above: index,
                until: usize::MAX,
            });
        }
        cover
    }

    /// The layers `comp` shows, and the comps in it.
    fn showing(&mut self, comp: &RenderComp, scale: f64, depth: usize, layers: &mut Layers) {
        let cover = self.cover(comp, 0, units(&comp.rect(), scale), scale);
        for (layer, _) in (comp.layers.iter().zip(&cover.hidden)).filter(|(_, hidden)| !**hidden) {
            if shows(layer) {
                layers.insert(layer.path.clone());
                if let LayerContent::Comp(inner) = &layer.content
                    && depth < DEEPEST
                {
                    self.showing(inner, scale, depth + 1, layers);
                }
            }
        }
    }

    fn shows_soon(&mut self, layer: &PrimPath, scale: f64) -> bool {
        if self.soon.is_none() {
            let mut frames = self.frames.take();
            let shown = frames.as_mut().and_then(|frames| {
                frames.shown_soon(&mut |comp| {
                    let mut layers = Layers::default();
                    self.showing(comp, scale, 0, &mut layers);
                    layers
                })
            });
            self.frames = frames;
            self.soon = Some(shown);
        }
        self.soon.iter().flatten().any(|soon| soon.contains(layer))
    }

    /// Nothing of the layers `indices` shows in this frame. Those that show
    /// within a second of playback are planned all the same, for the sources
    /// they read ([`RenderGraph::ready`]).
    pub(super) fn keep_ready(
        &mut self,
        comp: &RenderComp,
        indices: &[usize],
        region: IRect,
        scale: f64,
        depth: usize,
    ) {
        let first = self.nodes.len();
        let warnings = self.warnings.len();
        let flags = (self.time_dependent, self.traced, self.incomplete);
        for &index in indices {
            let layer = &comp.layers[index];
            // (An adjustment layer reads those below it, which come here too.)
            if !layer.adjustment && self.shows_soon(&layer.path, scale) {
                // Why it cannot be drawn is said when it is.
                let _ = self.layer_op(comp, index, region, scale, depth, &mut vec![index]);
            }
        }
        self.ready_from(first);
        self.warnings.truncate(warnings);
        (self.time_dependent, self.traced, self.incomplete) = flags;
    }

    /// The sources planned since there were `first` nodes are kept ready.
    pub(super) fn ready_from(&mut self, first: usize) {
        let sources = (first..self.nodes.len())
            .filter(|&i| matches!(self.nodes[i].kind, NodeKind::Source(_)));
        self.ready.extend(sources.map(|i| NodeId(i as u32)));
    }

    /// Whether all of `region` has an alpha of 1 in `ops`, layers of `comp` drawn
    /// into it. `lowest`: [`Cover::all`].
    pub(super) fn drawn_opaque(
        &mut self,
        comp: &RenderComp,
        lowest: Option<usize>,
        ops: &[LayerOp],
        region: IRect,
        scale: f64,
    ) -> bool {
        // In 16 and 32 bpc it can end a bit below 1 where more is drawn over it.
        let exact = ops.len() == 1 || self.clamp && !self.sixteen_bpc;
        let Some(layer) = lowest.map_or(comp.layers.last(), |i| comp.layers.get(i)) else {
            return false;
        };
        exact
            && ops.first().is_some_and(|op| op.layer == layer.path)
            && ops.iter().all(|op| op.blend.source_over_empty())
            && self.blend_gamma.is_none()
            && (lowest.is_some()
                || fills(layer)
                    && (self.placed(layer, scale))
                        .and_then(|at| self.opaque_part(layer, &at, region, scale, 0))
                        == Some(region))
    }

    /// Whether one of the layers of `comp` from `first` down fills `region` with alpha 1, and
    /// no layer above it can take any of that away.
    pub(super) fn filled(
        &mut self,
        comp: &RenderComp,
        first: usize,
        region: IRect,
        scale: f64,
    ) -> bool {
        if self.blend_gamma.is_some() || region.is_empty() {
            return false;
        }
        for layer in comp.layers.iter().skip(first).filter(|l| shows(l)) {
            if layer.adjustment || layer.blend_mode != BlendMode::Normal {
                return false;
            }
            if fills(layer)
                && let Some(at) = self.placed(layer, scale)
                && self.opaque_part(layer, &at, region, scale, 0) == Some(region)
            {
                return true;
            }
        }
        false
    }

    /// Where `layer` lies, if it is a plain picture that is not turned and its
    /// effects leave each pixel in its place; `None` when that is only known once
    /// it is planned.
    fn placed(&mut self, layer: &RenderLayer, scale: f64) -> Option<Placed> {
        let m = layer.transform.matrix2;
        if layer.quality != bae_anim::LayerQuality::Best
            || layer.bicubic
            || layer.matrix_3d.is_some()
            || !layer.motion_samples.is_empty()
            || layer.layer_styles.as_ref().is_some_and(|s| s.enabled)
            || m.x_axis.y != 0.0
            || m.y_axis.x != 0.0
        {
            return None;
        }
        let mut drawn = false;
        for e in layer.effects.iter().filter(|e| e.enabled) {
            let fx = self.effects.get(&e.effect)?;
            if fx.renders_pixels() {
                fx.keeps_opaque(e).then_some(())?;
                drawn = true;
            }
        }
        let (size, opaque) = match &layer.content {
            LayerContent::Solid {
                color,
                width,
                height,
            } => ([*width, *height], color[3] >= 1.0),
            // (A proxy's texels are larger than the layer's pixels, and so is
            // its soft edge. Mixed frames may add up to a little less than 1.)
            LayerContent::Footage(f) if f.proxy_of.is_none() => {
                let source = self.sources.footage(f).ok().flatten()?;
                let size = source.size();
                (source.bounds() == IRect::from_size(size[0], size[1]))
                    .then(|| (size, f.blend.is_none() && source.opaque()))?
            }
            LayerContent::Comp(inner) => {
                drawn = true;
                ([inner.width, inner.height], true)
            }
            _ => return None,
        };
        // Effects and pre-comps draw into images of the composite's texels: one
        // that starts or ends inside a texel leaves it partly transparent.
        if drawn && !whole(size, scale) {
            return None;
        }
        // The edge is soft: one texel wide, or one of the picture's own where it
        // is enlarged, which are the composite's texels where it was drawn.
        let texel = if drawn { scale } else { 1.0 };
        let soft = |axis: f64| (axis.abs() * texel / scale).max(1.0) * 0.5;
        let content = Rect::from_size(f64::from(size[0]), f64::from(size[1]));
        let at = content.transformed_bounds(&layer.transform);
        // From the centre of the composite's first texel.
        Some(Placed {
            size,
            from: [at.x0, at.y0].map(|v| v / scale - 0.5),
            to: [at.x1, at.y1].map(|v| v / scale - 0.5),
            soft: [soft(m.x_axis.x), soft(m.y_axis.y)],
            opaque,
        })
    }

    /// Whether an effect of `layer`, a picture of `size`, also draws outside it, like
    /// a shadow.
    fn draws_around(
        &self,
        comp: &RenderComp,
        layer: &RenderLayer,
        size: [u32; 2],
        scale: f64,
    ) -> bool {
        let content = Rect::from_size(f64::from(size[0]), f64::from(size[1]));
        let frame = self.effect_frame(comp, layer, content.round_out(), scale);
        let rect = units(&content, scale);
        layer.effects.iter().filter(|e| e.enabled).any(|e| {
            (self.effects.get(&e.effect)).is_some_and(|fx| {
                fx.renders_pixels() && fx.output_bounds(&frame.params(e), rect) != rect
            })
        })
    }

    /// The texels of `region` that `layer`, which [`fills`], has alpha 1 in; `None`
    /// when that is little or not known.
    fn opaque_part(
        &mut self,
        layer: &RenderLayer,
        placed: &Placed,
        region: IRect,
        scale: f64,
        depth: usize,
    ) -> Option<IRect> {
        if !placed.opaque {
            return None;
        }
        let part = placed.filled().intersect(&region);
        if part.area() * LEAST_PART < region.area() {
            return None;
        }
        if let LayerContent::Comp(inner) = &layer.content {
            let top = (inner.layers.iter())
                .find(|l| shows(l) && !matches!(l.content, LayerContent::None))
                .filter(|top| !top.adjustment && fills(top) && depth < DEEPEST)?;
            let all = units(&inner.rect(), scale);
            let at = self.placed(top, scale)?;
            if self.opaque_part(top, &at, all, scale, depth + 1)? != all {
                return None;
            }
        }
        Some(part)
    }
}

/// A plain picture in the texels of the composite ([`Builder::placed`]).
struct Placed {
    /// In the layer's pixels.
    size: [u32; 2],
    /// Its corners, from the centre of the first texel.
    from: [f64; 2],
    to: [f64; 2],
    /// Half the width of its soft edge.
    soft: [f64; 2],
    /// Whether all of the picture has alpha 1, a pre-comp's as far as is known.
    opaque: bool,
}

impl Placed {
    /// The texels it fills: their centres are inside by half the soft edge.
    fn filled(&self) -> IRect {
        let [x0, y0] = [0, 1].map(|i| (self.from[i] + self.soft[i]).ceil() as i32);
        let [x1, y1] = [0, 1].map(|i| (self.to[i] - self.soft[i]).floor() as i32 + 1);
        IRect::new(x0, y0, x1, y1)
    }

    /// The texels `layer` draws into at most, without what its effects draw around
    /// it; `None` when that is only known once it is planned.
    fn extent(&self, layer: &RenderLayer) -> Option<IRect> {
        let collapsed = matches!(layer.content, LayerContent::Comp(_)) && collapses(layer);
        if layer.blend_mode.is_stencil() || collapsed {
            return None;
        }
        let [x0, y0] = [0, 1].map(|i| (self.from[i] - self.soft[i]).floor() as i32 + 1);
        let [x1, y1] = [0, 1].map(|i| (self.to[i] + self.soft[i]).ceil() as i32);
        Some(IRect::new(x0, y0, x1, y1))
    }
}

/// Whether `layer` replaces what is below it wherever it is opaque.
fn fills(layer: &RenderLayer) -> bool {
    layer.opacity >= 1.0
        && layer.blend_mode == BlendMode::Normal
        && !layer.preserve_transparency
        && layer.track_matte.is_none()
        && layer.effect_masks.is_empty()
        && MaskStack::new(&layer.masks).is_none()
}

fn whole(size: [u32; 2], scale: f64) -> bool {
    size.map(f64::from).iter().all(|s| s % scale == 0.0)
}

/// Whether the layer is drawn in the frame at all.
fn shows(layer: &RenderLayer) -> bool {
    layer.visible && layer.active
}

#[cfg(test)]
mod tests {
    use glam::DVec2;

    use super::*;
    use crate::fixture::Lcg;
    use crate::input::{RenderEffect, TrackMatte};
    use crate::request::Resolution;

    thread_local! {
        /// Layers hide those below them only in all of the frame.
        pub static WHOLE_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    fn solid(name: &str, size: [u32; 2]) -> RenderLayer {
        let content = LayerContent::Solid {
            color: [0.2, 0.4, 0.6, 1.0],
            width: size[0],
            height: size[1],
        };
        RenderLayer::new(p(&format!("/comps/main/layers/{name}")), content)
    }

    fn comp(layers: Vec<RenderLayer>) -> RenderComp {
        let mut comp = RenderComp::new(p("/comps/main"), 200, 100);
        comp.layers = layers;
        comp
    }

    /// The layers drawn into the frame, from the bottom.
    fn drawn(comp: &RenderComp, request: &RenderRequest) -> Vec<String> {
        let graph = build(comp, request, &mut NoSources, &keeping()).unwrap();
        let NodeKind::Composite(c) = &graph.output_node().kind else {
            panic!()
        };
        c.ops.iter().map(|o| o.layer.name().to_owned()).collect()
    }

    fn placed(size: [u32; 2], scale: f64, at: (f64, f64)) -> RenderLayer {
        let mut layer = solid("cover", size);
        layer.transform = DAffine2::from_scale_angle_translation(
            DVec2::splat(scale),
            0.0,
            DVec2::new(at.0, at.1),
        );
        layer
    }

    #[test]
    fn nothing_is_drawn_under_a_layer_that_fills_the_frame() {
        let full = RenderRequest::full();
        let above = solid("above", [20, 20]);
        let mut stack = vec![above, placed([200, 100], 1.0, (0.0, 0.0))];
        stack.extend([solid("a", [150, 50]), solid("b", [150, 60])]);
        assert_eq!(drawn(&comp(stack.clone()), &full), ["cover", "above"]);
        let half = RenderRequest {
            resolution: Resolution::Half,
            ..full
        };
        assert_eq!(drawn(&comp(stack.clone()), &half), ["cover", "above"]);
        // A region of the frame may be covered where the frame is not.
        stack[1] = placed([100, 100], 1.0, (0.0, 0.0));
        assert_eq!(drawn(&comp(stack.clone()), &full).len(), 4);
        let roi = RenderRequest {
            roi: Some(IRect::new(10, 10, 90, 90)),
            ..full
        };
        assert_eq!(drawn(&comp(stack), &roi), ["cover", "above"]);
    }

    /// Clips of a film in letterbox over each other: only the top one shows.
    #[test]
    fn nothing_is_drawn_under_opaque_pixels_that_hide_it_all() {
        let wide = |name: &str| {
            let mut layer = solid(name, [200, 80]);
            layer.transform = DAffine2::from_translation(DVec2::new(0.0, 10.0));
            layer
        };
        let effect = |name: &str| RenderEffect {
            path: p("/comps/main/layers/wide/effects/e"),
            effect: name.into(),
            enabled: true,
            params: Vec::new(),
        };
        let mut adjustment = solid("adjustment", [200, 100]);
        adjustment.adjustment = true;
        let small = |at: (f64, f64)| {
            let mut layer = placed([50, 50], 1.0, at);
            layer.path = p("/comps/main/layers/small");
            layer
        };
        let mut stencil = small((60.0, 20.0));
        stencil.blend_mode = BlendMode::StencilAlpha;
        let mut multiplied = small((60.0, 20.0));
        multiplied.blend_mode = BlendMode::Multiply;
        let with = |name: &str, at: (f64, f64)| {
            let mut layer = small(at);
            layer.effects = vec![effect(name)];
            layer
        };
        let mut text = small((60.0, 20.0));
        text.bicubic = true;
        for (between, more) in [
            (None, 0),
            // (Where these draw is known once they are planned.)
            (Some(with("Unknown", (60.0, 20.0))), 0),
            (Some(text), 0),
            (Some(multiplied), 0),
            (Some(small((60.0, 40.0))), 0),
            (Some(small((60.0, 41.0))), 1),
            (Some(small((60.0, 9.5))), 1),
            (Some(small((0.0, 10.0))), 0),
            (Some(small((-20.0, 10.0))), 0),
            // It also draws outside its picture.
            (Some(stencil), 1),
            (Some(with("keeps", (60.0, 37.0))), 0),
            (Some(with("casts", (60.0, 20.0))), 0),
            (Some(with("casts", (60.0, 37.0))), 1),
            // It may move what is below out from under the one above it.
            (Some(adjustment), 1),
        ] {
            let name = between.as_ref().map(|l| l.path.to_string());
            let mut layers = vec![solid("above", [20, 20]), wide("wide")];
            layers.extend(between);
            layers.push(wide("below"));
            let ops = drawn(&comp(layers), &RenderRequest::full());
            assert_eq!(ops.len(), 2 + more, "{name:?}: {ops:?}");
        }
    }

    /// Random stacks, some of them in a pre-comp, have the same bits drawn whole.
    #[test]
    fn what_is_left_out_changes_no_pixel() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut random = Lcg::new(23);
        let mut pick = |of: &[f64]| of[(random.next_f64() * of.len() as f64) as usize];
        let mut stack = |name: &str| {
            let mut layers = Vec::new();
            for i in 0..7 {
                let size = [pick(&[40.0, 80.0, 120.0]), pick(&[24.0, 60.0, 90.0])];
                let mut layer = solid(&format!("{name}{i}"), size.map(|s| s as u32));
                if let LayerContent::Solid { color, .. } = &mut layer.content {
                    *color = [0, 1, 2, 3].map(|_| pick(&[0.1, 0.35, 0.8]) as f32);
                    color[3] = pick(&[1.0, 1.0, 1.0, 1.0, 1.0, 0.5]) as f32;
                }
                let scale = pick(&[0.5, 1.0, 1.0, 1.0, 1.25, 2.0]);
                layer.transform = DAffine2::from_scale_angle_translation(
                    DVec2::splat(scale),
                    pick(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.3]),
                    DVec2::new(pick(&[0.0, 8.0, 20.5, 40.0]), pick(&[0.0, 6.0, 10.25])),
                );
                layer.opacity = pick(&[1.0, 1.0, 1.0, 1.0, 1.0, 0.6]) as f32;
                let modes = [BlendMode::Normal, BlendMode::Screen, BlendMode::Dissolve];
                layer.blend_mode = modes[pick(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0]) as usize];
                layers.push(layer);
            }
            comp(layers)
        };
        let mut left_out = 0;
        for round in 0..60 {
            let mut comp = stack("a");
            if round % 3 == 0 {
                let mut inner = stack("b");
                inner.path = p("/comps/inner");
                comp.layers[2].content = LayerContent::Comp(Arc::new(inner));
            }
            let request = RenderRequest {
                resolution: [Resolution::Full, Resolution::Half][round % 2],
                ..RenderRequest::full()
            };
            let render = |whole: bool| {
                WHOLE_ONLY.set(whole);
                let mut renderer = crate::Renderer::with_config(
                    gpu.clone(),
                    crate::RendererConfig {
                        frame_cache_bytes: 0,
                        layer_cache: false,
                        ..Default::default()
                    },
                );
                let frame = renderer.render_frame(&comp, &request).unwrap();
                let ops = drawn(&comp, &request).len();
                WHOLE_ONLY.set(false);
                let pixels = crate::testing::read_pixels(&gpu, &frame.image).unwrap();
                let bits: Vec<_> = pixels.iter().map(|p| p.map(f32::to_bits)).collect();
                (bits, ops)
            };
            let (whole, seen) = (render(true), render(false));
            assert!(whole.0 == seen.0, "round {round}: {comp:?}");
            left_out += usize::from(seen.1 < whole.1);
        }
        assert!(left_out > 15, "{left_out} of 60 had something hidden");
    }

    /// An enlarged layer is soft for half of its own pixel at the edge.
    #[test]
    fn a_layer_covers_only_what_it_fills_to_the_edge() {
        for (cover, covers) in [
            (placed([200, 100], 1.0, (0.0, 0.0)), true),
            (placed([200, 100], 1.0, (0.5, 0.0)), false),
            (placed([200, 100], 1.0, (0.0, -1.0)), false),
            (placed([400, 200], 0.5, (0.0, 0.0)), true),
            (placed([100, 50], 2.0, (0.0, 0.0)), false),
            (placed([101, 51], 2.0, (-1.0, -1.0)), true),
            (placed([200, 100], -1.0, (200.0, 100.0)), true),
        ] {
            let at = cover.transform;
            let layers = drawn(
                &comp(vec![cover, solid("below", [200, 100])]),
                &RenderRequest::full(),
            );
            assert_eq!(layers.len() == 1, covers, "{at:?}");
        }
    }

    #[test]
    fn a_layer_that_may_show_what_is_below_covers_nothing() {
        let effect = RenderEffect {
            path: p("/comps/main/layers/cover/effects/e"),
            effect: "Unknown".into(),
            enabled: true,
            params: Vec::new(),
        };
        type Change = Box<dyn Fn(&mut RenderLayer)>;
        let changes: [(&str, Change); 11] = [
            ("opacity", Box::new(|l| l.opacity = 0.999)),
            ("blend", Box::new(|l| l.blend_mode = BlendMode::Multiply)),
            (
                "draft",
                Box::new(|l| l.quality = bae_anim::LayerQuality::Draft),
            ),
            ("bicubic", Box::new(|l| l.bicubic = true)),
            ("preserve", Box::new(|l| l.preserve_transparency = true)),
            ("off", Box::new(|l| l.visible = false)),
            ("adjustment", Box::new(|l| l.adjustment = true)),
            ("3D", Box::new(|l| l.matrix_3d = Some(Default::default()))),
            (
                "matte",
                Box::new(|l| {
                    l.track_matte = Some(TrackMatte {
                        layer: 1,
                        mode: TrackMatteMode::Luma,
                    });
                }),
            ),
            (
                "effect",
                Box::new(move |l| l.effects = vec![effect.clone()]),
            ),
            (
                "turned",
                Box::new(|l| {
                    l.transform = DAffine2::from_scale_angle_translation(
                        DVec2::splat(4.0),
                        0.01,
                        DVec2::splat(-200.0),
                    );
                }),
            ),
        ];
        let mut stack = vec![
            placed([200, 100], 1.0, (0.0, 0.0)),
            solid("below", [50, 50]),
        ];
        assert_eq!(
            drawn(&comp(stack.clone()), &RenderRequest::full()),
            ["cover"]
        );
        for (name, change) in changes {
            stack[0] = placed([200, 100], 1.0, (0.0, 0.0));
            change(&mut stack[0]);
            let layers = drawn(&comp(stack.clone()), &RenderRequest::full());
            assert!(layers.contains(&"below".to_owned()), "{name}: {layers:?}");
        }
    }

    #[test]
    fn a_precomp_covers_when_its_top_layer_does() {
        let precomp = |layers: Vec<RenderLayer>| {
            let mut inner = comp(layers);
            inner.path = p("/comps/inner");
            RenderLayer::new(
                p("/comps/main/layers/pre"),
                LayerContent::Comp(Arc::new(inner)),
            )
        };
        let below = || solid("below", [50, 50]);
        let cover = || placed([200, 100], 1.0, (0.0, 0.0));
        let full = RenderRequest::full();
        assert_eq!(
            drawn(&comp(vec![precomp(vec![cover()]), below()]), &full),
            ["pre"]
        );
        // What lies on it is drawn over it, and may not leave it fully opaque.
        let mut hidden = solid("hidden", [20, 20]);
        for shown in [false, true] {
            hidden.visible = shown;
            let layers = vec![precomp(vec![hidden.clone(), cover()]), below()];
            assert_eq!(drawn(&comp(layers), &full).len(), if shown { 2 } else { 1 });
        }
    }

    /// A video without alpha.
    struct Film(u64);

    impl LayerSource for Film {
        fn size(&self) -> [u32; 2] {
            [200, 100]
        }

        fn content_hash(&self, time: Time) -> u64 {
            hash_of(&(self.0, time))
        }

        fn opaque(&self) -> bool {
            true
        }

        fn render(
            &self,
            _: &mut crate::source::EncodeContext<'_>,
            _: &SourceRequest,
        ) -> Result<crate::source::GpuImage, RenderError> {
            unreachable!("only planned")
        }
    }

    struct Films;

    impl SourceResolver for Films {
        fn footage(&mut self, f: &FootageRef) -> Result<Option<Arc<dyn LayerSource>>, RenderError> {
            Ok(Some(Arc::new(Film(hash_of(&f.asset)))))
        }

        fn custom(&mut self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
            unreachable!()
        }
    }

    fn film(name: &str, time: Time) -> RenderLayer {
        let content = LayerContent::Footage(FootageRef {
            range: None,
            pass: None,
            asset: p(&format!("/assets/{name}")),
            name: name.into(),
            file: Some(name.into()),
            size: Some([200, 100]),
            source_time: time,
            sequence: None,
            alphabetical: false,
            file_revision: 0,
            psd_layer: None,
            blend: None,
            proxy_of: None,
            color: Arc::default(),
        });
        RenderLayer::new(p(&format!("/comps/main/layers/{name}")), content)
    }

    /// Reads the layer `film` a second later.
    struct ReadsFilm(bae_model::EffectDef);

    impl crate::effect::Effect for ReadsFilm {
        fn def(&self) -> &bae_model::EffectDef {
            &self.0
        }

        fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
            let later = params.comp_time + Time::from_seconds(1.0);
            vec![LayerDependency::source(p("/comps/main/layers/film"), later)]
        }

        fn render(
            &self,
            _: &mut crate::source::EncodeContext<'_>,
            _: &EffectParams<'_>,
            _: &crate::source::GpuImage,
            _: IRect,
        ) -> Result<crate::source::GpuImage, RenderError> {
            unreachable!("only planned")
        }
    }

    fn effects() -> EffectLibrary {
        let mut effects = EffectLibrary::new();
        effects.register(Arc::new(ReadsFilm(bae_model::EffectDef {
            match_name: "test.reads film".into(),
            name: String::new(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        })));
        effects
    }

    /// `film` under a layer that fills the frame until the comp's time is
    /// `until` seconds.
    struct Playing {
        until: f64,
        inside: bool,
        /// Of the frame's height, both of them.
        height: f64,
        upcoming: Upcoming,
        looked: usize,
        /// The time of the frame that is built, in seconds.
        now: f64,
    }

    impl Playing {
        fn at(&self, time: Time) -> RenderComp {
            let mut cover = placed([200, 100], 1.0, (0.0, 0.0));
            cover.active = time < Time::from_seconds(self.until);
            let mut film = film("film", time);
            for layer in [&mut cover, &mut film] {
                layer.transform = DAffine2::from_scale(DVec2::new(1.0, self.height));
            }
            let mut comp = comp(vec![cover, film]);
            comp.time = time;
            if self.inside {
                comp.path = p("/comps/inner");
                let layer = RenderLayer::new(
                    p("/comps/main/layers/pre"),
                    LayerContent::Comp(Arc::new(comp)),
                );
                comp = self::comp(vec![layer]);
                comp.time = time;
            }
            comp
        }

        /// Whether the film is drawn, and whether it is kept ready.
        fn film(&mut self, seconds: f64) -> [bool; 2] {
            self.now = seconds;
            let comp = self.at(Time::from_seconds(seconds));
            let effects = EffectLibrary::new();
            let request = RenderRequest::full();
            let graph = build_with(&comp, &request, &mut Films, &effects, Some(self)).unwrap();
            assert!(graph.warnings.is_empty());
            let sources = |ready: bool| {
                (graph.nodes.iter().enumerate())
                    .filter(|(_, n)| matches!(n.kind, NodeKind::Source(_)))
                    .any(|(i, _)| graph.ready.contains(&NodeId(i as u32)) == ready)
            };
            [sources(false), sources(true)]
        }
    }

    impl CompFrames for Playing {
        fn comp_at(&mut self, _: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
            Ok(Some(self.at(time)))
        }

        fn shown_soon(&mut self, look: &mut dyn FnMut(&RenderComp) -> Layers) -> Option<ShownSoon> {
            let now = self.now;
            let times = [1.0, 2.0].map(|n| Time::from_seconds(((now * 2.0).floor() + n) / 2.0));
            let mut upcoming = std::mem::take(&mut self.upcoming);
            let shown = upcoming.at(1, &p("/comps/main"), &times, |time| {
                self.looked += 1;
                Some(look(&self.at(time)))
            });
            self.upcoming = upcoming;
            Some(shown)
        }
    }

    /// A video goes on being decoded from half a second before it shows.
    #[test]
    fn a_hidden_film_is_kept_ready_before_it_shows() {
        for (inside, height) in [(false, 1.0), (true, 1.0), (false, 0.8), (true, 0.8)] {
            let mut playing = Playing {
                until: 3.2,
                inside,
                height,
                upcoming: Upcoming::default(),
                looked: 0,
                now: 0.0,
            };
            // One of the two frames looked at is new to it: it may show there.
            assert_eq!(playing.film(0.0), [false, true]);
            assert_eq!(playing.film(0.1), [false, false]);
            assert_eq!(playing.looked, 2);
            for tenth in 2..25 {
                let now = f64::from(tenth) / 10.0;
                assert_eq!(playing.film(now), [false, false], "{now}");
            }
            // Shown from 3.2 on, seen in the frame at 3.5.
            for tenth in 25..32 {
                let now = f64::from(tenth) / 10.0;
                assert_eq!(playing.film(now), [false, true], "{now}");
            }
            assert_eq!(playing.film(3.2), [true, false]);
            assert_eq!(playing.looked, 8);
        }
    }

    /// Whatever else reads a hidden layer still gets it.
    #[test]
    fn a_hidden_film_is_read_where_it_is_needed() {
        let request = RenderRequest::full();
        let effects = effects();
        let hidden = || {
            vec![
                solid("above", [20, 20]),
                placed([200, 100], 1.0, (0.0, 0.0)),
                film("film", Time::ZERO),
            ]
        };
        let sources = |layers: Vec<RenderLayer>| {
            let mut frames = Playing {
                until: 9.0,
                inside: false,
                height: 1.0,
                upcoming: Upcoming::default(),
                looked: 0,
                now: 0.0,
            };
            let comp = comp(layers);
            let graph =
                build_with(&comp, &request, &mut Films, &effects, Some(&mut frames)).unwrap();
            // Those the picture is made from: a node kept ready may be one.
            let (mut read, mut next) = (vec![false; graph.nodes.len()], vec![graph.output]);
            while let Some(id) = next.pop() {
                read[id.index()] = true;
                graph.nodes[id.index()]
                    .kind
                    .for_each_input(|i| next.push(i));
            }
            let sources = graph
                .nodes
                .iter()
                .zip(read)
                .filter_map(|(n, read)| match &n.kind {
                    NodeKind::Source(s) if read => Some(s.request.time),
                    _ => None,
                });
            sources.collect::<Vec<_>>()
        };
        assert!(sources(hidden()).is_empty());
        // As a track matte.
        let mut layers = hidden();
        layers[0].track_matte = Some(TrackMatte {
            layer: 2,
            mode: TrackMatteMode::Alpha,
        });
        assert_eq!(sources(layers), [Time::ZERO]);
        // By an effect, at another time (a displacement map, Echo).
        let mut layers = hidden();
        layers[0].effects = vec![RenderEffect {
            path: p("/comps/main/layers/above/effects/e"),
            effect: "test.reads film".into(),
            enabled: true,
            params: Vec::new(),
        }];
        assert_eq!(sources(layers), [Time::from_seconds(1.0)]);
        // In another comp that shows it.
        let mut layers = hidden();
        let mut inner = comp(vec![film("film", Time::ZERO)]);
        inner.path = p("/comps/inner");
        layers[0].content = LayerContent::Comp(Arc::new(inner));
        assert_eq!(sources(layers), [Time::ZERO]);
        // By `sampleImage`.
        let graph = build_sampled_image(
            &comp(hidden()),
            &request,
            &mut Films,
            &effects,
            None,
            &LayerDependency::source(p("/comps/main/layers/film"), Time::ZERO),
            None,
        );
        let graph = graph.unwrap().expect("has pixels");
        assert!((graph.nodes.iter()).any(|n| matches!(n.kind, NodeKind::Source(_))));
    }

    /// An effect that says whether it keeps pictures opaque, and draws so many
    /// pixels around them.
    struct Keeps(bae_model::EffectDef, bool, i32);

    impl crate::effect::Effect for Keeps {
        fn def(&self) -> &bae_model::EffectDef {
            &self.0
        }

        fn keeps_opaque(&self, _: &crate::input::RenderEffect) -> bool {
            self.1
        }

        fn output_bounds(&self, _: &EffectParams<'_>, input: IRect) -> IRect {
            input.inflate(self.2)
        }

        fn render(
            &self,
            _: &mut crate::source::EncodeContext<'_>,
            _: &EffectParams<'_>,
            _: &crate::source::GpuImage,
            _: IRect,
        ) -> Result<crate::source::GpuImage, RenderError> {
            unreachable!("only planned")
        }
    }

    fn keeping() -> EffectLibrary {
        let mut library = EffectLibrary::new();
        for (name, keeps, around) in [("keeps", true, 0), ("loses", false, 0), ("casts", true, 4)] {
            let def = effects().get("test.reads film").unwrap().def().clone();
            let match_name = name.into();
            let def = bae_model::EffectDef { match_name, ..def };
            library.register(Arc::new(Keeps(def, keeps, around)));
        }
        library
    }

    /// Effects know that they get a picture without transparent pixels.
    #[test]
    fn effects_of_a_film_without_alpha_are_told_so() {
        let library = keeping();
        let stack = |names: [&str; 3]| {
            (names.iter().enumerate())
                .map(|(i, name)| RenderEffect {
                    path: p(&format!("/comps/main/layers/film/effects/e{i}")),
                    effect: (*name).into(),
                    enabled: true,
                    params: Vec::new(),
                })
                .collect::<Vec<_>>()
        };
        let render = |layers: Vec<RenderLayer>, request: &RenderRequest| -> Vec<bool> {
            let graph = build(&comp(layers), request, &mut Films, &library).unwrap();
            let told = graph.nodes.iter().filter_map(|n| match &n.kind {
                NodeKind::Effect(e) => Some(e.frame.params(&e.instance).input_opaque),
                _ => None,
            });
            told.collect()
        };
        let told = |change: &dyn Fn(&mut RenderLayer), resolution: Resolution| {
            let mut film = film("film", Time::ZERO);
            film.effects = stack(["keeps", "loses", "keeps"]);
            change(&mut film);
            let request = RenderRequest {
                resolution,
                ..RenderRequest::full()
            };
            render(vec![film], &request)
        };
        assert_eq!(told(&|_| (), Resolution::Full), [true, true, false]);
        assert_eq!(told(&|_| (), Resolution::Half), [true, true, false]);
        // A third of 200 pixels ends inside a texel.
        assert_eq!(told(&|_| (), Resolution::Third), [false; 3]);
        // The shadow around it is not opaque.
        let shadow = |film: &mut RenderLayer| film.effects = stack(["casts", "keeps", "keeps"]);
        assert_eq!(told(&shadow, Resolution::Full), [true, false, false]);
        let masked = |film: &mut RenderLayer| {
            film.masks = vec![crate::input::RenderMask {
                path: p("/comps/main/layers/film/masks/m"),
                shape: crate::fixture::rect_path(20.0, 20.0, 80.0, 60.0),
                mode: crate::blend::MaskMode::Add,
                inverted: false,
                opacity: 1.0,
                feather: [0.0, 0.0],
                expansion: 0.0,
                linear_falloff: false,
                motion: Vec::new(),
            }];
        };
        assert_eq!(told(&masked, Resolution::Full), [false; 3]);
        let solid = |film: &mut RenderLayer| film.content = solid("film", [200, 100]).content;
        assert_eq!(told(&solid, Resolution::Full), [true, true, false]);
        assert_eq!(told(&solid, Resolution::Third), [false; 3]);

        // Those of a pre-comp that an opaque layer fills.
        let nested = |layers: Vec<RenderLayer>| {
            move |film: &mut RenderLayer| {
                let mut inner = RenderComp::new(p("/comps/inner"), 200, 100);
                inner.layers = layers.clone();
                film.content = LayerContent::Comp(Arc::new(inner));
            }
        };
        let (fills, small) = (
            self::solid("fills", [200, 100]),
            self::solid("small", [60, 30]),
        );
        let mut takes = small.clone();
        takes.blend_mode = BlendMode::SilhouetteAlpha;
        for (layers, known) in [
            (vec![fills.clone()], true),
            (vec![small.clone(), fills.clone()], true),
            (vec![small], false),
            (vec![takes, fills], false),
        ] {
            let of = told(&nested(layers), Resolution::Full);
            assert_eq!(of, [known, known, false]);
        }

        // Those of an adjustment layer over it too.
        let mut adjustment = self::solid("adjustment", [200, 100]);
        adjustment.adjustment = true;
        adjustment.effects = stack(["keeps", "loses", "keeps"]);
        let eight = RenderRequest::full();
        let sixteen = RenderRequest {
            depth: crate::BitDepth::Bpc16,
            ..eight
        };
        let below = |layer: Option<RenderLayer>| {
            let mut layers = vec![adjustment.clone()];
            layers.extend(layer);
            layers.push(film("film", Time::ZERO));
            layers
        };
        let known = [true, true, false];
        assert_eq!(render(below(None), &eight), known);
        assert_eq!(render(below(None), &sixteen), known);
        let mut hides = below(None);
        hides.push(self::solid("hidden", [20, 20]));
        assert_eq!(render(hides, &sixteen), known);
        let mut small = below(None);
        small[1].transform = DAffine2::from_translation(DVec2::new(0.0, 1.0));
        assert_eq!(render(small, &eight), [false; 3]);
        let over = |blend_mode| {
            let mut layer = self::solid("over", [50, 50]);
            layer.opacity = 0.3;
            layer.blend_mode = blend_mode;
            Some(layer)
        };
        assert_eq!(render(below(over(BlendMode::Normal)), &eight), known);
        assert_eq!(render(below(over(BlendMode::Normal)), &sixteen), [false; 3]);
        for mode in [BlendMode::StencilAlpha, BlendMode::SilhouetteLuma] {
            assert_eq!(render(below(over(mode)), &eight), [false; 3]);
        }
    }
}
