//! The fonts a comp is drawn with that this computer does not have: another one
//! is drawn instead, which nobody sees who looks at the finished movie only.

use bae_model::{PrimPath, Stage, Value};
use bae_package::FontUse;

/// The fonts of the text layers of `comp`, and of the comps in it, that are
/// neither installed nor came with the project, each with the layers. Those of
/// layers that are switched off are not counted. Not on the window's thread:
/// it waits until all fonts are known.
pub fn missing_fonts(stage: &Stage, comp: &PrimPath) -> Vec<FontUse> {
    let has = |name: &str| {
        let found = |fonts: &mut bae_text::FontSystem| {
            matches!(fonts.resolve(name), bae_text::FontMatch::Found(_)).then_some(())
        };
        bae_text::ask_fonts(found).is_some()
    };
    missing(stage, comp, has)
}

fn missing(stage: &Stage, comp: &PrimPath, has: impl Fn(&str) -> bool) -> Vec<FontUse> {
    let options = bae_package::CollectOptions {
        roots: vec![comp.clone()],
    };
    let is_on = |layer: &PrimPath| {
        let on = stage.prim(layer).and_then(|l| l.value("enabled").cloned());
        on != Some(Value::Bool(false))
    };
    let used = bae_package::collect::collect(stage, &options)
        .fonts
        .into_iter();
    used.filter(|font| !font.name.is_empty() && !has(&font.name))
        .filter_map(|mut font| {
            font.users.retain(is_on);
            (!font.users.is_empty()).then_some(font)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    use super::*;

    #[test]
    fn fonts_of_layers_that_are_drawn_and_not_there() {
        let mut stage = Stage::new();
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let who = AuthorId::new("user:a").unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            let out = reg.execute(&mut stage, &who, id, params);
            out.unwrap_or_else(|e| panic!("{id}: {e}")).output["path"].clone()
        };
        let inner = run("comp.create", json!({"name": "inner"}));
        let outer = run("comp.create", json!({"name": "outer"}));
        let other = run("comp.create", json!({"name": "other"}));
        let mut text = |comp: &serde_json::Value, name: &str, font: &str| {
            let at =
                json!({"comp": comp, "name": name, "text": "a", "font": font, "position": [9, 9]});
            run("text.create", at)
        };
        let there = text(&outer, "there", "Here-Bold");
        let gone = text(&outer, "gone", "Gone-Bold");
        let nested = text(&inner, "nested", "Gone-Bold");
        let off = text(&outer, "off", "Off-Bold");
        text(&other, "elsewhere", "Elsewhere-Bold");
        run(
            "layer.create",
            json!({"comp": outer, "kind": "pre_comp", "source": inner}),
        );
        run(
            "layer.set_attr",
            json!({"layers": [off], "attr": "enabled", "value": {"type": "bool", "value": false}}),
        );
        let comp: PrimPath = serde_json::from_value(outer).unwrap();
        let found = missing(&stage, &comp, |name| name == "Here-Bold");
        let [font] = &found[..] else {
            panic!("{found:?}, not {there}")
        };
        assert_eq!(font.name, "Gone-Bold");
        let mut users: Vec<_> = font.users.iter().map(|u| json!(u)).collect();
        users.sort_by_key(|u| u.to_string());
        let mut wanted = vec![gone, nested];
        wanted.sort_by_key(|u| u.to_string());
        assert_eq!(users, wanted);
    }
}
