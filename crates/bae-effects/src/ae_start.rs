//! What the layer and path parameters of After Effects 26.2's effects start
//! on, where that is not None: the effect's own layer, or one of the layer's
//! masks by its index (Stroke's Path on the first, Audio Waveform's on the
//! second). Read from every built-in effect by script (12-22) on a layer
//! with two masks. Generated; ids are the matchName suffixes, which are
//! BAE's parameter ids.

use bae_model::effect::OWN_LAYER;

/// (effect matchName, [(parameter id, `ParamFlags::default_ref`)]).
pub(crate) const START: &[(&str, &[(u32, i32)])] = &[
    ("ADBE ATG Extract", &[(1, 1), (13, 2)]),
    ("ADBE AudSpect", &[(1, OWN_LAYER), (4, 2)]),
    ("ADBE AudWave", &[(1, OWN_LAYER), (4, 2)]),
    ("ADBE Calculations", &[(6, OWN_LAYER)]),
    ("ADBE Channel Combiner", &[(3, OWN_LAYER)]),
    ("ADBE Color Link", &[(1, OWN_LAYER)]),
    ("ADBE Compound Arithmetic", &[(1, OWN_LAYER)]),
    ("ADBE Compound Blur", &[(1, OWN_LAYER)]),
    ("ADBE Difference", &[(1, OWN_LAYER)]),
    ("ADBE Difference Matte2", &[(2, OWN_LAYER)]),
    ("ADBE Displacement Map", &[(1, OWN_LAYER)]),
    ("ADBE Gradient Wipe", &[(3, OWN_LAYER)]),
    ("ADBE Layer Control", &[(1, OWN_LAYER)]),
    ("ADBE SCHMEAR", &[(1, 2), (2, 1)]),
    ("ADBE Scribble Fill", &[(2, 1)]),
    ("ADBE Set Matte2", &[(1, OWN_LAYER)]),
    ("ADBE Set Matte3", &[(1, OWN_LAYER)]),
    ("ADBE Stroke", &[(1, 1)]),
    ("ADBE Time Displacement", &[(1, OWN_LAYER)]),
    ("APC CardDanceCam", &[(8, OWN_LAYER)]),
    ("APC CardWipeCam", &[(6, OWN_LAYER), (22, OWN_LAYER)]),
    ("APC Caustics", &[(2, OWN_LAYER)]),
    ("APC Radio Waves", &[(18, OWN_LAYER), (66, 1)]),
    ("APC Vegas", &[(50, 1)]),
    ("CC Blobbylize", &[(2, OWN_LAYER)]),
    ("CC Environment", &[(1, OWN_LAYER)]),
    ("CC Glass", &[(2, OWN_LAYER)]),
    ("CC Glass Wipe", &[(2, OWN_LAYER), (3, OWN_LAYER)]),
    ("CC Hair", &[(8, OWN_LAYER)]),
    ("CC Image Wipe", &[(5, OWN_LAYER)]),
    ("CC Mr. Smoothie", &[(1, OWN_LAYER)]),
    ("CC Page Turn", &[(5, OWN_LAYER)]),
    ("CC Plastic", &[(2, OWN_LAYER)]),
    ("CC Sphere", &[(22, OWN_LAYER)]),
    ("CC Spotlight", &[(9, OWN_LAYER)]),
    ("CC Twister", &[(1, OWN_LAYER)]),
    ("CC WarpoMatic", &[(2, OWN_LAYER)]),
    ("CS Composite", &[(4, OWN_LAYER)]),
];

/// Says where the layer and path parameters of `def` start.
pub(crate) fn apply(def: &mut bae_model::EffectDef) {
    let Ok(i) = START.binary_search_by(|(m, _)| (*m).cmp(def.match_name.as_str())) else {
        return;
    };
    for p in &mut def.params {
        if let Some((_, start)) = START[i].1.iter().find(|(id, _)| *id == p.id) {
            p.flags.default_ref = *start;
        }
    }
}

#[cfg(test)]
mod tests {
    use bae_model::effect::OWN_LAYER;

    /// AE 26.2: Displacement Map starts on its own layer, Set Channels on
    /// none, Stroke on the first mask.
    #[test]
    fn registered_defs_say_where_references_start() {
        let start = |effect: &str, id| {
            let def = crate::get(effect).unwrap().registered_def();
            def.param(id).unwrap().flags.default_ref
        };
        assert_eq!(start("ADBE Displacement Map", 1), OWN_LAYER);
        assert_eq!(start("ADBE Set Channels", 1), 0);
        assert_eq!(start("ADBE Stroke", 1), 1);
        assert!(super::START.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
