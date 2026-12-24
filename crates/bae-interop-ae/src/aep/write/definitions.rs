//! What each effect is written from. A pseudo effect carries its definition
//! itself. A plug-in's effect is written from the one the AE project it was
//! read from has (kept on `/project`, [`pard::plug_ins`]), as it was: the
//! plug-in need not be installed, and may be another version than the one
//! the project was made with. The rest from the app's definitions.

use super::super::pard;
use super::effects::{self, EffectDefs};
use super::*;
use bae_model::EffectDef;
use bae_model::effect::DEFINITION_ATTR;
use std::borrow::Cow;
use std::collections::HashSet;

pub(super) struct Definitions<'a> {
    app: &'a dyn EffectDefs,
    /// The AE project's own, by matchName.
    kept: HashMap<String, pard::Kept>,
    /// What the project's expressions have between quotes.
    quoted: HashSet<&'a str>,
    /// The footage items that are one layer of a PSD file (their paths).
    psd_layers: HashSet<String>,
}

/// An effect's definition, and its parameter list (`parT`) where the AE
/// project it is from has one.
pub(super) struct Definition<'d> {
    pub(super) def: Option<Cow<'d, EffectDef>>,
    pub(super) part: Option<&'d [u8]>,
}

impl<'a> Definitions<'a> {
    pub(super) fn new(doc: &'a Interchange, app: &'a dyn EffectDefs) -> Self {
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
        let mut quoted = HashSet::new();
        doc.prims.iter().for_each(|t| quotes(t, &mut quoted));
        let mut psd_layers = HashSet::new();
        for t in &doc.prims {
            psd(t, "", &mut psd_layers);
        }
        Definitions {
            app,
            kept,
            quoted,
            psd_layers,
        }
    }

    /// Whether `layer` shows one layer of a PSD file.
    pub(super) fn is_of_psd(&self, layer: &PrimTree) -> bool {
        reference(layer, "source").is_some_and(|s| self.psd_layers.contains(s))
    }

    /// What effect `mn` has besides its parameters when it is new: an installed
    /// plug-in's own, without which some end the AE that opens the project.
    pub(super) fn new_state(&self, mn: &str) -> Option<Vec<u8>> {
        effects::new_state(mn).or_else(|| self.app.new_state(mn))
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
        // AE's own, whatever a file of an earlier BAE says of them.
        if effects::ae_params(mn).is_some() || effects::is_obsolete(mn) {
            return of(self.app.def(mn).map(Cow::Owned));
        }
        // One with a longer name than AE opens is written anew where that can be.
        let anew = mn != bae_model::effect::ae_name(mn) && self.app.def(mn).is_some();
        if let Some(kept) = self.kept.get(mn).filter(|_| !anew)
            && effects::misfit(effect, mn, &kept.def).is_none()
        {
            return Definition {
                def: Some(Cow::Borrowed(&kept.def)),
                part: Some(&kept.part),
            };
        }
        // None: a plug-in that is not installed (`effects::plan` says so).
        of(self.app.def(mn).map(Cow::Owned))
    }

    /// See [`EffectDefs::as_ae_keeps`].
    pub(super) fn as_ae_keeps(&self, mn: &str, effect: &bae_model::PrimSpec) -> Vec<(u32, Value)> {
        self.app.as_ae_keeps(mn, effect)
    }

    pub(super) fn default_names(&self, mn: &str) -> Vec<String> {
        self.app.default_names(mn)
    }

    /// Whether an expression may find an effect by this name: any that has it
    /// between quotes, whichever effect it means.
    pub(super) fn is_quoted(&self, name: &str) -> bool {
        self.quoted.contains(name)
    }
}

/// The paths of the footage in `tree` (in `folder`) that is a layer of a PSD.
fn psd(tree: &PrimTree, folder: &str, out: &mut HashSet<String>) {
    let path = format!("{folder}/{}", tree.name);
    tree.children.iter().for_each(|c| psd(c, &path, out));
    if tree
        .spec
        .attrs
        .contains_key(bae_model::psd::LayerImage::KEY)
    {
        out.insert(path);
    }
}

/// What the expressions of `tree` and its children have between two quotes
/// of a kind, and what is between those (a quote in a comment shifts them).
fn quotes<'a>(tree: &'a PrimTree, out: &mut HashSet<&'a str>) {
    for x in tree
        .spec
        .attrs
        .values()
        .filter_map(|a| a.expression.as_ref())
    {
        for quote in ['"', '\'', '`'] {
            out.extend(x.source.split(quote));
        }
    }
    tree.children.iter().for_each(|c| quotes(c, out));
}
