//! The transitions BAE draws, as a project of Premiere has them: which of their parameters it
//! goes by, and which it does not draw yet. (`bae-effects` draws them; its tests hold the two
//! against each other and against what Premiere 26.0.2 saves, `docs/reference/pr/effects.json`.)

use crate::timeline::Transition;

/// One of them.
#[derive(Clone, Copy, Debug)]
pub struct Known {
    /// Its name inside, without `AE.`.
    pub name: &'static str,
    /// The parameters BAE goes by.
    pub params: &'static [u32],
    /// Those it does not, with what a new one has: with that they do nothing, or what BAE does.
    pub missing: &'static [(u32, f64)],
    /// What `Direction` says for each option of parameter 8: a bit for every side it can come
    /// from, 1 the top, 2 right, 4 the bottom, 8 left, 16 the top right corner and on clockwise.
    pub sides: &'static [u32],
    /// Of one without that parameter: the only `Direction` BAE has it in.
    pub usual: u32,
}

impl Known {
    /// `Direction` as the option of parameter 8 it is, from 1.
    pub fn option(&self, direction: u32) -> Option<f64> {
        let i = self.sides.iter().position(|s| *s == direction)?;
        Some((i + 1) as f64)
    }

    /// What `x` has that BAE does not draw, as the file calls it.
    pub fn not_drawn(&self, x: &Transition) -> Vec<String> {
        let other = |(id, usual): &(u32, f64)| {
            let p = x.params.iter().find(|p| p.id == Some(*id))?;
            let v = p.param.value.as_ref()?.number()?;
            let name = match p.name.is_empty() {
                true => format!("parameter {id}"),
                false => p.name.clone(),
            };
            ((v - usual).abs() > 1e-6).then_some(name)
        };
        let mut out: Vec<String> = self.missing.iter().filter_map(other).collect();
        if x.border > 0.0 {
            out.push("Border Width".into());
        }
        let known = match self.sides.is_empty() {
            true => self.usual == 0 || self.usual == x.direction,
            false => self.sides.contains(&x.direction),
        };
        if x.direction != 0 && !known {
            out.push("Direction".into());
        }
        out
    }
}

/// The transition a project calls `name`.
pub fn known(name: &str) -> Option<&'static Known> {
    let name = name.strip_prefix("AE.").unwrap_or(name);
    KNOWN.iter().find(|k| k.name == name)
}

const fn of(
    name: &'static str,
    params: &'static [u32],
    missing: &'static [(u32, f64)],
    sides: &'static [u32],
    usual: u32,
) -> Known {
    Known {
        name,
        params,
        missing,
        sides,
        usual,
    }
}

const EDGES: &[u32] = &[1, 2, 4, 8];
const CORNERS: &[u32] = &[128, 16, 32, 64];
const ALL: &[u32] = &[1, 2, 4, 8, 16, 32, 64, 128];
/// From left to right, from top to bottom.
const ALONG: &[u32] = &[10, 5];

#[rustfmt::skip]
pub const KNOWN: [Known; 64] = [
    of("AE_Impact_Dissolve", &[16, 17], &[(5, 0.0), (34, 0.0), (31, 0.0)], &[], 0),
    of("ADBE Cross Dissolve New", &[], &[], &[], 0),
    of("ADBE Cross Dissolve", &[], &[], &[], 0),
    of("Impact_Film_Dissolve", &[16, 17], &[(31, 0.0)], &[], 0),
    of("ADBE Film Dissolve", &[], &[], &[], 0),
    of("Impact_Additive_Dissolve", &[16, 17], &[(31, 0.0)], &[], 0),
    of("ADBE Additive Dissolve", &[], &[], &[], 0),
    of("AE_Impact_Dip_To_Black", &[7060], &[(5, 0.0), (7081, 50.0), (8, 10.0)], &[], 0),
    of("ADBE Dip To Black", &[], &[], &[], 0),
    of("AE_Impact_Dip_To_White", &[7060], &[(5, 0.0), (7081, 50.0), (8, 10.0)], &[], 0),
    of("ADBE Dip To White", &[], &[], &[], 0),
    of("AE_Impact_Blur_To_Color", &[31, 7, 7060], &[(5, 0.0), (7081, 50.0), (26, 0.0), (24, 0.0), (8, 10.0)], &[], 0),
    of("AE_Impact_Blur_dissolve", &[5, 6, 7, 7080, 7060], &[(7081, 50.0), (27, 0.0), (8, 0.0), (9, 100.0), (10, 60.0)], &[], 0),
    of("ADBE Non-Additive Dissolve", &[], &[], &[], 0),
    of("AE_Impact_Push", &[29, 30, 5, 6, 43], &[(21, 2.0), (7124, 0.0), (7022, 0.0), (7023, 0.0), (38, 0.0), (44, 0.0), (7, 0.0), (36, 0.0)], &[], 0),
    of("AE_Impact_Roll", &[30, 31, 5, 7, 6], &[(22, 2.0), (7124, 0.0), (7022, 0.0), (7023, 0.0), (8, 0.0), (42, 0.0), (41, 0.0), (38, 0.0), (46, 0.0), (37, 0.0)], &[], 0),
    of("AE_Impact_Linear_Wipe", &[7020, 7021, 2, 3, 4, 5, 8, 6], &[(8023, 0.0), (7, 0.0), (11, 0.0)], &[], 0),
    of("Impact_Radial_Wipe", &[7020, 7021, 1, 7, 8, 10, 9, 11, 5, 27], &[(8023, 0.0), (4, 0.0), (16, 0.0)], &[], 0),
    of("AE_Impact_Clock_Wipe", &[7020, 7021, 2, 3, 4, 5, 8, 6], &[(8023, 0.0), (7, 0.0), (10, 0.0), (11, 0.0)], &[], 0),
    of("ADBE Push", &[8], &[], EDGES, 0),
    of("ADBE Slide", &[8], &[], EDGES, 0),
    of("ADBE Wipe", &[8], &[], ALL, 0),
    of("ADBE Band Wipe", &[8], &[], ALONG, 0),
    of("ADBE Band Slide", &[8], &[], ALONG, 0),
    of("ADBE Venetian Blinds", &[8], &[], ALONG, 0),
    of("ADBE Wedge Wipe", &[8], &[], ALL, 0),
    of("ADBE Iris Square", &[], &[], &[], 0),
    of("ADBE Iris Cross", &[], &[], &[], 0),
    of("ADBE Iris Diamond", &[], &[], &[], 0),
    of("ADBE Iris Round", &[], &[], &[], 0),
    of("ADBE Barn Doors", &[8], &[], ALONG, 0),
    of("ADBE Split", &[8], &[], ALONG, 0),
    of("ADBE Center Split", &[], &[], &[], 0),
    of("ADBE Inset", &[8], &[], CORNERS, 0),
    of("ADBE Clock Wipe", &[8], &[], ALL, 0),
    of("ADBE Radial Wipe", &[8], &[], CORNERS, 0),
    of("ADBE CheckerBoard", &[], &[], &[], 0),
    of("ADBE Checker Wipe", &[], &[], &[], 8),
    of("ADBE Spiral Boxes", &[], &[], &[], 0),
    of("ADBE Zig-Zag Blocks", &[], &[], &[], 0),
    of("ADBE Random Blocks", &[], &[], &[], 0),
    of("ADBE Random Wipe", &[], &[], &[], 5),
    of("ADBE Pinwheel", &[], &[], &[], 0),
    of("ADBE Iris Points", &[], &[], &[], 0),
    of("ADBE Iris Shapes", &[], &[], &[], 0),
    of("ADBE Iris Star", &[], &[], &[], 0),
    of("ADBE Random Invert", &[], &[], &[], 0),
    of("ADBE Center Merge", &[], &[], &[], 0),
    of("ADBE Zoom Trails", &[], &[], &[], 0),
    of("ADBE Cross Stretch", &[], &[], &[], 8),
    of("ADBE Stretch", &[], &[], &[], 8),
    of("ADBE Stretch In", &[], &[], &[], 8),
    of("ADBE Stretch Over", &[], &[], &[], 10),
    of("ADBE Spin", &[], &[], &[], 10),
    of("ADBE Spin Away", &[], &[], &[], 8),
    of("ADBE Tumble Away", &[], &[], &[], 8),
    of("ADBE Swap", &[], &[], &[], 8),
    of("ADBE Swing In", &[], &[], &[], 8),
    of("ADBE Swing Out", &[], &[], &[], 8),
    of("ADBE Doors", &[], &[], &[], 10),
    of("ADBE Zoom", &[], &[], &[], 0),
    of("ADBE Zoom Boxes", &[], &[], &[], 0),
    of("ADBE Multi-Spin", &[], &[], &[], 0),
    of("ADBE Sliding Boxes", &[], &[], &[], 8),
];
