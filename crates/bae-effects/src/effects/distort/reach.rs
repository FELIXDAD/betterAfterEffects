//! Where the distortions put a picture's pixels, from the maps in `warp.wgsl`
//! that tell where an output pixel reads. The bounds are not tight, only never
//! too small; `tests/ink.rs` tries them with random controls.
use std::f64::consts::{FRAC_2_PI, FRAC_PI_2, SQRT_2};

use bae_render::IRect;
use glam::DVec2;

use super::{Distortion, Kind, layer, point};
use crate::ink::Area;
use crate::params::Params;

impl Distortion {
    /// Where the effect draws a picture that covers only `ink` of the layer;
    /// `None` when that can be anywhere.
    pub(super) fn reach(&self, p: Params<'_>, ink: IRect) -> Option<IRect> {
        let (origin, size) = layer(p, ink);
        let scale = p.p.scale;
        // Interpolation reads it from half a pixel around.
        let ink = Area::of(ink).grown(DVec2::splat(0.5));
        let drawn = match self.kind {
            Kind::TurbulentDisplace => ink.grown(turbulence(p) + 0.25),
            Kind::WaveWarp => {
                let height = p.f(2).abs() * scale * if p.popup(1) == 9 { 0.35 } else { 1. };
                let along = DVec2::from_angle(p.f(4).to_radians()).abs();
                ink.grown(along * height + 0.5)
            }
            Kind::Ripple => ink.grown(DVec2::splat(1.125 * 0.25 * p.f(6).abs() * scale)),
            Kind::Bulge => {
                let radii = DVec2::new(p.f(1), p.f(2)) * scale;
                let height = p.f(4);
                let center = point(p, 3, origin, size) + 0.5;
                // It reads at least `gain` times as far from the centre
                // (within one step of the angular lookup, which is less than
                // this), averaging up to twice Bulge Height pixels.
                let step = 0.0035 * radii.max_element();
                let ink = ink.grown(DVec2::splat(step));
                let read = ink.grown(DVec2::splat(height.max(0.)));
                let gain = 1. - (1. - FRAC_2_PI) * height;
                let lens = Area::around(center, radii);
                let read = if gain > 0. {
                    read.scaled(center, [1., gain.recip()])
                } else {
                    lens
                };
                ink.joined(read, lens)
            }
            Kind::Spherize => {
                let center = point(p, 2, origin, size) + 0.5;
                let sphere = Area::around(center, DVec2::splat(p.f(1) * scale));
                ink.joined(ink.scaled(center, [1., FRAC_PI_2]), sphere)
            }
            Kind::Twirl => {
                let center = point(p, 3, origin, size) + 0.5;
                let angle = p.f(1).to_radians();
                // `radial_distance` falls short by up to 0.3 %.
                let radius = size.length() * p.f(2) * 0.01 * 1.004 + 1.;
                let read = ink.grown(DVec2::splat(angle.abs() * 0.5));
                let disc = Area::around(center, DVec2::splat(radius));
                ink.joined(read.swept(center, angle), disc)
            }
            Kind::Mirror => {
                let center = point(p, 1, origin, size) + 0.5;
                let n = DVec2::from_angle(p.f(2).to_radians());
                ink.union(ink.mapped(|q| q - n * (2. * (q - center).dot(n))))
            }
            // Close to where a pin's perspective vanishes a pixel averages the
            // whole picture.
            Kind::CornerPin
            | Kind::PowerPin
            | Kind::PolarCoordinates
            | Kind::Offset
            | Kind::OpticsCompensation
            | Kind::Transform => return None,
        };
        Some(drawn.pixels())
    }
}

/// The furthest Turbulent Displace moves a pixel along each axis.
fn turbulence(p: Params<'_>) -> DVec2 {
    let complexity = p.f(5);
    let (mut octaves, mut weight) = (0., 1.);
    for i in 0..complexity.ceil() as i32 {
        octaves += weight * (complexity - f64::from(i)).min(1.);
        weight = if i == 0 { 0.93 } else { weight * 0.69 };
    }
    // A lattice value blended half way to the next is normalised by the
    // square root of 2; Bulge and Twist take the difference of two.
    let field = SQRT_2
        * match p.popup(1) {
            9 => DVec2::new(0., 1.09),
            10 => DVec2::new(1.09, 0.),
            11.. => DVec2::splat(1.09),
            2 | 3 => DVec2::splat(2. * 0.98),
            6 | 7 => DVec2::splat(2. * 0.38),
            5 => DVec2::splat(0.9),
            _ => DVec2::splat(0.98),
        };
    field * octaves * (p.f(2) * p.f(3) * p.p.scale * 0.01).abs()
}
