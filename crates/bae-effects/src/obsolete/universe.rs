//! Red Giant Universe's Unmult (`Universe_Utilities_Unmult_Premi`, common in
//! real projects) opens as BAE's Unmult: unpremultiply by the brightest channel.
use super::*;

const MATCH_NAME: &str = "Universe_Utilities_Unmult_Premi";

pub(super) fn register(target: &Builtin, out: &mut Vec<Builtin>) {
    if target.info.match_name != "ADBE Unmult" {
        return;
    }
    let mut a = Definition::inherit(
        target,
        MATCH_NAME,
        "universe-unmult",
        "Unmult (Universe)",
        "Unmult（Universe）",
    );
    // The plug-in's own parameters, as its .aep definitions list them; its
    // preset buttons and hidden state carry no value.
    let param = |id: u32, name: &str, kind, default| EffectParamDef {
        id,
        name: name.into(),
        match_name: Some(format!("{MATCH_NAME}-{id:04}")),
        kind,
        default: Some(default),
        flags: Default::default(),
    };
    let tolerance = ParamKind::Slider {
        valid_min: 0.,
        valid_max: 100.,
        slider_min: 0.,
        slider_max: 100.,
        precision: 0,
        integer: false,
        display: "none".into(),
    };
    a.def.params = vec![
        param(1, "Unmult", ParamKind::Checkbox, Value::Bool(true)),
        param(2, "Invert", ParamKind::Checkbox, Value::Bool(false)),
        param(3, "Tolerance", tolerance, Value::Float(0.)),
    ];
    a.info.param_names_zh = vec![(1, "Unmult".into()), (2, "反转".into()), (3, "容差".into())];
    out.push(a.finish(
        target,
        Some(|p| {
            // Off: full coverage everywhere, the image passes through. Invert
            // keys out white instead of black; Tolerance drops more of the
            // near-background pixels while full signal stays opaque.
            let on = p.b(1);
            let level = if on { p.f(3) / 100. } else { -10000. };
            Translation::replace([
                (30, Value::Int(if p.b(2) { 2 } else { 1 })),
                (31, Value::Float(level)),
                (32, Value::Float(if on { 1. - level } else { 1. })),
                (33, Value::Bool(on)),
                (34, Value::Bool(on)),
            ])
        }),
    ));
}
