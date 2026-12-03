//! A gradient fill's or stroke's colors (the `colors`, `color_stops` and
//! `opacity_stops` attributes of Gradient Fill / Gradient Stroke).
//!
//! `colors` starts in AE's flat layout, the one .aep files and Lottie use:
//! `[location, r, g, b]` per color stop, then `[location, alpha]` per opacity
//! stop. With `opacity_stops` set (> 0) that many opacity stops follow, then
//! the midpoint of each pair of neighbouring color stops and of each pair of
//! neighbouring opacity stops. A midpoint is where the blend between the two
//! is half way, as a fraction of the gap (0.5: evenly). Without it (projects
//! from before midpoints, Lottie, Illustrator) every value after the color
//! stops is an opacity stop and the midpoints are 0.5. Keeping them in one
//! list keyframes them together, as AE does.

/// The narrowest and widest midpoint (AE's Location 5 %–95 %).
pub const MIDPOINT_RANGE: (f64, f64) = (0.05, 0.95);

/// Color stops, opacity stops and the midpoints between them, in location
/// order.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientColors {
    /// Location 0–1, RGB 0–1.
    pub colors: Vec<(f64, [f64; 3])>,
    /// Location 0–1, opacity 0–1.
    pub alphas: Vec<(f64, f64)>,
    /// Between `colors[i]` and `colors[i + 1]`.
    pub color_mids: Vec<f64>,
    /// Between `alphas[i]` and `alphas[i + 1]`.
    pub alpha_mids: Vec<f64>,
}

impl Default for GradientColors {
    /// A new gradient: white to black, opaque.
    fn default() -> Self {
        GradientColors {
            colors: vec![(0.0, [1.0; 3]), (1.0, [0.0; 3])],
            alphas: vec![(0.0, 1.0), (1.0, 1.0)],
            color_mids: vec![0.5],
            alpha_mids: vec![0.5],
        }
    }
}

/// How far the blend from one stop to the next has gone at `u` (0–1 across
/// the gap) when it is half way at `mid`. AE's curve (measured in AE 26.2):
/// a power curve from the far end for midpoints before the middle, from the
/// near end past it; straight at 0.5. The blend is of the stored (sRGB)
/// values.
pub fn blend(u: f64, mid: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    let mid = mid.clamp(MIDPOINT_RANGE.0, MIDPOINT_RANGE.1);
    if (mid - 0.5).abs() < 1e-9 {
        u
    } else if mid < 0.5 {
        1.0 - (1.0 - u).powf(0.5f64.ln() / (1.0 - mid).ln())
    } else {
        u.powf(0.5f64.ln() / mid.ln())
    }
}

/// The value of sorted `stops` at `t`, blended through `mids`; the end
/// values past the ends.
fn sample<T: Copy>(
    stops: &[(f64, T)],
    mids: &[f64],
    t: f64,
    lerp: impl Fn(T, T, f64) -> T,
) -> Option<T> {
    let (first, last) = (stops.first()?, stops.last()?);
    if t <= first.0 {
        return Some(first.1);
    }
    for (i, w) in stops.windows(2).enumerate() {
        let ((p0, v0), (p1, v1)) = (w[0], w[1]);
        if t <= p1 {
            let u = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
            let mid = mids.get(i).copied().unwrap_or(0.5);
            return Some(lerp(v0, v1, blend(u, mid)));
        }
    }
    Some(last.1)
}

fn mix3(a: [f64; 3], b: [f64; 3], u: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * u)
}

fn mix(a: f64, b: f64, u: f64) -> f64 {
    a + (b - a) * u
}

/// Sort stops by location, keeping each gap's midpoint with the stop before
/// it.
fn sorted<T: Copy>(stops: &mut Vec<(f64, T)>, mids: &mut Vec<f64>) {
    if stops.windows(2).all(|w| w[0].0 <= w[1].0) {
        return;
    }
    mids.resize(stops.len().saturating_sub(1), 0.5);
    let mut pairs: Vec<((f64, T), f64)> = stops
        .iter()
        .zip(mids.iter().copied().chain(std::iter::once(0.5)))
        .map(|(s, m)| (*s, m))
        .collect();
    pairs.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    *stops = pairs.iter().map(|p| p.0).collect();
    *mids = pairs
        .iter()
        .map(|p| p.1)
        .take(stops.len().saturating_sub(1))
        .collect();
}

impl GradientColors {
    /// From the attributes' values (see the module doc); `color_stops` and
    /// `opacity_stops` as stored.
    pub fn parse(list: &[f64], color_stops: usize, opacity_stops: usize) -> Self {
        let n = color_stops.min(list.len() / 4);
        let mut colors: Vec<(f64, [f64; 3])> = list[..n * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (c[0], [c[1], c[2], c[3]]))
            .collect();
        let rest = &list[n * 4..];
        let (alpha_part, mids) = if opacity_stops > 0 {
            rest.split_at((opacity_stops * 2).min(rest.len()))
        } else {
            (rest, &[][..])
        };
        let mut alphas: Vec<(f64, f64)> = alpha_part
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| (c[0], c[1]))
            .collect();
        let nc = colors.len().saturating_sub(1);
        let mut color_mids: Vec<f64> = mids.iter().copied().take(nc).collect();
        let mut alpha_mids: Vec<f64> = mids.iter().copied().skip(nc).collect();
        if colors.is_empty() {
            let d = GradientColors::default();
            colors = d.colors;
            color_mids = d.color_mids;
        }
        color_mids.resize(colors.len().saturating_sub(1), 0.5);
        alpha_mids.resize(alphas.len().saturating_sub(1), 0.5);
        sorted(&mut colors, &mut color_mids);
        sorted(&mut alphas, &mut alpha_mids);
        GradientColors {
            colors,
            alphas,
            color_mids,
            alpha_mids,
        }
    }

    /// The `colors` list to store with midpoints, and `opacity_stops`.
    pub fn to_list(&self) -> (Vec<f64>, usize) {
        let mut out = self.flat();
        let n = self.colors.len().saturating_sub(1);
        out.extend((0..n).map(|i| self.color_mids.get(i).copied().unwrap_or(0.5)));
        let n = self.alphas.len().saturating_sub(1);
        out.extend((0..n).map(|i| self.alpha_mids.get(i).copied().unwrap_or(0.5)));
        (out, self.alphas.len())
    }

    /// AE's flat layout without the midpoints.
    pub fn flat(&self) -> Vec<f64> {
        self.colors
            .iter()
            .flat_map(|(p, c)| [*p, c[0], c[1], c[2]])
            .chain(self.alphas.iter().flat_map(|(p, a)| [*p, *a]))
            .collect()
    }

    /// Some midpoint is not half way.
    pub fn has_midpoints(&self) -> bool {
        self.color_mids
            .iter()
            .chain(&self.alpha_mids)
            .any(|m| (m - 0.5).abs() > 1e-6)
    }

    /// AE's flat layout with each gap split by `extra` stops on the blend
    /// curve (for formats without midpoints: Lottie); and the number of
    /// color stops in it.
    pub fn baked(&self, extra: usize) -> (Vec<f64>, usize) {
        fn split<T: Copy>(
            stops: &[(f64, T)],
            extra: usize,
            at: impl Fn(f64) -> T,
        ) -> Vec<(f64, T)> {
            let mut out = Vec::new();
            for (i, s) in stops.iter().enumerate() {
                out.push(*s);
                if let Some(next) = stops.get(i + 1) {
                    for k in 1..=extra {
                        let t = s.0 + (next.0 - s.0) * k as f64 / (extra + 1) as f64;
                        out.push((t, at(t)));
                    }
                }
            }
            out
        }
        let colors = split(&self.colors, extra, |t| self.color_at(t));
        let alphas = split(&self.alphas, extra, |t| self.alpha_at(t));
        let flat = colors
            .iter()
            .flat_map(|(p, c)| [*p, c[0], c[1], c[2]])
            .chain(alphas.iter().flat_map(|(p, a)| [*p, *a]))
            .collect();
        (flat, colors.len())
    }

    /// The color at location `t`.
    pub fn color_at(&self, t: f64) -> [f64; 3] {
        sample(&self.colors, &self.color_mids, t, mix3).unwrap_or([1.0; 3])
    }

    /// The opacity at location `t` (opaque without opacity stops).
    pub fn alpha_at(&self, t: f64) -> f64 {
        sample(&self.alphas, &self.alpha_mids, t, mix).unwrap_or(1.0)
    }

    /// Locations where the gradient is drawn exactly when it is straight
    /// between them: every stop, and inside a gap whose midpoint is not half
    /// way `curve` more on the blend curve.
    pub fn ramp_positions(&self, curve: usize) -> Vec<f64> {
        let mut ts: Vec<f64> = Vec::new();
        let mut add = |stops: &[f64], mids: &[f64]| {
            for (i, w) in stops.windows(2).enumerate() {
                if mids.get(i).is_some_and(|m| (m - 0.5).abs() > 1e-6) {
                    for k in 1..=curve {
                        ts.push(w[0] + (w[1] - w[0]) * k as f64 / (curve + 1) as f64);
                    }
                }
            }
            ts.extend(stops);
        };
        let cs: Vec<f64> = self.colors.iter().map(|c| c.0).collect();
        let al: Vec<f64> = self.alphas.iter().map(|a| a.0).collect();
        add(&cs, &self.color_mids);
        add(&al, &self.alpha_mids);
        let mut ts: Vec<f64> = ts.into_iter().map(|t| t.clamp(0.0, 1.0)).collect();
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        ts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_lists_have_even_midpoints_and_new_ones_keep_them() {
        // AE / Lottie layout: white → red, opacity 1 → 0.5 → 1.
        let flat = [
            0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.5, 1.0, 1.0,
        ];
        let g = GradientColors::parse(&flat, 2, 0);
        assert_eq!(g.alphas.len(), 3);
        assert_eq!(
            (g.color_mids.clone(), g.alpha_mids.clone()),
            (vec![0.5], vec![0.5, 0.5])
        );
        assert!(!g.has_midpoints());
        assert_eq!(g.flat(), flat);
        // With midpoints: the list grows by them and says how many opacity
        // stops there are.
        let mut g = g;
        g.color_mids = vec![0.25];
        g.alpha_mids = vec![0.5, 0.75];
        let (list, opacity) = g.to_list();
        assert_eq!(opacity, 3);
        assert_eq!(list.len(), flat.len() + 3);
        assert_eq!(GradientColors::parse(&list, 2, opacity), g);
        // Half way at the midpoint, ends unchanged.
        assert!((g.color_at(0.25)[1] - 0.5).abs() < 1e-9);
        assert_eq!(g.color_at(0.0), [1.0; 3]);
        assert_eq!(g.color_at(1.0), [1.0, 0.0, 0.0]);
        // Nothing stored: white to black.
        assert_eq!(
            GradientColors::parse(&[], 2, 0).colors,
            GradientColors::default().colors
        );
    }

    #[test]
    fn baked_stops_follow_the_curve() {
        let g = GradientColors {
            color_mids: vec![0.25],
            ..Default::default()
        };
        let (flat, n) = g.baked(3);
        assert_eq!(n, 5);
        // The middle extra stop (location 0.5) has the curve's color there.
        let mid = &flat[8..12];
        assert_eq!(mid[0], 0.5);
        assert!((mid[1] - g.color_at(0.5)[0]).abs() < 1e-12);
        assert!(mid[1] < 0.5, "past the midpoint: darker than half way");
        // Half way at the midpoint on both sides of the middle; AE 26.2
        // draws 0.25 → 0.19 half way across a 0.25 gap.
        for m in [0.1, 0.25, 0.75, 0.9] {
            assert!((blend(m, m) - 0.5).abs() < 1e-12);
        }
        assert!((1.0 - blend(0.5, 0.25) - 0.188).abs() < 0.005);
    }
}
