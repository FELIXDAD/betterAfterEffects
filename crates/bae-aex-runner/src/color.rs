//! The colour conversions AE gives plug-ins: `in_data->utils->colorCB`
//! and the PF Color, Color16 and ColorFloat suites (RGB to and from HLS
//! and YIQ, luminance, hue, lightness, saturation), as the SDK guide
//! documents them for 8 bits:
//!
//! - HLS: hue, lightness and saturation each 0 to 1 in fixed point (hue 0
//!   is red, 1/3 green, 2/3 blue).
//! - YIQ: Y 0 to 1, I −0.5959 to 0.5959, Q −0.5227 to 0.5227, in fixed
//!   point (NTSC).
//! - Luminance: 100 times the luminance, 0 to 25500; hue: the angle mapped
//!   to 0–255; lightness and saturation 0–255.
//!
//! 16 bits answer on their own scale (0 to 32768, luminance times 100);
//! float in 0 to 1.

use after_effects_sys as ae;

/// Hue, lightness and saturation (each 0–1) of `rgb` (0–1).
fn rgb_to_hls([r, g, b]: [f64; 3]) -> [f64; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d <= f64::EPSILON {
        return [0.0, l, 0.0];
    }
    let s = if l <= 0.5 {
        d / (max + min)
    } else {
        d / (2.0 - max - min)
    };
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        2.0 + (b - r) / d
    } else {
        4.0 + (r - g) / d
    };
    [(h / 6.0).rem_euclid(1.0), l, s]
}

/// RGB (0–1) of hue, lightness and saturation (each 0–1).
fn hls_to_rgb([h, l, s]: [f64; 3]) -> [f64; 3] {
    if s <= 0.0 {
        return [l, l, l];
    }
    let q = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |t: f64| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

/// NTSC YIQ of `rgb` (0–1).
fn rgb_to_yiq([r, g, b]: [f64; 3]) -> [f64; 3] {
    [
        0.299 * r + 0.587 * g + 0.114 * b,
        0.596 * r - 0.274 * g - 0.322 * b,
        0.211 * r - 0.523 * g + 0.312 * b,
    ]
}

/// RGB (0–1) of NTSC YIQ.
fn yiq_to_rgb([y, i, q]: [f64; 3]) -> [f64; 3] {
    [
        y + 0.956 * i + 0.621 * q,
        y - 0.272 * i - 0.647 * q,
        y - 1.106 * i + 1.703 * q,
    ]
}

fn fixed(v: f64) -> ae::PF_Fixed {
    (v * 65536.0).round() as ae::PF_Fixed
}

fn unfixed(v: ae::PF_Fixed) -> f64 {
    f64::from(v) / 65536.0
}

/// A pixel type the conversions work on: its channels in 0–1 and the
/// scale of its whole-number answers.
trait Pixel {
    /// What luminance, hue, lightness and saturation answer in.
    type Answer;
    fn rgb(&self) -> [f64; 3];
    /// Sets red, green and blue (0–1); alpha stays.
    fn set_rgb(&mut self, rgb: [f64; 3]);
    /// `v` (0–1) as an answer; luminance is `times` (100) as much.
    fn answer(v: f64, times: f64) -> Self::Answer;
}

impl Pixel for ae::PF_Pixel {
    type Answer = ae::A_long;
    fn rgb(&self) -> [f64; 3] {
        [self.red, self.green, self.blue].map(|c| f64::from(c) / 255.0)
    }
    fn set_rgb(&mut self, [r, g, b]: [f64; 3]) {
        let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        (self.red, self.green, self.blue) = (c(r), c(g), c(b));
    }
    fn answer(v: f64, times: f64) -> ae::A_long {
        (v * 255.0 * times).round() as ae::A_long
    }
}

impl Pixel for ae::PF_Pixel16 {
    type Answer = ae::A_long;
    fn rgb(&self) -> [f64; 3] {
        [self.red, self.green, self.blue].map(|c| f64::from(c) / 32768.0)
    }
    fn set_rgb(&mut self, [r, g, b]: [f64; 3]) {
        let c = |v: f64| (v.clamp(0.0, 1.0) * 32768.0).round() as u16;
        (self.red, self.green, self.blue) = (c(r), c(g), c(b));
    }
    fn answer(v: f64, times: f64) -> ae::A_long {
        (v * 32768.0 * times).round() as ae::A_long
    }
}

impl Pixel for ae::PF_PixelFloat {
    type Answer = f32;
    fn rgb(&self) -> [f64; 3] {
        [self.red, self.green, self.blue].map(f64::from)
    }
    fn set_rgb(&mut self, [r, g, b]: [f64; 3]) {
        (self.red, self.green, self.blue) = (r as f32, g as f32, b as f32);
    }
    fn answer(v: f64, _: f64) -> f32 {
        v as f32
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
                        p.set_rgb(hls_to_rgb(hls.map(unfixed)));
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
                        let out = rgb_to_yiq(p.rgb()).map(fixed);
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
                        p.set_rgb(yiq_to_rgb(yiq.map(unfixed)));
                        ae::PF_Err_NONE as ae::PF_Err
                    }
                    _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
                }
            }

            /// One whole-number answer about a pixel.
            fn answer(rgb: *mut P, out: *mut A, f: impl Fn([f64; 3]) -> A) -> ae::PF_Err {
                // SAFETY: the plug-in's pixel and out value.
                match unsafe { (rgb.as_ref(), out.as_mut()) } {
                    (Some(p), Some(out)) => {
                        *out = f(p.rgb());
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
                answer(rgb, out, |c| P::answer(rgb_to_yiq(c)[0], 100.0))
            }

            unsafe extern "C" fn hue_(_: ae::PF_ProgPtr, rgb: *mut P, out: *mut A) -> ae::PF_Err {
                answer(rgb, out, |c| P::answer(rgb_to_hls(c)[0], 1.0))
            }

            unsafe extern "C" fn lightness_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                out: *mut A,
            ) -> ae::PF_Err {
                answer(rgb, out, |c| P::answer(rgb_to_hls(c)[1], 1.0))
            }

            unsafe extern "C" fn saturation_(
                _: ae::PF_ProgPtr,
                rgb: *mut P,
                out: *mut A,
            ) -> ae::PF_Err {
                answer(rgb, out, |c| P::answer(rgb_to_hls(c)[2], 1.0))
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

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    /// HLS and YIQ as the SDK defines them, and back.
    #[test]
    fn conversions_follow_the_sdk() {
        assert!(near(rgb_to_hls([1.0, 0.0, 0.0]), [0.0, 0.5, 1.0]));
        assert!(near(rgb_to_hls([0.0, 1.0, 0.0]), [1.0 / 3.0, 0.5, 1.0]));
        assert!(near(rgb_to_hls([0.0, 0.0, 1.0]), [2.0 / 3.0, 0.5, 1.0]));
        assert!(near(rgb_to_hls([0.5, 0.5, 0.5]), [0.0, 0.5, 0.0]));
        for rgb in [
            [0.2, 0.4, 0.9],
            [0.9, 0.1, 0.3],
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
        ] {
            assert!(near(hls_to_rgb(rgb_to_hls(rgb)), rgb), "{rgb:?}");
            let back = yiq_to_rgb(rgb_to_yiq(rgb));
            assert!(
                back.iter().zip(rgb).all(|(x, y)| (x - y).abs() < 2e-3),
                "{rgb:?}"
            );
        }
        assert!((rgb_to_yiq([1.0, 1.0, 1.0])[0] - 1.0).abs() < 1e-9);
    }

    /// The 8-bit answers on the SDK's scales: luminance times 100 (0 to
    /// 25500), hue, lightness and saturation 0 to 255; HLS in fixed point.
    #[test]
    fn eight_bit_answers_are_on_the_sdks_scales() {
        let s = &COLOR_SUITE8;
        let mut white = ae::PF_Pixel {
            alpha: 255,
            red: 255,
            green: 255,
            blue: 255,
        };
        let mut red = ae::PF_Pixel {
            alpha: 128,
            red: 255,
            green: 0,
            blue: 0,
        };
        let mut v: ae::A_long = 0;
        let r = std::ptr::null_mut();
        // SAFETY: valid pixels and out values for each call.
        unsafe {
            s.Luminance.unwrap()(r, &mut white, &mut v);
            assert_eq!(v, 25500);
            s.Lightness.unwrap()(r, &mut red, &mut v);
            assert_eq!(v, 128);
            s.Saturation.unwrap()(r, &mut red, &mut v);
            assert_eq!(v, 255);
            let mut blue = ae::PF_Pixel {
                alpha: 255,
                red: 0,
                green: 0,
                blue: 255,
            };
            s.Hue.unwrap()(r, &mut blue, &mut v);
            assert_eq!(v, 170);
            let mut hls = [0; 3];
            s.RGBtoHLS.unwrap()(r, &mut red, hls.as_mut_ptr());
            assert_eq!(hls, [0, 32768, 65536]);
            // Back to RGB: the colour, its alpha kept.
            let mut out = ae::PF_Pixel {
                alpha: 77,
                red: 0,
                green: 0,
                blue: 0,
            };
            s.HLStoRGB.unwrap()(r, hls.as_mut_ptr(), &mut out);
            assert_eq!((out.alpha, out.red, out.green, out.blue), (77, 255, 0, 0));
            // In-data callbacks answer the same.
            CALLBACKS8.Luminance.unwrap()(r, &mut white, &mut v);
            assert_eq!(v, 25500);
            // No pixel: refused.
            assert_eq!(
                s.Hue.unwrap()(r, std::ptr::null_mut(), &mut v),
                ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err
            );
        }
    }

    /// 16 bits answer on their scale, float in 0 to 1.
    #[test]
    fn deep_answers_are_on_their_scales() {
        let r = std::ptr::null_mut();
        let mut v: ae::A_long = 0;
        let mut f = 0f32;
        let mut white16 = ae::PF_Pixel16 {
            alpha: 32768,
            red: 32768,
            green: 32768,
            blue: 32768,
        };
        let mut grey = ae::PF_PixelFloat {
            alpha: 1.0,
            red: 0.25,
            green: 0.25,
            blue: 0.25,
        };
        // SAFETY: valid pixels and out values for each call.
        unsafe {
            COLOR_SUITE16.Lightness.unwrap()(r, &mut white16, &mut v);
            assert_eq!(v, 32768);
            COLOR_SUITE_FLOAT.Luminance.unwrap()(r, &mut grey, &mut f);
            assert!((f - 0.25).abs() < 1e-6);
        }
    }
}
