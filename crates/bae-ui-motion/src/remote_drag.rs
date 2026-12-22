//! A collaborator's in-progress numeric edits, for display only. They
//! never go through a command, enter undo, or change a rendered export.
use crate::Session;
use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::query;
use std::time::{Duration, Instant};

const MAX_TARGETS: usize = 64;
const STEP: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DragSample {
    pub path: PrimPath,
    pub attr: String,
    pub value: Value,
    pub time: Time,
    pub auto_key: bool,
}

#[derive(Debug)]
struct Track {
    sample: DragSample,
    from: Value,
    since: Instant,
    release: Option<Instant>,
    committed: bool,
}

fn blend(a: &Value, b: &Value, t: f64) -> Option<Value> {
    let lerp = |a: f64, b: f64| a * (1. - t) + b * t;
    macro_rules! vec_lerp {
        ($kind:ident,$a:ident,$b:ident) => {
            Value::$kind(std::array::from_fn(|i| lerp($a[i], $b[i])))
        };
    }
    Some(match (a, b) {
        (Value::Float(x), Value::Float(y)) => Value::Float(lerp(*x, *y)),
        (Value::Vec2(x), Value::Vec2(y)) => vec_lerp!(Vec2, x, y),
        (Value::Vec3(x), Value::Vec3(y)) => vec_lerp!(Vec3, x, y),
        (Value::Color(x), Value::Color(y)) => vec_lerp!(Color, x, y),
        _ => return None,
    })
}

impl Track {
    fn at(&self, now: Instant) -> Value {
        let fraction =
            (now.saturating_duration_since(self.since).as_secs_f64() / STEP.as_secs_f64()).min(1.);
        blend(&self.from, &self.sample.value, fraction).unwrap_or_else(|| self.sample.value.clone())
    }
}

#[derive(Default, Debug)]
pub(crate) struct RemoteDrags {
    tracks: Vec<Track>,
    shown: Vec<DragSample>,
    revision: Option<u64>,
}

impl RemoteDrags {
    fn update(&mut self, sample: DragSample, committed: bool, now: Instant) {
        if blend(&sample.value, &sample.value, 0.).is_none() {
            return;
        }
        if let Some(t) = self
            .tracks
            .iter_mut()
            .find(|t| t.sample.path == sample.path && t.sample.attr == sample.attr)
        {
            if t.sample != sample {
                t.from = t.at(now);
                t.since = now;
            }
            t.sample = sample;
            t.committed = committed;
            t.release = None;
        } else if self.tracks.len() < MAX_TARGETS {
            self.tracks.push(Track {
                from: sample.value.clone(),
                sample,
                since: now,
                release: None,
                committed,
            });
        }
    }
}

impl Session {
    /// Uncommitted panel scrubs and viewer moves. Only numeric properties
    /// cross presence, never arbitrary attribute payloads or expressions.
    pub fn drag_samples(&self) -> Vec<DragSample> {
        if let Some(s) = &self.scrub
            && s.committed.is_none()
        {
            return s
                .targets()
                .filter(|(_, v)| blend(v, v, 0.).is_some())
                .take(MAX_TARGETS)
                .map(|(p, v)| DragSample {
                    path: p.clone(),
                    attr: s.attr.clone(),
                    value: v.clone(),
                    time: s.time,
                    auto_key: s.auto_key,
                })
                .collect();
        }
        self.moving_layers
            .iter()
            .take(MAX_TARGETS)
            .cloned()
            .collect()
    }

    /// The complete set of collaborators' current drag previews on our
    /// branch. On release bridge the short gap before the log append arrives.
    pub fn peer_drags(
        &mut self,
        stage: &Stage,
        samples: impl IntoIterator<Item = DragSample>,
        now: Instant,
    ) {
        let tracks = &mut self.remote_drags;
        for t in &mut tracks.tracks {
            if !t.committed {
                t.release.get_or_insert(now);
            }
        }
        for sample in samples.into_iter().take(MAX_TARGETS) {
            if query::attr_spec(stage, &sample.path, &sample.attr).is_some() {
                tracks.update(sample, false, now);
            }
        }
    }

    /// Older clients and command-driven edits send only committed samples.
    /// Animate repeated changes, never a single edit, a paste or an undo of
    /// a subtree. The model itself has the exact new value throughout.
    pub fn peer_edits(&mut self, stage: &Stage, events: &[bae_model::StageEvent], now: Instant) {
        let Some(comp) = self.active_comp.as_ref() else {
            return;
        };
        for c in events.iter().flat_map(|e| &e.changes).take(MAX_TARGETS) {
            if let bae_model::Change::AttrChanged { path, attr, .. } = c
                && comp.is_prefix_of(path)
                && let Some(a) = query::attr_spec(stage, path, attr)
                && !a.is_animated()
                && a.expression.is_none()
                && let Some(value) = &a.value
                && blend(value, value, 0.).is_some()
            {
                self.remote_drags.update(
                    DragSample {
                        path: path.clone(),
                        attr: attr.clone(),
                        value: value.clone(),
                        time: self.time(comp),
                        auto_key: false,
                    },
                    true,
                    now,
                );
            }
        }
    }

    /// Sample once per UI pass so the viewer and property fields agree.
    pub fn animate_peers(&mut self, stage: &Stage, now: Instant) -> Option<Duration> {
        // Our own drag is noted again by the viewer it is in. Another viewer
        // does not end it, and one that is not drawn any more does.
        self.moving_layers.clear();
        let comp = self.active_comp.as_ref();
        let time = self.active_time();
        let r = &mut self.remote_drags;
        r.shown.clear();
        if r.tracks.is_empty() {
            r.revision = None;
            return None;
        }
        let prev = r
            .revision
            .replace(stage.revision())
            .unwrap_or(stage.revision());
        let changes = stage.changes_since(prev);
        if changes.is_none() {
            r.tracks.clear();
            return None;
        }
        let local: Vec<_> = changes
            .into_iter()
            .flatten()
            .filter(|e| e.origin != bae_model::EventOrigin::Remote)
            .flat_map(|e| &e.changes)
            .collect();
        let mut next = None;
        r.tracks.retain(|t| {
            let s = &t.sample;
            let elapsed = now.saturating_duration_since(t.since);
            if local.iter().any(|c| c.path().is_prefix_of(&s.path))
                || !stage.has_prim(&s.path)
                || t.release.is_some_and(|at| {
                    now.saturating_duration_since(at) >= Duration::from_millis(550)
                })
                || (t.committed && elapsed >= Duration::from_millis(450))
            {
                return false;
            }
            if t.committed && (t.from == s.value || elapsed >= STEP) {
                return true;
            }
            if !comp.is_some_and(|c| c.is_prefix_of(&s.path)) {
                return true;
            }
            if let Some(layer) = query::owning_layer(stage, &s.path)
                && (!query::layer_timing(stage, &layer).is_active(time)
                    || stage
                        .prim(&layer)
                        .and_then(|p| p.value("enabled"))
                        .is_some_and(|v| *v == Value::Bool(false)))
            {
                return true;
            }
            if let Some(spec) = query::attr_spec(stage, &s.path, &s.attr)
                && (spec.is_animated() || s.auto_key)
                && time != s.time
            {
                return true;
            }
            if elapsed < STEP && t.from != s.value {
                next = Some(Duration::ZERO);
            }
            if t.release.is_some() {
                next = Some(next.unwrap_or(Duration::from_millis(550)));
            }
            r.shown.push(DragSample {
                value: t.at(now),
                ..s.clone()
            });
            true
        });
        next
    }

    pub(crate) fn preview_value(&self, path: &PrimPath, attr: &str) -> Option<&Value> {
        self.scrub
            .as_ref()
            .and_then(|s| s.value_for(path, attr))
            .or_else(|| {
                self.remote_drags
                    .shown
                    .iter()
                    .find(|s| s.path == *path && s.attr == attr)
                    .map(|s| &s.value)
            })
    }

    pub(crate) fn remote_editing(&self) -> bool {
        !self.is_playing() && !self.remote_drags.shown.is_empty()
    }

    pub(crate) fn add_peer_overrides(&self, stage: &Stage, out: &mut Vec<bae_anim::AttrOverride>) {
        if self.is_playing() {
            return;
        }
        for s in &self.remote_drags.shown {
            if out.iter().any(|o| o.prim == s.path && o.attr == s.attr) {
                continue;
            }
            out.push(bae_anim::AttrOverride {
                prim: s.path.clone(),
                attr: s.attr.clone(),
                spec: bae_motion::keys::spec_with_value_at(
                    stage,
                    &s.path,
                    &s.attr,
                    query::to_key_time(stage, &s.path, s.time),
                    s.value.clone(),
                    s.auto_key,
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retargets_from_the_displayed_value_and_reaches_the_last_sample() {
        let t = Instant::now();
        let mut tracks = RemoteDrags::default();
        let sample = |x| DragSample {
            path: PrimPath::new("/layer").unwrap(),
            attr: "transform:position".into(),
            value: Value::Vec3([x, 0., 0.]),
            time: Time::ZERO,
            auto_key: false,
        };
        tracks.update(sample(0.), false, t);
        tracks.update(sample(20.), false, t);
        let mid = t + STEP / 2;
        assert_eq!(tracks.tracks[0].at(mid), sample(10.).value);
        tracks.update(sample(40.), false, mid);
        assert_eq!(tracks.tracks[0].at(mid), sample(10.).value);
        assert_eq!(tracks.tracks[0].at(mid + STEP / 2), sample(25.).value);
        assert_eq!(tracks.tracks[0].at(mid + STEP), sample(40.).value);
        assert_eq!(
            blend(&Value::Float(0.), &Value::Float(1.), 0.5),
            Some(Value::Float(0.5))
        );
        assert_eq!(blend(&Value::Bool(false), &Value::Bool(true), 0.5), None);
    }
}
