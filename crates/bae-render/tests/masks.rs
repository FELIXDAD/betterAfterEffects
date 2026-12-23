//! Layer masks on the GPU against CPU references of AE's mask formulas
//! (docs/spec/ae/compositing-3d-color.md AE-CMP-038..045).

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_model::{BezierPath, EffectDef, FrameRate, PrimPath, Time, Value};
use bae_render::fixture::{SceneBuilder, ellipse_path, rect_path};
use bae_render::mask::feather_sigma;
use bae_render::{
    AnimEvaluator, CompEvaluator, Effect, EffectParams, EncodeContext, GpuImage, IRect,
    LayerContent, MaskMode, OutputAlpha, RenderComp, RenderEffect, RenderError, RenderLayer,
    RenderMask, RenderRequest, Renderer, Resolution, TrackMatte, TrackMatteMode,
};
use glam::{DAffine2, DVec2};

fn gpu() -> Option<Arc<GpuContext>> {
    bae_gpu::testing::shared_context()
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// A white solid of `size` with its top-left corner at `at`.
fn solid(name: &str, size: [u32; 2], at: [f64; 2]) -> RenderLayer {
    let mut l = RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color: [1.0, 1.0, 1.0, 1.0],
            width: size[0],
            height: size[1],
        },
    );
    l.transform = DAffine2::from_translation(DVec2::new(at[0], at[1]));
    l
}

fn mask(mode: MaskMode, shape: BezierPath) -> RenderMask {
    RenderMask {
        path: p("/comps/main/layers/l/masks/m"),
        shape,
        mode,
        inverted: false,
        opacity: 1.0,
        feather: [0.0, 0.0],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

struct Image {
    w: u32,
    data: Vec<u8>,
}

impl Image {
    fn alpha(&self, x: u32, y: u32) -> u8 {
        self.data[((y * self.w + x) * 4 + 3) as usize]
    }

    fn alpha_f(&self, x: u32, y: u32) -> f64 {
        f64::from(self.alpha(x, y)) / 255.0
    }
}

fn render(r: &mut Renderer, comp: &RenderComp, req: &RenderRequest) -> Image {
    let frame = r.render_frame(comp, req).unwrap();
    assert!(
        frame.warnings.iter().all(|w| !w.contains("mask")),
        "{:?}",
        frame.warnings
    );
    let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    Image {
        w: img.width,
        data: img.data,
    }
}

/// One layer (a white solid filling a `w`×`h` comp) with `masks`.
fn masked_comp(w: u32, h: u32, masks: Vec<RenderMask>) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), w, h);
    let mut l = solid("l", [w, h], [0.0, 0.0]);
    l.masks = masks;
    comp.layers.push(l);
    comp
}

fn to8(v: f64) -> i32 {
    (v.clamp(0.0, 1.0) * 255.0).round() as i32
}

fn assert_alpha(img: &Image, x: u32, y: u32, expected: f64, tol: i32, what: &str) {
    let got = i32::from(img.alpha(x, y));
    assert!(
        (got - to8(expected)).abs() <= tol,
        "{what}: alpha at ({x}, {y}) = {got}, expected {} ({expected:.4})",
        to8(expected)
    );
}

/// AE-CMP-038 accumulation for per-mask values `m` (top first). (A first mask
/// that subtracts is an inverted one that adds.)
fn combine(modes: &[MaskMode], m: &[f64]) -> f64 {
    let mut acc = match modes[0] {
        MaskMode::Intersect | MaskMode::Darken => 1.0,
        _ => 0.0,
    };
    for (mode, m) in modes.iter().zip(m) {
        acc = match mode {
            MaskMode::Add => acc + m - acc * m,
            MaskMode::Subtract => acc * (1.0 - m),
            MaskMode::Intersect => acc * m,
            MaskMode::Lighten => f64::max(acc, *m),
            MaskMode::Darken => f64::min(acc, *m),
            MaskMode::Difference => (acc - m).abs(),
            MaskMode::None => acc,
        };
    }
    acc
}

const MODES: [MaskMode; 6] = [
    MaskMode::Add,
    MaskMode::Subtract,
    MaskMode::Intersect,
    MaskMode::Lighten,
    MaskMode::Darken,
    MaskMode::Difference,
];

#[test]
fn rect_mask_is_pixel_exact_and_half_pixel_edges_are_half_covered() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    // Integer edges: pixels 20..60 × 10..30 inside.
    let comp = masked_comp(
        80,
        40,
        vec![mask(MaskMode::Add, rect_path(20.0, 10.0, 60.0, 30.0))],
    );
    let img = render(&mut r, &comp, &req);
    for (x, y, a) in [
        (19, 20, 0),
        (20, 20, 255),
        (59, 20, 255),
        (60, 20, 0),
        (40, 9, 0),
        (40, 10, 255),
        (40, 29, 255),
        (40, 30, 0),
        (0, 0, 0),
    ] {
        assert_eq!(img.alpha(x, y), a, "({x}, {y})");
    }
    // Half-pixel edges: the boundary pixels are half covered (a quarter at the
    // corner).
    let comp = masked_comp(
        80,
        40,
        vec![mask(MaskMode::Add, rect_path(20.5, 10.5, 59.5, 29.5))],
    );
    let img = render(&mut r, &comp, &req);
    assert_alpha(&img, 20, 20, 0.5, 1, "left edge");
    // Of 16 cells across, the one the line is on counts to the right and below
    // of the mask, not to the left and above (AE 26.2.1).
    assert_alpha(&img, 59, 20, 9.0 / 16.0, 1, "right edge");
    assert_alpha(&img, 40, 10, 0.5, 1, "top edge");
    assert_alpha(&img, 20, 10, 0.25, 1, "corner");
    assert_alpha(&img, 21, 11, 1.0, 0, "inside");
}

#[test]
fn ellipse_mask_coverage_matches_its_area() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let comp = masked_comp(
        100,
        100,
        vec![mask(MaskMode::Add, ellipse_path(10.0, 20.0, 90.0, 80.0))],
    );
    let img = render(&mut r, &comp, &RenderRequest::default());
    let sum: f64 = (0..100)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .map(|(x, y)| img.alpha_f(x, y))
        .sum();
    let area = std::f64::consts::PI * 40.0 * 30.0;
    // The cubic approximation of a circle is within 0.03 % of its radius.
    assert!((sum - area).abs() / area < 0.003, "{sum} vs {area}");
    assert_alpha(&img, 50, 50, 1.0, 0, "centre");
    assert_alpha(&img, 10, 20, 0.0, 0, "bounding box corner");
}

/// A mask is merged where it is and nowhere else: small ones with feathers of
/// their own (and rasters of their own scale), at the layer's edges and beyond,
/// give what each of them alone gives, put together.
/// Away from its edge a mask covers all or nothing, to the last bit: windings
/// that nearly cancel left a trace of the layer along whole rows.
#[test]
fn a_mask_leaves_nothing_outside_its_path() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    let (w, h) = (240, 160);
    let mut worst = [0.0_f32; 2];
    for i in 0..40 {
        let t = f64::from(i);
        let (cx, cy) = (
            118.0 + (t * 0.37).fract() * 5.0,
            79.0 + (t * 0.71).fract() * 3.0,
        );
        let (rx, ry) = (
            50.0 + (t * 0.19).fract() * 40.0,
            35.0 + (t * 0.53).fract() * 30.0,
        );
        let path = ellipse_path(cx - rx, cy - ry, cx + rx, cy + ry);
        for inverted in [false, true] {
            let mut only = mask(MaskMode::Add, path.clone());
            only.inverted = inverted;
            let (texels, _) = texels(&mut r, &masked_comp(w, h, vec![only]));
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = (f64::from(x) + 0.5 - cx, f64::from(y) + 0.5 - cy);
                    let away = (dx / rx).hypot(dy / ry);
                    let edge = 3.0 / rx.min(ry);
                    let full = match away {
                        a if a > 1.0 + edge => inverted,
                        a if a < 1.0 - edge => !inverted,
                        _ => continue,
                    };
                    let alpha = f32::from_bits(texels[(y * w + x) as usize][3]);
                    let off = (alpha - f32::from(u8::from(full))).abs();
                    let end = &mut worst[usize::from(full)];
                    *end = end.max(off);
                }
            }
        }
    }
    println!(
        "off by {worst:?}, or 1/{:.0} and 1/{:.0}",
        1.0 / worst[0],
        1.0 / worst[1]
    );
    assert_eq!(worst, [0.0; 2]);
}

#[test]
fn small_masks_merge_as_each_of_them_is_alone() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    let (w, h) = (200, 140);
    let parts = [
        (MaskMode::Add, [20.0, 20.0, 90.0, 80.0], 0.0, 0.8, false),
        (
            MaskMode::Difference,
            [60.5, 40.25, 130.0, 100.0],
            30.0,
            0.7,
            false,
        ),
        (
            MaskMode::Subtract,
            [-40.0, 60.0, 40.0, 180.0],
            9.0,
            0.6,
            false,
        ),
        (
            MaskMode::Lighten,
            [150.0, -20.0, 260.0, 30.0],
            50.0,
            0.9,
            false,
        ),
        (
            MaskMode::Difference,
            [300.0, 10.0, 340.0, 50.0],
            4.0,
            1.0,
            false,
        ),
        (MaskMode::Add, [100.0, 90.0, 104.0, 94.0], 2.0, 1.0, false),
        (
            MaskMode::Subtract,
            [10.0, 10.0, 190.0, 130.0],
            16.0,
            0.4,
            true,
        ),
        (MaskMode::Add, [120.0, 110.0, 180.0, 135.0], 1.0, 0.5, false),
    ];
    let masks: Vec<RenderMask> = parts
        .iter()
        .map(|&(mode, [x0, y0, x1, y1], feather, opacity, inverted)| {
            let mut m = mask(mode, ellipse_path(x0, y0, x1, y1));
            m.feather = [feather, feather];
            m.opacity = opacity;
            m.inverted = inverted;
            m
        })
        .collect();
    let alone: Vec<Image> = masks
        .iter()
        .map(|m| {
            let mut m = m.clone();
            m.mode = MaskMode::Add;
            render(&mut r, &masked_comp(w, h, vec![m]), &req)
        })
        .collect();
    let modes: Vec<MaskMode> = masks.iter().map(|m| m.mode).collect();
    let img = render(&mut r, &masked_comp(w, h, masks), &req);
    for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
        let m: Vec<f64> = alone.iter().map(|i| i.alpha_f(x, y)).collect();
        // (Each of them is rounded.)
        assert_alpha(&img, x, y, combine(&modes, &m), 2, "together");
    }
}

/// Differences among other masks, twice in one layer and in only one of two
/// layers that share the atlas page: each is from what is merged before it.
#[test]
fn differences_are_from_the_masks_before_them() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let rects = [
        [4.0, 4.0, 60.0, 60.0],
        [20.0, 0.0, 76.0, 50.0],
        [0.0, 30.0, 80.0, 44.0],
        [34.0, 10.0, 50.0, 80.0],
    ];
    let stacks = [
        [
            (MaskMode::Add, 0.6),
            (MaskMode::Difference, 0.5),
            (MaskMode::Subtract, 0.3),
            (MaskMode::Difference, 0.8),
        ],
        [
            (MaskMode::Difference, 0.7),
            (MaskMode::Add, 0.4),
            (MaskMode::Lighten, 0.9),
            (MaskMode::Intersect, 0.5),
        ],
    ];
    let mut comp = RenderComp::new(p("/comps/main"), 160, 80);
    for (i, stack) in stacks.iter().enumerate() {
        let mut l = solid(&format!("l{i}"), [80, 80], [80.0 * i as f64, 0.0]);
        l.masks = (stack.iter().zip(rects))
            .map(|(&(mode, opacity), [x0, y0, x1, y1])| {
                let mut m = mask(mode, rect_path(x0, y0, x1, y1));
                m.opacity = opacity;
                m
            })
            .collect();
        comp.layers.push(l);
    }
    let img = render(&mut r, &comp, &RenderRequest::default());
    for (i, stack) in stacks.iter().enumerate() {
        for (x, y) in (2..80)
            .step_by(5)
            .flat_map(|y| (2..80).step_by(5).map(move |x| (x, y)))
        {
            let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let m: Vec<f64> = (stack.iter().zip(rects))
                .map(|((_, opacity), [x0, y0, x1, y1])| {
                    let inside = fx > x0 && fx < x1 && fy > y0 && fy < y1;
                    f64::from(u8::from(inside)) * f64::from(*opacity)
                })
                .collect();
            let modes = stack.map(|(mode, _)| mode);
            let want = combine(&modes, &m);
            let at = x + 80 * i as u32;
            assert_alpha(&img, at, y, want, 1, &format!("layer {i}"));
        }
    }
}

#[test]
fn every_mode_alone_and_after_a_partial_add_mask() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    let a = rect_path(10.0, 10.0, 50.0, 50.0);
    let b = rect_path(30.0, 30.0, 70.0, 70.0);
    // Probe points: A only, B only, both, neither.
    let probes = [(20, 20), (60, 60), (40, 40), (75, 5)];
    let inside = |x: u32, y: u32, r: [f64; 4]| {
        let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        if fx > r[0] && fx < r[2] && fy > r[1] && fy < r[3] {
            1.0
        } else {
            0.0
        }
    };
    let (ra, rb) = ([10.0, 10.0, 50.0, 50.0], [30.0, 30.0, 70.0, 70.0]);
    for mode in MODES {
        // Alone (exercises the start value): mask B at 50 % opacity.
        let mut mb = mask(mode, b.clone());
        mb.opacity = 0.5;
        let img = render(&mut r, &masked_comp(80, 80, vec![mb.clone()]), &req);
        for (x, y) in probes {
            let b = inside(x, y, rb);
            // Taken away first of all: half of the rest stays, nothing inside
            // (AE 26.2.1).
            let want = match mode {
                MaskMode::Subtract => 0.5 * (1.0 - b),
                mode => combine(&[mode], &[0.5 * b]),
            };
            assert_alpha(&img, x, y, want, 1, &format!("{mode:?} alone"));
        }
        // Below a 60 % Add mask A (exercises the accumulator and blend states).
        let mut ma = mask(MaskMode::Add, a.clone());
        ma.opacity = 0.6;
        let img = render(&mut r, &masked_comp(80, 80, vec![ma, mb]), &req);
        for (x, y) in probes {
            let want = combine(
                &[MaskMode::Add, mode],
                &[0.6 * inside(x, y, ra), 0.5 * inside(x, y, rb)],
            );
            assert_alpha(&img, x, y, want, 1, &format!("Add + {mode:?}"));
        }
    }
}

#[test]
fn three_masks_and_none_or_open_masks() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    let mut open = rect_path(0.0, 0.0, 80.0, 80.0);
    open.closed = false;
    let masks = vec![
        mask(MaskMode::None, rect_path(0.0, 0.0, 80.0, 80.0)),
        mask(MaskMode::Add, open),
        mask(MaskMode::Add, rect_path(0.0, 0.0, 40.0, 80.0)),
        mask(MaskMode::Add, rect_path(40.0, 0.0, 80.0, 80.0)),
        mask(MaskMode::Subtract, rect_path(30.0, 30.0, 50.0, 50.0)),
    ];
    let img = render(&mut r, &masked_comp(80, 80, masks), &req);
    assert_alpha(&img, 10, 10, 1.0, 0, "first add");
    assert_alpha(&img, 70, 10, 1.0, 0, "second add");
    assert_alpha(&img, 40, 40, 0.0, 0, "subtracted");
    // Only None / open masks: the layer is untouched.
    let mut open = rect_path(10.0, 10.0, 20.0, 20.0);
    open.closed = false;
    let img = render(
        &mut r,
        &masked_comp(
            80,
            80,
            vec![
                mask(MaskMode::None, rect_path(10.0, 10.0, 20.0, 20.0)),
                mask(MaskMode::Add, open),
            ],
        ),
        &req,
    );
    assert_alpha(&img, 70, 70, 1.0, 0, "no active mask");
}

#[test]
fn inverted_masks_and_mask_opacity() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    let mut m = mask(MaskMode::Add, rect_path(20.0, 20.0, 60.0, 60.0));
    m.inverted = true;
    let img = render(&mut r, &masked_comp(80, 80, vec![m.clone()]), &req);
    assert_alpha(&img, 40, 40, 0.0, 0, "inside inverted");
    assert_alpha(&img, 5, 5, 1.0, 0, "outside inverted");
    m.opacity = 0.4;
    let img = render(&mut r, &masked_comp(80, 80, vec![m.clone()]), &req);
    assert_alpha(&img, 40, 40, 0.0, 0, "inside inverted 40 %");
    assert_alpha(&img, 5, 5, 0.4, 1, "outside inverted 40 %");
    m.inverted = false;
    let img = render(&mut r, &masked_comp(80, 80, vec![m.clone()]), &req);
    assert_alpha(&img, 40, 40, 0.4, 1, "inside 40 %");
    assert_alpha(&img, 5, 5, 0.0, 0, "outside 40 %");
    // Subtract + inverted = Add.
    m.opacity = 1.0;
    m.inverted = true;
    m.mode = MaskMode::Subtract;
    let img = render(&mut r, &masked_comp(80, 80, vec![m]), &req);
    assert_alpha(&img, 40, 40, 1.0, 0, "subtract inverted inside");
    assert_alpha(&img, 5, 5, 0.0, 0, "subtract inverted outside");
    // Opacity 0 Add mask hides the layer (AE-CMP-040).
    let mut zero = mask(MaskMode::Add, rect_path(20.0, 20.0, 60.0, 60.0));
    zero.opacity = 0.0;
    let comp = masked_comp(80, 80, vec![zero]);
    let frame = r.render_frame(&comp, &req).unwrap();
    assert_eq!(frame.stats.draws, 0, "nothing to draw");
}

#[test]
fn expansion_grows_with_round_corners_and_shrinks_with_sharp_ones() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    let mut m = mask(MaskMode::Add, rect_path(30.0, 30.0, 70.0, 70.0));
    m.expansion = 5.0;
    let img = render(&mut r, &masked_comp(100, 100, vec![m.clone()]), &req);
    assert_alpha(&img, 25, 50, 1.0, 1, "grown left edge");
    assert_alpha(&img, 24, 50, 0.0, 1, "outside grown edge");
    assert_alpha(&img, 74, 50, 1.0, 1, "grown right edge");
    assert_alpha(&img, 75, 50, 0.0, 1, "outside grown right edge");
    // Rounded corner: (25.5, 25.5) is 6.4 px from the corner (30, 30).
    assert_alpha(&img, 25, 25, 0.0, 1, "rounded corner");
    assert_alpha(&img, 27, 27, 1.0, 1, "inside the rounded corner");
    m.expansion = -5.0;
    let img = render(&mut r, &masked_comp(100, 100, vec![m.clone()]), &req);
    assert_alpha(&img, 35, 50, 1.0, 1, "shrunk left edge");
    assert_alpha(&img, 34, 50, 0.0, 1, "outside shrunk edge");
    assert_alpha(&img, 35, 35, 1.0, 1, "sharp inner corner");
    m.expansion = -25.0;
    let img = render(&mut r, &masked_comp(100, 100, vec![m]), &req);
    assert_alpha(&img, 50, 50, 0.0, 0, "shrunk away");
}

/// Share (%) of the image's alpha.
fn white_percent(img: &Image) -> f64 {
    let n = img.data.len() / 4;
    let sum: f64 = img.data.chunks(4).map(|px| f64::from(px[3])).sum();
    100.0 * sum / (255.0 * n as f64)
}

#[test]
fn expansion_past_the_curvature_grows_and_shrinks_like_ae() {
    // A 1920×1080 white solid with a centred 400×200 ellipse mask (Add, no
    // feather): AE's white share (%) for each Mask Expansion (measured on a
    // project built from scratch, 2026-12-20). Past the ellipse's smallest
    // curvature radius (50 px) the inward offset folds over: growing still
    // fills out to the whole layer, shrinking past the half height (100 px)
    // leaves nothing.
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    for (expansion, ae) in [
        (0.0, 3.02),
        (300.0, 30.7),
        (600.0, 74.5),
        (1000.0, 100.0),
        (2000.0, 100.0),
        (-50.0, 1.07),
        (-150.0, 0.0),
        (-300.0, 0.0),
    ] {
        let mut m = mask(MaskMode::Add, ellipse_path(760.0, 440.0, 1160.0, 640.0));
        m.expansion = expansion;
        let img = render(&mut r, &masked_comp(1920, 1080, vec![m]), &req);
        let got = white_percent(&img);
        assert!(
            (got - ae).abs() < 0.15,
            "expansion {expansion}: {got:.2} % white, AE {ae} %"
        );
        if expansion > 0.0 {
            assert_alpha(&img, 960, 540, 1.0, 0, "the middle stays covered");
        }
    }
}

#[test]
fn expansion_follows_the_distance_to_a_concave_path() {
    // A smooth star (curved arms, tips of a few px radius, round notches):
    // growing fills its notches round, shrinking past its arms' half width
    // leaves only the core, then nothing.
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    let star: Vec<[f64; 2]> = (0..10)
        .map(|i| {
            let a = std::f64::consts::PI * f64::from(i) / 5.0 + 0.1;
            let radius = if i % 2 == 0 { 80.0 } else { 28.0 };
            [100.0 + radius * a.cos(), 100.0 + radius * a.sin()]
        })
        .collect();
    let n = star.len();
    // Catmull-Rom tangents.
    let out: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let (a, b) = (star[(i + n - 1) % n], star[(i + 1) % n]);
            [(b[0] - a[0]) / 6.0, (b[1] - a[1]) / 6.0]
        })
        .collect();
    let shape = BezierPath {
        vertices: star.clone(),
        in_tangents: out.iter().map(|t| [-t[0], -t[1]]).collect(),
        out_tangents: out.clone(),
        closed: true,
        feather: Vec::new(),
    };
    // The reference: the path as a fine polyline.
    let mut line: Vec<[f64; 2]> = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        let p0 = star[i];
        let p1 = [p0[0] + out[i][0], p0[1] + out[i][1]];
        let p3 = star[j];
        let p2 = [p3[0] - out[j][0], p3[1] - out[j][1]];
        for k in 0..100 {
            let t = f64::from(k) / 100.0;
            let c = 1.0 - t;
            let at = |d: usize| {
                c * c * c * p0[d]
                    + 3.0 * c * c * t * p1[d]
                    + 3.0 * c * t * t * p2[d]
                    + t * t * t * p3[d]
            };
            line.push([at(0), at(1)]);
        }
    }
    let edges: Vec<([f64; 2], [f64; 2])> = (0..line.len())
        .map(|i| (line[i], line[(i + 1) % line.len()]))
        .collect();
    let distance = |p: [f64; 2]| {
        edges
            .iter()
            .map(|(a, b)| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1])
                    / (d[0] * d[0] + d[1] * d[1]))
                    .clamp(0.0, 1.0);
                (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
            })
            .fold(f64::INFINITY, f64::min)
    };
    // Nonzero winding of the star at `p`.
    let inside = |p: [f64; 2]| {
        let mut w = 0;
        for (a, b) in &edges {
            if (a[1] <= p[1]) != (b[1] <= p[1]) {
                let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                if x > p[0] {
                    w += if b[1] > a[1] { 1 } else { -1 };
                }
            }
        }
        w != 0
    };
    let field: Vec<(f64, bool)> = (0..200 * 200)
        .map(|i| {
            let p = [f64::from(i % 200) + 0.5, f64::from(i / 200) + 0.5];
            (distance(p), inside(p))
        })
        .collect();
    for expansion in [24.0f32, 60.0, 150.0, -6.0, -16.0, -21.0, -30.0] {
        let mut m = mask(MaskMode::Add, shape.clone());
        m.expansion = expansion;
        let img = render(&mut r, &masked_comp(200, 200, vec![m]), &req);
        let e = f64::from(expansion.abs());
        let mut checked = 0;
        for y in 0..200 {
            for x in 0..200 {
                let (d, inside) = field[(y * 200 + x) as usize];
                // Skip the anti-aliased texels along both boundaries.
                if (d - e).abs() < 1.0 || d < 1.0 {
                    continue;
                }
                let want = if expansion > 0.0 {
                    inside || d < e
                } else {
                    inside && d > e
                };
                assert_alpha(
                    &img,
                    x,
                    y,
                    if want { 1.0 } else { 0.0 },
                    1,
                    &format!("expansion {expansion}"),
                );
                checked += 1;
            }
        }
        assert!(checked > 30_000);
    }
}

/// Coverage of a vertical edge at `edge` feathered with a bell of standard
/// deviation `sigma`, at pixel centre `x + 0.5` (inside to the left): what
/// three boxes in a row make of it, as AE's feather is (26.2.1).
fn feathered_step(x: u32, edge: f64, sigma: f64) -> f64 {
    let t = (f64::from(x) + 0.5 - edge) / (2.0 * sigma);
    let tail = |t: f64| (1.5 - t).max(0.0).powi(3) / 6.0;
    if t.abs() < 0.5 {
        0.5 - 0.75 * t + t.powi(3) / 3.0
    } else if t > 0.0 {
        tail(t)
    } else {
        1.0 - tail(-t)
    }
}

#[test]
fn feather_is_a_bell_centred_on_the_edge_per_axis() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    for (feather, tol) in [(20.0, 2), (100.0, 3)] {
        let w = 1000;
        let mut m = mask(MaskMode::Add, rect_path(-100.0, -100.0, 500.0, 300.0));
        m.feather = [feather as f32, 0.0];
        let img = render(&mut r, &masked_comp(w, 100, vec![m]), &req);
        let sigma = feather_sigma(feather);
        for x in (500 - (3.0 * sigma) as u32..500 + (3.0 * sigma) as u32).step_by(3) {
            let want = feathered_step(x, 500.0, sigma);
            assert_alpha(&img, x, 50, want, tol, &format!("feather {feather} x"));
        }
        // The edge (x = 500) lies between pixels 499 and 500.
        let mid = (img.alpha_f(499, 50) + img.alpha_f(500, 50)) / 2.0;
        assert!((mid - 0.5).abs() < 0.01, "half at the edge: {mid}");
    }
    // Different x / y feather: a corner region far from the layer frame.
    let mut m = mask(MaskMode::Add, rect_path(50.0, 50.0, 150.0, 150.0));
    m.feather = [30.0, 6.0];
    let img = render(&mut r, &masked_comp(200, 200, vec![m]), &req);
    let (sx, sy) = (feather_sigma(30.0), feather_sigma(6.0));
    for x in [40u32, 45, 50, 55, 60] {
        // Left edge at x = 50, inside to the right.
        let want = 1.0 - feathered_step(x, 50.0, sx);
        assert_alpha(&img, x, 100, want, 2, "x feather");
    }
    for y in [46u32, 48, 50, 52, 54] {
        let want = 1.0 - feathered_step(y, 50.0, sy);
        assert_alpha(&img, 100, y, want, 2, "y feather");
    }
}

#[test]
fn a_feather_leaves_the_layers_own_edge_alone() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    // A mask covering the whole solid and more: only the mask's edges are
    // feathered, where they are, and the layer ends as it does without one
    // (AE 26.2.1; AE-CMP-041).
    let mut m = mask(MaskMode::Add, rect_path(-50.0, -50.0, 150.0, 150.0));
    m.feather = [20.0, 20.0];
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    let mut l = solid("l", [100, 100], [50.0, 50.0]);
    l.masks = vec![m];
    comp.layers.push(l);
    let img = render(&mut r, &comp, &RenderRequest::default());
    assert_alpha(&img, 50, 100, 1.0, 0, "layer edge");
    assert_alpha(&img, 100, 100, 1.0, 1, "layer centre");
    assert_alpha(&img, 49, 100, 0.0, 0, "outside the layer");
}

#[test]
fn masks_animate_with_keyframes() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("main", 100, 100, FrameRate::FPS_30, Time::from_seconds(2.0))
        .unwrap();
    let layer = b
        .solid_layer(&comp, "l", [1.0, 1.0, 1.0, 1.0], [100, 100], [0.0, 0.0])
        .unwrap();
    let m = b
        .mask(&layer, "m", rect_path(0.0, 0.0, 20.0, 100.0), "add")
        .unwrap();
    // The path moves 0 → 60 px right over one second; feather 0 → 10.
    b.key(
        &m,
        "path",
        Time::ZERO,
        Value::Bezier(rect_path(0.0, 0.0, 20.0, 100.0)),
    )
    .unwrap();
    b.key(
        &m,
        "path",
        Time::from_seconds(1.0),
        Value::Bezier(rect_path(60.0, 0.0, 80.0, 100.0)),
    )
    .unwrap();
    b.key(&m, "opacity", Time::ZERO, Value::Float(100.0))
        .unwrap();
    b.key(&m, "opacity", Time::from_seconds(1.0), Value::Float(50.0))
        .unwrap();
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let req = RenderRequest::default();
    let at = |eval: &mut AnimEvaluator, r: &mut Renderer, s: f64| {
        let rc = eval.evaluate(&stage, &comp, Time::from_seconds(s)).unwrap();
        assert_eq!(rc.layers[0].masks.len(), 1);
        render(r, &rc, &req)
    };
    let img = at(&mut eval, &mut r, 0.0);
    assert_alpha(&img, 10, 50, 1.0, 0, "t = 0 inside");
    assert_alpha(&img, 40, 50, 0.0, 0, "t = 0 outside");
    let img = at(&mut eval, &mut r, 0.5);
    // Halfway: the mask spans 30..50 at 75 % opacity.
    assert_alpha(&img, 10, 50, 0.0, 0, "t = 0.5 left");
    assert_alpha(&img, 40, 50, 0.75, 1, "t = 0.5 inside");
    let img = at(&mut eval, &mut r, 1.0);
    assert_alpha(&img, 70, 50, 0.5, 1, "t = 1 inside");
    assert_alpha(&img, 40, 50, 0.0, 0, "t = 1 left");
}

#[test]
fn masks_live_in_layer_space_and_follow_resolution() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    let mut l = solid("l", [50, 50], [0.0, 0.0]);
    l.masks = vec![mask(MaskMode::Add, rect_path(10.0, 10.0, 30.0, 30.0))];
    // Scale 300 % then move: the mask's layer rect 10..30 lands at 30+20..90+20.
    l.transform = DAffine2::from_translation(DVec2::new(20.0, 20.0))
        * DAffine2::from_scale(DVec2::splat(3.0));
    comp.layers.push(l);
    let img = render(&mut r, &comp, &RenderRequest::default());
    // Drawn on the layer's pixels, three of the comp's each, which are blended
    // as the layer's own are (AE 26.2.1).
    let third = 1.0 / 3.0;
    for (x, want) in [(48, 0.0), (49, third), (50, 2.0 * third), (51, 1.0)] {
        assert_alpha(&img, x, 80, want, 1, "left edge at 300 %");
    }
    for (x, want) in [(108, 1.0), (109, 2.0 * third), (110, third), (111, 0.0)] {
        assert_alpha(&img, x, 80, want, 1, "right edge at 300 %");
    }
    // Rotated 30° and scaled 150 %: the masked area is the mask's area × 2.25.
    let mut rotated = comp.clone();
    rotated.layers[0].transform = DAffine2::from_translation(DVec2::new(100.0, 100.0))
        * DAffine2::from_angle(30f64.to_radians())
        * DAffine2::from_scale(DVec2::splat(1.5))
        * DAffine2::from_translation(DVec2::new(-20.0, -20.0));
    let img = render(&mut r, &rotated, &RenderRequest::default());
    let sum: f64 = (0..200)
        .flat_map(|y| (0..200).map(move |x| (x, y)))
        .map(|(x, y)| img.alpha_f(x, y))
        .sum();
    assert!((sum - 400.0 * 2.25).abs() < 4.0, "rotated area {sum}");
    // Half resolution: the same on the layer's half-resolution pixels.
    let req = RenderRequest {
        resolution: Resolution::Half,
        ..RenderRequest::default()
    };
    let img = render(&mut r, &comp, &req);
    assert_eq!(img.w, 100);
    for (x, want) in [(23, 0.0), (24, third), (25, 2.0 * third), (26, 1.0)] {
        assert_alpha(&img, x, 40, want, 1, "half res left edge");
    }
    for (x, want) in [(53, 1.0), (54, 2.0 * third), (55, third), (56, 0.0)] {
        assert_alpha(&img, x, 40, want, 1, "half res right edge");
    }
}

#[test]
fn masked_layers_as_track_mattes() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 100, 100);
    // Matte layer (index 0): a solid masked to 20..60, video off.
    let mut matte = solid("matte", [100, 100], [0.0, 0.0]);
    matte.visible = false;
    matte.masks = vec![mask(MaskMode::Add, rect_path(20.0, 0.0, 60.0, 100.0))];
    let mut fill = solid("fill", [100, 100], [0.0, 0.0]);
    fill.track_matte = Some(TrackMatte {
        layer: 0,
        mode: TrackMatteMode::Alpha,
    });
    comp.layers.push(matte);
    comp.layers.push(fill);
    let img = render(&mut r, &comp, &RenderRequest::default());
    assert_alpha(&img, 10, 50, 0.0, 0, "outside the matte's mask");
    assert_alpha(&img, 40, 50, 1.0, 0, "inside the matte's mask");
}

/// A test effect that ignores its input and fills its whole output opaque white:
/// if masks run before effects (AE), the result is not masked.
struct OpaqueFill(EffectDef);

impl Effect for OpaqueFill {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let s = input.pixel_scale;
        let px = |v: i32| (f64::from(v) * s).round() as i32;
        let rect = IRect::new(
            px(output_roi.x0),
            px(output_roi.y0),
            px(output_roi.x1),
            px(output_roi.y1),
        );
        let _ = params;
        let out = ctx.allocate(rect, s)?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.opaque"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        Ok(out)
    }
}

#[test]
fn masks_apply_before_effects() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    r.effects_mut().register(Arc::new(OpaqueFill(EffectDef {
        match_name: "test.opaque".into(),
        name: "Opaque".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    })));
    let mut m = mask(MaskMode::Add, rect_path(20.0, 20.0, 60.0, 60.0));
    let mut comp = masked_comp(80, 80, vec![m.clone()]);
    comp.layers[0].effects.push(RenderEffect {
        path: p("/comps/main/layers/l/effects/fx"),
        effect: "test.opaque".into(),
        enabled: true,
        params: Vec::new(),
    });
    // The effect sees the masked layer: bounds shrink to the mask, then the
    // effect fills them; outside the mask's bounds nothing is drawn.
    let img = render(&mut r, &comp, &RenderRequest::default());
    assert_alpha(&img, 40, 40, 1.0, 0, "inside");
    assert_alpha(&img, 5, 5, 0.0, 0, "outside the mask bounds");
    // An inverted mask leaves the whole layer; the effect paints over the hole.
    m.inverted = true;
    comp.layers[0].masks = vec![m];
    let img = render(&mut r, &comp, &RenderRequest::default());
    assert_alpha(&img, 40, 40, 1.0, 0, "hole filled by the effect");
}

#[test]
fn masked_solid_with_effect_reads_the_masked_pixels() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    // A pass-through effect: the masked pixels come out unchanged.
    struct Copy(EffectDef);
    impl Effect for Copy {
        fn def(&self) -> &EffectDef {
            &self.0
        }
        fn render(
            &self,
            _ctx: &mut EncodeContext<'_>,
            _params: &EffectParams<'_>,
            input: &GpuImage,
            _roi: IRect,
        ) -> Result<GpuImage, RenderError> {
            Ok(input.clone())
        }
    }
    r.effects_mut().register(Arc::new(Copy(EffectDef {
        match_name: "test.copy".into(),
        name: "Copy".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    })));
    let mut m = mask(MaskMode::Add, rect_path(20.5, 20.0, 60.0, 60.0));
    m.opacity = 0.5;
    let mut comp = masked_comp(80, 80, vec![m]);
    comp.layers[0].effects.push(RenderEffect {
        path: p("/comps/main/layers/l/effects/fx"),
        effect: "test.copy".into(),
        enabled: true,
        params: Vec::new(),
    });
    let img = render(&mut r, &comp, &RenderRequest::default());
    assert_alpha(&img, 40, 40, 0.5, 1, "inside");
    assert_alpha(&img, 20, 40, 0.25, 1, "half-covered edge");
    assert_alpha(&img, 5, 5, 0.0, 0, "outside");
}

#[test]
fn many_masked_layers_share_atlases_without_crosstalk() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let req = RenderRequest::default();
    // Twelve layers side by side, each with its own masks (feathered, inverted,
    // expanded, several per layer) – all packed into the same atlas pages.
    let layers: Vec<RenderLayer> = (0..12)
        .map(|i| {
            let x = f64::from(i % 4) * 60.0;
            let y = f64::from(i / 4) * 60.0;
            let mut l = solid(&format!("l{i}"), [60, 60], [x, y]);
            let mut a = mask(MaskMode::Add, ellipse_path(5.0, 8.0, 55.0, 52.0));
            a.feather = [f64::from(i) as f32 * 3.0, f64::from(11 - i) as f32];
            a.inverted = i % 4 == 1;
            a.expansion = if i % 3 == 2 { -4.0 } else { 0.0 };
            l.masks.push(a);
            if i % 2 == 0 {
                let mut b = mask(MODES[i as usize % 6], rect_path(20.0, 20.0, 40.0, 40.0));
                b.opacity = 0.7;
                l.masks.push(b);
            }
            l
        })
        .collect();
    let mut all = RenderComp::new(p("/comps/main"), 240, 180);
    all.layers = layers.clone();
    let together = render(&mut r, &all, &req);
    for (i, layer) in layers.into_iter().enumerate() {
        let mut alone = RenderComp::new(p("/comps/main"), 240, 180);
        alone.layers.push(layer);
        let img = render(&mut r, &alone, &req);
        let (x0, y0) = ((i % 4) as u32 * 60, (i / 4) as u32 * 60);
        for y in y0..y0 + 60 {
            for x in x0..x0 + 60 {
                // A mask's texels do not depend on its place in the atlas.
                let (a, b) = (img.alpha(x, y), together.alpha(x, y));
                assert_eq!(a, b, "layer {i} at ({x}, {y}): alone {a}, together {b}");
            }
        }
    }
}

/// Feather Falloff on a variable-width feather point (AE-CMP-042/043): the
/// alpha across the 30 px band of AE 26.2.1's render (row 50, x 120–150) —
/// Smooth is smoothstep, Linear a straight ramp; a uniform Mask Feather is
/// the same for both (AE renders it identically).
#[test]
fn feather_falloff_matches_ae_on_a_feather_point() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    const AE_SMOOTH: [i32; 31] = [
        254, 252, 248, 243, 237, 229, 220, 210, 200, 189, 177, 166, 154, 141, 128, 115, 102, 90,
        78, 66, 56, 45, 36, 27, 19, 12, 7, 3, 1, 0, 0,
    ];
    const AE_LINEAR: [i32; 31] = [
        247, 238, 230, 222, 213, 205, 196, 187, 179, 170, 162, 154, 145, 137, 128, 119, 111, 102,
        94, 85, 77, 69, 60, 52, 43, 34, 26, 17, 9, 1, 0,
    ];
    let shape = BezierPath {
        vertices: vec![[50.0, 0.0], [150.0, 0.0], [150.0, 100.0], [50.0, 100.0]],
        in_tangents: vec![[0.0; 2]; 4],
        out_tangents: vec![[0.0; 2]; 4],
        closed: true,
        feather: vec![bae_model::FeatherPoint {
            segment: 1,
            t: 0.5,
            radius: 30.0,
            tension: 0.0,
            hold: false,
            inner: true,
            corner_angle: 0.0,
        }],
    };
    for (linear, ae) in [(false, AE_SMOOTH), (true, AE_LINEAR)] {
        let mut m = mask(MaskMode::Add, shape.clone());
        m.linear_falloff = linear;
        let img = render(
            &mut r,
            &masked_comp(200, 100, vec![m]),
            &RenderRequest::full(),
        );
        let got: Vec<i32> = (120..151).map(|x| i32::from(img.alpha(x, 50))).collect();
        for (i, (g, a)) in got.iter().zip(ae).enumerate() {
            assert!(
                (g - a).abs() <= 10,
                "linear={linear} x={}: {got:?} vs AE {ae:?}",
                120 + i
            );
        }
    }
}

/// Layer > Mask > Motion Blur (AE-CMP-046) against AE 26.2.1 (row 50 of a
/// 40 px mask moving 20 px per frame, 180° shutter, phase −90°): Same As
/// Layer blurs with the layer's switch, On without it, Off never; the ramp
/// spans the 10 px the mask travels while the shutter is open.
#[test]
fn mask_motion_blur_matches_ae() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    // Left edge, x 75..85; AE: same for Same As Layer (switch on) and On (off).
    const AE_BLURRED: [i32; 11] = [22, 46, 72, 98, 122, 149, 173, 199, 225, 249, 255];
    for (mode, layer_switch, blurred) in [
        ("same_as_layer", true, true),
        ("on", false, true),
        ("off", true, false),
        ("same_as_layer", false, false),
    ] {
        let mut b = SceneBuilder::new();
        let fps = FrameRate::from_fps(25.0);
        let comp = b
            .comp("main", 200, 100, fps, Time::from_seconds(2.0))
            .unwrap();
        b.set(&comp, "motion_blur", Value::Bool(true)).unwrap();
        let layer = b
            .solid_layer(&comp, "l", [1.0, 1.0, 1.0, 1.0], [200, 100], [0.0, 0.0])
            .unwrap();
        b.set(&layer, "motion_blur", Value::Bool(layer_switch))
            .unwrap();
        let m = b
            .mask(&layer, "m", rect_path(20.0, 20.0, 60.0, 80.0), "add")
            .unwrap();
        b.set(&m, "motion_blur", Value::Enum(mode.into())).unwrap();
        b.key(
            &m,
            "path",
            Time::ZERO,
            Value::Bezier(rect_path(20.0, 20.0, 60.0, 80.0)),
        )
        .unwrap();
        b.key(
            &m,
            "path",
            Time::from_seconds(1.0),
            Value::Bezier(rect_path(520.0, 20.0, 560.0, 80.0)),
        )
        .unwrap();
        let stage = b.into_stage();
        let mut eval = AnimEvaluator::new(None);
        let rc = eval
            .evaluate(&stage, &comp, Time::from_seconds(0.12))
            .unwrap();
        let img = render(&mut r, &rc, &RenderRequest::default());
        let got: Vec<i32> = (75..86).map(|x| i32::from(img.alpha(x, 50))).collect();
        if blurred {
            for (g, a) in got.iter().zip(AE_BLURRED) {
                assert!(
                    (g - a).abs() <= 16,
                    "{mode} {layer_switch}: {got:?} vs AE {AE_BLURRED:?}"
                );
            }
        } else {
            assert_eq!(
                &got[..5],
                &[0; 5],
                "{mode} {layer_switch}: sharp edge at 80: {got:?}"
            );
            assert_eq!(&got[5..], &[255; 6], "{mode} {layer_switch}: {got:?}");
        }
    }
}

/// A renderer drawing every frame: no frame cache, no layered cache.
fn uncached(gpu: &Arc<GpuContext>) -> Renderer {
    Renderer::with_config(
        gpu.clone(),
        bae_render::RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..Default::default()
        },
    )
}

/// Renders `comp` and reads the working image back bit for bit.
fn texels(r: &mut Renderer, comp: &RenderComp) -> (Vec<[u32; 4]>, bae_render::FrameStats) {
    let frame = r.render_frame(comp, &RenderRequest::default()).unwrap();
    let pixels = bae_render::testing::read_pixels(r.gpu(), &frame.image).unwrap();
    (
        pixels.iter().map(|p| p.map(f32::to_bits)).collect(),
        frame.stats,
    )
}

/// Twelve layers, each with a feathered ellipse mask (every other one also a
/// rectangle in another mode), moved by `offset`.
fn masked_layers(offset: [f64; 2]) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 260, 200);
    comp.layers = (0..12)
        .map(|i| {
            let x = f64::from(i % 4) * 60.0 + offset[0];
            let y = f64::from(i / 4) * 60.0 + offset[1];
            let mut l = solid(&format!("l{i}"), [60, 60], [x, y]);
            let mut a = mask(MaskMode::Add, ellipse_path(5.0, 8.0, 55.0, 52.0));
            a.feather = [f64::from(i) as f32 * 3.0 + 2.0, 6.0];
            a.expansion = if i % 3 == 2 { -4.0 } else { 0.0 };
            l.masks.push(a);
            if i % 2 == 0 {
                let mut b = mask(MODES[i as usize % 6], rect_path(20.0, 20.0, 40.0, 40.0));
                b.opacity = 0.7;
                l.masks.push(b);
            }
            l
        })
        .collect();
    comp
}

/// Mask rasters live in layer space: when layers only move, the next frame
/// draws none of them again, and every frame is the same bit for bit as one
/// drawn from scratch.
#[test]
fn moving_masked_layers_reuse_their_rasters_bit_for_bit() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    let rasters = 18;
    let (first, stats) = texels(&mut r, &masked_layers([0.0, 0.0]));
    assert_eq!((stats.masks_drawn, stats.masks_reused), (rasters, 0));
    for offset in [[3.5, 1.25], [-7.0, 4.75], [0.0, 0.0]] {
        let comp = masked_layers(offset);
        let (moved, stats) = texels(&mut r, &comp);
        assert_eq!(
            (stats.masks_drawn, stats.masks_reused),
            (0, rasters),
            "{offset:?}"
        );
        let (scratch, stats) = texels(&mut uncached(&gpu), &comp);
        assert_eq!(stats.masks_drawn, rasters);
        assert!(moved == scratch, "{offset:?}: differs from a fresh render");
    }
    let (again, _) = texels(&mut r, &masked_layers([0.0, 0.0]));
    assert!(again == first, "the first frame again");
}

/// A mask whose path, feather or expansion changed is drawn again, alone;
/// inversion and opacity apply where the raster is read, so they reuse it.
/// Every frame matches one drawn from scratch.
#[test]
fn changed_mask_inputs_draw_the_raster_again() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    let rasters = 18;
    texels(&mut r, &masked_layers([0.0, 0.0]));
    type Change = fn(&mut RenderMask);
    let changes: [(&str, Change, Option<usize>); 5] = [
        // Another shape in the same bounds: the layout stays, one is drawn.
        (
            "path",
            |m| m.shape = rect_path(5.0, 8.0, 55.0, 52.0),
            Some(1),
        ),
        // A larger region moves the others in the atlas: they are copied.
        ("feather", |m| m.feather[1] += 0.5, Some(1)),
        ("expansion", |m| m.expansion = 2.0, Some(1)),
        ("inverted", |m| m.inverted = true, Some(0)),
        ("opacity", |m| m.opacity = 0.5, Some(0)),
    ];
    for (what, change, drawn) in changes {
        let mut comp = masked_layers([0.0, 0.0]);
        change(&mut comp.layers[5].masks[0]);
        let (changed, stats) = texels(&mut r, &comp);
        match drawn {
            Some(n) => assert_eq!(
                (stats.masks_drawn, stats.masks_reused),
                (n, rasters - n),
                "{what}"
            ),
            None => assert!(stats.masks_drawn >= 1, "{what}: {stats:?}"),
        }
        let (scratch, _) = texels(&mut uncached(&gpu), &comp);
        assert!(changed == scratch, "{what}: differs from a fresh render");
        // Back to the original: only what changed is drawn again.
        let (_, stats) = texels(&mut r, &masked_layers([0.0, 0.0]));
        if let Some(n) = drawn {
            assert_eq!(stats.masks_drawn, n, "{what} undone");
        }
    }
}

/// A mask path animating every frame keeps only the latest frame's rasters:
/// the textures do not grow from frame to frame, whether the path changes
/// within its bounds (the others are reused in place) or moves (the layout
/// changes and they are copied).
#[test]
fn animated_masks_keep_one_frame() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    let frame = |i: u32| {
        let mut comp = masked_layers([0.0, 0.0]);
        let m = &mut comp.layers[0].masks[0];
        let t = f64::from(i);
        if i <= 6 {
            // Flatter within the same bounds.
            let k = 1.0 - 0.04 * t;
            m.shape
                .in_tangents
                .iter_mut()
                .chain(&mut m.shape.out_tangents)
                .for_each(|v| {
                    *v = [v[0] * k, v[1] * k];
                });
        } else {
            m.shape = ellipse_path(5.0 + 0.37 * t, 8.0, 50.0 + 0.37 * t, 52.0);
        }
        comp
    };
    texels(&mut r, &frame(0));
    let mut used = r.pool_stats().bytes;
    for i in 1..12 {
        let (_, stats) = texels(&mut r, &frame(i));
        assert_eq!(stats.masks_drawn, 1, "frame {i}: {stats:?}");
        // The first frame copying to new pages holds the old ones too while
        // it copies; from then on they take turns.
        if i == 7 {
            used = r.pool_stats().bytes;
        }
        assert!(
            r.pool_stats().bytes <= used,
            "frame {i}: {} > {used}",
            r.pool_stats().bytes
        );
    }
}

/// While every mask changes every frame, nothing can be reused: after a few
/// such frames the pages are no longer kept. Once masks repeat they are kept
/// again, and the frame after reuses them.
#[test]
fn mask_pages_are_kept_only_while_they_are_reused() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    let frame = |offset: [f64; 2], feather: f32| {
        let mut comp = masked_layers(offset);
        for m in comp.layers.iter_mut().flat_map(|l| &mut l.masks) {
            m.feather[1] += feather;
        }
        comp
    };
    let (_, stats) = texels(&mut r, &frame([0.0, 0.0], 0.0));
    assert!(stats.mask_bytes_kept > 0);
    let mut kept = Vec::new();
    for i in 1..=5 {
        let (_, stats) = texels(&mut r, &frame([0.0, 0.0], i as f32 * 0.25));
        assert_eq!(stats.masks_reused, 0, "frame {i}");
        kept.push(stats.mask_bytes_kept);
    }
    assert!(kept[0] > 0 && kept[1] > 0, "{kept:?}");
    assert!(kept[2..].iter().all(|b| *b == 0), "{kept:?}");
    // The same masks again: kept, then reused by the next frame.
    let (_, stats) = texels(&mut r, &frame([0.0, 0.0], 1.25));
    assert_eq!(stats.masks_reused, 0);
    assert!(stats.mask_bytes_kept > 0, "{stats:?}");
    let (_, stats) = texels(&mut r, &frame([2.0, 1.0], 1.25));
    assert_eq!((stats.masks_drawn, stats.masks_reused), (0, 18));
}

/// Export renders frames one after another (continuous): every frame of a
/// sequence with moving layers and changing masks is the same bit for bit as
/// one rendered by a fresh renderer.
#[test]
fn exported_frames_with_kept_masks_match_fresh_renders() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    r.set_continuous(true);
    for i in 0..8 {
        let t = f64::from(i);
        let mut comp = masked_layers([t * 3.25, -t * 1.5]);
        // Every third frame one mask changes shape, every fourth one grows.
        if i % 3 == 1 {
            comp.layers[4].masks[0].shape = rect_path(5.0, 8.0, 55.0, 52.0);
        }
        if i % 4 == 2 {
            comp.layers[7].masks[0].feather[0] += 4.0;
        }
        let (frame, stats) = texels(&mut r, &comp);
        if i > 0 {
            assert!(stats.masks_reused >= 16, "frame {i}: {stats:?}");
        }
        let (scratch, _) = texels(&mut uncached(&gpu), &comp);
        assert!(frame == scratch, "frame {i} differs from a fresh render");
    }
    r.set_continuous(false);
}

/// A layer moving across the view's edge, one pixel a frame: its mask is
/// drawn only where it shows, in a window snapped to 128 texels of the whole
/// raster, so it is drawn again only in the frame the window crosses a grid
/// line. Every frame matches a fresh render.
#[test]
fn a_layer_crossing_the_view_edge_redraws_its_mask_only_at_grid_lines() {
    let Some(gpu) = gpu() else { return };
    let mut r = uncached(&gpu);
    let comp_at = |x: f64| {
        let mut comp = RenderComp::new(p("/comps/main"), 200, 100);
        let mut l = solid("l", [400, 80], [x, 10.0]);
        let mut m = mask(MaskMode::Add, ellipse_path(0.0, 0.0, 400.0, 80.0));
        m.feather = [12.0, 12.0];
        l.masks.push(m);
        comp.layers.push(l);
        comp
    };
    let mut drawn = Vec::new();
    // The view cuts the layer at layer x 133 to 164 (and 333 to 364).
    for i in 0..32 {
        let x = -133.0 - f64::from(i);
        let comp = comp_at(x);
        let (frame, stats) = texels(&mut r, &comp);
        drawn.push(stats.masks_drawn);
        let (scratch, _) = texels(&mut uncached(&gpu), &comp);
        assert!(frame == scratch, "x = {x}: differs from a fresh render");
    }
    assert_eq!(drawn[0], 1);
    assert_eq!(drawn.iter().sum::<usize>(), 2, "{drawn:?}");
}

/// A white 300 × 200 solid with an ellipse mask (`feather`), placed by
/// `transform` (layer pixels → comp pixels), in a `w` × `h` comp.
fn masked_solid(w: u32, h: u32, transform: DAffine2, feather: f32) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), w, h);
    let mut l = RenderLayer::new(
        p("/comps/main/layers/l"),
        LayerContent::Solid {
            color: [1.0, 1.0, 1.0, 1.0],
            width: 300,
            height: 200,
        },
    );
    l.transform = transform;
    let mut m = mask(MaskMode::Add, ellipse_path(10.0, 10.0, 290.0, 190.0));
    m.feather = [feather; 2];
    l.masks.push(m);
    comp.layers.push(l);
    comp
}

/// Pixels of `a` (`aw` wide) at `x, y` that differ from those of `b` (`bw`
/// wide) at `x + dx, y + dy`, over `w` × `h`.
#[allow(clippy::too_many_arguments)]
fn differing(
    a: &[[u32; 4]],
    aw: u32,
    b: &[[u32; 4]],
    bw: u32,
    [dx, dy]: [u32; 2],
    w: u32,
    h: u32,
) -> usize {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| a[(y * aw + x) as usize] != b[((y + dy) * bw + x + dx) as usize])
        .count()
}

/// A layer the view cuts off shows exactly the mask texels it shows whole:
/// what shows of it is the same bit for bit as in a view that shows all of
/// it. Cut by the comp's right and bottom edges (the whole view is a larger
/// comp): hard and feathered masks at 100 %, scaled down (two layer pixels
/// per mask texel), scaled up and turned. Cut by the left and top edges
/// (the layer moved by whole pixels into a larger comp; at 100 % and 50 %
/// with offsets exact in binary, so the layer's own texel coordinates are the
/// same in both): hard and feathered.
#[test]
fn a_layer_cut_off_by_the_view_shows_the_mask_it_shows_whole() {
    let Some(gpu) = gpu() else { return };
    let render = |comp: &RenderComp| texels(&mut uncached(&gpu), comp).0;
    let cases: [(&str, f64, f64); 4] = [
        ("100 %", 1.0, 0.0),
        ("37 %", 0.37, 0.0),
        ("160 %", 1.6, 0.0),
        ("80 %, turned 17°", 0.8, 17.0),
    ];
    for feather in [0.0f32, 12.0] {
        for (what, scale, degrees) in cases {
            // Centred near (240, 160): a 240 × 160 comp shows its top left.
            let t = DAffine2::from_translation(DVec2::new(240.3, 160.6))
                * DAffine2::from_angle(degrees.to_radians())
                * DAffine2::from_scale(DVec2::splat(scale))
                * DAffine2::from_translation(DVec2::new(-150.0, -100.0));
            let whole = render(&masked_solid(480, 320, t, feather));
            let cut = render(&masked_solid(240, 160, t, feather));
            assert_eq!(
                differing(&cut, 240, &whole, 480, [0, 0], 240, 160),
                0,
                "{what}, feather {feather}"
            );
        }
        // Cut on the left and top in a 240 × 160 comp; whole 128 and 64
        // pixels further in a 480 × 320 one.
        for (scale, x, y) in [(1.0, -100.25, -60.75), (0.5, -50.25, -30.75)] {
            let at = |x: f64, y: f64| {
                DAffine2::from_translation(DVec2::new(x, y))
                    * DAffine2::from_scale(DVec2::splat(scale))
            };
            let cut = render(&masked_solid(240, 160, at(x, y), feather));
            let whole = render(&masked_solid(480, 320, at(x + 128.0, y + 64.0), feather));
            assert_eq!(
                differing(&cut, 240, &whole, 480, [128, 64], 240, 160),
                0,
                "cut on the left and top at {scale}, feather {feather}"
            );
        }
    }
}

/// A pass-through effect; `submits`: it first submits the frame's encoder (as
/// effects do to read their work back mid-frame).
struct PassThrough {
    def: EffectDef,
    submits: bool,
}

impl Effect for PassThrough {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if self.submits {
            let fresh = ctx
                .gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            let done = ctx.replace_encoder(fresh);
            ctx.gpu.queue().submit([done.finish()]);
        }
        Ok(input.clone())
    }
}

/// Masked layers with an effect: the masked layer-space composites are
/// recorded before the effects run. An effect submitting the frame's encoder
/// mid-frame sees them drawn exactly as one that does not (their records are
/// uploaded before any effect runs).
#[test]
fn an_effect_submitting_mid_frame_sees_what_was_drawn_before_it() {
    let Some(gpu) = gpu() else { return };
    let frame = |submits: bool| {
        let mut r = uncached(&gpu);
        r.effects_mut().register(Arc::new(PassThrough {
            def: EffectDef {
                match_name: "test.pass".into(),
                name: "Pass".into(),
                category: String::new(),
                plugin: None,
                params: Vec::new(),
                thread_safe: true,
                gpu: true,
            },
            submits,
        }));
        let mut comp = masked_layers([0.0, 0.0]);
        for (i, l) in comp.layers.iter_mut().enumerate() {
            l.effects.push(RenderEffect {
                path: p(&format!("/comps/main/layers/l{i}/effects/fx")),
                effect: "test.pass".into(),
                enabled: true,
                params: Vec::new(),
            });
        }
        texels(&mut r, &comp).0
    };
    let quiet = frame(false);
    assert!(quiet.iter().any(|p| p[3] != 0), "something drawn");
    assert!(
        frame(true) == quiet,
        "an effect submitting mid-frame lost what was drawn before it"
    );
}

/// An effect that paints its region one opaque color (on an opaque layer,
/// what AE's Fill draws).
struct Paint(EffectDef, wgpu::Color);

impl Effect for Paint {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let s = input.pixel_scale;
        let px = |v: i32| (f64::from(v) * s).round() as i32;
        let rect = IRect::new(
            px(output_roi.x0),
            px(output_roi.y0),
            px(output_roi.x1),
            px(output_roi.y1),
        );
        let out = ctx.allocate(rect, s)?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.paint"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.1),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        Ok(out)
    }
}

/// A mask a text layer runs along and one an effect is limited to do not mask
/// their layer (AE), but effects still draw along them (Stroke's Path set to
/// either): they stay in the layer's masks, with mode None. Another mask
/// keeps its mode.
#[test]
fn masks_that_do_not_mask_stay_for_effects_to_draw_along() {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("Main", 200, 100, FrameRate::FPS_30, Time::from_seconds(1.0))
        .unwrap();
    let text = b.layer(&comp, "Title", "text", None).unwrap();
    let along = b
        .mask(&text, "Along", rect_path(-60.0, -30.0, 60.0, 20.0), "add")
        .unwrap();
    b.set(&text, "text:path", Value::PrimRef(along)).unwrap();
    let solid = b
        .solid_layer(&comp, "Red", [1.0, 0.0, 0.0, 1.0], [200, 100], [0.0, 0.0])
        .unwrap();
    let limit = b
        .mask(&solid, "Limit", rect_path(0.0, 0.0, 100.0, 100.0), "add")
        .unwrap();
    b.mask(
        &solid,
        "Cut",
        rect_path(140.0, 40.0, 160.0, 60.0),
        "subtract",
    )
    .unwrap();
    b.prim(&format!("{}/effects", solid.as_str()), "Folder")
        .unwrap();
    let fx = b
        .prim(&format!("{}/effects/fx", solid.as_str()), "Effect")
        .unwrap();
    b.set(&fx, "match_name", Value::String("ADBE Stroke".into()))
        .unwrap();
    b.set(&fx, bae_model::effect::MASK_ATTR, Value::PrimRef(limit))
        .unwrap();
    let stage = b.into_stage();
    let rc = AnimEvaluator::new(None)
        .evaluate(&stage, &comp, Time::ZERO)
        .unwrap();
    let modes = |layer: &PrimPath| -> Vec<(String, MaskMode)> {
        let l = rc.layers.iter().find(|l| l.path == *layer).unwrap();
        l.masks
            .iter()
            .map(|m| (m.path.name().to_owned(), m.mode))
            .collect()
    };
    assert_eq!(modes(&text), [("Along".to_owned(), MaskMode::None)]);
    assert_eq!(
        modes(&solid),
        [
            ("Limit".to_owned(), MaskMode::None),
            ("Cut".to_owned(), MaskMode::Subtract)
        ]
    );
}

/// An effect limited to a mask of its layer (Compositing Options > Masks,
/// `compositing:mask`): its result inside the mask, the layer as it was
/// before the effect outside, and the mask no longer masks the layer, also
/// with the effect switched off; another mask still does. The three comps of
/// bae-interop-ae's t30 (`build_t30.jsx`: a red solid, a Fill in blue
/// limited to the left half, sharp and feathered 40 px, and a switched-off
/// Exposure), against the frames AE 26.2.1 drew of them (8-bit, straight,
/// at y = 50).
#[test]
fn an_effect_limited_to_a_mask_works_inside_it_and_the_mask_does_not_cut_the_layer() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    r.effects_mut().register(Arc::new(Paint(
        EffectDef {
            match_name: "test.blue".into(),
            name: "Blue".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        },
        wgpu::Color::BLUE,
    )));
    let rate = FrameRate::FPS_30;
    let mut b = SceneBuilder::new();
    let mut comps = Vec::new();
    for (name, feather) in [("Limited", 0.0), ("Feathered", 40.0), ("Disabled", 40.0)] {
        let comp = b
            .comp(name, 200, 100, rate, Time::from_seconds(1.0))
            .unwrap();
        let layer = b
            .solid_layer(
                &comp,
                &format!("Red{name}"),
                [1.0, 0.0, 0.0, 1.0],
                [200, 100],
                [0.0, 0.0],
            )
            .unwrap();
        let limit = b
            .mask(&layer, "Limit", rect_path(0.0, 0.0, 100.0, 100.0), "add")
            .unwrap();
        b.set(&limit, "feather", Value::Vec2([feather, feather]))
            .unwrap();
        let disabled = name == "Disabled";
        if !disabled {
            b.mask(
                &layer,
                "Cut",
                rect_path(140.0, 40.0, 160.0, 60.0),
                "subtract",
            )
            .unwrap();
        }
        b.prim(&format!("{}/effects", layer.as_str()), "Folder")
            .unwrap();
        let fx = b
            .prim(&format!("{}/effects/fx", layer.as_str()), "Effect")
            .unwrap();
        let effect = if disabled {
            "ADBE Exposure2"
        } else {
            "test.blue"
        };
        b.set(&fx, "match_name", Value::String(effect.into()))
            .unwrap();
        b.set(&fx, "enabled", Value::Bool(!disabled)).unwrap();
        b.set(&fx, bae_model::effect::MASK_ATTR, Value::PrimRef(limit))
            .unwrap();
        comps.push((comp, name));
    }
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    // AE's pixels (x, RGBA) and how far BAE may be (8-bit steps): the
    // feather's falloff is BAE's Gaussian (`feather_is_a_gaussian…`).
    type Expected<'a> = (&'a [(u32, [u8; 4])], i32);
    let ae: [Expected<'_>; 3] = [
        (
            &[
                (10, [0, 0, 255, 255]),
                (99, [0, 0, 255, 255]),
                (100, [255, 0, 0, 255]),
                (120, [255, 0, 0, 255]),
                (150, [0, 0, 0, 0]),
                (190, [255, 0, 0, 255]),
            ],
            1,
        ),
        (
            &[
                (10, [66, 0, 189, 255]),
                (50, [0, 0, 255, 255]),
                (80, [28, 0, 227, 255]),
                (90, [72, 0, 183, 255]),
                (100, [132, 0, 123, 255]),
                (110, [191, 0, 64, 255]),
                (120, [232, 0, 23, 255]),
                (130, [250, 0, 5, 255]),
                (150, [0, 0, 0, 0]),
                (190, [255, 0, 0, 255]),
            ],
            4,
        ),
        (
            &[
                (10, [255, 0, 0, 255]),
                (100, [255, 0, 0, 255]),
                (150, [255, 0, 0, 255]),
                (190, [255, 0, 0, 255]),
            ],
            1,
        ),
    ];
    for ((comp, name), (expected, tolerance)) in comps.iter().zip(ae) {
        let rc = eval.evaluate(&stage, comp, Time::ZERO).unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        assert!(frame.warnings.is_empty(), "{name}: {:?}", frame.warnings);
        let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        for &(x, want) in expected {
            let i = ((50 * img.width + x) * 4) as usize;
            let got = &img.data[i..i + 4];
            // A transparent pixel's color means nothing.
            let channels = if want[3] == 0 { 3..4 } else { 0..4 };
            let off = channels
                .map(|c| (i32::from(got[c]) - i32::from(want[c])).abs())
                .max()
                .unwrap();
            assert!(off <= tolerance, "{name} x={x}: BAE {got:?}, AE {want:?}");
        }
    }
}
