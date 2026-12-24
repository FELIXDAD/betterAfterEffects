//! Separable minimum/maximum filters for Minimax and Simple Choker.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::EffectDef;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::catalog::DefBuilder;
use crate::gpu::{self, Resource, UniformWriter};
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect};
use crate::{Builtin, rust_builtin};

use super::image_grid;

const LABEL: &str = "bae.effects.morphology";
const SOURCE: &str = bae_gpu::wgsl!("../shaders/morphology.wgsl");
const UNIFORM_SIZE: u32 = 160;

struct Morphology {
    def: EffectDef,
    choker: bool,
}

pub(crate) fn minimax() -> Builtin {
    let (def, zh) = DefBuilder::new("ADBE Minimax", "Minimax", "Channel")
        .popup(
            1,
            "Operation",
            "操作",
            2,
            &[
                "Minimum",
                "Maximum",
                "Minimum Then Maximum",
                "Maximum Then Minimum",
            ],
        )
        .slider(
            2,
            "Radius",
            "半径",
            0.0,
            [0.0, 32_000.0],
            [0.0, 100.0],
            1,
            "pixels",
        )
        .popup(
            3,
            "Channel",
            "通道",
            1,
            &["Color", "Alpha and Color", "Red", "Green", "Blue", "Alpha"],
        )
        .popup(
            4,
            "Direction",
            "方向",
            1,
            &["Horizontal & Vertical", "Just Horizontal", "Just Vertical"],
        )
        .checkbox(5, "Don't Shrink Edges", "不要收缩边缘", false)
        .build();
    rust_builtin(
        (Arc::new(Morphology { def, choker: false }), zh),
        "minimax",
        "最小/最大",
        &["minimum", "maximum", "erode", "dilate", "最小", "最大"],
    )
}

pub(crate) fn simple_choker() -> Builtin {
    let (def, zh) = DefBuilder::new("ADBE Simple Choker", "Simple Choker", "Matte")
        .popup(1, "View", "视图", 1, &["Final Output", "Matte"])
        .slider(
            2,
            "Choke Matte",
            "阻塞遮罩",
            0.0,
            [-100.0, 100.0],
            [-10.0, 10.0],
            2,
            "pixels",
        )
        .build();
    rust_builtin(
        (Arc::new(Morphology { def, choker: true }), zh),
        "simple-choker",
        "简单阻塞工具",
        &["choke", "spread", "matte", "遮罩", "阻塞"],
    )
}

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    image_grid::kernel(rt, format, LABEL, SOURCE, UNIFORM_SIZE)?;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Step {
    x: i32,
    y: i32,
    minimum: bool,
}

impl Step {
    fn read(self, roi: IRect) -> IRect {
        IRect::new(
            roi.x0.saturating_sub(self.x),
            roi.y0.saturating_sub(self.y),
            roi.x1.saturating_add(self.x),
            roi.y1.saturating_add(self.y),
        )
    }
}

// Taking extrema at -step, 0 and +step extends a radius-r contiguous
// window to radius r + step whenever step <= 2r + 1. Each pass can triple
// the covered width, with no loop over the user-controlled radius on GPU.
fn axis(steps: &mut Vec<Step>, want: i32, horizontal: bool, minimum: bool) {
    let mut reach = 0;
    while reach < want {
        let step = (reach * 2 + 1).min(want - reach);
        reach += step;
        steps.push(Step {
            x: if horizontal { step } else { 0 },
            y: if horizontal { 0 } else { step },
            minimum,
        });
    }
}

/// A minimum or a maximum over a window that reaches so far to each side.
#[derive(Clone, Copy, Debug)]
struct Extreme {
    x: i32,
    y: i32,
    minimum: bool,
}

enum Work {
    Extrema(Vec<Extreme>),
    /// Simple Choker's, which reaches so far.
    Blur(i32),
}

impl Work {
    /// `most`: how far it is worth to reach across and down.
    fn steps(&self, most: [i32; 2]) -> Vec<Step> {
        let mut steps = Vec::new();
        match self {
            Self::Extrema(all) => {
                for (i, e) in all.iter().enumerate() {
                    // Across and down, then down and across: the two in the middle write to
                    // images of one place, a third less memory for a large radius. (The
                    // order of one extreme's axes makes no difference to it.)
                    for across in [i % 2 == 0, i % 2 != 0] {
                        let reach = if across {
                            e.x.min(most[0])
                        } else {
                            e.y.min(most[1])
                        };
                        axis(&mut steps, reach, across, e.minimum);
                    }
                }
            }
            Self::Blur(0) => {}
            Self::Blur(r) => steps.extend([(*r, 0), (0, *r)].map(|(x, y)| Step {
                x,
                y,
                minimum: false,
            })),
        }
        steps
    }

    /// How far it is worth to reach for `roi` of a picture that is `domain`: from there on a
    /// window has the same in it however large it gets.
    ///
    /// One that reaches as far as both are wide has all of the picture in it, and what is
    /// beyond, on either side. Of a maximum and then a minimum half of that is enough: the
    /// maximum grows, and with each of its windows ending in the picture on one side at most
    /// there is one for each place to end at. (Not the other way round: a minimum does not
    /// grow, and with repeated edges its windows end in the picture sooner than that.)
    fn worth(&self, roi: IRect, domain: IRect) -> [i32; 2] {
        let size = roi.union(&domain).size().map(|n| n as i32);
        match self {
            Self::Extrema(all) => match all[..] {
                [first, second] if !first.minimum && second.minimum => size.map(|n| n / 2 + 1),
                _ => size,
            },
            Self::Blur(_) => [i32::MAX; 2],
        }
    }
}

/// What the steps read and write, and the images between them.
struct Plan {
    steps: Vec<Step>,
    /// Where there is something for each step to read.
    domains: Vec<IRect>,
    /// What each step reads, and after the last what is asked for.
    rects: Vec<IRect>,
    /// How many steps in a row write to images of one place, and that place. (Not the last
    /// step, which writes the result.)
    images: Vec<(usize, IRect)>,
}

impl Plan {
    fn new(steps: Vec<Step>, roi: IRect, domain: IRect) -> Self {
        // What each step has to read: a maximum or a blur reaches past what it
        // was given, for the steps after it too.
        let mut domains = vec![domain; steps.len()];
        for (i, step) in steps[..steps.len() - 1].iter().enumerate() {
            domains[i + 1] = if step.minimum {
                domains[i]
            } else {
                step.read(domains[i])
            };
        }
        let mut rects = vec![roi; steps.len() + 1];
        for (i, &step) in steps.iter().enumerate().rev() {
            rects[i] = step.read(rects[i + 1]).intersect(&domains[i]);
        }
        let between = steps.len() - 1;
        let all = rects[1..].iter().fold(roi, |all, r| all.union(r));
        let mut images = Vec::new();
        if between > 0 && all.area() <= 2 * roi.area().max(domain.area()) {
            images.push((between, all));
        } else {
            // Steps across need little of the height and those down little of the width:
            // one place for all would be as wide and as high as they reach.
            let mut i = 0;
            while i < between {
                let across = steps[i].x > 0;
                let same = steps[i..between].iter().take_while(|s| (s.x > 0) == across);
                let n = same.count();
                let place = rects[i + 1..=i + n].iter();
                let place = place.fold(IRect::EMPTY, |all, r| all.union(r));
                // (Nothing of the picture gets here: any place will do.)
                let any = IRect::new(roi.x0, roi.y0, roi.x0 + 1, roi.y0 + 1);
                images.push((n, if place.is_empty() { any } else { place }));
                i += n;
            }
        }
        Self {
            steps,
            domains,
            rects,
            images,
        }
    }
}

struct Setup {
    work: Work,
    mask: u32,
    repeat: bool,
    view_matte: bool,
    sigma: f32,
    gain: f32,
    bias: f32,
}

/// Simple Choker's blur σ (layer pixels), remap gain, threshold and the
/// spread threshold's offset at Choke Matte values (AE 26.2: hard edge, alpha
/// ramp and soft-disc renders at 16 bpc; the blur fits a Gaussian within 0.3
/// of 255). Linear in between; the last segment extends to 100.
const CHOKER: [[f64; 5]; 15] = [
    [0.0, 0.0, 1.0, 0.5, 0.0],
    [0.25, 0.512, 1.0, 0.5, 0.0],
    [0.5, 0.684, 1.138, 0.5601, 0.0013],
    [1.0, 0.891, 1.992, 0.7481, 0.0018],
    [1.5, 1.007, 2.656, 0.8108, 0.0019],
    [2.0, 1.067, 3.188, 0.8422, 0.0019],
    [3.0, 1.412, 3.985, 0.8736, 0.0035],
    [4.5, 1.786, 5.930, 0.8717, 0.0055],
    [5.0, 1.925, 6.538, 0.8718, 0.0055],
    [7.0, 2.728, 9.445, 0.8718, 0.0055],
    [10.0, 3.392, 13.418, 0.8718, 0.0055],
    [15.0, 4.732, 19.610, 0.8718, 0.0055],
    [20.0, 6.053, 28.159, 0.8718, 0.0055],
    [30.0, 8.611, 41.1, 0.8718, 0.0055],
    [50.0, 14.46, 69.0, 0.8718, 0.0055],
];

/// [σ, gain, threshold, spread offset] at Choke Matte `amount` (0..100).
fn choker_curve(amount: f64) -> [f64; 4] {
    let i = CHOKER
        .iter()
        .rposition(|r| r[0] <= amount)
        .unwrap_or(0)
        .min(CHOKER.len() - 2);
    let (a, b) = (CHOKER[i], CHOKER[i + 1]);
    let t = (amount - a[0]) / (b[0] - a[0]);
    std::array::from_fn(|k| a[k + 1] + (b[k + 1] - a[k + 1]) * t)
}

impl Morphology {
    fn radius(&self, params: &EffectParams<'_>) -> i32 {
        let value = Params::new(&self.def, params).f(2);
        if self.choker {
            (3.5 * Self::choker_sigma(value, params.scale)).ceil() as i32
        } else {
            (value.clamp(0.0, 32_000.0) * params.scale)
                .round()
                .clamp(0.0, 32_000.0) as i32
        }
    }

    fn choker_sigma(value: f64, scale: f64) -> f64 {
        choker_curve(value.abs().min(100.0))[0] * scale
    }

    fn setup(&self, params: &EffectParams<'_>) -> Setup {
        let p = Params::new(&self.def, params);
        let r = self.radius(params);
        if self.choker {
            // A Gaussian on alpha, then a clipped linear remap around a
            // threshold (spreading mirrors it); see `choker_curve`.
            let choke = p.f(2).clamp(-100.0, 100.0);
            let [_, gain, threshold, spread_offset] = choker_curve(choke.abs());
            let threshold = if choke >= 0.0 {
                threshold
            } else {
                1.0 - threshold - spread_offset
            };
            let (gain, bias) = (gain, 0.5 - gain * threshold);
            return Setup {
                work: Work::Blur(r),
                mask: 8,
                repeat: false,
                view_matte: p.popup(1) == 2,
                sigma: Self::choker_sigma(choke, params.scale) as f32,
                gain: gain as f32,
                bias: bias as f32,
            };
        }
        let operations: &[bool] = match p.popup(1) {
            1 => &[true],
            3 => &[true, false],
            4 => &[false, true],
            _ => &[false],
        };
        let direction = p.popup(4);
        let extrema = operations.iter().map(|&minimum| Extreme {
            x: if direction == 3 { 0 } else { r },
            y: if direction == 2 { 0 } else { r },
            minimum,
        });
        let mask = match p.popup(3) {
            2 => 15,
            3 => 1,
            4 => 2,
            5 => 4,
            6 => 8,
            _ => 7,
        };
        Setup {
            work: Work::Extrema(extrema.collect()),
            mask,
            repeat: p.b(5),
            view_matte: false,
            sigma: 0.0,
            gain: 1.0,
            bias: 0.0,
        }
    }
}

impl Effect for Morphology {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        let p = Params::new(&self.def, params);
        if self.choker && p.popup(1) == 2 {
            return input.union(&image_grid::layer_rect(params));
        }
        // Maximum lets the alpha grow, past the layer's edges too, black where
        // only the alpha is asked for; the two that go back end where they
        // began (AE 26.2.1).
        let grows = if self.choker {
            p.f(2) < 0.0
        } else {
            matches!(p.popup(3), 2 | 6) && p.popup(1) == 2
        };
        if !grows {
            return input;
        }
        let r = self.radius(params);
        let reach = |on: bool| if on { r } else { 0 };
        Step {
            x: reach(self.choker || p.popup(4) != 3),
            y: reach(self.choker || p.popup(4) != 2),
            minimum: false,
        }
        .read(input)
    }

    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        let work = self.setup(params).work;
        work.steps([i32::MAX; 2])
            .iter()
            .rev()
            .fold(roi, |r, &s| s.read(r))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, roi)
    }
}

impl TargetEffect for Morphology {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.setup(params)
            .encode(target, params, input, roi, self.choker)
    }
}

pub(crate) enum Extremum {
    Min(i32),
    Max(i32),
}
impl Extremum {
    pub(crate) fn radius(&self) -> i32 {
        match *self {
            Self::Min(r) | Self::Max(r) => r,
        }
    }
}

/// Apply separable extrema to the alpha channel on the render grid.
pub(crate) fn filter_alpha(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
    roi: IRect,
    operations: &[Extremum],
) -> Result<GpuImage, RenderError> {
    let extrema = operations.iter().map(|op| Extreme {
        x: op.radius(),
        y: op.radius(),
        minimum: matches!(op, Extremum::Min(_)),
    });
    Setup {
        work: Work::Extrema(extrema.collect()),
        mask: 8,
        repeat: true,
        view_matte: false,
        sigma: 0.,
        gain: 1.,
        bias: 0.,
    }
    .encode(target, params, input, roi, false)
}
impl Setup {
    fn encode(
        self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
        choker: bool,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let grid = image_grid::grid_scale(params, input);
        let domain =
            image_grid::layer_rect(params).union(&image_grid::pixel_rect(input.rect, 1.0 / grid));
        let mut steps = self.work.steps(self.work.worth(roi, domain));
        if steps.is_empty() {
            if !self.view_matte {
                return Ok(input.clone());
            }
            steps.push(Step {
                x: 0,
                y: 0,
                minimum: false,
            });
        }
        self.draw(target, params, input, choker, Plan::new(steps, roi, domain))
    }

    fn draw(
        self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        choker: bool,
        plan: Plan,
    ) -> Result<GpuImage, RenderError> {
        let Self {
            mask,
            repeat,
            view_matte,
            sigma,
            gain,
            bias,
            ..
        } = self;
        let Plan {
            steps,
            domains,
            rects,
            images,
        } = plan;
        let grid = image_grid::grid_scale(params, input);
        let roi = rects[steps.len()];
        let output = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let rt = gpu::runtime(target.gpu());
        let kernel = image_grid::kernel(&rt, target.format(), LABEL, SOURCE, UNIFORM_SIZE)?;
        let mut images = images.into_iter();
        // The images the next steps write to by turns, for how many steps, and their place.
        let (mut writes, mut left, mut place) = (Vec::new(), 0, roi);
        let mut before: Option<GpuImage> = None;
        for (i, step) in steps.iter().enumerate() {
            let first = i == 0;
            let last = i == steps.len() - 1;
            if last {
                (writes, place) = (vec![output.clone()], roi);
            } else if left == 0 {
                (left, place) = images.next().expect("one for every step but the last");
                let rect = image_grid::pixel_rect(place, grid);
                writes = (0..left.min(2))
                    .map(|_| target.allocate(rect, grid))
                    .collect::<Result<_, _>>()?;
            }
            left = left.saturating_sub(1);
            // (The one the step before did not write to.)
            writes.rotate_left(1);
            let dst = writes[0].clone();
            let src = before.as_ref().unwrap_or(input);
            let mut w = UniformWriter::with_size(UNIFORM_SIZE as usize);
            image_grid::image_coords(&mut w, 0, src, grid);
            image_grid::image_coords(&mut w, 32, input, grid);
            w.i32s(64, &image_grid::rect4(rects[i]))
                .i32s(80, &image_grid::rect4(rects[i + 1]))
                .i32s(96, &image_grid::rect4(domains[i]))
                .i32s(112, &[step.x, step.y, place.x0, place.y0])
                .f32(128, sigma)
                .u32(132, mask)
                .u32(
                    136,
                    u32::from(step.minimum)
                        | (u32::from(first) << 1)
                        | (u32::from(last) << 2)
                        | (u32::from(repeat) << 3)
                        | (u32::from(choker) << 4)
                        | (u32::from(view_matte) << 5)
                        | ((params.store() as u32) << 6),
                )
                .f32(144, gain)
                .f32(148, bias);
            let offset = gpu::push_uniform(&rt, &w);
            let group = rt.bind_group(
                &kernel,
                &[
                    Resource::Uniform,
                    Resource::View(&src.view),
                    Resource::View(&input.view),
                    Resource::View(&dst.view),
                ],
            );
            let pass = target.compute_pass();
            gpu::dispatch(pass, &kernel, &group, &[offset], rects[i + 1].size());
            before = Some(dst);
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_cover_every_integer_in_the_radius() {
        for r in [0, 1, 2, 3, 7, 20, 100, 32_000] {
            let mut plan = Vec::new();
            axis(&mut plan, r, true, false);
            let mut reach = 0;
            for step in plan {
                assert!((1..=2 * reach + 1).contains(&step.x));
                reach += step.x;
            }
            assert_eq!(reach, r);
        }
    }

    /// What there is between the steps does not grow with the radius: a few times what is
    /// asked for and what is there, also where one of them lies beside the other.
    #[test]
    fn huge_radii_take_no_more_room_than_the_picture() {
        let domain = IRect::from_size(1920, 1080);
        let away = IRect::new(2500, 300, 3100, 1300);
        for operations in [&[true][..], &[false], &[true, false], &[false, true]] {
            for roi in [domain, away, IRect::new(700, 400, 760, 440)] {
                for r in [1, 30, 500, 2_000, 9_000, 32_000] {
                    let all = operations.iter().map(|&minimum| Extreme {
                        x: r,
                        y: r,
                        minimum,
                    });
                    let work = Work::Extrema(all.collect());
                    let steps = work.steps(work.worth(roi, domain));
                    let plan = Plan::new(steps, roi, domain);
                    let written = plan.images.iter().map(|(n, _)| n).sum::<usize>();
                    assert_eq!(written, plan.steps.len() - 1);
                    let largest = plan.images.iter().map(|(_, r)| r.area()).max();
                    let around = roi.union(&domain).area();
                    let largest = largest.unwrap_or(0);
                    assert!(
                        largest <= 5 * around,
                        "{operations:?} {roi:?} {r}: {largest} of {around}"
                    );
                    // Each step writes within its image.
                    let mut step = 0;
                    for &(n, place) in &plan.images {
                        for rect in &plan.rects[step + 1..=step + n] {
                            assert!(place.contains(rect), "{place:?} {rect:?}");
                        }
                        step += n;
                    }
                }
            }
        }
    }

    /// Usual radii go as ever: two images that all steps write to.
    #[test]
    fn a_usual_radius_takes_two_images_in_one_place() {
        let domain = IRect::from_size(1920, 1080);
        for r in [2, 20, 100] {
            let work = Work::Extrema(vec![Extreme {
                x: r,
                y: r,
                minimum: false,
            }]);
            let plan = Plan::new(work.steps(work.worth(domain, domain)), domain, domain);
            assert_eq!(plan.images.len(), 1, "{r}");
        }
    }

    /// To the last bit what it was when every step reached as far as it was told, across and
    /// then down, and all wrote to two images in one place, whatever the radius is to the
    /// size of the picture.
    #[test]
    fn the_picture_is_the_same_however_far_it_is_worth_to_reach() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let Some(minimax) = crate::get("ADBE Minimax") else {
            unreachable!("built in")
        };
        let format = wgpu::TextureFormat::Rgba32Float;
        let [w, h] = [19, 12];
        let domain = IRect::from_size(w, h);
        // Holes, edges that are not transparent, and more than white.
        let pixels = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            let a = [0.0, 0.25, 0.5, 1.0][(x * 7 + y * 5 + x * y) as usize % 4];
            let v = |k: u32| ((x * k + y * 3) % 11) as f32 / 8.0;
            [v(5) * a, v(7) * a, v(2) * a, a]
        });
        let data: Vec<u8> = pixels.flatten().flat_map(f32::to_le_bytes).collect();
        let texture = bae_gpu::transfer::create_texture_with_data(
            &gpu,
            &wgpu::TextureDescriptor {
                label: Some("morphology test"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: crate::IMAGE_USAGE,
                view_formats: &[],
            },
            &data,
        )
        .unwrap();
        let input = GpuImage::from_texture(texture, bae_render::ImageAlpha::Premultiplied);
        let rois = [
            domain,
            IRect::new(4, 3, 9, 8),
            // Past the edges, and beside the picture.
            IRect::new(-9, -5, 30, 20),
            IRect::new(26, 2, 33, 9),
        ];
        let path = bae_model::PrimPath::new("/a/effects/fx").unwrap();
        let mut compared = 0;
        for operation in 1..=4 {
            for repeat in [false, true] {
                for direction in 1..=3 {
                    for radius in [1, 4, 6, 7, 10, 11, 12, 13, 18, 19, 20, 25, 39, 60] {
                        let instance = bae_render::RenderEffect {
                            path: path.clone(),
                            effect: "ADBE Minimax".into(),
                            enabled: true,
                            params: vec![
                                (1, bae_model::Value::Int(operation)),
                                (2, bae_model::Value::Float(f64::from(radius))),
                                (3, bae_model::Value::Int(2)),
                                (4, bae_model::Value::Int(direction)),
                                (5, bae_model::Value::Bool(repeat)),
                            ],
                        };
                        let params = EffectParams {
                            float: true,
                            ..EffectParams::new(&instance)
                        };
                        let setup = || {
                            let def = minimax.def().clone();
                            Morphology { def, choker: false }.setup(&params)
                        };
                        // Not every radius with every part: they all take their turn.
                        let roi = rois[(radius + operation as i32 + direction as i32) as usize % 4];
                        let mut target = crate::Standalone::new(gpu.clone(), format);
                        let new = setup().encode(&mut target, &params, &input, roi, false);
                        let Work::Extrema(all) = setup().work else {
                            unreachable!("Minimax takes extrema")
                        };
                        let mut steps = Vec::new();
                        for e in all {
                            axis(&mut steps, e.x, true, e.minimum);
                            axis(&mut steps, e.y, false, e.minimum);
                        }
                        let before = Plan::new(steps, roi, domain);
                        let all = before.rects[1..].iter().fold(roi, |all, r| all.union(r));
                        let before = Plan {
                            images: vec![(before.steps.len() - 1, all)]
                                .into_iter()
                                .filter(|(n, _)| *n > 0)
                                .collect(),
                            ..before
                        };
                        let old = setup().draw(&mut target, &params, &input, false, before);
                        target.finish().unwrap();
                        let [new, old] = [new, old].map(|image| {
                            let pixels = bae_render::testing::read_pixels(&gpu, &image.unwrap());
                            pixels
                                .unwrap()
                                .iter()
                                .map(|p| p.map(f32::to_bits))
                                .collect::<Vec<_>>()
                        });
                        assert!(
                            new == old,
                            "operation {operation}, repeat {repeat}, direction {direction}, \
                             radius {radius}, {roi:?}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 4 * 2 * 3 * 14);
    }
}
