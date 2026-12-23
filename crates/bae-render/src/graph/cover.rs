//! Layers nobody sees: under one that covers the picture with opaque pixels
//! nothing shows, so nothing is decoded or drawn there.

use rustc_hash::FxHashSet;

use super::*;

/// How deep pre-comps are looked into.
const DEEPEST: usize = 8;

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
    /// The first layer of `comp`, from `first` down the stack, under which no
    /// layer shows in `region` (composite texels at `scale`). A layer it is not
    /// sure of covers nothing.
    pub(super) fn covering(
        &mut self,
        comp: &RenderComp,
        first: usize,
        region: IRect,
        scale: f64,
    ) -> Option<usize> {
        // In other light than the buffers' every blend reads what is below.
        if self.blend_gamma.is_some() || region.is_empty() {
            return None;
        }
        // The last layer has none below it.
        let last = comp.layers.len().checked_sub(1)?;
        (first..last).find(|&i| self.covers_all(&comp.layers[i], region, scale, 0))
    }

    /// The layers `comp` shows, and the comps in it.
    fn showing(&mut self, comp: &RenderComp, scale: f64, depth: usize, layers: &mut Layers) {
        let region = units(&comp.rect(), scale);
        let lowest = self.covering(comp, 0, region, scale);
        for (index, layer) in comp.layers.iter().enumerate() {
            if lowest.is_some_and(|lowest| index > lowest) {
                break;
            }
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
        let sources = (first..self.nodes.len())
            .filter(|&i| matches!(self.nodes[i].kind, NodeKind::Source(_)));
        self.ready.extend(sources.map(|i| NodeId(i as u32)));
        self.warnings.truncate(warnings);
        (self.time_dependent, self.traced, self.incomplete) = flags;
    }

    /// Whether `layer` alone fills `region` with pixels of alpha 1.
    fn covers_all(&mut self, layer: &RenderLayer, region: IRect, scale: f64, depth: usize) -> bool {
        if !shows(layer)
            || layer.adjustment
            || layer.opacity < 1.0
            || layer.blend_mode != BlendMode::Normal
            || layer.quality != bae_anim::LayerQuality::Best
            || layer.bicubic
            || layer.preserve_transparency
            || layer.track_matte.is_some()
            || layer.matrix_3d.is_some()
            || !layer.motion_samples.is_empty()
            || layer.layer_styles.as_ref().is_some_and(|s| s.enabled)
            || MaskStack::new(&layer.masks).is_some()
            || !layer.effect_masks.is_empty()
            || !(layer.effects.iter().filter(|e| e.enabled)).all(|e| {
                (self.effects.get(&e.effect))
                    .is_some_and(|fx| !fx.renders_pixels() || fx.keeps_opaque(e))
            })
        {
            return false;
        }
        // Effects and pre-comps draw into images of the composite's texels: one
        // that starts or ends inside a texel leaves it partly transparent.
        let drawn = (layer.effects.iter().filter(|e| e.enabled))
            .any(|e| (self.effects.get(&e.effect)).is_some_and(|fx| fx.renders_pixels()));
        let whole = |size: [u32; 2]| size.map(f64::from).iter().all(|s| s % scale == 0.0);
        let covers = |size: [u32; 2], drawn: bool| {
            let texel = if drawn { scale } else { 1.0 };
            (!drawn || whole(size)) && fills(layer, size, texel, region, scale)
        };
        match &layer.content {
            LayerContent::Solid {
                color,
                width,
                height,
            } => color[3] >= 1.0 && covers([*width, *height], drawn),
            // (A proxy's texels are larger than the layer's pixels, and so is
            // its soft edge. Mixed frames may add up to a little less than 1.)
            LayerContent::Footage(f) if f.proxy_of.is_none() && f.blend.is_none() => {
                f.size.is_none_or(|size| covers(size, drawn))
                    && self
                        .sources
                        .footage(f)
                        .ok()
                        .flatten()
                        .is_some_and(|s| s.opaque() && covers(s.size(), drawn))
            }
            LayerContent::Comp(inner) => {
                covers([inner.width, inner.height], true)
                    && depth < DEEPEST
                    && (inner.layers.iter())
                        .find(|l| shows(l) && !matches!(l.content, LayerContent::None))
                        .is_some_and(|top| {
                            self.covers_all(top, units(&inner.rect(), scale), scale, depth + 1)
                        })
            }
            _ => false,
        }
    }
}

/// Whether the layer is drawn in the frame at all.
fn shows(layer: &RenderLayer) -> bool {
    layer.visible && layer.active
}

/// Whether a layer `size` pixels large, placed by its 2D transform, covers each
/// texel of `region` whole. Its edge is soft: one texel wide, or one of its own
/// (`texel` of its pixels large) where it is enlarged.
fn fills(layer: &RenderLayer, size: [u32; 2], texel: f64, region: IRect, scale: f64) -> bool {
    let m = layer.transform.matrix2;
    if m.x_axis.y != 0.0 || m.y_axis.x != 0.0 {
        return false;
    }
    let content = Rect::from_size(f64::from(size[0]), f64::from(size[1]));
    let placed = content.transformed_bounds(&layer.transform);
    // The centre of a texel has to be half that width inside.
    let soft = |axis: f64| ((axis.abs() * texel / scale).max(1.0) - 1.0) * 0.5;
    let (x, y) = (soft(m.x_axis.x), soft(m.y_axis.y));
    let need = region.to_rect();
    placed.x0 <= (need.x0 - x) * scale
        && placed.y0 <= (need.y0 - y) * scale
        && placed.x1 >= (need.x1 + x) * scale
        && placed.y1 >= (need.y1 + y) * scale
}

#[cfg(test)]
mod tests {
    use glam::DVec2;

    use super::*;
    use crate::input::{RenderEffect, TrackMatte};
    use crate::request::Resolution;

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
        let graph = build(comp, request, &mut NoSources, &EffectLibrary::new()).unwrap();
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
        stack.extend(["a", "b"].map(|name| solid(name, [50, 50])));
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
                &comp(vec![cover, solid("below", [50, 50])]),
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
        upcoming: Upcoming,
        looked: usize,
        /// The time of the frame that is built, in seconds.
        now: f64,
    }

    impl Playing {
        fn at(&self, time: Time) -> RenderComp {
            let mut cover = placed([200, 100], 1.0, (0.0, 0.0));
            cover.active = time < Time::from_seconds(self.until);
            let mut comp = comp(vec![cover, film("film", time)]);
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
        for inside in [false, true] {
            let mut playing = Playing {
                until: 3.2,
                inside,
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
}
