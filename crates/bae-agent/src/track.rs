//! Motion tracking for agents: `track.start`, `track.status`, `track.cancel`.
//!
//! The analysis is behind [`Analyses`] so this crate stays GPU-free, as frames are
//! behind [`crate::FrameRenderer`]; the app gives it. It runs on by itself. What it
//! found goes into the project, as one step of the agent's, in the `track.status`
//! call that sees its end.

use std::time::Duration;

use bae_model::{PrimPath, Stage};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value as Json;

/// Which way to follow from the first frame.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    Both,
}

/// How a mask may move.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MaskMotion {
    Position,
    PositionRotation,
    #[default]
    PositionScaleRotation,
    PositionScaleRotationSkew,
    Perspective,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct TrackStartParams {
    /// What to follow: one tracker (tracker_create makes it, with its points), or masks
    /// of one layer, or one effect: 3D Camera Tracker (ADBE 3D Tracker) or Warp
    /// Stabilizer (ADBE SubspaceStabilizer).
    pub targets: Vec<PrimPath>,
    /// Comp frame to begin at, from 0: the one where the points or masks are where they
    /// belong (default 0). Trackers and masks only.
    #[serde(default)]
    pub frame: i64,
    /// forward (default) to the layer's last frame, backward to its first, or both.
    /// Trackers and masks only.
    #[serde(default)]
    pub direction: Direction,
    /// Masks only: how they may move (default position_scale_rotation).
    #[serde(default)]
    pub method: MaskMotion,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct TrackStatusParams {
    /// The number track_start gave.
    pub job: u64,
    /// Wait this long for the end, 0 to 60 seconds (default 20).
    #[serde(default)]
    pub wait_seconds: Option<f64>,
}

impl TrackStatusParams {
    pub fn wait(&self) -> Duration {
        Duration::from_secs_f64(self.wait_seconds.unwrap_or(20.).clamp(0., 60.))
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct TrackCancelParams {
    /// The number track_start gave.
    pub job: u64,
    /// Keep the frames of a tracker or of masks found so far: track_status puts them
    /// into the project (default: nothing is kept).
    #[serde(default)]
    pub keep: bool,
}

/// What an analysis that has ended leaves for the project.
#[derive(Clone, Debug)]
pub struct Found {
    /// The command that keeps it, and its parameters.
    pub command: String,
    pub params: Json,
    /// What the agent is told besides.
    pub told: Json,
}

/// Runs analyses. Implemented by the app.
pub trait Analyses: Send + Sync {
    /// Starts to follow what `what` names in `stage`; returns at once, with the job's
    /// number and how many frames it has to go through.
    fn start(&self, stage: &Stage, what: &TrackStartParams) -> Result<Json, String>;
    /// How far the job is, after at most `wait`, sooner at its end. Called without the
    /// workspace.
    fn status(&self, job: u64, wait: Duration) -> Result<Json, String>;
    /// What a job that has ended found, to be kept in `stage`; `None` while it runs.
    fn found(&self, stage: &Stage, job: u64) -> Result<Option<Found>, String>;
    /// It is kept: the job is done with.
    fn kept(&self, job: u64);
    /// Ends the job. With `keep` what it found so far is there for [`Self::found`].
    fn cancel(&self, job: u64, keep: bool) -> Result<Json, String>;
}
