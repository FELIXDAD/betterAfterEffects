//! AE Curves' settings as BAE keeps them in the Curves parameter: a
//! `FloatList` of `[channel, x, y]` triples, 0–1 values. The curve tool keeps
//! up to [`MAX_POINTS`] points per channel (channels 0–4 = RGB, Red, Green,
//! Blue, Alpha; a channel left out is the identity). The pencil keeps a
//! 256-entry map per channel (channels 5–9), all five written so the mode is
//! known. Open/Save read and write Photoshop's .acv and .amp files as AE 26.2
//! does (five curves or maps: RGB, Red, Green, Blue, Alpha).

use bae_model::Value;

/// RGB, Red, Green, Blue, Alpha.
pub const CHANNELS: usize = 5;
/// AE keeps at most 16 points per channel, the ends included.
pub const MAX_POINTS: usize = 16;
/// Entries of a pencil map.
pub const MAP_LEN: usize = 256;

/// Channel offset of the pencil maps in the parameter.
const MAP_CHANNEL: f64 = 5.0;
/// The identity curve.
const IDENTITY: [[f64; 2]; 2] = [[0.0, 0.0], [1.0, 1.0]];

/// One mode's settings for every channel.
#[derive(Clone, Debug, PartialEq)]
pub enum CurveSettings {
    /// The curve tool: sorted points per channel.
    Points([Vec<[f64; 2]>; CHANNELS]),
    /// The pencil: a map per channel.
    Map(Box<[[f64; MAP_LEN]; CHANNELS]>),
}

impl Default for CurveSettings {
    fn default() -> Self {
        Self::Points(std::array::from_fn(|_| IDENTITY.to_vec()))
    }
}

fn identity_map() -> [f64; MAP_LEN] {
    std::array::from_fn(|i| i as f64 / 255.0)
}

/// AE's values are whole steps of 1/255.
fn step(v: f64) -> f64 {
    (v.clamp(0.0, 1.0) * 255.0).round() / 255.0
}

impl CurveSettings {
    /// The settings in the Curves parameter (the identity when unset).
    pub fn from_value(value: Option<&Value>) -> Self {
        let Some(Value::FloatList(list)) = value else {
            return Self::default();
        };
        let triples = list.as_chunks::<3>().0;
        if triples.iter().any(|t| t[0] >= MAP_CHANNEL) {
            let mut maps = Box::new([identity_map(); CHANNELS]);
            for &[ch, x, y] in triples {
                let ch = ch - MAP_CHANNEL;
                if (0.0..CHANNELS as f64).contains(&ch) {
                    let i = (x * 255.0).round().clamp(0.0, 255.0) as usize;
                    maps[ch as usize][i] = y;
                }
            }
            return Self::Map(maps);
        }
        let mut points: [Vec<[f64; 2]>; CHANNELS] = Default::default();
        for &[ch, x, y] in triples {
            if (0.0..CHANNELS as f64).contains(&ch) {
                points[ch as usize].push([x, y]);
            }
        }
        for p in &mut points {
            p.sort_by(|a, b| a[0].total_cmp(&b[0]));
            if p.len() < 2 {
                *p = IDENTITY.to_vec();
            }
        }
        Self::Points(points)
    }

    /// The parameter value: identity curves are left out; maps are all kept.
    pub fn to_value(&self) -> Value {
        let mut out = Vec::new();
        match self {
            Self::Points(points) => {
                for (ch, p) in points.iter().enumerate() {
                    if p.as_slice() != IDENTITY {
                        for &[x, y] in p {
                            out.extend([ch as f64, x, y]);
                        }
                    }
                }
            }
            Self::Map(maps) => {
                for (ch, map) in maps.iter().enumerate() {
                    for (i, &y) in map.iter().enumerate() {
                        out.extend([ch as f64 + MAP_CHANNEL, i as f64 / 255.0, y]);
                    }
                }
            }
        }
        Value::FloatList(out)
    }

    /// Whether the pencil drew the settings (maps, not points).
    pub fn is_pencil(&self) -> bool {
        matches!(self, Self::Map(_))
    }

    /// Whether `channel` changes nothing.
    pub fn is_identity(&self, channel: usize) -> bool {
        match self {
            Self::Points(p) => p[channel].as_slice() == IDENTITY,
            Self::Map(m) => m[channel] == identity_map(),
        }
    }

    /// The channel as 1024 output values over the input range (what the
    /// effect applies and the graph draws).
    pub fn samples(&self, channel: usize) -> [f64; 1024] {
        match self {
            Self::Points(p) => super::curves::samples(&mut p[channel].clone()),
            Self::Map(m) => {
                let map = &m[channel];
                std::array::from_fn(|k| {
                    let x = k as f64 * 255.0 / 1023.0;
                    let i = (x as usize).min(MAP_LEN - 2);
                    let t = x - i as f64;
                    map[i] * (1.0 - t) + map[i + 1] * t
                })
            }
        }
    }

    /// The channel as the effect draws it: [`Self::samples`], and in 32 bpc
    /// (`float`) with what lies past black and white.
    pub(super) fn sampled(&self, channel: usize, float: bool) -> super::curves::Sampled {
        match self {
            Self::Points(p) => super::curves::spline(&mut p[channel].clone(), float),
            Self::Map(_) => {
                let values = self.samples(channel);
                let step = |i: usize| (values[i + 1] - values[i]) * 1023.0;
                super::curves::Sampled {
                    values,
                    ends: [step(0), step(1022)],
                }
            }
        }
    }

    /// The channel as AE's 256-entry table (whole steps): a curve's spline
    /// sampled at each input level, or the map.
    pub fn table(&self, channel: usize) -> [f64; MAP_LEN] {
        match self {
            Self::Points(p) => {
                let curve = super::curves::samples(&mut p[channel].clone());
                // Input level i is sample i * 1023 / 255 (exactly a sample).
                std::array::from_fn(|i| step(curve[i * 1023 / 255]))
            }
            Self::Map(m) => m[channel],
        }
    }

    /// AE's pencil: every channel becomes its table.
    pub fn to_pencil(&self) -> Self {
        match self {
            Self::Points(_) => Self::Map(Box::new(std::array::from_fn(|ch| self.table(ch)))),
            Self::Map(_) => self.clone(),
        }
    }

    /// AE's curve tool after the pencil: every channel becomes nine points,
    /// the map at input levels 0, 32, 64, 96, 128, 159, 191, 223 and 255.
    pub fn to_points(&self) -> Self {
        match self {
            Self::Points(_) => self.clone(),
            Self::Map(m) => Self::Points(std::array::from_fn(|ch| {
                (0..=8)
                    .map(|k| {
                        let i = (k as f64 * 255.0 / 8.0).round() as usize;
                        [i as f64 / 255.0, m[ch][i]]
                    })
                    .collect()
            })),
        }
    }

    /// Reset: the channel becomes the identity (in the current mode).
    pub fn reset(&mut self, channel: usize) {
        match self {
            Self::Points(p) => p[channel] = IDENTITY.to_vec(),
            Self::Map(m) => m[channel] = identity_map(),
        }
    }

    /// AE's Smooth, pressed `presses` times in a row: the channel's map (a
    /// curve becomes the pencil first) blurred by a Gaussian of σ 12.4 levels
    /// cut at 32 levels, σ and reach growing with each press (measured in
    /// AE 26.2: the first press exactly, later ones within 2 levels). The
    /// ends stay put: the map is mirrored through them.
    pub fn smooth(&self, channel: usize, presses: u32) -> Self {
        let Self::Map(mut maps) = self.to_pencil() else {
            unreachable!("to_pencil makes maps")
        };
        let n = f64::from(presses.max(1));
        let (sigma, reach) = (12.4 * n, 32 * presses.max(1) as i64);
        let weights: Vec<f64> = (-reach..=reach)
            .map(|d| (-0.5 * (d as f64 / sigma).powi(2)).exp())
            .collect();
        let total: f64 = weights.iter().sum();
        let map = maps[channel];
        let at = |x: i64| -> f64 {
            let last = MAP_LEN as i64 - 1;
            if x < 0 {
                2.0 * map[0] - map[(-x).min(last) as usize]
            } else if x > last {
                2.0 * map[last as usize] - map[(2 * last - x).max(0) as usize]
            } else {
                map[x as usize]
            }
        };
        maps[channel] = std::array::from_fn(|i| {
            let sum: f64 = (-reach..=reach)
                .zip(&weights)
                .map(|(d, w)| at(i as i64 + d) * w)
                .sum();
            step(sum / total)
        });
        Self::Map(maps)
    }

    /// AE's Auto for `channel`, from the effect input's histogram (`bins`:
    /// red, green, blue, alpha counts per level; RGB uses the three colour
    /// channels together). The input's darkest and lightest levels (0.1 %
    /// of the pixels clipped at each end) stretch to 0 and 255, and the
    /// channel becomes nine points as AE writes them; the other channels
    /// keep their curves as nine points too. AE 26.2 bends the stretch (by
    /// up to 22 levels on the measured inputs; `docs/effects/ae-accuracy.md`).
    pub fn auto(&self, channel: usize, bins: &[[u32; MAP_LEN]; 4]) -> Self {
        let counts: Vec<u64> = (0..MAP_LEN)
            .map(|i| match channel {
                0 => (0..3).map(|c| u64::from(bins[c][i])).sum(),
                4 => u64::from(bins[3][i]),
                c => u64::from(bins[c - 1][i]),
            })
            .collect();
        let total: u64 = counts.iter().sum();
        let clip = total / 1000;
        // The first level from either end past the clipped pixels.
        let edge = |order: &[usize]| {
            let mut seen = 0;
            order.iter().copied().find(|&i| {
                seen += counts[i];
                seen > clip
            })
        };
        let up: Vec<usize> = (0..MAP_LEN).collect();
        let down: Vec<usize> = (0..MAP_LEN).rev().collect();
        let (Some(lo), Some(hi)) = (edge(&up), edge(&down)) else {
            return self.clone();
        };
        let (lo, hi) = (lo as f64, hi as f64);
        let Self::Points(mut points) = self.to_pencil().to_points() else {
            unreachable!("to_points makes points")
        };
        points[channel] = (0..=8)
            .map(|k| {
                let x = (k as f64 * 255.0 / 8.0).round();
                let y = if hi > lo {
                    ((x - lo) / (hi - lo)).clamp(0.0, 1.0)
                } else if x < lo {
                    0.0
                } else {
                    1.0
                };
                [x / 255.0, step(y)]
            })
            .collect();
        Self::Points(points)
    }

    /// A Photoshop/AE curves file (.acv): version, count, then per curve its
    /// point count and (output, input) pairs, big-endian 16-bit, 0–255. The
    /// first five curves are RGB, Red, Green, Blue, Alpha.
    pub fn from_acv(bytes: &[u8]) -> Option<Self> {
        let word = |at: usize| -> Option<f64> {
            let b = bytes.get(at..at + 2)?;
            Some(f64::from(u16::from_be_bytes([b[0], b[1]])))
        };
        let count = word(2)? as usize;
        let mut points: [Vec<[f64; 2]>; CHANNELS] = std::array::from_fn(|_| IDENTITY.to_vec());
        let mut at = 4;
        // Curves past the fifth (a version 4 file's extras) are not read.
        for slot in points.iter_mut().take(count) {
            let n = word(at)? as usize;
            at += 2;
            let mut curve = Vec::with_capacity(n);
            for _ in 0..n {
                let (output, input) = (word(at)?, word(at + 2)?);
                curve.push([input.min(255.0) / 255.0, output.min(255.0) / 255.0]);
                at += 4;
            }
            curve.sort_by(|a, b| a[0].total_cmp(&b[0]));
            curve.dedup_by(|a, b| a[0] == b[0]);
            if (2..=MAX_POINTS).contains(&curve.len()) {
                *slot = curve;
            }
        }
        Some(Self::Points(points))
    }

    /// The .acv AE writes: version 1, five curves of whole levels. The pencil
    /// saves maps instead ([`Self::to_amp`]).
    pub fn to_acv(&self) -> Vec<u8> {
        let Self::Points(points) = self.to_points() else {
            unreachable!("to_points makes points")
        };
        let mut out = vec![0, 1, 0, CHANNELS as u8];
        for curve in &points {
            out.extend((curve.len() as u16).to_be_bytes());
            for &[x, y] in curve {
                let level = |v: f64| ((v.clamp(0.0, 1.0) * 255.0).round() as u16).to_be_bytes();
                out.extend(level(y));
                out.extend(level(x));
            }
        }
        out
    }

    /// A Photoshop/AE map file (.amp): 256 bytes per channel. AE's has five
    /// (RGB, Red, Green, Blue, Alpha); Photoshop's RGB maps have three (Red,
    /// Green, Blue).
    pub fn from_amp(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty()
            || !bytes.len().is_multiple_of(MAP_LEN)
            || bytes.len() > CHANNELS * MAP_LEN
        {
            return None;
        }
        let tables = bytes.len() / MAP_LEN;
        let first = if tables == 3 { 1 } else { 0 };
        let mut maps = Box::new([identity_map(); CHANNELS]);
        for (k, table) in bytes.as_chunks::<MAP_LEN>().0.iter().enumerate() {
            maps[first + k] = std::array::from_fn(|i| f64::from(table[i]) / 255.0);
        }
        Some(Self::Map(maps))
    }

    /// The .amp AE writes: five maps of whole levels.
    pub fn to_amp(&self) -> Vec<u8> {
        (0..CHANNELS)
            .flat_map(|ch| self.table(ch))
            .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(v: f64) -> u8 {
        (v * 255.0).round() as u8
    }

    #[test]
    fn the_parameter_round_trips_both_modes() {
        let mut points = CurveSettings::default();
        let CurveSettings::Points(p) = &mut points else {
            unreachable!()
        };
        p[1] = vec![[0.0, 0.0], [128.0 / 255.0, 64.0 / 255.0], [1.0, 1.0]];
        let value = points.to_value();
        // Only the changed channel is written.
        assert_eq!(
            value,
            Value::FloatList(vec![
                1.0,
                0.0,
                0.0,
                1.0,
                128.0 / 255.0,
                64.0 / 255.0,
                1.0,
                1.0,
                1.0
            ])
        );
        assert_eq!(CurveSettings::from_value(Some(&value)), points);
        let pencil = points.to_pencil();
        assert_eq!(CurveSettings::from_value(Some(&pencil.to_value())), pencil);
        assert!(pencil.is_pencil());
        assert!(CurveSettings::from_value(None).is_identity(0));
    }

    /// AE 26.2 saved this curve (RGB 64→192, Red 128→64) as .acv and, in the
    /// pencil, as .amp: the maps are the natural spline at whole levels.
    #[test]
    fn pencil_maps_are_aes_spline_tables() {
        let mut s = CurveSettings::default();
        let CurveSettings::Points(p) = &mut s else {
            unreachable!()
        };
        p[1] = vec![[0.0, 0.0], [128.0 / 255.0, 64.0 / 255.0], [1.0, 1.0]];
        let red = s.to_pencil().to_amp()[256..512].to_vec();
        // AE's map at a few input levels.
        for (i, ae) in [(0, 0), (3, 1), (64, 20), (128, 64), (192, 148), (255, 255)] {
            assert_eq!(red[i], ae, "level {i}");
        }
        // The curve tool takes nine points from the map.
        let CurveSettings::Points(back) = s.to_pencil().to_points() else {
            unreachable!()
        };
        let xs: Vec<u8> = back[1].iter().map(|p| level(p[0])).collect();
        assert_eq!(xs, [0, 32, 64, 96, 128, 159, 191, 223, 255]);
    }

    #[test]
    fn acv_files_read_and_write_as_ae_does() {
        // The start of the .acv AE 26.2 saved: version 1, five curves; Red
        // has (0,0), (128 → 64), (255,255).
        let mut s = CurveSettings::default();
        let CurveSettings::Points(p) = &mut s else {
            unreachable!()
        };
        p[1] = vec![[0.0, 0.0], [128.0 / 255.0, 64.0 / 255.0], [1.0, 1.0]];
        let acv = s.to_acv();
        assert_eq!(&acv[..4], &[0, 1, 0, 5]);
        assert_eq!(&acv[4..14], &[0, 2, 0, 0, 0, 0, 0, 255, 0, 255]);
        assert_eq!(
            &acv[14..28],
            &[0, 3, 0, 0, 0, 0, 0, 64, 0, 128, 0, 255, 0, 255]
        );
        assert_eq!(CurveSettings::from_acv(&acv), Some(s));
    }

    #[test]
    fn amp_files_hold_five_maps_or_photoshops_three() {
        let mut bytes: Vec<u8> = (0..=255).collect();
        bytes.extend((0..=255u8).map(|i| 255 - i));
        bytes.extend(0..=255u8);
        let s = CurveSettings::from_amp(&bytes).unwrap();
        // Three maps are Red, Green, Blue.
        assert!(s.is_identity(0));
        assert_eq!(level(s.table(2)[0]), 255);
        assert_eq!(s.to_amp().len(), 1280);
        assert_eq!(CurveSettings::from_amp(&s.to_amp()), Some(s));
        assert_eq!(CurveSettings::from_amp(&[0; 100]), None);
    }

    /// AE 26.2's Auto on two flat tones (64 and 192): they become black and
    /// white, nine points (AE bends the middle up to 147 at 128).
    #[test]
    fn auto_stretches_the_input_levels() {
        let mut bins = [[0u32; MAP_LEN]; 4];
        for channel in bins.iter_mut().take(3) {
            channel[64] = 1000;
            channel[192] = 1000;
        }
        let CurveSettings::Points(p) = CurveSettings::default().auto(0, &bins) else {
            unreachable!()
        };
        let levels: Vec<(u8, u8)> = p[0].iter().map(|q| (level(q[0]), level(q[1]))).collect();
        assert_eq!(
            levels,
            [
                (0, 0),
                (32, 0),
                (64, 0),
                (96, 64),
                (128, 128),
                (159, 189),
                (191, 253),
                (223, 255),
                (255, 255)
            ]
        );
        // The other channels keep their (straight) curves as nine points.
        assert_eq!(p[1].len(), 9);
    }

    /// AE 26.2's Smooth on a 64 → 192 step at level 128 (one press).
    #[test]
    fn smooth_matches_ae() {
        let step: Vec<u8> = (0..256).map(|i| if i < 128 { 64 } else { 192 }).collect();
        let s = CurveSettings::from_amp(&step.repeat(5)).unwrap();
        let once = s.smooth(0, 1).to_amp();
        let ae = [
            64, 64, 65, 65, 65, 66, 66, 67, 67, 68, 69, 70, 71, 72, 74, 75, 77, 79, 81, 84, 86, 89,
            92, 95, 99, 102, 106, 110, 114, 118, 122, 126, 130, 134, 138, 142, 146, 150, 154, 157,
            161, 164, 167, 170, 172, 175, 177, 179, 181, 182, 184, 185, 186, 187, 188, 189, 189,
            190, 190, 191, 191, 191, 192, 192,
        ];
        assert_eq!(&once[96..160], &ae);
        // Only the chosen channel changes.
        assert_eq!(&once[256..512], &step[..]);
    }
}
