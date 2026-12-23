//! What keeps a layer where it is when it gets another parent, as After
//! Effects 26.2.1 does it (`docs/spec/ae/transform-keyframes-expressions.md`,
//! AE-ANI-017): its values and keyframes are what they were, seen from the
//! new parent. A parent that stretches unevenly and turns would need the child
//! to be slanted, which no layer's properties say: the turn goes to its
//! rotation, and its scale is what is left of the stretch along its own axes.

use bae_anim::EvaluatedLayer;
use bae_anim::glam::{DMat2, DMat3, DMat4, DVec2, DVec3, EulerRot};
use bae_model::{AttrSpec, CommandError, ModelError, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dimensions::is_separated;
use crate::query;
use crate::util::write_attr;

const POSITION: &str = "transform:position";
const COMPONENTS: [&str; 3] = [
    "transform:position_x",
    "transform:position_y",
    "transform:position_z",
];
const POINT_OF_INTEREST: &str = "transform:point_of_interest";
const SCALE: &str = "transform:scale";
const ROTATION: &str = "transform:rotation";
const ORIENTATION: &str = "transform:orientation";

/// Where a layer's children lie: its space in the comp's.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ParentSpace {
    /// Column by column.
    world: [f64; 16],
    /// As 2D layers see it.
    flat: [f64; 16],
    three_d: bool,
}

impl ParentSpace {
    pub(crate) fn of(layer: &EvaluatedLayer) -> Self {
        ParentSpace {
            world: layer.world_matrix.to_cols_array(),
            flat: layer.flat_matrix.to_cols_array(),
            three_d: layer.switches.three_d || eye_kind(layer),
        }
    }

    /// What a child, 3D or not, takes it for.
    fn seen(&self, three_d: bool) -> DMat4 {
        let world = DMat4::from_cols_array(&self.world);
        if !three_d {
            // A 2D layer sees its parents as if they were 2D, too.
            DMat4::from_cols_array(&self.flat)
        } else if self.three_d {
            world
        } else {
            // AE takes a 2D parent to stretch depth as much as the rest.
            let (x, y) = (world.x_axis, world.y_axis);
            let area = (x.x * y.y - x.y * y.x).abs();
            world * DMat4::from_scale(DVec3::new(1.0, 1.0, area.sqrt()))
        }
    }
}

/// `layer`'s values so that it stays where it is at comp time `now` when its
/// parent `old` becomes `new` (as they are then; `None`: the comp itself).
/// They stay as they are when either parent is squashed flat.
pub(crate) fn keep_in_place(
    tx: &mut Transaction<'_>,
    layer: &EvaluatedLayer,
    old: Option<&ParentSpace>,
    new: Option<&ParentSpace>,
    now: Time,
) -> Result<(), CommandError> {
    let eye = eye_kind(layer);
    let three_d = eye || layer.switches.three_d;
    let world = |parent: Option<&ParentSpace>| parent.map_or(DMat4::IDENTITY, |p| p.seen(three_d));
    let (old, new) = (world(old), world(new));
    let flat = |m: &DMat4| DMat3::from_mat4(*m).determinant().abs() < 1e-9;
    if flat(&old) || flat(&new) {
        return Ok(());
    }
    let change = new.inverse() * old;
    if change.abs_diff_eq(DMat4::IDENTITY, 1e-12) {
        return Ok(());
    }
    let path = &layer.path;
    move_position(tx, path, &change, now)?;
    if eye {
        edit(tx, path, POINT_OF_INTEREST, |v, _| moved(&change, v))?;
    }
    let linear = DMat3::from_mat4(change);
    // One that turns by itself (along its path, towards a point) keeps its own
    // turn.
    let turns_itself = layer.transform.auto_orient != Default::default();
    if three_d {
        let turn = Turn3::new(linear);
        if !eye {
            scale(tx, path, |stage, t| turn.scale(own_turn(stage, path, t)))?;
        }
        if !turns_itself {
            edit(tx, path, ORIENTATION, |v, _| match v {
                Value::Vec3(o) => Some(Value::Vec3(turn.orientation(*o))),
                _ => None,
            })?;
        }
    } else {
        let turn = Turn2::new(DMat2::from_cols(
            linear.x_axis.truncate(),
            linear.y_axis.truncate(),
        ));
        scale(tx, path, |stage, t| {
            turn.scale(number(stage, path, ROTATION, t)).extend(1.0)
        })?;
        if !turns_itself {
            edit(tx, path, ROTATION, |v, _| {
                v.as_f64().map(|r| Value::Float(turn.rotation(r)))
            })?;
            if turn.mirrored {
                reverse_speeds(tx, path)?;
            }
        }
    }
    Ok(())
}

/// Cameras and lights: always 3D, without a scale.
fn eye_kind(layer: &EvaluatedLayer) -> bool {
    use bae_model::LayerKind::{Camera, Light};
    matches!(layer.kind, Camera | Light)
}

/// A change of space in 2D: a turn after a stretch along the axes (after a
/// flip of x). What it slants is left out.
struct Turn2 {
    degrees: f64,
    stretch: DVec2,
    mirrored: bool,
}

impl Turn2 {
    fn new(m: DMat2) -> Self {
        let mirrored = m.determinant() < 0.0;
        let x = if mirrored { -m.x_axis } else { m.x_axis };
        let along = x.length();
        Turn2 {
            degrees: x.y.atan2(x.x).to_degrees(),
            stretch: DVec2::new(along, m.determinant().abs() / along),
            mirrored,
        }
    }

    fn rotation(&self, own: f64) -> f64 {
        self.degrees + if self.mirrored { -own } else { own }
    }

    /// What the scale of a layer turned by `own` degrees is multiplied by.
    fn scale(&self, own: f64) -> DVec2 {
        let along = (self.stretch * DVec2::from_angle(own.to_radians())).length();
        let across = self.stretch.element_product() / along;
        DVec2::new(if self.mirrored { -along } else { along }, across)
    }
}

/// The same in 3D (a flip turns all axes round).
struct Turn3 {
    turn: DMat3,
    stretch: DVec3,
    sign: f64,
}

impl Turn3 {
    fn new(m: DMat3) -> Self {
        let sign = m.determinant().signum();
        let (turn, stretch) = apart(m * sign);
        Turn3 {
            turn,
            stretch,
            sign,
        }
    }

    fn orientation(&self, own: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = own.map(f64::to_radians);
        let (x, y, z) =
            (self.turn * DMat3::from_euler(EulerRot::XYZ, x, y, z)).to_euler(EulerRot::XYZ);
        [x, y, z].map(|a| a.to_degrees().rem_euclid(360.0))
    }

    /// What the scale of a layer with the turn `own` is multiplied by.
    fn scale(&self, own: DMat3) -> DVec3 {
        apart(DMat3::from_diagonal(self.stretch) * own).1 * self.sign
    }
}

/// `m` as a turn times a triangular matrix: the turn and that one's diagonal.
fn apart(m: DMat3) -> (DMat3, DVec3) {
    let x = m.x_axis.normalize();
    let y = (m.y_axis - x * x.dot(m.y_axis)).normalize();
    let z = x.cross(y);
    let stretch = DVec3::new(m.x_axis.length(), y.dot(m.y_axis), z.dot(m.z_axis));
    (DMat3::from_cols(x, y, z), stretch)
}

fn number(stage: &Stage, layer: &PrimPath, attr: &str, t: Time) -> f64 {
    let v = query::sample_attr(stage, layer, attr, t);
    v.and_then(|v| v.as_f64()).unwrap_or(0.0)
}

/// A 3D layer's own turn at layer time `t`.
fn own_turn(stage: &Stage, layer: &PrimPath, t: Time) -> DMat3 {
    let turn = |[x, y, z]: [f64; 3]| {
        let [x, y, z] = [x, y, z].map(f64::to_radians);
        DMat3::from_euler(EulerRot::XYZ, x, y, z)
    };
    let orientation = match query::sample_attr(stage, layer, ORIENTATION, t) {
        Some(Value::Vec3(o)) => o,
        _ => [0.0; 3],
    };
    let rotation = ["transform:rotation_x", "transform:rotation_y", ROTATION];
    turn(orientation) * turn(rotation.map(|a| number(stage, layer, a, t)))
}

fn moved(change: &DMat4, v: &Value) -> Option<Value> {
    Some(match v {
        Value::Vec3(p) => Value::Vec3(change.transform_point3((*p).into()).to_array()),
        Value::Vec2([x, y]) => {
            let p = change.transform_point3(DVec3::new(*x, *y, 0.0));
            Value::Vec2([p.x, p.y])
        }
        _ => return None,
    })
}

/// What `attr` of `layer` holds: what is authored, or its default.
fn held(stage: &Stage, layer: &PrimPath, attr: &str) -> Result<AttrSpec, CommandError> {
    let view = stage
        .prim(layer)
        .ok_or_else(|| ModelError::NoSuchPrim(layer.clone()))?;
    Ok(view.attr(attr).cloned().unwrap_or_else(|| AttrSpec {
        value: query::static_value(&view, attr),
        ..Default::default()
    }))
}

/// `f` of each keyframe's value (and its layer time) and of the static one's.
fn edit(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    attr: &str,
    mut f: impl FnMut(&Value, Option<Time>) -> Option<Value>,
) -> Result<(), CommandError> {
    let mut spec = held(tx.stage(), layer, attr)?;
    if let Some(v) = spec.value.as_ref().and_then(|v| f(v, None)) {
        spec.value = Some(v);
    }
    for (t, k) in &mut spec.keyframes {
        if let Some(v) = f(&k.value, Some(*t)) {
            k.value = v;
        }
    }
    write_attr(tx, layer, attr, spec)
}

/// Position, or X, Y and Z Position: each keyframe of one goes by where the
/// others are at its time.
fn move_position(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    change: &DMat4,
    now: Time,
) -> Result<(), CommandError> {
    if !is_separated(tx.stage(), layer) {
        let mut spec = held(tx.stage(), layer, POSITION)?;
        spec.value = spec.value.as_ref().and_then(|v| moved(change, v));
        for k in spec.keyframes.values_mut() {
            k.value = moved(change, &k.value).unwrap_or_else(|| k.value.clone());
            // The path's handles turn and stretch with it.
            for t in [&mut k.spatial_in, &mut k.spatial_out]
                .into_iter()
                .flatten()
            {
                *t = change.transform_vector3((*t).into()).to_array();
            }
        }
        return write_attr(tx, layer, POSITION, spec);
    }
    let now = query::to_key_time(tx.stage(), layer, now);
    let mut specs = Vec::with_capacity(3);
    for (axis, attr) in COMPONENTS.iter().enumerate() {
        let stage = tx.stage();
        let at = |t: Time| {
            let p = COMPONENTS.map(|a| number(stage, layer, a, t));
            Value::Float(change.transform_point3(p.into())[axis])
        };
        let mut spec = held(stage, layer, attr)?;
        spec.value = Some(at(now));
        for (t, k) in &mut spec.keyframes {
            k.value = at(*t);
        }
        specs.push((*attr, spec));
    }
    for (attr, spec) in specs {
        write_attr(tx, layer, attr, spec)?;
    }
    Ok(())
}

/// Scale times `by` at each keyframe's (layer) time, its speeds with it.
fn scale(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    by: impl Fn(&Stage, Time) -> DVec3,
) -> Result<(), CommandError> {
    let stage = tx.stage();
    let mut spec = held(stage, layer, SCALE)?;
    let times = |v: &Value, by: DVec3| match v {
        Value::Vec3(s) => Value::Vec3((DVec3::from(*s) * by).to_array()),
        Value::Vec2(s) => Value::Vec2((DVec2::from(*s) * by.truncate()).to_array()),
        other => other.clone(),
    };
    if let Some(v) = &spec.value {
        spec.value = Some(times(v, by(stage, Time::ZERO)));
    }
    for (t, k) in &mut spec.keyframes {
        let by = by(stage, *t);
        k.value = times(&k.value, by);
        for eases in [&mut k.ease_in, &mut k.ease_out] {
            for (e, by) in eases.iter_mut().zip(by.to_array()) {
                e.speed *= by;
            }
        }
    }
    write_attr(tx, layer, SCALE, spec)
}

/// Rotation goes the other way round in a mirrored space.
fn reverse_speeds(tx: &mut Transaction<'_>, layer: &PrimPath) -> Result<(), CommandError> {
    let mut spec = held(tx.stage(), layer, ROTATION)?;
    let eases = |k: &mut bae_model::Keyframe| {
        let both = k.ease_in.iter_mut().chain(&mut k.ease_out);
        both.for_each(|e| e.speed = -e.speed);
    };
    spec.keyframes.values_mut().for_each(eases);
    write_attr(tx, layer, ROTATION, spec)
}
