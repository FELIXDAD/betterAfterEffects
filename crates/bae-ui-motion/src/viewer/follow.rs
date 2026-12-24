//! What a drag in the viewer shows where something follows it: expressions
//! that read the dragged layer or path (the shape of Create Nulls From Paths
//! while one of its nulls is dragged, a rig, a layer of another comp), or
//! layers that turn towards a dragged camera.
//!
//! Most drags change nothing but the layer under the pointer and its children,
//! and moving those in the evaluated comp costs nothing. Where something
//! follows, the comp is evaluated as the drag's end will leave it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_anim::{AttrOverride, EvaluatedComp, EvaluatedLayer, glam};
use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::keys::ValueEdit;
use bae_motion::query;

/// Whether something follows the drag in progress, other than the children.
#[derive(Debug, Default)]
pub(super) struct Followers(Option<Looked>);

#[derive(Debug)]
struct Looked {
    follow: bool,
    at: Instant,
    took: Duration,
}

impl Followers {
    pub fn follow(&self) -> bool {
        self.0.as_ref().is_some_and(|l| l.follow)
    }

    /// Nothing is dragged.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// Whether to look (again): an expression can start to follow on the way,
    /// but looking takes an evaluation, a tenth of the time at most.
    pub fn due(&self, now: Instant) -> bool {
        self.0
            .as_ref()
            .is_none_or(|l| !l.follow && now.saturating_duration_since(l.at) >= l.took * 10)
    }

    /// `evaluated`: the comp as the drag's end will leave it; `moved`: with only
    /// the dragged layers moved.
    pub fn looked(&mut self, evaluated: &EvaluatedComp, moved: &EvaluatedComp, since: Instant) {
        let follow = evaluated.layers.len() != moved.layers.len()
            || evaluated
                .layers
                .iter()
                .zip(&moved.layers)
                .any(|(a, b)| !same(a, b));
        self.0 = Some(Looked {
            follow,
            at: Instant::now(),
            took: since.elapsed(),
        });
    }
}

/// Whether both draw the same. The matrices come from two ways of adding them
/// up; what a layer was read by says nothing about it, nor whether it stays as it
/// is at other times, which one that is dragged does not.
fn same(a: &EvaluatedLayer, b: &EvaluatedLayer) -> bool {
    let close = |a: glam::DMat4, b: glam::DMat4| a.abs_diff_eq(b, 1e-6);
    if !close(a.world_matrix, b.world_matrix)
        || !close(a.local_matrix, b.local_matrix)
        || !close(a.flat_matrix, b.flat_matrix)
    {
        return false;
    }
    if a == b {
        return true;
    }
    let mut b = b.clone();
    b.world_matrix = a.world_matrix;
    b.local_matrix = a.local_matrix;
    b.flat_matrix = a.flat_matrix;
    b.depends_on.clone_from(&a.depends_on);
    b.paced_as(a);
    *a == b
}

/// The values a drag has reached: `commits` are the `attr.set_many` edits it
/// would end with now, `paths` the mask and shape paths it changes.
pub(super) fn overrides(
    stage: &Stage,
    time: Time,
    auto_key: bool,
    commits: Vec<serde_json::Value>,
    paths: Vec<(PrimPath, bae_model::BezierPath)>,
) -> Vec<AttrOverride> {
    let mut edits: Vec<ValueEdit> = commits
        .into_iter()
        .filter_map(|edit| serde_json::from_value(edit).ok())
        .collect();
    edits.extend(paths.into_iter().map(|(path, value)| ValueEdit {
        time: query::to_key_time(stage, &path, time),
        path,
        attr: "path".into(),
        value: Value::Bezier(value.into()),
    }));
    edits.retain(|e| stage.has_prim(&e.path));
    bae_motion::keys::specs_with_edits(stage, edits, auto_key)
        .into_iter()
        .map(|(prim, attr, spec)| AttrOverride { prim, attr, spec })
        .collect()
}

/// `edits` over the `live` values of a drag elsewhere.
pub(crate) fn merged(live: &[AttrOverride], edits: &[AttrOverride]) -> Vec<AttrOverride> {
    let other = |l: &&AttrOverride| !edits.iter().any(|e| e.prim == l.prim && e.attr == l.attr);
    live.iter().filter(other).chain(edits).cloned().collect()
}

/// [`Followers::looked`] and what to show of it.
pub(super) fn look(
    followers: &mut Followers,
    evaluated: Arc<EvaluatedComp>,
    comp: &mut Arc<EvaluatedComp>,
    since: Instant,
) {
    followers.looked(&evaluated, comp, since);
    if followers.follow() {
        *comp = evaluated;
    }
}
