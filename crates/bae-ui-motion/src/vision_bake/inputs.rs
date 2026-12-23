//! Inputs to the layer-space render in `start`. Compare composed attributes
//! (including their keyframes and expressions), not the edit history.
use bae_anim::schema::{comp, effect, layer};
use bae_model::{AttrSpec, PrimPath, PrimType, PrimView, Stage, Value};
use bae_motion::query;
use std::collections::{BTreeMap, HashSet};

#[derive(PartialEq)]
struct Input {
    path: PrimPath,
    ty: Option<PrimType>,
    attrs: BTreeMap<String, AttrSpec>,
}

impl Input {
    fn read(prim: &PrimView<'_>, include: impl Fn(&str) -> bool) -> Self {
        Self {
            path: prim.path().clone(),
            ty: prim.prim_type().cloned(),
            attrs: prim
                .attr_names()
                .into_iter()
                .filter(|name| include(name))
                .filter_map(|name| Some((name.to_owned(), prim.attr(name)?.clone())))
                .collect(),
        }
    }
}

#[derive(PartialEq)]
pub(super) struct FreezeInputs {
    sixteen: bool,
    // Order matters for effects, masks, shape contents and nested layers.
    nodes: Vec<Input>,
}

impl FreezeInputs {
    pub(super) fn capture(stage: &Stage, roto: &PrimPath) -> Option<Self> {
        let path = bae_motion::effect::layer_of_effect(roto)?;
        let owner = stage.prim(&path)?;
        let comp = stage.prim(&query::owning_comp(stage, &path)?)?;
        let mut nodes = vec![
            Input::read(&comp, |name| {
                matches!(
                    name,
                    comp::FRAME_RATE | comp::DURATION | comp::FRAME_BLENDING
                )
            }),
            // `alone` removes the outer transform, opacity and compositing switches.
            Input::read(&owner, |name| {
                matches!(
                    name,
                    layer::KIND
                        | layer::SOURCE
                        | layer::START_TIME
                        | layer::IN_POINT
                        | layer::OUT_POINT
                        | layer::STRETCH
                        | layer::TIME_REMAP_ENABLED
                        | layer::TIME_REMAP
                        | layer::FRAME_BLENDING
                        | layer::EFFECTS_ENABLED
                        | layer::QUALITY
                        | layer::COLLAPSE_TRANSFORMATION
                        | "sampling"
                ) || name.starts_with("text:")
                    || name.starts_with(bae_model::essential::OVERRIDE_PREFIX)
            }),
        ];
        let mut pending = bae_motion::effect::effects_of(stage, &path);
        let index = pending.iter().position(|fx| fx == roto)?;
        pending.truncate(index + 1);
        pending.extend(
            owner
                .children()
                .into_iter()
                .filter(|p| matches!(p.name(), layer::MASKS | layer::CONTENTS | layer::ANIMATORS)),
        );
        pending.extend(
            owner
                .value(layer::SOURCE)
                .and_then(Value::as_prim_ref)
                .cloned(),
        );
        pending.reverse();

        // A precomp's pixels depend on its layer stack and their source assets.
        // Visit shared assets just once and tolerate cyclic references.
        let mut seen = HashSet::new();
        while let Some(path) = pending.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(prim) = stage.prim(&path) else {
                continue;
            };
            nodes.push(Input::read(&prim, |name| {
                if prim.is_a(&PrimType::EFFECT) {
                    return matches!(
                        name,
                        effect::MATCH_NAME
                            | effect::ENABLED
                            | bae_model::effect::MASK_ATTR
                            | "state"
                    ) || name.starts_with(effect::PARAM_PREFIX);
                }
                !matches!(
                    name,
                    "name"
                        | "label"
                        | "comment"
                        | "guides"
                        | "locked"
                        | "shy"
                        | "work_area_start"
                        | "work_area_duration"
                        | "poster_time"
                )
            }));
            if prim.is_a(&PrimType::COMP) {
                pending.extend(query::comp_layers(stage, &path).into_iter().rev());
            } else if !prim.is_a(&PrimType::ASSET) {
                pending.extend(
                    prim.children()
                        .into_iter()
                        .rev()
                        .filter(|child| child.name() != query::MARKERS),
                );
                if prim.is_a(&PrimType::LAYER) {
                    pending.extend(
                        prim.value(layer::SOURCE)
                            .and_then(Value::as_prim_ref)
                            .cloned(),
                    );
                }
            }
        }
        Some(Self {
            sixteen: crate::project::project_depth(stage) != "8",
            nodes,
        })
    }
}
