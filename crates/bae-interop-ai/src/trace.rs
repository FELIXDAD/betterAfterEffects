//! Object ▸ Image Trace: a placed picture becomes paths.

use std::path::PathBuf;

use bae_draw::trace::{Mode, Options, trace};
use bae_model::{Command, CommandError, PrimPath, Transaction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A picture of more pixels is looked at smaller.
const MOST: f64 = 2_000_000.0;

pub struct TraceArt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TraceMode {
    #[default]
    Bw,
    Gray,
    Color,
}

#[derive(Deserialize, JsonSchema)]
pub struct TraceArtParams {
    /// A placed picture of a drawing.
    pub image: PrimPath,
    /// The file it shows.
    pub file: PathBuf,
    #[serde(default)]
    pub mode: TraceMode,
    /// Black and white: what is darker is black, 1 to 255.
    #[serde(default)]
    pub threshold: Option<f64>,
    /// How many colors or grays, 2 to 256.
    #[serde(default)]
    pub colors: Option<usize>,
    /// Percent: how near the outlines are to the picture.
    #[serde(default)]
    pub paths: Option<f64>,
    /// Percent: how much of a turn is a corner.
    #[serde(default)]
    pub corners: Option<f64>,
    /// Areas of fewer pixels are left out.
    #[serde(default)]
    pub noise: Option<f64>,
    /// White is not there.
    #[serde(default)]
    pub ignore_white: bool,
    /// Last segment of the path of the group (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TracedOutput {
    pub path: PrimPath,
    pub paths: usize,
    pub colors: usize,
    pub anchors: usize,
}

impl Command for TraceArt {
    type Params = TraceArtParams;
    type Output = TracedOutput;
    const ID: &'static str = "art.trace";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Image Trace";
    const DESCRIPTION: &'static str = "Make paths of a placed picture of a drawing: its areas in black and white, in some grays or in a few colors, as a group in its place. Returns the group, and how many paths, colors and anchors it has.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<TracedOutput, CommandError> {
        let usual = Options::default();
        let part = |value: Option<f64>, or: f64| value.map_or(or, |v| (v / 100.0).clamp(0.0, 1.0));
        let options = Options {
            mode: match p.mode {
                TraceMode::Bw => Mode::BlackWhite {
                    threshold: p.threshold.unwrap_or(128.0) / 255.0,
                },
                TraceMode::Gray => Mode::Gray {
                    levels: p.colors.unwrap_or(16),
                },
                TraceMode::Color => Mode::Color {
                    colors: p.colors.unwrap_or(6),
                },
            },
            paths: part(p.paths, usual.paths),
            corners: part(p.corners, usual.corners),
            noise: p.noise.unwrap_or(usual.noise),
            without_white: p.ignore_white,
        };
        let name = p.file.file_name().unwrap_or_default().to_string_lossy();
        let picture = crate::drawn::read(&p.file);
        let picture = picture.ok_or_else(|| {
            CommandError::Failed(format!("{name} is no picture that can be read"))
        })?;
        let [w, h] = picture.size().map(f64::from);
        let level = picture.level((MOST / (w * h)).sqrt().min(1.0));
        let size = level.size.map(|v| v as usize);
        let mut regions = trace(&level.pixels, size, &options);
        // (As large as the picture is itself.)
        let scale = [w / size[0] as f64, h / size[1] as f64];
        for region in &mut regions {
            let contours = region.outline.contours.iter_mut();
            for anchor in contours.flat_map(|c| &mut c.anchors) {
                for v in [&mut anchor.at, &mut anchor.into, &mut anchor.out] {
                    *v = [v[0] * scale[0], v[1] * scale[1]];
                }
            }
        }
        let mut colors: Vec<[u64; 3]> = regions.iter().map(|r| r.color.map(f64::to_bits)).collect();
        colors.sort_unstable();
        colors.dedup();
        let anchors = regions.iter().map(|r| r.outline.anchors().count()).sum();
        let count = regions.len();
        let path = bae_draw::commands::put_traced(tx, &p.image, regions, p.prim)?;
        Ok(TracedOutput {
            path,
            paths: count,
            colors: colors.len(),
            anchors,
        })
    }
}
