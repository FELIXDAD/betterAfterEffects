//! The parameters expressions name in English, by number.
//!
//! After Effects looks a parameter up by the name it shows, in the language it
//! runs in: `effect("Drift Over Time")("Direction")`, as its own presets have
//! it, fails in a Chinese AE and turns the expression off (AE 26.2.1; applying
//! the preset there translates it). `effect("Drift Over Time")(1)` works in
//! all of them.

use super::effects::{self, EffectDefs};
use super::*;
use bae_model::effect::EffectParamDef;
use std::borrow::Cow;

/// `doc` with the English names of built-in effects' parameters in its
/// expressions as numbers, where the effect's name tells which effect it is.
pub(super) fn numbered<'a>(doc: &'a Interchange, defs: &dyn EffectDefs) -> Cow<'a, Interchange> {
    let mut names = Names {
        defs,
        effects: HashMap::new(),
        own: Vec::new(),
        places: HashMap::new(),
    };
    doc.prims.iter().for_each(|t| names.collect(t));
    if !doc.prims.iter().any(|t| names.has(t)) {
        return Cow::Borrowed(doc);
    }
    let mut doc = doc.clone();
    doc.prims.iter_mut().for_each(|t| names.number(t));
    Cow::Owned(doc)
}

struct Names<'d, 'a> {
    defs: &'d dyn EffectDefs,
    /// The matchNames of the effects there are of each name.
    effects: HashMap<&'a str, Vec<&'a str>>,
    /// The names and matchNames of those on the layer an expression is on.
    own: Vec<(String, String)>,
    /// Where each effect's parameters are, once asked for.
    places: HashMap<String, Places>,
}

/// AE's effects whose parameters keep their names: Puppet's and Paint's are in
/// groups BAE does not list, and the others open a dialog when a script adds
/// them, so that nobody has compared their numbers. All others' are AE's:
/// `property(n).matchName` in AE 26.2.1, 293 effects with 3707 parameters of the
/// table and 74 more, group ends and hidden parameters counted, Compositing
/// Options after them.
const NOT_NUMBERED: &[&str] = &[
    "ADBE Apply Color LUT",
    "ADBE Apply Color LUT2",
    "ADBE FreePin3",
    "ADBE Numbers2",
    "ADBE Paint",
    "ADBE RefineMatte",
    "ADBE Samurai",
];

/// An effect's parameters by their English names: the number AE gives each, or
/// `None` where that would not be the same one everywhere.
type Places = HashMap<String, Option<usize>>;

impl<'a> Names<'_, 'a> {
    fn collect(&mut self, tree: &'a PrimTree) {
        if let (Some(name), Some(mn)) = (string(tree, "name"), string(tree, "match_name")) {
            let all = self.effects.entry(name).or_default();
            if !all.contains(&mn) {
                all.push(mn);
            }
        }
        tree.children.iter().for_each(|c| self.collect(c));
    }

    fn has(&mut self, tree: &PrimTree) -> bool {
        let outer = self.enter(tree);
        let mut sources = tree
            .spec
            .attrs
            .values()
            .filter_map(|a| a.expression.as_ref());
        let has = sources.any(|x| self.rewrite(&x.source).is_some())
            || tree.children.iter().any(|c| self.has(c));
        self.leave(outer);
        has
    }

    fn number(&mut self, tree: &mut PrimTree) {
        let outer = self.enter(tree);
        for x in tree
            .spec
            .attrs
            .values_mut()
            .filter_map(|a| a.expression.as_mut())
        {
            if let Some(source) = self.rewrite(&x.source) {
                x.source = source;
            }
        }
        tree.children.iter_mut().for_each(|c| self.number(c));
        self.leave(outer);
    }

    /// The effects of the outer layer, when `tree` is one with its own.
    fn enter(&mut self, tree: &PrimTree) -> Option<Vec<(String, String)>> {
        let effects = tree.children.iter().find(|c| c.name == "effects")?;
        let named = |t| Some((string(t, "name")?.into(), string(t, "match_name")?.into()));
        let own = effects.children.iter().filter_map(named).collect();
        Some(std::mem::replace(&mut self.own, own))
    }

    fn leave(&mut self, outer: Option<Vec<(String, String)>>) {
        if let Some(outer) = outer {
            self.own = outer;
        }
    }

    /// `source` with its names as numbers; `None`: there are none.
    fn rewrite(&mut self, source: &str) -> Option<String> {
        let mut out = String::new();
        let mut done = 0;
        for (at, _) in source.match_indices("effect") {
            let before = source[..at].trim_end();
            if before.len() == at
                && before.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$'))
            {
                continue;
            }
            let Some((effect, rest)) = called(&source[at + "effect".len()..]) else {
                continue;
            };
            let rest = rest.trim_start();
            let rest = rest.strip_prefix(".param").unwrap_or(rest);
            let Some((param, _)) = called(rest) else {
                continue;
            };
            let Some(place) = self.place(effect, param, !before.ends_with('.')) else {
                continue;
            };
            // The literal, quotes included.
            let from = param.as_ptr() as usize - source.as_ptr() as usize - 1;
            out.push_str(&source[done..from]);
            out.push_str(&place.to_string());
            done = from + param.len() + 2;
        }
        (done > 0).then(|| out + &source[done..])
    }

    /// The number of the parameter called `param` of the effect called `effect`:
    /// the layer's own, or when it is the same in all that have one.
    fn place(&mut self, effect: &str, param: &str, own: bool) -> Option<usize> {
        let mut found = None;
        let here = self.own.iter().find(|(name, _)| own && name == effect);
        let candidates = match here {
            Some((_, mn)) => vec![mn.clone()],
            None => self
                .effects
                .get(effect)?
                .iter()
                .map(|mn| (*mn).to_owned())
                .collect(),
        };
        for mn in candidates {
            let defs = self.defs;
            let places = self
                .places
                .entry(mn)
                .or_insert_with_key(|mn| places(mn, defs));
            match (places.get(param), found) {
                (None, _) => {}
                (Some(None), _) => return None,
                (Some(Some(n)), Some(other)) if *n != other => return None,
                (Some(n), _) => found = *n,
            }
        }
        found
    }
}

/// The text a call with one string literal has, `("Direction")`, and what
/// follows the call.
fn called(source: &str) -> Option<(&str, &str)> {
    let rest = source.trim_start().strip_prefix('(')?.trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (text, rest) = rest[1..].split_once(quote)?;
    if text.contains(['\\', '\n', '\r']) {
        return None;
    }
    Some((text, rest.trim_start().strip_prefix(')')?))
}

fn places(mn: &str, defs: &dyn EffectDefs) -> Places {
    let mut out = Places::new();
    let Some(def) = defs.def(mn) else {
        return out;
    };
    // AE translates the names of its own effects only; the others' (a pseudo
    // effect's, a plug-in's) are the same in every language.
    let table = effects::ae_params(mn);
    let order: Option<Vec<u32>> = match table {
        Some(table) => Some(table.iter().map(|(id, _)| *id).collect()),
        // Those the table does not have: the controls AE's presets come with
        // (Drift Over Time), effects it no longer offers.
        None if mn.starts_with("ADBE ") && !NOT_NUMBERED.contains(&mn) => {
            let listed = |p: &&EffectParamDef| {
                (p.match_name.is_some() || !p.flags.hidden)
                    && !crate::aep::old_text::is_own(mn, p.id)
            };
            Some(def.params.iter().filter(listed).map(|p| p.id).collect())
        }
        None => None,
    };
    let params = def.params.iter().filter(|p| p.kind.value_type().is_some());
    // English ones: a definition from the project itself has the names of the
    // AE it was made in, which finds them.
    for p in params.filter(|p| p.name.is_ascii()) {
        let place = order
            .as_ref()
            .and_then(|o| o.iter().position(|id| *id == p.id));
        out.entry(p.name.clone())
            .and_modify(|p| *p = None)
            .or_insert(place.map(|i| i + 1));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::effect::{EffectDef, ParamKind};
    use bae_model::{Expression, PrimSpec};

    fn tree(name: &str, attrs: Vec<(&str, AttrSpec)>, children: Vec<PrimTree>) -> PrimTree {
        PrimTree {
            name: name.into(),
            spec: PrimSpec {
                attrs: attrs.into_iter().collect(),
                ..PrimSpec::default()
            },
            children,
        }
    }

    /// AE's Levels has Input Black third, after its histogram; an effect of
    /// another maker keeps its names, and what is no parameter stays.
    #[test]
    fn english_parameter_names_become_numbers() {
        let defs = |mn: &str| {
            let names: &[(u32, &str)] = match mn {
                "ADBE Slider Control" => &[(1, "Slider")],
                "ADBE Easy Levels2" => &[(1, "Channel:"), (3, "Input Black"), (4, "Input White")],
                "ADBE CM Throw" => &[(1, "Direction"), (2, "Speed")],
                "ADBE FreePin3" => &[(1, "Puppet Engine")],
                "Vendor Glow" => &[(1, "Slider"), (2, "Amount")],
                _ => return None,
            };
            let param = |&(id, name): &(u32, &str)| EffectParamDef {
                id,
                name: name.into(),
                match_name: None,
                kind: ParamKind::Angle,
                default: None,
                flags: Default::default(),
            };
            Some(EffectDef {
                match_name: mn.into(),
                name: mn.into(),
                category: String::new(),
                plugin: None,
                params: names.iter().map(param).collect(),
                thread_safe: true,
                gpu: false,
            })
        };
        let written = |source: &str| {
            let text = |s: &str| AttrSpec::with_value(Value::String(s.into()));
            let effect = |name, mn| {
                let attrs = vec![("name", text(name)), ("match_name", text(mn))];
                tree(name, attrs, vec![])
            };
            let mut opacity = AttrSpec::with_value(Value::Float(100.));
            opacity.expression = Some(Expression::new(source));
            let effects = vec![
                effect("Speed", "ADBE Slider Control"),
                effect("Levels", "ADBE Easy Levels2"),
                effect("Drift", "ADBE CM Throw"),
                effect("Puppet", "ADBE FreePin3"),
                effect("Both", "ADBE Slider Control"),
            ];
            let mut doc = Interchange::new(crate::format::Generator {
                name: "test".into(),
                version: String::new(),
            });
            let layer = |name, opacity, effects| {
                let effects = tree("effects", vec![], effects);
                tree(name, vec![("opacity", opacity)], vec![effects])
            };
            let other = vec![
                effect("Glow", "Vendor Glow"),
                effect("Both", "Vendor Glow"),
                effect("Else", "Vendor Glow"),
                effect("Else", "ADBE Slider Control"),
            ];
            let none = AttrSpec::with_value(Value::Float(1.));
            doc.prims = vec![layer("L", opacity, effects), layer("M", none, other)];
            let out = numbered(&doc, &defs);
            let changed = matches!(out, Cow::Owned(_));
            let spec = &out.prims[0].spec.attrs["opacity"];
            let source = spec.expression.as_ref().unwrap().source.clone();
            (source, changed)
        };
        for (source, want) in [
            (r#"effect("Speed")("Slider")"#, r#"effect("Speed")(1)"#),
            (r#"effect("Drift")("Speed")"#, r#"effect("Drift")(2)"#),
            // The layer's own, whatever others are called so.
            (r#"effect("Both")("Slider")"#, r#"effect("Both")(1)"#),
            (
                r#"s = thisComp.layer("A").effect( 'Speed' ) ( 'Slider' ).value * 2; effect("Levels")("Input Black") + s"#,
                r#"s = thisComp.layer("A").effect( 'Speed' ) ( 1 ).value * 2; effect("Levels")(3) + s"#,
            ),
            (
                r#"effect("Speed").param("Slider")"#,
                r#"effect("Speed").param(1)"#,
            ),
        ] {
            assert_eq!(written(source), (want.to_owned(), true));
        }
        for source in [
            r#"effect("Speed")(1)"#,
            r#"effect("Speed")("ADBE Slider Control-0001")"#,
            r#"thisComp.layer("M").effect("Glow")("Amount")"#,
            // Of either maker: which one it is depends on the layer.
            r#"thisComp.layer(index + 1).effect("Both")("Slider")"#,
            r#"effect("Else")("Slider")"#,
            r#"effect("Puppet")("Puppet Engine")"#,
            r#"effect("Nobody")("Slider")"#,
            r#"myeffect("Speed")("Slider") + text.sourceText"#,
        ] {
            assert_eq!(written(source), (source.to_owned(), false));
        }
    }
}
