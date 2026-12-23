//! CMYK through the ICC profile a PDF embeds (Illustrator embeds the document's), as
//! Illustrator shows it on screen: relative colorimetric with black point compensation.
//!
//! Reads the lookup tables of version 2 profiles (`mft1`, `mft2`), which all printing
//! profiles in use have. Anything else is `None` and stays the plain formula.

use std::sync::Arc;

/// An `lut8Type` or `lut16Type` table, its values 0 to 1.
#[derive(Debug)]
struct Table {
    inputs: usize,
    grid: usize,
    /// `size` entries for each input and each of the three or four outputs.
    before: Vec<f32>,
    after: Vec<f32>,
    size: [usize; 2],
    outputs: usize,
    values: Vec<f32>,
    /// Of a 16-bit table: L* and a*, b* end at 0xFF00.
    wide: bool,
}

/// A CMYK profile.
#[derive(Clone, Debug)]
pub(crate) struct Cmyk {
    to_lab: Arc<Table>,
    /// The Y of the darkest it prints, of white 1.
    black: f64,
}

fn number(d: &[u8], at: usize, bytes: usize) -> Option<usize> {
    let b = d.get(at..at + bytes)?;
    Some(b.iter().fold(0, |n, b| n << 8 | usize::from(*b)))
}

impl Table {
    fn read(d: &[u8], inputs: usize, outputs: usize) -> Option<Table> {
        let wide = match d.get(..4)? {
            b"mft1" => false,
            b"mft2" => true,
            _ => return None,
        };
        if number(d, 8, 1)? != inputs || number(d, 9, 1)? != outputs {
            return None;
        }
        let grid = number(d, 10, 1)?;
        let (size, start) = if wide {
            ([number(d, 48, 2)?, number(d, 50, 2)?], 52)
        } else {
            ([256, 256], 48)
        };
        if grid < 2 || size[0] < 2 || size[1] < 2 {
            return None;
        }
        let counts = [
            inputs * size[0],
            grid.checked_pow(inputs as u32)?.checked_mul(outputs)?,
            outputs * size[1],
        ];
        let width = if wide { 2 } else { 1 };
        let mut at = start;
        let mut parts = counts.map(|n| {
            let bytes = d.get(at..at + n * width);
            at += n * width;
            bytes.map(|b| match wide {
                true => (b.as_chunks::<2>().0.iter())
                    .map(|b| f32::from(u16::from_be_bytes(*b)) / 65535.0)
                    .collect(),
                false => b
                    .iter()
                    .map(|b| f32::from(*b) / 255.0)
                    .collect::<Vec<f32>>(),
            })
        });
        Some(Table {
            inputs,
            grid,
            before: parts[0].take()?,
            values: parts[1].take()?,
            after: parts[2].take()?,
            size,
            outputs,
            wide,
        })
    }

    fn curve(values: &[f32], x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0) * (values.len() - 1) as f64;
        let i = (x as usize).min(values.len() - 2);
        let (a, b) = (f64::from(values[i]), f64::from(values[i + 1]));
        a + (b - a) * (x - i as f64)
    }

    fn eval(&self, input: &[f64]) -> Vec<f64> {
        // The corner of the cell and how far into it, on each axis.
        let axes: Vec<(usize, f64)> = (0..self.inputs)
            .map(|i| {
                let c = &self.before[i * self.size[0]..(i + 1) * self.size[0]];
                let x = Self::curve(c, input[i]) * (self.grid - 1) as f64;
                let at = (x as usize).min(self.grid - 2);
                (at, x - at as f64)
            })
            .collect();
        let mut out = vec![0.0; self.outputs];
        for corner in 0..1usize << self.inputs {
            let (mut at, mut weight) = (0, 1.0);
            for (i, (cell, part)) in axes.iter().enumerate() {
                let up = corner >> i & 1;
                at = at * self.grid + cell + up;
                weight *= if up == 1 { *part } else { 1.0 - part };
            }
            if weight > 0.0 {
                for (o, v) in out.iter_mut().zip(&self.values[at * self.outputs..]) {
                    *o += weight * f64::from(*v);
                }
            }
        }
        for (i, o) in out.iter_mut().enumerate() {
            let c = &self.after[i * self.size[1]..(i + 1) * self.size[1]];
            *o = Self::curve(c, *o);
        }
        out
    }
}

/// D50, the white of profiles.
const WHITE: [f64; 3] = [0.9642, 1.0, 0.8249];

fn lab_to_xyz([l, a, b]: [f64; 3]) -> [f64; 3] {
    let y = (l + 16.0) / 116.0;
    let f = |t: f64| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            (t - 4.0 / 29.0) * 108.0 / 841.0
        }
    };
    [
        WHITE[0] * f(y + a / 500.0),
        WHITE[1] * f(y),
        WHITE[2] * f(y - b / 200.0),
    ]
}

impl Cmyk {
    pub fn read(profile: &[u8]) -> Option<Cmyk> {
        if profile.get(16..24)? != b"CMYKLab " {
            return None;
        }
        let tag = |name: &[u8]| {
            let n = number(profile, 128, 4)?.min(256);
            let entry = (0..n).map(|i| 132 + i * 12);
            let at = entry
                .into_iter()
                .find(|&at| profile.get(at..at + 4) == Some(name))?;
            let (start, size) = (number(profile, at + 4, 4)?, number(profile, at + 8, 4)?);
            profile.get(start..start.checked_add(size)?)
        };
        // (The relative colorimetric one; a profile with one table has that one.)
        let to_lab = tag(b"A2B1").or_else(|| tag(b"A2B0"))?;
        let to_lab = Table::read(to_lab, 4, 3)?;
        let mut out = Cmyk {
            to_lab: Arc::new(to_lab),
            black: 0.0,
        };
        // The darkest it prints: what black becomes in the profile's own inks.
        let inks = tag(b"B2A0").and_then(|t| Table::read(t, 3, 4)).map(|t| {
            let middle = if t.wide {
                32768.0 / 65535.0
            } else {
                128.0 / 255.0
            };
            t.eval(&[0.0, middle, middle])
        });
        let inks = inks.unwrap_or_else(|| vec![1.0; 4]);
        let [l, ..] = out.lab([inks[0], inks[1], inks[2], inks[3]]);
        out.black = lab_to_xyz([l.min(50.0), 0.0, 0.0])[1];
        Some(out)
    }

    fn lab(&self, inks: [f64; 4]) -> [f64; 3] {
        let v = self.to_lab.eval(&inks);
        let wide = self.to_lab.wide;
        let scale = if wide { 65535.0 / 65280.0 } else { 1.0 };
        let ab = |v: f64| v * scale * 255.0 - 128.0;
        [v[0] * scale * 100.0, ab(v[1]), ab(v[2])]
    }

    /// sRGB, 0 to 1.
    pub fn to_rgb(&self, inks: [f64; 4]) -> [f64; 3] {
        let xyz = lab_to_xyz(self.lab(inks));
        let [x, y, z] = [0, 1, 2].map(|i| {
            let v = xyz[i] / WHITE[i];
            WHITE[i] * (v - self.black) / (1.0 - self.black)
        });
        let linear = [
            3.134_136 * x - 1.617_386 * y - 0.490_662 * z,
            -0.978_795 * x + 1.916_254 * y + 0.033_443 * z,
            0.071_955 * x - 0.228_977 * y + 1.405_386 * z,
        ];
        linear.map(|v| {
            let v = v.clamp(0.0, 1.0);
            if v <= 0.003_130_8 {
                12.92 * v
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile of one 16-bit table with two steps an ink: neutral, L* 100 without ink, less
    /// 60 for full black and 10 for each of the others.
    fn profile() -> Vec<u8> {
        let be = |v: u32| v.to_be_bytes();
        let mut table = b"mft2\0\0\0\0\x04\x03\x02\0".to_vec();
        table.extend([0; 36]);
        table.extend([0, 2, 0, 2]);
        let line = [0_u16, 65535];
        let curve = |out: &mut Vec<u8>| line.iter().for_each(|v| out.extend(v.to_be_bytes()));
        (0..4).for_each(|_| curve(&mut table));
        for corner in 0..16_u32 {
            // (The first ink changes slowest.)
            let ink = |i: u32| f64::from(corner >> (3 - i) & 1);
            let l = 100.0 - 60.0 * ink(3) - 10.0 * (ink(0) + ink(1) + ink(2));
            for v in [l / 100.0 * 65280.0, 32768.0, 32768.0] {
                table.extend((v as u16).to_be_bytes());
            }
        }
        (0..3).for_each(|_| curve(&mut table));
        let mut out = vec![0; 16];
        out.extend(b"CMYKLab ");
        out.resize(128, 0);
        out.extend(be(1));
        out.extend(b"A2B1");
        out.extend(be(144));
        out.extend(be(table.len() as u32));
        out.extend(table);
        out
    }

    /// White paper is white and all inks are black, whatever the profile prints them as; what
    /// lies between is its lightness, moved as much.
    #[test]
    fn a_profile_gives_the_colours() {
        let cmyk = Cmyk::read(&profile()).unwrap();
        let grey = |inks| {
            let [r, g, b] = cmyk.to_rgb(inks);
            assert!((r - g).abs() < 2e-3 && (g - b).abs() < 2e-3, "{r} {g} {b}");
            g
        };
        assert!((grey([0.0; 4]) - 1.0).abs() < 1e-3);
        assert!(grey([1.0; 4]).abs() < 1e-3);
        // Half black: L* 70, a Y of 0.4072, above the 0.0112 of L* 10.
        let y = (0.4072_f64 - 0.01126) / (1.0 - 0.01126);
        let want = 1.055 * y.powf(1.0 / 2.4) - 0.055;
        let got = grey([0.0, 0.0, 0.0, 0.5]);
        assert!((got - want).abs() < 2e-3, "{got}, {want}");
    }

    #[test]
    fn damaged_profiles_are_left_out() {
        let good = profile();
        for end in 0..good.len() {
            assert!(Cmyk::read(&good[..end]).is_none(), "{end}");
        }
        let rgb = [&good[..16], b"RGB XYZ ", &good[24..]].concat();
        assert!(Cmyk::read(&rgb).is_none());
    }
}
