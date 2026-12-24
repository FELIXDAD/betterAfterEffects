//! A project without what no `.aep` can have of it (`super::unwritable`
//! lists it), for a user who saves it all the same.

use super::definitions::Definitions;
use super::effects::{self, EffectDefs, Problem};
use super::{check, essential, layer_styles, string};
use crate::Interchange;
use bae_model::PrimTree;

/// `doc` with all that [`super::unwritable`] lists left out: layers of a kind
/// AE has not, effects BAE cannot write, single parameters where only they are
/// in the way.
pub fn without_unwritable(doc: &Interchange, defs: &dyn EffectDefs) -> Interchange {
    let defs = Definitions::new(doc, defs);
    let mut out = doc.clone();
    for t in &mut out.prims {
        match t.name.as_str() {
            "project" => {
                if crate::aep::color::written(Some(t)).is_none() {
                    t.spec.attrs.remove("working_space");
                }
                let attrs = &mut t.spec.attrs;
                attrs.retain(|k, _| k != "ae:workingGamma" || !check::odd_gamma(doc));
            }
            "comps" => t.children.iter_mut().for_each(|c| comp(c, &defs)),
            _ => {}
        }
    }
    out
}

fn comp(t: &mut PrimTree, defs: &Definitions<'_>) {
    for list in t.children.iter_mut().filter(|c| c.name == "layers") {
        list.children
            .retain(|l| check::known_kind(string(l, "kind").unwrap_or("solid")));
        for layer in &mut list.children {
            self::layer(layer, defs);
        }
    }
    let path = format!("/comps/{}", t.name);
    let known = essential::known_entries(t, &path, defs);
    fn keep(list: &mut Vec<PrimTree>, known: &[String]) {
        let property = |e: &PrimTree| {
            let ty = e.spec.prim_type.as_ref();
            ty.is_some_and(|t| t.as_str() == "EssentialProperty")
        };
        list.retain(|e| !property(e) || known.contains(&e.name));
        for e in list {
            keep(&mut e.children, known);
        }
    }
    for list in t.children.iter_mut().filter(|c| c.name == "essential") {
        keep(&mut list.children, &known);
    }
}

fn layer(t: &mut PrimTree, defs: &Definitions<'_>) {
    t.spec.attrs.retain(|k, _| !check::kept_styles(k));
    t.children.retain(|g| !check::unknown_content(g));
    for g in &mut t.children {
        if g.name == bae_model::layer_styles::PRIM {
            for (.., id) in layer_styles::not_written(g) {
                g.spec.attrs.remove(&bae_model::effect::param_attr(id));
            }
        }
        if g.name == "effects" {
            g.children.retain_mut(|e| effect(e, defs));
        }
    }
}

/// `t` without the parameters that cannot be written; whether the rest can.
fn effect(t: &mut PrimTree, defs: &Definitions<'_>) -> bool {
    let mn = string(t, "match_name").unwrap_or("").to_owned();
    let whole = t.clone();
    t.spec
        .attrs
        .retain(|k, a| check::parameter_problem(&whole, &mn, k, a).is_none());
    loop {
        let def = defs.of(t).def.map(std::borrow::Cow::into_owned);
        let id = match effects::plan(t, &mn, def.as_ref()) {
            Ok(_) => return true,
            Err(Problem::NoDefinition) => return false,
            Err(Problem::Parameter(id)) => id,
        };
        let set = t.spec.attrs.remove(&bae_model::effect::param_attr(id));
        if set.is_none() {
            return false;
        }
    }
}
