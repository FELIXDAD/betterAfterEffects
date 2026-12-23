//! The samplers of the PF Sampling suites and of `in_data->utils`. Plug-ins call them
//! many times for each pixel they draw, so each kind of pixel has code of its own.
//! It is written out: the closures of `array::map` and `from_fn` stay calls where the
//! compiler goes for size, one for each channel.

use after_effects_sys as ae;

use crate::host::unfixed;

/// A pixel in a world: straight colour, alpha first.
pub(crate) trait Pixel: Copy {
    /// White, and opaque.
    const ONE: f32;
    /// Alpha, red, green and blue, up to [`Self::ONE`].
    fn channels(self) -> [f32; 4];
    fn of(channels: [f32; 4]) -> Self;
}

impl Pixel for ae::PF_Pixel {
    const ONE: f32 = 255.0;

    #[inline(always)]
    fn channels(self) -> [f32; 4] {
        [
            f32::from(self.alpha),
            f32::from(self.red),
            f32::from(self.green),
            f32::from(self.blue),
        ]
    }

    #[inline(always)]
    fn of([alpha, red, green, blue]: [f32; 4]) -> Self {
        // (`as` stops at 0 and 255.)
        ae::PF_Pixel {
            alpha: (alpha + 0.5) as u8,
            red: (red + 0.5) as u8,
            green: (green + 0.5) as u8,
            blue: (blue + 0.5) as u8,
        }
    }
}

impl Pixel for ae::PF_Pixel16 {
    const ONE: f32 = 32768.0;

    #[inline(always)]
    fn channels(self) -> [f32; 4] {
        [
            f32::from(self.alpha),
            f32::from(self.red),
            f32::from(self.green),
            f32::from(self.blue),
        ]
    }

    #[inline(always)]
    fn of([alpha, red, green, blue]: [f32; 4]) -> Self {
        ae::PF_Pixel16 {
            alpha: (alpha + 0.5).min(32768.0) as u16,
            red: (red + 0.5).min(32768.0) as u16,
            green: (green + 0.5).min(32768.0) as u16,
            blue: (blue + 0.5).min(32768.0) as u16,
        }
    }
}

impl Pixel for ae::PF_PixelFloat {
    const ONE: f32 = 1.0;

    #[inline(always)]
    fn channels(self) -> [f32; 4] {
        [self.alpha, self.red, self.green, self.blue]
    }

    #[inline(always)]
    fn of([alpha, red, green, blue]: [f32; 4]) -> Self {
        ae::PF_PixelFloat {
            alpha,
            red,
            green,
            blue,
        }
    }
}

/// Pixels of kind `P` of a world, read where asked.
#[derive(Clone, Copy)]
pub(crate) struct Source<P> {
    data: *const P,
    rowbytes: isize,
    width: i32,
    height: i32,
}

impl<P: Pixel> Source<P> {
    /// `None` for a world without pixels. (Those of a world are of the kind the plug-in
    /// says, by the function it calls: it may have made the world itself.)
    #[inline(always)]
    pub(crate) fn of(world: &ae::PF_EffectWorld) -> Option<Self> {
        (!world.data.is_null()).then_some(Source {
            data: world.data.cast_const().cast(),
            rowbytes: world.rowbytes as isize,
            width: world.width,
            height: world.height,
        })
    }

    /// # Safety
    /// (`x`, `y`) is inside.
    #[inline(always)]
    unsafe fn at(&self, x: i32, y: i32) -> P {
        // SAFETY: as the caller accepts; rows need not be aligned.
        unsafe {
            let row = self.data.byte_offset(y as isize * self.rowbytes);
            row.offset(x as isize).read_unaligned()
        }
    }

    #[inline(always)]
    fn or_nothing(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return [0.0; 4];
        }
        // SAFETY: just looked at.
        unsafe { self.at(x, y) }.channels()
    }

    /// The nearest pixel as it is, a transparent one's colour too, half ways the later
    /// one; outside nothing (AE 26.2.1).
    #[inline(always)]
    pub(crate) fn nearest(&self, x: ae::PF_Fixed, y: ae::PF_Fixed) -> P {
        let x = ((i64::from(x) + 0x8000) >> 16) as i32;
        let y = ((i64::from(y) + 0x8000) >> 16) as i32;
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return P::of([0.0; 4]);
        }
        // SAFETY: just looked at.
        unsafe { self.at(x, y) }
    }

    /// The four pixels around (`x`, `y`): the two above, the two below.
    #[inline(always)]
    fn around(&self, x: ae::PF_Fixed, y: ae::PF_Fixed) -> [[f32; 4]; 4] {
        let (x0, y0) = (x >> 16, y >> 16);
        let inside = x0 >= 0 && y0 >= 0 && x0 < self.width - 1 && y0 < self.height - 1;
        if inside {
            // SAFETY: all four are.
            unsafe {
                [
                    self.at(x0, y0).channels(),
                    self.at(x0 + 1, y0).channels(),
                    self.at(x0, y0 + 1).channels(),
                    self.at(x0 + 1, y0 + 1).channels(),
                ]
            }
        } else {
            [
                self.or_nothing(x0, y0),
                self.or_nothing(x0 + 1, y0),
                self.or_nothing(x0, y0 + 1),
                self.or_nothing(x0 + 1, y0 + 1),
            ]
        }
    }

    /// The four pixels around (`x`, `y`) by how near they are and by their alpha;
    /// outside is transparent.
    #[inline(always)]
    pub(crate) fn between(&self, x: ae::PF_Fixed, y: ae::PF_Fixed) -> P {
        let [a, b, c, d] = self.around(x, y);
        let (tx, ty) = (part_of_pixel(x), part_of_pixel(y));
        let (mut na, mut nb) = ((1.0 - tx) * (1.0 - ty), tx * (1.0 - ty));
        let (mut nc, mut nd) = ((1.0 - tx) * ty, tx * ty);
        let opaque = a[0] == P::ONE && b[0] == P::ONE && c[0] == P::ONE && d[0] == P::ONE;
        let mut alpha = P::ONE;
        if !opaque {
            (na, nb, nc, nd) = (na * a[0], nb * b[0], nc * c[0], nd * d[0]);
            alpha = na + nb + nc + nd;
            if alpha <= 0.0 {
                return P::of([0.0; 4]);
            }
            (na, nb, nc, nd) = (na / alpha, nb / alpha, nc / alpha, nd / alpha);
        }
        // (All four at once: the alpha's is not used.)
        let mut out = [0.0; 4];
        for k in 0..4 {
            out[k] = a[k] * na + b[k] * nb + c[k] * nc + d[k] * nd;
        }
        out[0] = alpha;
        P::of(out)
    }

    /// The box from `rx`, `ry` before (`x`, `y`) to as much after it, each pixel by how
    /// much of it is inside and by its alpha; at least a pixel large, and nothing with a
    /// radius of 0 (AE 26.2.1). Outside counts as transparent.
    #[inline(always)]
    pub(crate) fn within(&self, x: ae::PF_Fixed, y: ae::PF_Fixed, radius: [ae::PF_Fixed; 2]) -> P {
        let (rx, ry) = (unfixed(radius[0]), unfixed(radius[1]));
        if rx <= 0.0 || ry <= 0.0 {
            return P::of([0.0; 4]);
        }
        let (across, down) = (
            Reach::new(unfixed(x), rx.max(0.5), self.width),
            Reach::new(unfixed(y), ry.max(0.5), self.height),
        );
        let mut sum = [0.0f64; 4];
        for py in down.first..down.end {
            let row = down.part(py);
            for px in across.first..across.end {
                // SAFETY: a reach stays inside the world.
                let [a, r, g, b] = unsafe { self.at(px, py) }.channels();
                let share = row * across.part(px) * f64::from(a);
                sum[0] += share;
                sum[1] += share * f64::from(r);
                sum[2] += share * f64::from(g);
                sum[3] += share * f64::from(b);
            }
        }
        let [alpha, r, g, b] = sum;
        if alpha <= 0.0 {
            return P::of([0.0; 4]);
        }
        let whole = across.size() * down.size();
        P::of([
            (alpha / whole) as f32,
            (r / alpha) as f32,
            (g / alpha) as f32,
            (b / alpha) as f32,
        ])
    }

    /// [`Self::between`] of premultiplied colour: the alpha is one of the channels.
    pub(crate) fn between_premul(&self, x: ae::PF_Fixed, y: ae::PF_Fixed) -> P {
        let [a, b, c, d] = self.around(x, y);
        let (tx, ty) = (part_of_pixel(x), part_of_pixel(y));
        let mut out = [0.0; 4];
        for k in 0..4 {
            let above = a[k] * (1.0 - tx) + b[k] * tx;
            let below = c[k] * (1.0 - tx) + d[k] * tx;
            out[k] = above * (1.0 - ty) + below * ty;
        }
        P::of(out)
    }

    /// [`Self::within`] of premultiplied colour, for the `area` the plug-in says the box
    /// has: nothing when it says none.
    pub(crate) fn within_premul(
        &self,
        x: ae::PF_Fixed,
        y: ae::PF_Fixed,
        radius: [ae::PF_Fixed; 2],
        area: ae::PF_Fixed,
    ) -> P {
        let (rx, ry) = (unfixed(radius[0]), unfixed(radius[1]));
        if rx <= 0.0 || ry <= 0.0 || area <= 0 {
            return P::of([0.0; 4]);
        }
        let across = Reach::new(unfixed(x), rx.max(0.5), self.width);
        let down = Reach::new(unfixed(y), ry.max(0.5), self.height);
        let mut sum = [0.0f64; 4];
        for py in down.first..down.end {
            for px in across.first..across.end {
                // SAFETY: a reach stays inside the world.
                let p = unsafe { self.at(px, py) }.channels();
                let share = down.part(py) * across.part(px) / unfixed(area);
                for k in 0..4 {
                    sum[k] += share * f64::from(p[k]);
                }
            }
        }
        P::of([sum[0] as f32, sum[1] as f32, sum[2] as f32, sum[3] as f32])
    }
}

/// The pixels an interval touches, and how much of each is in it.
struct Reach {
    from: f64,
    to: f64,
    first: i32,
    end: i32,
}

impl Reach {
    #[inline(always)]
    fn new(at: f64, r: f64, size: i32) -> Reach {
        let (from, to) = (at - r, at + r);
        Reach {
            from,
            to,
            first: (from + 0.5).floor().max(0.0) as i32,
            end: (to + 0.5).ceil().min(f64::from(size)) as i32,
        }
    }

    #[inline(always)]
    fn part(&self, i: i32) -> f64 {
        let i = f64::from(i);
        (self.to.min(i + 0.5) - self.from.max(i - 0.5)).max(0.0)
    }

    #[inline(always)]
    fn size(&self) -> f64 {
        self.to - self.from
    }
}

/// What of `v` is after its whole pixels.
#[inline(always)]
fn part_of_pixel(v: ae::PF_Fixed) -> f32 {
    (v & 0xffff) as f32 / 65536.0
}
