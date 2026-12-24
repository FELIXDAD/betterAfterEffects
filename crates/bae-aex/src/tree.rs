//! A layer's property tree as AE's Dynamic Stream suite shows it, from the
//! layer's prims ([`bae_render::effect::TreeNode`]): AE's groups and match
//! names come from the AE interchange mapping (`bae_interop_ae::mapping`),
//! the same names .aep import and export use.

use std::sync::Arc;

use bae_aex_host::definitions::{Definition, numbers};
use bae_aex_host::ipc::{MaskPath, StreamGroup, StreamKind, StreamNode};
use bae_interop_ae::export::ae_match_name;
use bae_interop_ae::mapping;
use bae_model::effect::{EffectDef, ParamKind};
use bae_model::{PrimPath, Value};
use bae_render::effect::TreeNode;

const TEXT: &str = "ADBE Text Properties";

/// AE's tree of a layer of kind `kind` (`text`, `shape`, `camera` …), and the effects in
/// it. `definition`: an effect's by match name; `layer_id`: AE's number of a layer.
pub(crate) fn stream_tree(
    kind: &str,
    layer: &TreeNode,
    definition: &dyn Fn(&str) -> Option<Arc<EffectDef>>,
    layer_id: &dyn Fn(&PrimPath) -> u32,
) -> (StreamNode, Vec<Definition>) {
    let mut made = Made {
        definition,
        layer_id,
        effects: Vec::new(),
    };
    let mut root = StreamNode {
        match_name: match kind {
            "text" => "ADBE Text Layer",
            "shape" => "ADBE Vector Layer",
            "camera" => "ADBE Camera Layer",
            "light" => "ADBE Light Layer",
            _ => "ADBE AV Layer",
        }
        .into(),
        group: StreamGroup::Named,
        ..StreamNode::default()
    };
    leaves(&mut root, "Layer", layer);
    for child in &layer.children {
        made.place(&mut root, child, Place::Layer);
    }
    (root, made.effects)
}

struct Made<'a> {
    definition: &'a dyn Fn(&str) -> Option<Arc<EffectDef>>,
    layer_id: &'a dyn Fn(&PrimPath) -> u32,
    effects: Vec<Definition>,
}

/// Where a prim's AE group goes.
#[derive(Clone, Copy)]
enum Place {
    /// Among the layer's own groups.
    Layer,
    /// Inside a shape group's contents.
    Shapes,
    /// Inside a text animator.
    Animator,
}

impl Made<'_> {
    /// Adds `prim` (and what it holds) under `parent`.
    fn place(&mut self, parent: &mut StreamNode, prim: &TreeNode, at: Place) {
        let token = |attr: &str| {
            prim.attrs
                .iter()
                .find(|a| a.attr == attr)
                .and_then(|a| a.value.as_str())
                .map(str::to_owned)
        };
        let (container, name): (&[(&str, StreamGroup)], Option<String>) =
            match (prim.prim_type.as_str(), at) {
                ("Mask", _) => (
                    &[("ADBE Mask Parade", StreamGroup::Indexed)],
                    Some("ADBE Mask Atom".into()),
                ),
                ("Effect", _) => (
                    &[("ADBE Effect Parade", StreamGroup::Indexed)],
                    token("match_name"),
                ),
                ("TextAnimator", _) => (
                    &[
                        (TEXT, StreamGroup::Named),
                        ("ADBE Text Animators", StreamGroup::Indexed),
                    ],
                    ae_match_name("TextAnimator", token),
                ),
                ("TextSelector", Place::Animator) => (
                    &[("ADBE Text Selectors", StreamGroup::Indexed)],
                    ae_match_name("TextSelector", token),
                ),
                (ty, Place::Shapes) => (
                    &[("ADBE Vectors Group", StreamGroup::Indexed)],
                    ae_match_name(ty, token),
                ),
                (ty, Place::Layer) => (
                    &[("ADBE Root Vectors Group", StreamGroup::Indexed)],
                    ae_match_name(ty, token),
                ),
                (ty, Place::Animator) => (&[], ae_match_name(ty, token)),
            };
        let Some(name) = name else {
            // A folder of prims (masks, effects, contents): its prims go here.
            for child in &prim.children {
                self.place(parent, child, at);
            }
            return;
        };
        let holder = group(parent, container);
        holder.children.push(StreamNode {
            match_name: name,
            group: StreamGroup::Named,
            ..StreamNode::default()
        });
        let node = holder.children.last_mut().expect("pushed");
        if prim.prim_type == "Effect" {
            self.effect(node, prim);
        } else {
            leaves(node, &prim.prim_type, prim);
        }
        let inner = match prim.prim_type.as_str() {
            "ShapeGroup" => Place::Shapes,
            "TextAnimator" => Place::Animator,
            _ => at,
        };
        for child in &prim.children {
            self.place(node, child, inner);
        }
    }

    /// An effect's parameters: AE's `<effect match name>-NNNN`.
    fn effect(&mut self, node: &mut StreamNode, prim: &TreeNode) {
        let mut paths = Vec::new();
        if let Some(effect) = (self.definition)(&node.match_name) {
            let of_path = effect.params.iter().filter(|p| p.kind == ParamKind::Path);
            paths.extend(of_path.map(|p| p.id));
            let effect = Definition::of(effect);
            node.definition = Some(effect.id);
            if !self.effects.contains(&effect) {
                self.effects.push(effect);
            }
        }
        for a in &prim.attrs {
            let Some(id) = bae_model::effect::param_id(&a.attr) else {
                continue;
            };
            let name = format!("{}-{id:04}", node.match_name);
            let mut leaf = leaf_node(&name, &a.value, a.animated);
            // (A path parameter's is a mask, whose number is not known here.)
            if let Value::PrimRef(at) = &a.value
                && !paths.contains(&id)
            {
                (leaf.kind, leaf.value[0]) = (StreamKind::Layer, f64::from((self.layer_id)(at)));
            }
            node.children.push(leaf);
        }
    }
}

/// The group at `path` under `parent` (named groups made on the way).
fn group<'a>(parent: &'a mut StreamNode, path: &[(&str, StreamGroup)]) -> &'a mut StreamNode {
    let Some(((name, kind), rest)) = path.split_first() else {
        return parent;
    };
    let at = match parent.children.iter().position(|c| c.match_name == *name) {
        Some(i) => i,
        None => {
            parent.children.push(StreamNode {
                match_name: (*name).into(),
                group: *kind,
                ..StreamNode::default()
            });
            parent.children.len() - 1
        }
    };
    group(&mut parent.children[at], rest)
}

/// The properties of a `prim_type` prim, each where AE has it.
fn leaves(node: &mut StreamNode, prim_type: &str, prim: &TreeNode) {
    let aims = ["ADBE Camera Layer", "ADBE Light Layer"].contains(&node.match_name.as_str());
    for a in &prim.attrs {
        // AE keeps a camera's or light's point of interest where others have the anchor.
        let attr = match a.attr.as_str() {
            "transform:anchor_point" if aims => continue,
            "transform:point_of_interest" if aims => "transform:anchor_point",
            attr => attr,
        };
        let Some(m) = mapping::property_of_attr(prim_type, attr) else {
            continue;
        };
        let Some((leaf, groups)) = m.ae.split_last() else {
            continue;
        };
        let path: Vec<(&str, StreamGroup)> =
            groups.iter().map(|g| (*g, StreamGroup::Named)).collect();
        let value = m.conv.export(&a.value).unwrap_or_else(|| a.value.clone());
        group(node, &path)
            .children
            .push(leaf_node(leaf, &value, a.animated));
    }
}

/// A bezier path as the runner's path outlines hold it.
pub(crate) fn outline(path: &bae_model::BezierPath) -> MaskPath {
    MaskPath {
        id: 0,
        name: String::new(),
        closed: path.closed,
        inverted: false,
        mode: 0,
        vertices: (0..path.vertices.len())
            .map(|i| {
                let at = |v: &[[f64; 2]]| v.get(i).copied().unwrap_or([0.0; 2]);
                let ([x, y], [ix, iy], [ox, oy]) = (
                    path.vertices[i],
                    at(&path.in_tangents),
                    at(&path.out_tangents),
                );
                [x, y, ix, iy, ox, oy]
            })
            .collect(),
        opacity: 100.0,
        feather: [0.0; 2],
        expansion: 0.0,
        linear_falloff: false,
        feathers: Vec::new(),
    }
}

/// A property `match_name` holding `value`.
fn leaf_node(match_name: &str, value: &Value, animated: bool) -> StreamNode {
    let spatial = ["Position", "Anchor", "Point"]
        .iter()
        .any(|w| match_name.contains(w));
    let mut node = StreamNode {
        match_name: match_name.into(),
        name: match_name.trim_start_matches("ADBE ").into(),
        group: StreamGroup::Leaf,
        animated,
        ..StreamNode::default()
    };
    node.value = numbers(value).unwrap_or_default();
    node.kind = match value {
        Value::Float(_) | Value::Int(_) | Value::Bool(_) => StreamKind::OneD,
        Value::Vec2(_) if spatial => StreamKind::TwoDSpatial,
        Value::Vec2(_) => StreamKind::TwoD,
        Value::Vec3(_) if spatial => StreamKind::ThreeDSpatial,
        Value::Vec3(_) => StreamKind::ThreeD,
        Value::Color(_) => StreamKind::Color,
        Value::Bezier(path) => {
            node.path = Some(outline(path));
            StreamKind::Path
        }
        Value::TextDocument(doc) => {
            node.text = Some(doc.text.clone());
            StreamKind::Text
        }
        _ => StreamKind::NoData,
    };
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_render::effect::TreeAttr;

    fn prim(prim_type: &str, attrs: Vec<(&str, Value, bool)>, children: Vec<TreeNode>) -> TreeNode {
        TreeNode {
            prim_type: prim_type.into(),
            attrs: attrs
                .into_iter()
                .map(|(attr, value, animated)| TreeAttr {
                    attr: attr.into(),
                    value,
                    animated,
                })
                .collect(),
            children,
        }
    }

    /// The node at match-name path `path` under `node`.
    fn at<'a>(node: &'a StreamNode, path: &[&str]) -> &'a StreamNode {
        path.iter().fold(node, |n, name| {
            n.children
                .iter()
                .find(|c| c.match_name == *name)
                .unwrap_or_else(|| panic!("no {name} under {}", n.match_name))
        })
    }

    /// A shape layer's transform, contents and masks land in AE's groups
    /// under AE's match names, with their values and kinds.
    #[test]
    fn a_shape_layer_reads_as_aes_tree() {
        let rect = prim(
            "Rect",
            vec![("size", Value::Vec2([40.0, 20.0]), false)],
            Vec::new(),
        );
        let group = prim("ShapeGroup", Vec::new(), vec![rect]);
        let path = bae_model::BezierPath {
            closed: true,
            vertices: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            in_tangents: vec![[0.0; 2]; 3],
            out_tangents: vec![[0.0; 2]; 3],
            ..Default::default()
        };
        let mask = prim(
            "Mask",
            vec![("path", Value::Bezier(path.into()), false)],
            Vec::new(),
        );
        let layer = prim(
            "Layer",
            vec![("transform:position", Value::Vec2([100.0, 50.0]), true)],
            vec![group, mask],
        );
        let (tree, effects) = stream_tree("shape", &layer, &|_| None, &|_| 0);
        assert!(effects.is_empty());
        assert_eq!(tree.match_name, "ADBE Vector Layer");
        let position = at(&tree, &["ADBE Transform Group", "ADBE Position"]);
        assert_eq!(position.kind, StreamKind::TwoDSpatial);
        assert_eq!(position.value, [100.0, 50.0, 0.0, 0.0]);
        assert!(position.animated);
        let contents = at(&tree, &["ADBE Root Vectors Group"]);
        assert_eq!(contents.group, StreamGroup::Indexed);
        let size = at(
            contents,
            &[
                "ADBE Vector Group",
                "ADBE Vectors Group",
                "ADBE Vector Shape - Rect",
                "ADBE Vector Rect Size",
            ],
        );
        assert_eq!((size.kind, size.value[0]), (StreamKind::TwoD, 40.0));
        let shape = at(
            &tree,
            &["ADBE Mask Parade", "ADBE Mask Atom", "ADBE Mask Shape"],
        );
        assert_eq!(shape.kind, StreamKind::Path);
        assert_eq!(shape.path.as_ref().map(|p| p.vertices.len()), Some(3));
    }

    /// AE has what a camera or a light looks at where other layers have their anchor point.
    #[test]
    fn a_camera_s_point_of_interest_is_its_anchor() {
        let at_point = |v: f64| Value::Vec3([v, 90.0, 0.0]);
        let layer = prim(
            "Layer",
            vec![
                ("transform:anchor_point", at_point(1.0), false),
                ("transform:point_of_interest", at_point(160.0), false),
            ],
            Vec::new(),
        );
        for (kind, x) in [("camera", 160.0), ("light", 160.0), ("solid", 1.0)] {
            let (tree, _) = stream_tree(kind, &layer, &|_| None, &|_| 0);
            let anchor = at(&tree, &["ADBE Transform Group", "ADBE Anchor Point"]);
            assert_eq!(anchor.value, [x, 90.0, 0.0, 0.0], "{kind}");
            assert_eq!(tree.children[0].children.len(), 1);
        }
    }
}
