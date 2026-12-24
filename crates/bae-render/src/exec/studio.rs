//! What After Effects 26.2.1 lights models with in a comp without lights: a
//! hidden environment light, fixed in the comp. Fitted to its pictures of
//! spheres of 12 materials from seven sides, then of flat layers turned 28 ways:
//! six soft lights (spherical Gaussians) and light from everywhere. The mean
//! difference is one 8-bit level on matt surfaces, two to four on glossy ones;
//! mirrors show soft lights instead of its picture.
//!
//! What a surface gets of them is worked out once, into a small texture
//! (`t_studio` in `gpu/mesh.wgsl`): a slice for each roughness, by the mirrored
//! direction, and one for a matt surface, by where it faces. A flat layer faces
//! one way and has one roughness: it gets [`matt`] and [`lobes`].

use bae_gpu::wgpu;
use glam::{DVec2, DVec3};
use half::f16;
use std::sync::OnceLock;

/// Where a light is (comp space: right, down, away), how narrow and how strong.
const LIGHTS: [([f64; 3], f64, f64); 6] = [
    ([0.37642, -0.63292, -0.67655], 109.27, 67.335),
    ([0.56323, -0.59951, -0.56865], 87.914, 8.8447),
    ([-0.30597, -0.18505, 0.93388], 43.685, 1.4185),
    ([-0.78204, -0.56799, -0.25652], 82.129, 1.0968),
    ([0.48913, -0.13961, 0.86097], 9.6468, 0.4959),
    ([0.47042, -0.49122, -0.73308], 5.5362, 0.76126),
];

/// Its color, and the light from everywhere. As in the shader (`from_studio`).
pub(crate) const COLOR: [f32; 3] = [1.0505, 1.0, 0.9616];
pub(crate) const EVERYWHERE: f64 = 0.02441;

/// Texels along a side of a slice, slices from smooth to rough. As in the shader.
const SIDE: u32 = 96;
const SMOOTH_TO_ROUGH: u32 = 24;

/// The light a matt surface facing `n` gets (Hill's fit of a Lambertian
/// surface under a spherical Gaussian).
pub(crate) fn matt(n: DVec3) -> f64 {
    let light = |&(at, sharp, strength): &([f64; 3], f64, f64)| {
        let (e1, e2) = ((-sharp).exp(), (-2.0 * sharp).exp());
        let scale = 1.0 + 2.0 * e2 - 1.0 / sharp;
        let bias = (e1 - e2) / sharp - e2;
        let x = (1.0 - scale).sqrt();
        let facing = n.dot(DVec3::from(at));
        let (a, b) = (0.36 * facing, x / (4.0 * 0.36));
        let shade = if a.abs() <= b {
            (a + b) * (a + b) / x
        } else {
            facing.clamp(0.0, 1.0)
        };
        strength * 2.0 * (1.0 - e2) / sharp * (scale * shade + bias)
    };
    LIGHTS.iter().map(light).sum()
}

/// The light around the mirrored direction `r` as a surface of `rough`
/// spreads it: both lobes' product, much as sharp as the softer one.
fn mirrored(r: DVec3, rough: f64) -> f64 {
    let light =
        |(at, sharp, strength): (DVec3, f64, f64)| strength * (sharp * (r.dot(at) - 1.0)).exp();
    lobes(rough).map(light).iter().sum()
}

/// The lights as a surface of `rough` mirrors them: where, how narrow, how strong.
pub(crate) fn lobes(rough: f64) -> [(DVec3, f64, f64); LIGHTS.len()] {
    let spread = 0.3623 / rough.max(1e-3).powi(4) + 2.517;
    LIGHTS.map(|(at, sharp, strength)| {
        let part = spread / (sharp + spread);
        (DVec3::from(at), sharp * part, strength * part)
    })
}

/// The direction of a texel: an octahedron's sides folded out, the middle ones
/// away from the camera. The outer texels lie on the edge.
fn direction(x: u32, y: u32) -> DVec3 {
    let p = DVec2::new(x.into(), y.into()) / f64::from(SIDE - 1) * 2.0 - 1.0;
    let z = 1.0 - p.x.abs() - p.y.abs();
    let fold = (-z).max(0.0);
    DVec3::new(p.x - fold.copysign(p.x), p.y - fold.copysign(p.y), z).normalize()
}

/// What the texture holds, worked out once (some milliseconds: off the UI
/// thread, as what is compiled is).
pub(super) fn texels() -> &'static [f16] {
    static TEXELS: OnceLock<Vec<f16>> = OnceLock::new();
    TEXELS.get_or_init(|| {
        let slices = (0..=SMOOTH_TO_ROUGH).flat_map(|z| {
            let rough = f64::from(z) / f64::from(SMOOTH_TO_ROUGH - 1);
            let texel = move |x, y| match direction(x, y) {
                d if z == SMOOTH_TO_ROUGH => matt(d),
                d => mirrored(d, rough),
            };
            (0..SIDE).flat_map(move |y| (0..SIDE).map(move |x| f16::from_f64(texel(x, y))))
        });
        slices.collect()
    })
}

fn size() -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: SMOOTH_TO_ROUGH + 1,
    }
}

fn texture(device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bae-render.mesh.studio"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::R16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Bound where a comp has lights.
pub(super) fn none(device: &wgpu::Device) -> wgpu::TextureView {
    texture(device, Default::default()).create_view(&Default::default())
}

/// The texture of the hidden light.
pub(super) fn upload(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = texture(device, size());
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(texels()),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE * 2),
            rows_per_image: Some(SIDE),
        },
        size(),
    );
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the shader reads the texture.
    fn read(d: DVec3, z: f64) -> f64 {
        let p = d.truncate() / (d.x.abs() + d.y.abs() + d.z.abs());
        let q = if d.z < 0.0 {
            let fold = |a: f64, b: f64| (1.0 - b.abs()).copysign(a);
            DVec2::new(fold(p.x, p.y), fold(p.y, p.x))
        } else {
            p
        };
        let at = (q * 0.5 + 0.5) * f64::from(SIDE - 1);
        let mut out = 0.0;
        for corner in 0..8 {
            let near = [at.x, at.y, z].map(f64::floor);
            let mut weight = 1.0;
            let mut cell = [0; 3];
            for (i, v) in [at.x, at.y, z].into_iter().enumerate() {
                let up = corner >> i & 1 == 1;
                let part = v - near[i];
                weight *= if up { part } else { 1.0 - part };
                cell[i] = near[i] as usize + usize::from(up);
            }
            let [side, slices] = [SIDE as usize, SMOOTH_TO_ROUGH as usize + 1];
            if weight > 0.0 && cell[0] < side && cell[1] < side && cell[2] < slices {
                let texel = texels()[(cell[2] * side + cell[1]) * side + cell[0]];
                out += weight * f64::from(texel);
            }
        }
        out
    }

    /// The texture has what the lights give, in every direction.
    #[test]
    fn the_texture_is_the_lights() {
        // In 8-bit levels of a white surface.
        let level = |light: f64| {
            let v = (light + 0.025).min(1.0);
            255.0 * (1.055 * v.powf(1.0 / 2.4) - 0.055)
        };
        const ROUGH: [f64; 6] = [0.05, 0.17, 0.23, 0.4, 0.63, 0.97];
        let (mut worst, mut sum) = ([0f64; 7], [0f64; 7]);
        for i in 0..20_000 {
            // Evenly over the sphere.
            let z = 1.0 - (2.0 * f64::from(i) + 1.0) / 20_000.0;
            let (sin, cos) = (f64::from(i) * 2.399_963).sin_cos();
            let flat = (1.0 - z * z).sqrt();
            let d = DVec3::new(cos * flat, sin * flat, z);
            let slice = |rough: f64| read(d, rough * f64::from(SMOOTH_TO_ROUGH - 1));
            let glossy = ROUGH.map(|rough| (slice(rough), mirrored(d, rough)));
            let matt = (read(d, f64::from(SMOOTH_TO_ROUGH)), matt(d));
            for (k, (is, want)) in glossy.into_iter().chain([matt]).enumerate() {
                let off = (level(is) - level(want)).abs();
                worst[k] = worst[k].max(off);
                sum[k] += off / 20_000.0;
            }
        }
        println!("worst {worst:.1?}, mean {sum:.2?}");
        assert!(worst.iter().all(|off| *off < 13.0), "{worst:?}");
        assert!(sum.iter().all(|off| *off < 0.6), "{sum:?}");
    }
}
