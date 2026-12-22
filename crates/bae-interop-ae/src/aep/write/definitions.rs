//! What each effect is written from. A pseudo effect carries its definition
//! itself. A plug-in's effect is written from the one the AE project it was
//! read from has (kept on `/project`, [`pard::plug_ins`]), as it was: the
//! plug-in need not be installed, and may be another version than the one
//! the project was made with. The rest from the app's definitions.

use super::super::pard;
use super::effects::{self, EffectDefs};
use super::*;
use bae_model::EffectDef;
use bae_model::effect::{DEFINITION_ATTR, param_id};
use std::borrow::Cow;

pub(super) struct Definitions<'a> {
    app: &'a dyn EffectDefs,
    /// The AE project's own, by matchName.
    kept: HashMap<String, pard::Kept>,
}

/// An effect's definition, and its parameter list (`parT`) where the AE
/// project it is from has one.
pub(super) struct Definition<'d> {
    pub(super) def: Option<Cow<'d, EffectDef>>,
    pub(super) part: Option<&'d [u8]>,
}

impl<'a> Definitions<'a> {
    pub(super) fn new(doc: &Interchange, app: &'a dyn EffectDefs) -> Self {
        let project = doc.prims.iter().find(|t| t.name == "project");
        let attrs = project.into_iter().flat_map(|p| &p.spec.attrs);
        let kept = attrs
            .filter_map(|(name, a)| {
                let mn = pard::kept_effect(name)?;
                let Some(Value::Bytes(data)) = &a.value else {
                    return None;
                };
                let kept = pard::kept(&mn, data)?;
                Some((mn, kept))
            })
            .collect();
        Definitions { app, kept }
    }

    pub(super) fn of(&self, effect: &PrimTree) -> Definition<'_> {
        let of = |def| Definition { def, part: None };
        if let Some(own) =
            string(effect, DEFINITION_ATTR).and_then(|j| serde_json::from_str(j).ok())
        {
            return of(Some(Cow::Owned(own)));
        }
        let Some(mn) = string(effect, "match_name") else {
            return of(None);
        };
        if effects::ae_params(mn).is_some() {
            return of(self.app.def(mn).map(Cow::Owned));
        }
        if let Some(kept) = self.kept.get(mn)
            && fits(effect, mn, &kept.def)
        {
            return Definition {
                def: Some(Cow::Borrowed(&kept.def)),
                part: Some(&kept.part),
            };
        }
        // Parameters of another version of the plug-in: as their values are.
        of(self
            .app
            .def(mn)
            .filter(|d| fits(effect, mn, d))
            .map(Cow::Owned))
    }

    pub(super) fn default_names(&self, mn: &str) -> Vec<String> {
        self.app.default_names(mn)
    }
}

/// Whether `def` has each parameter `effect` has a value of, as a kind the
/// value can be of.
fn fits(effect: &PrimTree, mn: &str, def: &EffectDef) -> bool {
    use effects::*;
    let number = |kind| {
        matches!(
            kind,
            SLIDER | FIX_SLIDER | FLOAT_SLIDER | ANGLE | CHECKBOX | POPUP
        )
    };
    effect.spec.attrs.iter().all(|(name, a)| {
        let Some(id) = param_id(name) else {
            return true;
        };
        let Some(kind) = def.param(id).and_then(kind_of) else {
            return false;
        };
        match kind_of_value(mn, a) {
            Some(value @ (COLOR | POINT | POINT_3D)) => value == kind,
            Some(value) if number(value) => number(kind),
            _ => !number(kind) && !matches!(kind, COLOR | POINT | POINT_3D),
        }
    })
}
