//! The effects that render in a comp: they get ready before a frame shows
//! them, and one that may wait on another process keeps the comp's frames off
//! the UI thread.

use std::collections::{HashMap, HashSet};

use bae_app::Registry;
use bae_model::{Change, PrimPath, Stage, Value, essential};
use bae_motion::{effect, query};
use bae_render::Effect;

/// Whether one of the effects `names` may wait on another process
/// ([`Effect::may_wait`]).
pub(crate) fn may_wait(names: &[String], effects: &Registry<dyn Effect>) -> bool {
    names.iter().any(|name| {
        effects
            .get(&bae_render::effect::registry_id(name))
            .is_some_and(|e| e.may_wait())
    })
}

/// What [`CompEffects::of`] reads of layers and effects.
fn is_read(attr: &str) -> bool {
    matches!(
        attr,
        "enabled"
            | "solo"
            | "guide"
            | "track_matte_layer"
            | "effects_enabled"
            | "kind"
            | "source"
            | "match_name"
    ) || attr.starts_with(essential::OVERRIDE_PREFIX)
}

/// Whether the edits since `revision` may change what [`CompEffects::of`]
/// finds: anything but changes of attributes it does not read (and a history
/// that no longer reaches back that far).
pub(crate) fn may_differ(stage: &Stage, revision: u64) -> bool {
    !stage.holds_since(revision, |change| match change {
        Change::AttrChanged { attr, .. } => is_read(attr),
        _ => true,
    })
}

/// What each layer of the comps looked at last has of effects, so that after
/// an edit only the layers it changed are looked at.
#[derive(Default)]
pub(crate) struct CompEffects {
    /// The project version, and the layers by path.
    comps: HashMap<PrimPath, (u64, HashMap<PrimPath, LayerEffects>)>,
}

struct LayerEffects {
    enabled: bool,
    solo: bool,
    guide: bool,
    matte: Option<PrimPath>,
    /// What a pre-comp layer shows: its comp, and other media in that (a
    /// footage item has no layers).
    shows: Vec<PrimPath>,
    /// The match names of its effects that are on, if they are.
    effects: Vec<String>,
}

impl LayerEffects {
    fn read(stage: &Stage, layer: &PrimPath) -> Option<Self> {
        let on = |view: &bae_model::PrimView<'_>, attr: &str, default: bool| {
            query::static_value(view, attr)
                .and_then(|v| v.as_bool())
                .unwrap_or(default)
        };
        let view = stage.prim(layer)?;
        let item = |attr: &str| match view.value(attr) {
            Some(Value::PrimRef(item)) => Some(item.clone()),
            _ => None,
        };
        let mut shows = Vec::new();
        let kind = view.value("kind").and_then(Value::as_str);
        if kind == Some("pre_comp") {
            shows.extend(item("source"));
            let other = essential::replaced_media(stage, layer);
            shows.extend(other.into_iter().map(|(_, item)| item));
        }
        let effects = match on(&view, "effects_enabled", true) {
            true => effect::effects_of(stage, layer),
            false => Vec::new(),
        };
        let effects = effects.iter().filter_map(|effect| {
            let effect = stage.prim(effect).filter(|e| on(e, "enabled", true))?;
            Some(effect.value("match_name")?.as_str()?.to_owned())
        });
        Some(Self {
            enabled: on(&view, "enabled", true),
            // (A camera's or light's hides none of the others.)
            solo: on(&view, "solo", false)
                && !matches!(kind, Some("camera" | "light" | "audio")),
            guide: on(&view, "guide", false),
            matte: item("track_matte_layer"),
            shows,
            effects: effects.collect(),
        })
    }
}

impl CompEffects {
    /// The match names of the effects that render in `comp` and the comps
    /// nested in it, each once: switched-on effects, on layers with their
    /// effects switched on whose video is on (only the soloed ones when a
    /// layer is soloed; guide layers only in `comp` itself), and on the track
    /// mattes those use. Nested comps count only through such layers.
    pub(crate) fn of(&mut self, stage: &Stage, comp: &PrimPath) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let mut comps = vec![(comp.clone(), true)];
        let mut seen = HashSet::new();
        while let Some((comp, top)) = comps.pop() {
            if !seen.insert(comp.clone()) {
                continue;
            }
            let paths = query::comp_layers(stage, &comp);
            let known = self.layers(stage, &comp, &paths);
            let layers = || paths.iter().filter_map(|path| known.get_key_value(path));
            let any_solo = layers().any(|(_, l)| l.solo);
            let shown = |l: &LayerEffects| l.enabled && (!any_solo || l.solo) && (top || !l.guide);
            let mut mattes = Vec::new();
            for (_, l) in layers().filter(|(_, l)| shown(l)) {
                let matte = l.matte.as_ref().and_then(|m| known.get_key_value(m));
                // (One that is shown is there already.)
                mattes.extend(matte.filter(|(_, m)| !shown(m)));
            }
            for (_, layer) in layers().filter(|(_, l)| shown(l)).chain(mattes) {
                comps.extend(layer.shows.iter().map(|item| (item.clone(), false)));
                for name in &layer.effects {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
            }
        }
        self.comps.retain(|comp, _| seen.contains(comp));
        names
    }

    /// The layers `paths` of `comp`: those that changed read again.
    fn layers(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        paths: &[PrimPath],
    ) -> &HashMap<PrimPath, LayerEffects> {
        let (revision, layers) = self.comps.entry(comp.clone()).or_default();
        match crate::common::changed_layers(stage, comp, *revision, is_read) {
            Some(changed) => layers.retain(|path, _| !changed.contains(path)),
            None => layers.clear(),
        }
        *revision = stage.revision();
        for path in paths {
            if !layers.contains_key(path)
                && let Some(layer) = LayerEffects::read(stage, path)
            {
                layers.insert(path.clone(), layer);
            }
        }
        layers
    }
}
