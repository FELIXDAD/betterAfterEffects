//! The colour conversions AE gives plug-ins: `in_data->utils->colorCB`
//! and the PF Color, Color16 and ColorFloat suites (RGB to and from HLS
//! and YIQ, luminance, hue, lightness, saturation), as AE 26.2.1 answers
//! (`tools/aex-probe`), which is not all as the SDK guide says:
//!
//! - HLS in fixed point: hue in degrees (0 is red, 120 green, 240 blue),
//!   lightness and saturation 0 to 1.
//! - YIQ in fixed point, each product rounded by itself.
//! - Luminance: 30, 59 and 11 of red, green and blue, in whole numbers (white
//!   is 100 times the most a channel can be); hue: the angle as a part of the
//!   turn; lightness: whole numbers cut off. Saturation is not that of HLS but
//!   the difference of the largest and the smallest channel, less the further
//!   the lightness is from the middle.
//! - Back from HLS nothing is clamped: a channel out of range wraps. From YIQ
//!   it is clamped.
//!
//! 16 bits answer on their own scale (0 to 32768); float in 0 to 1.

use after_effects_sys as ae;

/// The largest and the smallest of the channels.
fn ends([r, g, b]: [f32; 3]) -> (f32, f32) {
    (r.max(g).max(b), r.min(g).min(b))
}

/// The hue of `rgb` in degrees, 0 for a grey.
fn hue([r, g, b]: [f32; 3]) -> f32 {
    let (max, min) = ends([r, g, b]);
    let d = max - min;
    if d <= 0.0 {
        return 0.0;
    }
    let sixths = if max == r {
        (g - b) / d
    } else if max == g {
        2.0 + (b - r) / d
    } else {
        4.0 + (r - g) / d
    };
    let degrees = sixths * 60.0;
    if degrees < 0.0 {
        degrees + 360.0
    } else {
        degrees
    }
}

/// Hue in degrees, lightness and saturation (0–1) of `rgb` (0–1).
fn rgb_to_hls(rgb: [f32; 3]) -> [f32; 3] {
    let (max, min) = ends(rgb);
    let (sum, d) = (max + min, max - min);
    let s = match d <= 0.0 {
        true => 0.0,
        false if sum <= 1.0 => d / sum,
        false => d / (2.0 - sum),
    };
    [hue(rgb), sum / 2.0, s]
}

/// The suites' own saturation (0–1), which is not that of HLS.
fn saturation(rgb: [f32; 3]) -> f32 {
    let (max, min) = ends(rgb);
    let sum = max + min;
    (max - min) * sum.min(2.0 - sum)
}

/// RGB (0–1) of hue in degrees, lightness and saturation (0–1).
fn hls_to_rgb([h, l, s]: [f32; 3]) -> [f32; 3] {
    if s == 0.0 {
        return [l; 3];
    }
    let q = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |h: f32| {
        let h = h.rem_euclid(360.0);
        if h < 60.0 {
            p + (q - p) * h / 60.0
        } else if h < 180.0 {
            q
        } else if h < 240.0 {
            p + (q - p) * (240.0 - h) / 60.0
        } else {
            p
        }
    };
    [channel(h + 120.0), channel(h), channel(h - 120.0)]
}

/// Red, green and blue in Y, I and Q.
const YIQ: [[f64; 3]; 3] = [
    [0.2989, 0.5866, 0.1144],
    [0.5959, -0.2741, -0.3218],
    [0.2113, -0.5227, 0.3113],
];

/// YIQ of `rgb` (0–1), in fixed point.
fn rgb_to_yiq(rgb: [f64; 3]) -> [ae::PF_Fixed; 3] {
    YIQ.map(|row| {
        let products = row.iter().zip(rgb).map(|(by, c)| by * c * 65536.0);
        products.map(|p| (p + 0.5).floor() as ae::PF_Fixed).sum()
    })
}

/// RGB (0–1) of YIQ.
fn yiq_to_rgb([y, i, q]: [f32; 3]) -> [f32; 3] {
    [
        y + 0.9562 * i + 0.6210 * q,
        y - 0.2717 * i - 0.6485 * q,
        y - 1.1053 * i + 1.7020 * q,
    ]
}

fn fixed(v: f32) -> ae::PF_Fixed {
    (f64::from(v) * 65536.0 + 0.5).floor() as ae::PF_Fixed
}

fn unfixed(v: ae::PF_Fixed) -> f32 {
    v as f32 / 65536.0
}

/// A pixel type the conversions work on.
trait Pixel {
    /// What luminance, hue, lightness and saturation answer in.
    type Answer;
    /// Its channels in 0–1, in the single precision AE has them in.
    fn rgb(&self) -> [f32; 3];
    /// The same exactly.
    fn exact(&self) -> [f64; 3];
    /// Sets red, green and blue (0–1); alpha stays. One out of range wraps, or
    /// is clamped.
    fn set_rgb(&mut self, rgb: [f32; 3], clamp: bool);
    fn luminance(&self) -> Self::Answer;
    fn hue(&self) -> Self::Answer;
    fn lightness(&self) -> Self::Answer;
    fn saturation(&self) -> Self::Answer;
}

macro_rules! whole_numbers {
    ($pixel:ty, $channel:ty, $most:literal, $rgb:expr) => {
        impl Pixel for $pixel {
            type Answer = ae::A_long;
            fn rgb(&self) -> [f32; 3] {
                [self.red, self.green, self.blue].map($rgb)
            }
            fn exact(&self) -> [f64; 3] {
                [self.red, self.green, self.blue].map(|c| f64::from(c) / $most)
            }
            fn set_rgb(&mut self, rgb: [f32; 3], clamp: bool) {
                let [r, g, b] = rgb.map(|v| {
                    let v = if clamp { v.clamp(0.0, 1.0) } else { v };
                    (f64::from(v) * $most + 0.5).floor() as i32 as $channel
                });
                (self.red, self.green, self.blue) = (r, g, b);
            }
            fn luminance(&self) -> ae::A_long {
                let [r, g, b] = [self.red, self.green, self.blue].map(ae::A_long::from);
                30 * r + 59 * g + 11 * b
            }
            fn hue(&self) -> ae::A_long {
                (f64::from(hue(self.rgb())) / 360.0 * $most).round() as ae::A_long
            }
            fn lightness(&self) -> ae::A_long {
                let all = [self.red, self.green, self.blue].map(ae::A_long::from);
                let (max, min) = (all.iter().max(), all.iter().min());
                (max.unwrap_or(&0) + min.unwrap_or(&0)) / 2
            }
            fn saturation(&self) -> ae::A_long {
                (f64::from(saturation(self.rgb())) * $most) as ae::A_long
            }
        }
    };
}

// (AE multiplies 8 bits with the nearest there is to 1/255.)
whole_numbers!(ae::PF_Pixel, u8, 255.0, |c| f32::from(c) * (1.0 / 255.0));
whole_numbers!(ae::PF_Pixel16, u16, 32768.0, |c| f32::from(c) / 32768.0);

impl Pixel for ae::PF_PixelFloat {
    type Answer = f32;
    fn rgb(&self) -> [f32; 3] {
        [self.red, self.green, self.blue]
    }
    fn exact(&self) -> [f64; 3] {
        self.rgb().map(f64::from)
    }
    fn set_rgb(&mut self, [r, g, b]: [f32; 3], _: bool) {
        (self.red, self.green, self.blue) = (r, g, b);
    }
    fn luminance(&self) -> f32 {
        let [r, g, b] = self.rgb();
        0.299 * r + 0.587 * g + 0.114 * b
    }
    fn hue(&self) -> f32 {
        hue(self.rgb()) / 360.0
    }
    fn lightness(&self) -> f32 {
        let (max, min) = ends(self.rgb());
        (max + min) / 2.0
    }
    fn saturation(&self) -> f32 {
        saturation(self.rgb())
    }
}

/// The eight conversions for pixel type `$pixel`, as the suite `$suite`.
macro_rules! conversions {
    ($suite:ident: $ty:path, $pixel:ty) => {
        pub(crate) static $suite: $ty = {
            type P = $pixel;
            type A = <$pixel as Pixel>::Answer;

            unsafe extern "C" fn rgb_to_hls_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                hls: *mut ae::PF_Fixed,
            ) -> ae::PF_Err {
                // SAFETY: the plug-in's pixel and its 3 fixed out values.
                match unsafe { rgb.as_ref() } {
                    Some(p) if !hls.is_null() => {
                        let out = rgb_to_hls(p.rgb()).map(fixed);
                        // SAFETY: as above.
                        unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), hls, 3) };
                        ae::PF_Err_NONE as ae::PF_Err
                    }
                    _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
                }
            }

            unsafe extern "C" fn hls_to_rgb_(
                _: ae::PF_ProgPtr,
                hls: *mut ae::PF_Fixed,
                rgb: *mut P,
            ) -> ae::PF_Err {
                // SAFETY: the plug-in's 3 fixed values and its out pixel.
                match unsafe { rgb.as_mut() } {
                    Some(p) if !hls.is_null() => {
                        // SAFETY: as above.
                        let hls = unsafe { [*hls, *hls.add(1), *hls.add(2)] };
                        p.set_rgb(hls_to_rgb(hls.map(unfixed)), false);
                        ae::PF_Err_NONE as ae::PF_Err
                    }
                    _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
                }
            }

            unsafe extern "C" fn rgb_to_yiq_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                yiq: *mut ae::PF_Fixed,
            ) -> ae::PF_Err {
                // SAFETY: the plug-in's pixel and its 3 fixed out values.
                match unsafe { rgb.as_ref() } {
                    Some(p) if !yiq.is_null() => {
                        let out = rgb_to_yiq(p.exact());
                        // SAFETY: as above.
                        unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), yiq, 3) };
                        ae::PF_Err_NONE as ae::PF_Err
                    }
                    _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
                }
            }

            unsafe extern "C" fn yiq_to_rgb_(
                _: ae::PF_ProgPtr,
                yiq: *mut ae::PF_Fixed,
                rgb: *mut P,
            ) -> ae::PF_Err {
                // SAFETY: the plug-in's 3 fixed values and its out pixel.
                match unsafe { rgb.as_mut() } {
                    Some(p) if !yiq.is_null() => {
                        // SAFETY: as above.
                        let yiq = unsafe { [*yiq, *yiq.add(1), *yiq.add(2)] };
                        p.set_rgb(yiq_to_rgb(yiq.map(unfixed)), true);
                        ae::PF_Err_NONE as ae::PF_Err
                    }
                    _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
                }
            }

            /// One whole-number answer about a pixel.
            fn answer(rgb: *mut P, out: *mut A, f: impl Fn(&P) -> A) -> ae::PF_Err {
                // SAFETY: the plug-in's pixel and out value.
                match unsafe { (rgb.as_ref(), out.as_mut()) } {
                    (Some(p), Some(out)) => {
                        *out = f(p);
                        ae::PF_Err_NONE as ae::PF_Err
                    }
                    _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
                }
            }

            unsafe extern "C" fn luminance_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                out: *mut A,
            ) -> ae::PF_Err {
                answer(rgb, out, P::luminance)
            }

            unsafe extern "C" fn hue_(_: ae::PF_ProgPtr, rgb: *mut P, out: *mut A) -> ae::PF_Err {
                answer(rgb, out, P::hue)
            }

            unsafe extern "C" fn lightness_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                out: *mut A,
            ) -> ae::PF_Err {
                answer(rgb, out, P::lightness)
            }

            unsafe extern "C" fn saturation_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                out: *mut A,
            ) -> ae::PF_Err {
                answer(rgb, out, P::saturation)
            }

            $ty {
                RGBtoHLS: Some(rgb_to_hls_),
                HLStoRGB: Some(hls_to_rgb_),
                RGBtoYIQ: Some(rgb_to_yiq_),
                YIQtoRGB: Some(yiq_to_rgb_),
                Luminance: Some(luminance_),
                Hue: Some(hue_),
                Lightness: Some(lightness_),
                Saturation: Some(saturation_),
            }
        };
    };
}

conversions!(CALLBACKS8: ae::PF_ColorCallbacks, ae::PF_Pixel);
conversions!(COLOR_SUITE8: ae::PF_ColorCallbacksSuite1, ae::PF_Pixel);
conversions!(COLOR_SUITE16: ae::PF_ColorCallbacks16Suite1, ae::PF_Pixel16);
conversions!(COLOR_SUITE_FLOAT: ae::PF_ColorCallbacksFloatSuite1, ae::PF_PixelFloat);

#[cfg(test)]
mod tests {
    use super::*;

    /// RGB, HLS and YIQ in fixed point, then luminance, hue, lightness and
    /// saturation.
    type Told<A> = ([u8; 3], [i32; 3], [i32; 3], [A; 4]);

    /// AE 26.2.1's answers for 8 bits.
    #[rustfmt::skip]
    const EIGHT: [Told<i32>; 16] = [
        ([0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0, 0]),
        ([255, 255, 255], [0, 65536, 0], [65529, 1, -7], [25500, 0, 255, 0]),
        ([255, 0, 0], [0, 32768, 65536], [19589, 39053, 13848], [7650, 0, 127, 255]),
        ([0, 255, 0], [7864320, 32768, 65536], [38443, -17963, -34256], [15045, 85, 127, 255]),
        ([0, 0, 255], [15728640, 32768, 65536], [7497, -21089, 20401], [2805, 170, 127, 255]),
        ([255, 255, 0], [3932160, 32768, 65536], [58032, 21090, -20408], [22695, 43, 127, 255]),
        ([0, 255, 255], [11796480, 32768, 65536], [45940, -39052, -13855], [17850, 128, 127, 255]),
        ([255, 0, 255], [19660800, 32768, 65536], [27086, 17964, 34249], [10455, 213, 127, 255]),
        ([127, 127, 127], [0, 32640, 0], [32636, 1, -3], [12700, 0, 127, 0]),
        ([128, 128, 128], [0, 32897, 0], [32893, 0, -3], [12800, 0, 128, 0]),
        ([1, 2, 3], [13762560, 514, 32768], [467, -236, 25], [181, 149, 2, 0]),
        ([200, 100, 50], [1310720, 32125, 39322], [31910, 19451, 1427], [12450, 14, 125, 147]),
        ([10, 250, 130], [9830400, 33411, 62915], [42280, -26832, -22640], [16480, 106, 130, 235]),
        ([254, 0, 1], [23577480, 32640, 65536], [19541, 38817, 13873], [7631, 255, 127, 253]),
        ([17, 17, 18], [15728640, 4498, 1872], [4398, -83, 79], [1711, 170, 17, 0]),
        ([90, 200, 90], [7864320, 37266, 32768], [39712, -7749, -14780], [15490, 85, 145, 94]),
    ];

    /// For the same colours in 16 bits, and in float.
    #[rustfmt::skip]
    const SIXTEEN: [Told<i32>; 16] = [
        ([0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0, 0]),
        ([255, 255, 255], [0, 65536, 0], [65529, 1, -7], [3276800, 0, 32768, 0]),
        ([255, 0, 0], [0, 32768, 65536], [19589, 39053, 13848], [983040, 0, 16384, 32768]),
        ([0, 255, 0], [7864320, 32768, 65536], [38443, -17963, -34256], [1933312, 10923, 16384, 32768]),
        ([0, 0, 255], [15728640, 32768, 65536], [7497, -21089, 20401], [360448, 21845, 16384, 32768]),
        ([255, 255, 0], [3932160, 32768, 65536], [58032, 21090, -20408], [2916352, 5461, 16384, 32768]),
        ([0, 255, 255], [11796480, 32768, 65536], [45940, -39052, -13855], [2293760, 16384, 16384, 32768]),
        ([255, 0, 255], [19660800, 32768, 65536], [27086, 17964, 34249], [1343488, 27307, 16384, 32768]),
        ([127, 127, 127], [0, 32640, 0], [32637, -1, -3], [1632000, 0, 16320, 0]),
        ([128, 128, 128], [0, 32896, 0], [32893, 0, -3], [1644800, 0, 16448, 0]),
        ([1, 2, 3], [13770210, 515, 32704], [467, -235, 26], [23279, 19125, 257, 4]),
        ([200, 100, 50], [1310720, 32125, 39322], [31909, 19450, 1428], [1599825, 1820, 16062, 18896]),
        ([10, 250, 130], [9830400, 33410, 62913], [42279, -26831, -22639], [2117680, 13653, 16705, 30235]),
        ([254, 0, 1], [23577418, 32639, 65536], [19542, 38816, 13873], [980589, 32746, 16319, 32510]),
        ([17, 17, 18], [15728640, 4498, 1865], [4398, -83, 79], [219908, 21845, 2249, 17]),
        ([90, 200, 90], [7864320, 37265, 32767], [39711, -7749, -14780], [1990465, 10923, 18632, 12195]),
    ];

    #[rustfmt::skip]
    const FLOAT: [Told<f32>; 16] = [
        ([0, 0, 0], [0, 0, 0], [0, 0, 0], [0.0, 0.0, 0.0, 0.0]),
        ([255, 255, 255], [0, 65536, 0], [65529, 1, -7], [1.0, 0.0, 1.0, 0.0]),
        ([255, 0, 0], [0, 32768, 65536], [19589, 39053, 13848], [0.299, 0.0, 0.5, 1.0]),
        ([0, 255, 0], [7864320, 32768, 65536], [38443, -17963, -34256], [0.587, 0.33333334, 0.5, 1.0]),
        ([0, 0, 255], [15728640, 32768, 65536], [7497, -21089, 20401], [0.114, 0.6666667, 0.5, 1.0]),
        ([255, 255, 0], [3932160, 32768, 65536], [58032, 21090, -20408], [0.88600004, 0.16666667, 0.5, 1.0]),
        ([0, 255, 255], [11796480, 32768, 65536], [45940, -39052, -13855], [0.70100003, 0.5, 0.5, 1.0]),
        ([255, 0, 255], [19660800, 32768, 65536], [27086, 17964, 34249], [0.413, 0.8333333, 0.5, 1.0]),
        ([127, 127, 127], [0, 32639, 0], [32636, 1, -3], [0.49803922, 0.0, 0.49803922, 0.0]),
        ([128, 128, 128], [0, 32897, 0], [32893, 0, -3], [0.5019608, 0.0, 0.5019608, 0.0]),
        ([1, 2, 3], [13762560, 514, 32768], [467, -236, 25], [0.0071176477, 0.5833333, 0.007843138, 0.0001230296]),
        ([200, 100, 50], [1310720, 32125, 39322], [31910, 19451, 1427], [0.48705882, 0.05555555, 0.49019608, 0.5767013]),
        ([10, 250, 130], [9830400, 33411, 62915], [42280, -26832, -22640], [0.64533335, 0.41666666, 0.50980395, 0.922722]),
        ([254, 0, 1], [23577480, 32639, 65536], [19541, 38817, 13873], [0.29827452, 0.9993439, 0.49803922, 0.99217224]),
        ([17, 17, 18], [15728640, 4498, 1872], [4398, -83, 79], [0.067113735, 0.6666667, 0.068627454, 0.0005382545]),
        ([90, 200, 90], [7864320, 37266, 32768], [39712, -7749, -14780], [0.6061569, 0.33333334, 0.5686275, 0.37216458]),
    ];

    /// Three fixed numbers, and what they are as HLS and as YIQ: in 8 bits, then
    /// in 16.
    type Back = ([i32; 3], [u8; 3], [u8; 3], [u16; 3], [u16; 3]);

    #[rustfmt::skip]
    const BACK: [Back; 9] = [
        ([0, 32768, 65536], [255, 0, 0], [255, 0, 255], [32768, 0, 0], [32768, 0, 32768]),
        ([21845, 32768, 65536], [255, 1, 0], [255, 0, 255], [32768, 182, 0], [32768, 0, 32768]),
        ([43690, 16384, 32768], [96, 33, 32], [255, 70, 255], [12288, 4187, 4096], [32768, 8994, 32768]),
        ([65536, 32768, 65536], [255, 4, 0], [255, 55, 255], [32768, 546, 0], [32768, 7066, 32768]),
        ([-10000, 32768, 65536], [255, 0, 1], [241, 0, 254], [32768, 0, 83], [31015, 0, 32662]),
        ([80000, 70000, 65536], [255, 33, 34], [255, 72, 255], [32768, 37141, 37232], [32768, 9240, 32768]),
        ([30000, 40000, 0], [156, 156, 156], [255, 74, 0], [20000, 20000, 20000], [32768, 9566, 0]),
        ([30000, 40000, 90000], [36, 21, 19], [255, 0, 255], [37534, 2733, 2466], [32768, 0, 32768]),
        ([30000, -500, -500], [254, 254, 254], [114, 119, 116], [65288, 65284, 65284], [14606, 15230, 14851]),
    ];

    /// The same in float.
    #[rustfmt::skip]
    const BACK_FLOAT: [([i32; 3], [f32; 3], [f32; 3]); 9] = [
        ([0, 32768, 65536], [1.00000, 0.00000, 0.00000], [1.09910, -0.78435, 1.14935]),
        ([21845, 32768, 65536], [1.00000, 0.00556, 0.00000], [1.43243, -0.45102, 1.48268]),
        ([43690, 16384, 32768], [0.37500, 0.12778, 0.12500], [1.21621, 0.27448, 1.24133]),
        ([65536, 32768, 65536], [1.00000, 0.01667, 0.00000], [2.09910, 0.21565, 2.14935]),
        ([-10000, 32768, 65536], [1.00000, 0.00000, 0.00254], [0.94651, -0.93694, 0.99676]),
        ([80000, 70000, 65536], [1.00000, 1.13346, 1.13623], [2.86303, 0.28200, 1.74212]),
        ([30000, 40000, 0], [0.61035, 0.61035, 0.61035], [1.04138, 0.29193, -0.21686]),
        ([30000, 40000, 90000], [1.14545, 0.08342, 0.07525], [1.89420, -0.59865, 2.12048]),
        ([30000, -500, -500], [-0.00757, -0.00769, -0.00769], [0.44573, 0.46478, 0.45321]),
    ];

    const NONE: ae::PF_ProgPtr = std::ptr::null_mut();

    macro_rules! ask {
        ($suite:expr, $pixel:expr, $answer:ty) => {{
            let (s, mut p) = (&$suite, $pixel);
            let (mut hls, mut yiq, mut four) = ([0; 3], [0; 3], [<$answer>::default(); 4]);
            // SAFETY: valid pixels and out values for each call.
            unsafe {
                s.RGBtoHLS.unwrap()(NONE, &mut p, hls.as_mut_ptr());
                s.RGBtoYIQ.unwrap()(NONE, &mut p, yiq.as_mut_ptr());
                s.Luminance.unwrap()(NONE, &mut p, &mut four[0]);
                s.Hue.unwrap()(NONE, &mut p, &mut four[1]);
                s.Lightness.unwrap()(NONE, &mut p, &mut four[2]);
                s.Saturation.unwrap()(NONE, &mut p, &mut four[3]);
            }
            (hls, yiq, four)
        }};
    }

    #[test]
    fn colors_are_told_as_in_ae() {
        for (rgb, hls, yiq, four) in EIGHT {
            let [red, green, blue] = rgb;
            let p = ae::PF_Pixel {
                alpha: 128,
                red,
                green,
                blue,
            };
            assert_eq!(ask!(COLOR_SUITE8, p, i32), (hls, yiq, four), "{rgb:?}");
            assert_eq!(ask!(CALLBACKS8, p, i32), (hls, yiq, four), "{rgb:?}");
        }
        for (rgb, hls, yiq, four) in SIXTEEN {
            let [red, green, blue] = rgb.map(|v| ((u32::from(v) * 32768 + 127) / 255) as u16);
            let p = ae::PF_Pixel16 {
                alpha: 16384,
                red,
                green,
                blue,
            };
            assert_eq!(ask!(COLOR_SUITE16, p, i32), (hls, yiq, four), "{rgb:?}");
        }
        for (rgb, hls, yiq, four) in FLOAT {
            let [red, green, blue] = rgb.map(|v| f32::from(v) / 255.0);
            let p = ae::PF_PixelFloat {
                alpha: 0.5,
                red,
                green,
                blue,
            };
            let got = ask!(COLOR_SUITE_FLOAT, p, f32);
            assert_eq!((got.0, got.1), (hls, yiq), "{rgb:?}");
            let near = got.2.iter().zip(four).all(|(a, b)| (a - b).abs() < 1e-6);
            assert!(near, "{rgb:?}: {:?}, not {four:?}", got.2);
        }
    }

    #[test]
    fn colors_come_back_as_in_ae() {
        for (from, hls, yiq, hls16, yiq16) in BACK {
            let mut v = from;
            let mut p = ae::PF_Pixel {
                alpha: 77,
                red: 9,
                green: 9,
                blue: 9,
            };
            let mut deep = ae::PF_Pixel16 {
                alpha: 77,
                red: 9,
                green: 9,
                blue: 9,
            };
            // SAFETY: valid values and out pixels for each call.
            unsafe {
                COLOR_SUITE8.HLStoRGB.unwrap()(NONE, v.as_mut_ptr(), &mut p);
                assert_eq!((p.alpha, [p.red, p.green, p.blue]), (77, hls), "{from:?}");
                COLOR_SUITE8.YIQtoRGB.unwrap()(NONE, v.as_mut_ptr(), &mut p);
                assert_eq!([p.red, p.green, p.blue], yiq, "{from:?}");
                COLOR_SUITE16.HLStoRGB.unwrap()(NONE, v.as_mut_ptr(), &mut deep);
                assert_eq!([deep.red, deep.green, deep.blue], hls16, "{from:?}");
                COLOR_SUITE16.YIQtoRGB.unwrap()(NONE, v.as_mut_ptr(), &mut deep);
                assert_eq!([deep.red, deep.green, deep.blue], yiq16, "{from:?}");
            }
        }
        for (from, hls, yiq) in BACK_FLOAT {
            let mut v = from;
            let mut p = ae::PF_PixelFloat {
                alpha: 0.5,
                red: 9.0,
                green: 9.0,
                blue: 9.0,
            };
            let near = |p: &ae::PF_PixelFloat, want: [f32; 3]| {
                let got = [p.red, p.green, p.blue];
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1.1e-5)
            };
            // SAFETY: as above.
            unsafe {
                COLOR_SUITE_FLOAT.HLStoRGB.unwrap()(NONE, v.as_mut_ptr(), &mut p);
                assert!(near(&p, hls), "{from:?}: {p:?}, not {hls:?}");
                COLOR_SUITE_FLOAT.YIQtoRGB.unwrap()(NONE, v.as_mut_ptr(), &mut p);
                assert!(near(&p, yiq), "{from:?}: {p:?}, not {yiq:?}");
            }
        }
    }

    #[test]
    fn no_pixel_is_refused() {
        let mut v: ae::A_long = 0;
        // SAFETY: a null pixel, which is asked about.
        let err = unsafe { COLOR_SUITE8.Hue.unwrap()(NONE, std::ptr::null_mut(), &mut v) };
        assert_eq!(err, ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
}
