//! The default camera of a comp: what 3D layers are seen through while no
//! camera layer is on. AE keeps it with every comp as a hidden camera layer
//! (`DLay`) and leaves out what is its own for the comp's size. It is not that
//! once the comp was resized (the zoom stays), or the user turned or set it.
//! BAE has it in the comp's `default_camera:*`.

use std::collections::HashMap;

use bae_model::schema::{DEFAULT_CAMERA, attr_def, default_camera_attr};
use bae_model::{AttrSpec, PrimSpec, PrimTree, PrimType, Value};

use super::{Chunk, Clock, CompFrame, DEFAULT_APERTURE, LayerInfo, Reader, set};
use crate::{mapping, names};

/// Where a camera layer has its point of interest.
const ANCHOR: &str = "transform:anchor_point";
const POINT_OF_INTEREST: &str = "transform:point_of_interest";

/// What `attr` of the default camera of a comp of `size` is when nothing was
/// set, its zoom being `zoom` (`own`: the comp's own).
fn own_value(attr: &str, size: (u32, u32), zoom: f64, own: f64) -> Option<Value> {
    let [x, y] = [size.0, size.1].map(|n| f64::from(n) / 2.0);
    Some(match attr {
        "camera:zoom" | "camera:focus_distance" => Value::Float(own),
        "camera:aperture" => Value::Float(DEFAULT_APERTURE),
        // (In front of the comp as far as its zoom, which may be another size's.)
        "transform:position" => Value::Vec3([x, y, -zoom]),
        POINT_OF_INTEREST => Value::Vec3([x, y, 0.0]),
        _ => attr_def(&PrimType::LAYER, attr)?.default.to_value()?,
    })
}

/// The same but for how AE rounds what it works out.
fn same(a: &Value, b: &Value) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0);
    match (a, b) {
        (Value::Vec3(a), Value::Vec3(b)) => a.iter().zip(b).all(|(a, b)| near(*a, *b)),
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => near(a, b),
            _ => a == b,
        },
    }
}

impl Reader<'_> {
    /// The default camera of the comp in `chunk`, into its attributes `s`.
    pub(super) fn default_camera(
        &self,
        chunk: &Chunk<'_>,
        comp_path: &str,
        clock: Clock,
        comp: CompFrame,
        s: &mut PrimSpec,
    ) {
        let Some(list) = chunk.children.iter().find(|c| c.is_list(b"DLay")) else {
            return;
        };
        let info = LayerInfo::read(list, self);
        if info.kind != "camera" {
            return;
        }
        // (Nobody sees it, or could do anything about what is reported of it.)
        let mut report = Vec::new();
        let none = HashMap::new();
        let camera = self.layer(
            &info,
            list,
            "camera",
            comp_path,
            comp_path,
            &none,
            clock,
            comp,
            &mut report,
        );
        let kept = camera.spec.attrs.iter().filter_map(|(name, a)| {
            let m = mapping::property("Layer", &names::decode(name)?)?;
            let attr = match m.attr {
                ANCHOR => POINT_OF_INTEREST,
                attr => attr,
            };
            Some((attr, m.conv.import(a.value.as_ref()?)?))
        });
        let kept: HashMap<&str, Value> = kept.collect();
        let own = comp.default_zoom();
        let zoom = kept.get("camera:zoom").and_then(Value::as_f64);
        for (attr, v) in &kept {
            if let Some(name) = default_camera_attr(attr)
                && let Some(own) = own_value(attr, comp.size, zoom.unwrap_or(own), own)
                && !same(v, &own)
            {
                set(s, &name, v.clone());
            }
        }
        if !info.flags.towards {
            set(s, TYPE, Value::Enum("one_node".into()));
        }
    }
}

const TYPE: &str = "default_camera:type";

/// The default camera of comp `t` as a camera layer has it (AE's names and
/// units), without what is AE's own.
pub(super) fn as_layer(t: &PrimTree) -> PrimTree {
    let mut spec = PrimSpec::def(PrimType::LAYER);
    for (name, a) in &t.spec.attrs {
        let Some(name) = name.strip_prefix(DEFAULT_CAMERA) else {
            continue;
        };
        let of = |group: &str| {
            let attr = format!("{group}:{name}");
            let attr = match attr.as_str() {
                POINT_OF_INTEREST => ANCHOR,
                attr => attr,
            };
            mapping::property_of_attr("Layer", attr)
        };
        if let Some(m) = of("camera").or_else(|| of("transform"))
            && let Some(v) = a.value.as_ref().and_then(|v| m.conv.export(v))
        {
            let key = names::encode_names(m.ae);
            spec.attrs.insert(key.into(), AttrSpec::with_value(v));
        }
    }
    PrimTree {
        name: "default_camera".to_owned(),
        spec,
        children: Vec::new(),
    }
}

/// Whether the default camera of comp `t` turns towards its point of interest.
pub(super) fn aims(t: &PrimTree) -> bool {
    let ty = t.spec.attrs.get(TYPE).and_then(|a| a.value.as_ref());
    ty.and_then(Value::as_str) != Some("one_node")
}
