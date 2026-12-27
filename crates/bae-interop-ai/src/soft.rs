//! Pictures of effects: shadows, glows, feather and blur, made without a graphics card on whatever
//! thread asks, and kept until there are too many.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use bae_draw::effects::{Soft, picture_size};
use bae_vector::kurbo::{Affine, Vec2};
use bae_vector::scene::{DrawItem, ImageDraw};
use bae_vector::{Picture, VectorScene};

/// No picture has more pixels: it is coarser then.
const MOST: f64 = 16_777_216.0;
/// Those that were not asked for the longest go when all are more bytes than this.
const ROOM: usize = 256 << 20;

/// The pictures that were made last, the newest at the end.
#[derive(Default)]
pub(crate) struct Softs(Vec<(u64, Arc<Picture>)>);

fn bytes(picture: &Picture) -> usize {
    picture
        .size()
        .iter()
        .map(|v| *v as usize)
        .product::<usize>()
        * 4
}

impl Softs {
    fn get(&mut self, key: u64) -> Option<Arc<Picture>> {
        let at = self.0.iter().position(|(known, _)| *known == key)?;
        let one = self.0.remove(at);
        let picture = one.1.clone();
        self.0.push(one);
        Some(picture)
    }

    fn put(&mut self, key: u64, picture: Arc<Picture>) {
        self.0.push((key, picture));
        let mut all: usize = self.0.iter().map(|(_, p)| bytes(p)).sum();
        while all > ROOM && self.0.len() > 1 {
            all -= bytes(&self.0.remove(0).1);
        }
    }
}

/// The picture of `soft` of `items`, in their coordinates.
pub(crate) fn picture(
    known: &parking_lot::Mutex<Softs>,
    items: &[DrawItem],
    soft: &Soft,
    resolution: f64,
) -> Option<DrawItem> {
    let mut scene = VectorScene {
        items: items.to_vec(),
    };
    // (A pixel around it, for the edge.)
    let around = soft.reach() + 72.0 / resolution.max(1.0);
    let area = scene.bounds(true)?.inflate(around, around);
    if !(area.is_finite() && area.area() > 0.0) {
        return None;
    }
    let (size, scale) = picture_size(area, resolution, MOST);
    let mut key = DefaultHasher::new();
    // (Wherever it is: what is only moved has the same picture.)
    let near = |v: Vec2| Vec2::new((v.x * 64.0).round() / 64.0, (v.y * 64.0).round() / 64.0);
    let corner = near(area.origin().to_vec2());
    let mut there = scene.clone();
    let by = Affine::translate(-corner);
    there
        .items
        .iter_mut()
        .for_each(|i| bae_draw::scene::place_item(i, by));
    there.content_hash().hash(&mut key);
    let numbers = match *soft {
        Soft::Cast {
            blur,
            color: [r, g, b],
        } => [0.0, blur, r, g, b],
        Soft::Inner {
            blur,
            color: [r, g, b],
            middle,
        } => [if middle { 1.0 } else { 4.0 }, blur, r, g, b],
        Soft::Dark { blur, by } => [5.0, blur, by, 0.0, 0.0],
        Soft::Feather { radius } => [2.0, radius, 0.0, 0.0, 0.0],
        Soft::Blur { blur } => [3.0, blur, 0.0, 0.0, 0.0],
    };
    numbers.map(f64::to_bits).hash(&mut key);
    (size, scale.to_bits()).hash(&mut key);
    let key = key.finish();
    let found = known.lock().get(key);
    let picture = match found {
        Some(picture) => picture,
        None => {
            scene = there;
            let to = Affine::scale(scale) * Affine::translate(corner - area.origin().to_vec2());
            let pixels = made(
                crate::export::premultiplied(&scene, to, size),
                size,
                soft,
                scale,
            );
            let new = Arc::new(Picture::new(size, pixels, true)?);
            known.lock().put(key, new.clone());
            new
        }
    };
    Some(DrawItem::Image(ImageDraw {
        picture,
        transform: Affine::translate(area.origin().to_vec2()) * Affine::scale(1.0 / scale),
        opacity: 1.0,
    }))
}

/// `drawn`, premultiplied, as `soft` makes it: straight.
fn made(mut drawn: Vec<u8>, size: [u32; 2], soft: &Soft, scale: f64) -> Vec<u8> {
    let pixels = drawn.as_chunks_mut::<4>().0;
    let alpha = |pixels: &[[u8; 4]]| -> Vec<f32> {
        pixels.iter().map(|p| f32::from(p[3]) / 255.0).collect()
    };
    let byte = |v: f32| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    // How much of it is left after a feather: nothing at the edge, all where that is far.
    let feather = |pixels: &[[u8; 4]], radius: f64| -> Vec<f32> {
        // (By its outline: what is seen through has the same as what is not.)
        let mut plane = alpha(pixels);
        plane.iter_mut().for_each(|v| *v = (*v * 32.0).min(1.0));
        blur(&mut plane, size, radius * scale / 2.0);
        plane
            .iter_mut()
            .for_each(|v| *v = (2.0 * *v - 1.0).clamp(0.0, 1.0));
        plane
    };
    match *soft {
        Soft::Cast { blur: far, color } => {
            let mut plane = alpha(pixels);
            blur(&mut plane, size, far * scale);
            let [r, g, b] = color.map(|v| byte(v as f32));
            for (pixel, a) in pixels.iter_mut().zip(plane) {
                *pixel = [r, g, b, byte(a)];
            }
        }
        Soft::Inner {
            blur: far,
            color,
            middle,
        } => {
            let left = feather(pixels, far);
            let [r, g, b] = color.map(|v| byte(v as f32));
            for (pixel, left) in pixels.iter_mut().zip(left) {
                let part = if middle { left } else { 1.0 - left };
                *pixel = [r, g, b, byte(f32::from(pixel[3]) / 255.0 * part)];
            }
        }
        Soft::Feather { radius } => {
            let left = feather(pixels, radius);
            for (pixel, left) in pixels.iter_mut().zip(left) {
                let [r, g, b, a] = straight(pixel.map(f32::from));
                *pixel = [r, g, b, byte(f32::from(a) / 255.0 * left)];
            }
        }
        Soft::Blur { blur: far } | Soft::Dark { blur: far, .. } => {
            if let Soft::Dark { by, .. } = *soft {
                // (Of its color before the opacity: that is in all three.)
                for pixel in pixels.iter_mut() {
                    let less = by as f32 * f32::from(pixel[3]);
                    for c in &mut pixel[..3] {
                        *c = (f32::from(*c) - less + 0.5).max(0.0) as u8;
                    }
                }
            }
            let mut planes = [0, 1, 2, 3]
                .map(|i| -> Vec<f32> { pixels.iter().map(|p| f32::from(p[i])).collect() });
            for plane in &mut planes {
                blur(plane, size, far * scale);
            }
            for (i, pixel) in pixels.iter_mut().enumerate() {
                *pixel = straight([planes[0][i], planes[1][i], planes[2][i], planes[3][i]]);
            }
        }
    }
    drawn
}

/// From premultiplied, all of 255.
fn straight([r, g, b, a]: [f32; 4]) -> [u8; 4] {
    if a <= 0.0 {
        return [0; 4];
    }
    let byte = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u8;
    let [r, g, b] = [r, g, b].map(|v| byte(v / a * 255.0));
    [r, g, b, byte(a)]
}

/// A Gaussian blur of `sigma` pixels; nothing is around the plane.
fn blur(plane: &mut [f32], [wide, high]: [u32; 2], sigma: f64) {
    let (wide, high) = (wide as usize, high as usize);
    if sigma < 0.05 || plane.is_empty() {
        return;
    }
    if sigma < 4.0 {
        let reach = (sigma * 3.0).ceil() as usize;
        let weight = |i: usize| (-0.5 * (i as f64 / sigma).powi(2)).exp();
        let all = weight(0) + 2.0 * (1..=reach).map(weight).sum::<f64>();
        let kernel: Vec<f32> = (0..=reach).map(|i| (weight(i) / all) as f32).collect();
        rows(plane, wide, |row, out| {
            for (x, out) in out.iter_mut().enumerate() {
                let at = |i: usize| row.get(i).copied().unwrap_or(0.0);
                let sides = kernel.iter().enumerate().skip(1);
                let sides = sides.map(|(i, k)| {
                    let left = if x >= i { at(x - i) } else { 0.0 };
                    k * (left + at(x + i))
                });
                *out = kernel[0] * at(x) + sides.sum::<f32>();
            }
        });
        let mut turned = transposed(plane, wide, high);
        rows(&mut turned, high, |row, out| {
            for (x, out) in out.iter_mut().enumerate() {
                let at = |i: usize| row.get(i).copied().unwrap_or(0.0);
                let sides = kernel.iter().enumerate().skip(1);
                let sides = sides.map(|(i, k)| {
                    let left = if x >= i { at(x - i) } else { 0.0 };
                    k * (left + at(x + i))
                });
                *out = kernel[0] * at(x) + sides.sum::<f32>();
            }
        });
        plane.copy_from_slice(&transposed(&turned, high, wide));
        return;
    }
    // Three boxes, one after the other, are as good as one.
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let mut less = ideal.floor() as usize;
    if less.is_multiple_of(2) {
        less -= 1;
    }
    let l = less as f64;
    let count = ((12.0 * sigma * sigma - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round();
    let boxes = [0, 1, 2].map(|i| if (i as f64) < count { less } else { less + 2 } / 2);
    let each = |plane: &mut [f32], wide: usize| {
        for reach in boxes {
            rows(plane, wide, |row, out| boxed(row, out, reach));
        }
    };
    each(plane, wide);
    let mut turned = transposed(plane, wide, high);
    each(&mut turned, high);
    plane.copy_from_slice(&transposed(&turned, high, wide));
}

/// `each` row of `plane` from what it was, some at a time beside each other.
fn rows(plane: &mut [f32], wide: usize, each: impl Fn(&[f32], &mut [f32]) + Sync) {
    let threads = std::thread::available_parallelism()
        .map_or(4, usize::from)
        .min(8);
    let high = plane.len() / wide.max(1);
    let part = high.div_ceil(threads).max(32) * wide;
    std::thread::scope(|all| {
        for part in plane.chunks_mut(part) {
            let each = &each;
            all.spawn(move || {
                let mut was = vec![0.0; wide];
                for row in part.chunks_exact_mut(wide) {
                    was.copy_from_slice(row);
                    each(&was, row);
                }
            });
        }
    });
}

/// The average of each with `reach` of those before and after it.
fn boxed(row: &[f32], out: &mut [f32], reach: usize) {
    let part = 1.0 / (2 * reach + 1) as f32;
    let at = |i: usize| row.get(i).copied().unwrap_or(0.0);
    let mut sum: f32 = row.iter().take(reach).sum();
    for (x, out) in out.iter_mut().enumerate() {
        sum += at(x + reach);
        *out = sum.max(0.0) * part;
        if x >= reach {
            sum -= row[x - reach];
        }
    }
}

fn transposed(plane: &[f32], wide: usize, high: usize) -> Vec<f32> {
    const SIDE: usize = 32;
    let mut out = vec![0.0; plane.len()];
    for y0 in (0..high).step_by(SIDE) {
        for x0 in (0..wide).step_by(SIDE) {
            for y in y0..(y0 + SIDE).min(high) {
                for x in x0..(x0 + SIDE).min(wide) {
                    out[x * high + y] = plane[y * wide + x];
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_vector::kurbo::{Rect, Shape as _};
    use bae_vector::scene::FillDraw;
    use bae_vector::{Brush, FillRule};

    fn square() -> Vec<DrawItem> {
        vec![DrawItem::Fill(FillDraw {
            path: Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1),
            transform: Affine::translate((100.0, 100.0)),
            rule: FillRule::NonZero,
            brush: Brush::Solid([1.0, 0.0, 0.0, 1.0]),
            opacity: 1.0,
        })]
    }

    /// The opacity at `x` in the middle of the square's height.
    fn along(soft: Soft, resolution: f64, all: &[f64]) -> Vec<f64> {
        let known = parking_lot::Mutex::default();
        let Some(DrawItem::Image(image)) = picture(&known, &square(), &soft, resolution) else {
            panic!("a picture")
        };
        let [wide, _] = image.picture.size();
        let one = |x: &f64| {
            let at = image.transform.inverse() * bae_vector::kurbo::Point::new(*x, 150.0);
            let i = at.y as usize * wide as usize + at.x as usize;
            f64::from(image.picture.pixels()[i * 4 + 3]) / 255.0
        };
        all.iter().map(one).collect()
    }

    /// How much of a Gaussian curve is left of `x`.
    fn part_of_gauss(x: f64) -> f64 {
        let steps = 2000;
        let from = -6.0;
        let wide = (x.clamp(from, 6.0) - from) / f64::from(steps);
        let at = |i: i32| (-0.5 * (from + (f64::from(i) + 0.5) * wide).powi(2)).exp();
        (0..steps).map(at).sum::<f64>() * wide / std::f64::consts::TAU.sqrt()
    }

    fn near(is: &[f64], wanted: &[f64], off: f64) {
        assert_eq!(is.len(), wanted.len());
        for (is, wanted) in is.iter().zip(wanted) {
            assert!((is - wanted).abs() <= off, "{is} {wanted}");
        }
    }

    /// Against what Illustrator 30.4 made of a black square with a white one under it.
    #[test]
    fn they_are_as_wide_as_illustrators() {
        // (A shadow is a Gaussian blur as wide as it says: half at the edge.)
        let black = [0.0; 3];
        let cast = |blur| Soft::Cast { blur, color: black };
        near(
            &along(cast(5.0), 300.0, &[95.0, 100.0, 105.0, 150.0]),
            &[0.159, 0.5, 0.841, 1.0],
            0.02,
        );
        near(
            &along(cast(20.0), 300.0, &[60.0, 80.0, 100.0]),
            &[0.023, 0.159, 0.5],
            0.02,
        );
        near(
            &along(Soft::Blur { blur: 2.4 }, 300.0, &[97.6, 100.0, 102.4]),
            &[0.159, 0.5, 0.841],
            0.03,
        );
        let feather = |radius| Soft::Feather { radius };
        near(
            &along(feather(10.0), 300.0, &[98.0, 101.1, 104.1, 107.1, 110.1]),
            &[0.0, 0.20, 0.60, 0.86, 0.98],
            0.05,
        );
        near(
            &along(feather(20.0), 300.0, &[101.1, 104.1, 110.1, 119.1]),
            &[0.07, 0.30, 0.64, 0.94],
            0.05,
        );
        let inner = |blur, middle| Soft::Inner {
            blur,
            color: black,
            middle,
        };
        near(
            &along(inner(10.0, false), 300.0, &[101.1, 104.1, 107.1, 113.1]),
            &[0.80, 0.40, 0.14, 0.0],
            0.05,
        );
        near(
            &along(inner(12.0, true), 300.0, &[100.5, 103.5, 106.5, 109.5]),
            &[0.078, 0.439, 0.718, 0.89],
            0.05,
        );
        // Boxes and the short kernel are both right where they meet: against the curve, in the
        // middle of each pixel.
        for blur in [0.66, 0.68, 1.5] {
            let known = parking_lot::Mutex::default();
            let Some(DrawItem::Image(image)) = picture(&known, &square(), &cast(blur), 216.0)
            else {
                panic!("a picture")
            };
            let [wide, high] = image.picture.size().map(|v| v as usize);
            let row = high / 2 * wide;
            for x in 0..wide / 2 {
                let at = image.transform * bae_vector::kurbo::Point::new(x as f64 + 0.5, 0.0);
                let is = f64::from(image.picture.pixels()[(row + x) * 4 + 3]) / 255.0;
                let wanted = part_of_gauss((at.x - 100.0) / blur);
                assert!(
                    (is - wanted).abs() < 0.02,
                    "{blur} at {}: {is} {wanted}",
                    at.x
                );
            }
        }
    }

    #[test]
    fn a_picture_is_made_once_wherever_it_is() {
        let known = parking_lot::Mutex::default();
        let soft = Soft::Cast {
            blur: 5.0,
            color: [0.0; 3],
        };
        let make = |items: &[DrawItem]| match picture(&known, items, &soft, 72.0) {
            Some(DrawItem::Image(image)) => image,
            _ => panic!("a picture"),
        };
        let first = make(&square());
        let mut moved = square();
        bae_draw::scene::place_item(&mut moved[0], Affine::translate((30.0, 0.0)));
        let second = make(&moved);
        assert!(Arc::ptr_eq(&first.picture, &second.picture));
        let by = second.transform.translation() - first.transform.translation();
        assert!((by - Vec2::new(30.0, 0.0)).hypot() < 1e-9);
        assert_eq!(known.lock().0.len(), 1);
        // Nothing drawn has none.
        assert!(picture(&known, &[], &soft, 72.0).is_none());
    }
}
