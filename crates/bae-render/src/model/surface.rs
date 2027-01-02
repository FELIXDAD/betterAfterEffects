//! Surface queries use the same geometry, camera and layer matrices as the viewer.
//! No colour or depth buffer readback. A hit is local to the moving layer.
use super::{Model, ModelFile, State, get_file, shapes};
use bae_anim::{EvaluatedComp, EvaluatedLayer, LayerSource};
use bae_model::{PrimPath, Stage};
use glam::{DMat4, DVec3};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Hit {
    pub layer: PrimPath,
    pub position: [f64; 3],
    pub distance: f64,
}

fn geometry(
    stage: &Stage,
    layer: &EvaluatedLayer,
    file: &dyn Fn(&PrimPath) -> Option<PathBuf>,
) -> Option<(Arc<Model>, DMat4)> {
    if let Some(mesh) = &layer.mesh {
        return Some((shapes::cached(mesh)?, layer.world_matrix));
    }
    let LayerSource::Asset { asset, info, .. } = &layer.source else {
        return None;
    };
    if info.kind != "model" {
        return None;
    }
    let file = ModelFile::of(&stage.prim(asset)?, file(asset)?);
    let State::Ready(model) = get_file(&file, false) else {
        return None;
    };
    let world = layer.world_matrix * model.layer_matrix();
    Some((model, world))
}

/// The nearest visible triangle along a camera ray. Keep the ray's parameter
/// in world units even for non-uniformly scaled and nested objects.
pub fn pick(
    stage: &Stage,
    comp: &EvaluatedComp,
    file: &dyn Fn(&PrimPath) -> Option<PathBuf>,
    origin: DVec3,
    direction: DVec3,
) -> Option<Hit> {
    let dir = direction.try_normalize()?;
    let mut best = f64::INFINITY;
    let mut hit = None;
    for layer in &comp.layers {
        if !layer.visible || !layer.switches.enabled {
            continue;
        }
        let Some((model, world)) = geometry(stage, layer, file) else {
            continue;
        };
        let inv = world.inverse();
        if !inv.is_finite() {
            continue;
        }
        let start = inv.transform_point3(origin);
        let ray = inv.transform_vector3(dir);
        if let Some(t) = intersect(&model, start, ray, best) {
            best = t;
            let position = layer
                .world_matrix
                .inverse()
                .transform_point3(origin + dir * t);
            hit = Some(Hit {
                layer: layer.path.clone(),
                position: position.to_array(),
                distance: t,
            });
        }
    }
    hit
}

fn intersect(model: &Model, origin: DVec3, dir: DVec3, limit: f64) -> Option<f64> {
    let [lo, hi] = model.bounds();
    let mut near: f64 = 0.;
    let mut far = limit;
    for i in 0..3 {
        let (lo, hi) = (f64::from(lo[i]) - origin[i], f64::from(hi[i]) - origin[i]);
        if dir[i] == 0. {
            if lo > 0. || hi < 0. {
                return None;
            }
        } else {
            let (a, b) = (lo / dir[i], hi / dir[i]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    if near > far {
        return None;
    }
    let mut best = limit;
    for part in &model.parts {
        let vertex = |i: u32| DVec3::from_array(part.positions[i as usize].map(f64::from));
        for tri in part.indices.chunks_exact(3) {
            let a = vertex(tri[0]);
            let (e, f) = (vertex(tri[1]) - a, vertex(tri[2]) - a);
            let p = dir.cross(f);
            let det = e.dot(p);
            if det == 0. {
                continue;
            }
            let delta = origin - a;
            let u = delta.dot(p) / det;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = delta.cross(e);
            let v = dir.dot(q) / det;
            if v < 0. || u + v > 1. {
                continue;
            }
            let t = f.dot(q) / det;
            if t > 0. && t < best {
                best = t;
            }
        }
    }
    (best < limit).then_some(best)
}
