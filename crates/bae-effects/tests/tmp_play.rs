//! Temporary: the values Playground's "other settings" get.
mod common;
#[test]
fn values() {
    for fx in bae_effects::builtins() {
        let name = fx.info.match_name.as_str();
        if name != "ADBE Playgnd" { continue; }
        let mut rng = common::Rng::of(name);
        for (id, v) in common::values(fx, &mut rng, [150., 90.]) {
            if [103, 110, 134, 135, 136, 202, 231, 453].contains(&id) { eprintln!("P{id} = {v:?}"); }
        }
        for k in 0..3 {
            let mut rng = common::Rng::of(name);
            for _ in 0..=k { let v = common::values(fx, &mut rng, [150., 90.]); if k == 2 { eprintln!("{}", v.len()); } }
        }
    }
}
#[test]
fn settings() {
    use bae_model::Value;
    for fx in bae_effects::builtins() {
        let name = fx.info.match_name.as_str();
        if !(name.starts_with("ADBE OCIO") || ["ADBE ProfileToProfile", "ADBE Exposure", "ADBE KeyCleaner", "ADBE RefineMatte2"].contains(&name)) { continue; }
        let mut rng = common::Rng::of(name);
        for k in 0..3 {
            let mut other = common::values(fx, &mut rng, [150., 90.]);
            for (_, v) in &mut other { if let Value::Int(n) = v { *n = (*n).min(40); } }
            for (id, v) in other {
                let p = fx.def().params.iter().find(|p| p.id == id).unwrap();
                let option = match (&p.kind, &v) { (bae_model::ParamKind::Popup { options }, Value::Int(i)) => format!("{:?}", options.get(*i as usize - 1)), _ => String::new() };
                eprintln!("SET {name} other {k}: {id} {:?} = {v:?} {option}", p.name);
            }
        }
    }
}
