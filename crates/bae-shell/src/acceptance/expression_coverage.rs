//! How much of AE's animation presets' expressions run compiled: every
//! `.ffx` under `BAE_FFX_DIR` (AE's Presets folder) goes onto a new layer of
//! its own comp, as AE applies a preset with no layer selected, and its comp
//! is evaluated at a few times. Prints counts only. Without `BAE_FFX_DIR`
//! the test does nothing.

use super::*;

#[test]
fn preset_expressions_run_compiled() {
    let Some(root) = std::env::var_os("BAE_FFX_DIR") else {
        return;
    };
    let mut files = Vec::new();
    collect(Path::new(&root), &mut files);
    files.sort();
    let mut gui = Gui::new();
    let defs = gui
        .app
        .resource::<bae_ui_motion::effects::EffectRegistries>()
        .cloned()
        .expect("effect registries");
    let (mut applied, mut unread) = (0, 0);
    // Error messages (names and numbers left out) → expressions.
    let mut errors: std::collections::HashMap<
        String,
        std::collections::HashSet<(PrimPath, String)>,
    > = Default::default();
    bae_anim::count_expressions(true);
    for (i, file) in files.iter().enumerate() {
        let Ok(preset) = std::fs::read(file)
            .map_err(|e| e.to_string())
            .and_then(|bytes| bae_motion::preset::read_preset(&bytes, &|m| defs.def(m)))
        else {
            unread += 1;
            continue;
        };
        gui.dispatch(Invocation::with_params(
            "comp.create",
            serde_json::json!({ "name": format!("preset {i}") }),
        ));
        let Some(comp) = bae_motion::query::comps(gui.stage()).pop() else {
            continue;
        };
        gui.dispatch(Invocation::with_params(
            "effect.apply_preset",
            serde_json::json!({
                "layers": [],
                "effects": preset.effects,
                "properties": preset.properties,
                "styles": preset.styles,
                "contents": preset.contents,
                "new_layer": { "comp": comp, "name": format!("preset {i}") },
            }),
        ));
        applied += 1;
        for t in [0.0, 0.5, 1.0, 2.5] {
            let Ok(ec) =
                bae_anim::evaluate_comp(gui.stage(), &comp, bae_model::Time::from_seconds(t))
            else {
                continue;
            };
            for e in ec.errors {
                errors
                    .entry(message_kind(&e.message))
                    .or_default()
                    .insert((e.prim, e.attr));
            }
        }
    }
    let counts = bae_anim::expression_counts();
    bae_anim::count_expressions(false);
    let compiles = counts
        .iter()
        .filter(|(s, ..)| bae_anim::expression_compiles(s))
        .count();
    let all_compiled = counts
        .iter()
        .filter(|(_, c, j, _)| *c > 0 && *j == 0)
        .count();
    // Expressions erring in JavaScript (a skipped effect, a reference the
    // preset assumes): AE would show an error too.
    let erring = counts.iter().filter(|(_, _, _, e)| *e > 0).count();
    // `BAE_EXPR_FALLBACKS`: a local file for the ones that compile, run
    // without error and still went to JavaScript (what to compile next).
    if let Some(out) = std::env::var_os("BAE_EXPR_FALLBACKS") {
        let fell: Vec<&str> = counts
            .iter()
            .filter(|(s, _, j, e)| *j > 0 && *e == 0 && bae_anim::expression_compiles(s))
            .map(|(s, ..)| &**s)
            .collect();
        std::fs::write(out, fell.join("\n\u{1e}\n")).unwrap();
    }
    let (runs_compiled, runs_js) = counts
        .iter()
        .fold((0, 0), |(c, j), (_, rc, rj, _)| (c + rc, j + rj));
    println!(
        "presets {} (applied {applied}, unreadable {unread}); expressions evaluated {}: compile {compiles}, \
         ran compiled every time {all_compiled}, erring in JavaScript {erring}; evaluations compiled \
         {runs_compiled}, in JavaScript {runs_js}",
        files.len(),
        counts.len(),
    );
    let mut kinds: Vec<(usize, String)> = errors.into_iter().map(|(k, v)| (v.len(), k)).collect();
    kinds.sort_by(|a, b| b.cmp(a));
    for (n, kind) in kinds.iter().take(10) {
        println!("  {n:4}  {kind}");
    }
}

/// A message with its quoted names and numbers left out.
fn message_kind(message: &str) -> String {
    let mut out = String::new();
    let mut quoted = None;
    for c in message.chars() {
        match (quoted, c) {
            (None, '\u{2018}' | '\'' | '"') => {
                quoted = Some(if c == '\u{2018}' { '\u{2019}' } else { c });
                out.push('…');
            }
            (Some(end), c) if c == end => quoted = None,
            (Some(_), _) => {}
            (None, c) if c.is_ascii_digit() => {
                if !out.ends_with('#') {
                    out.push('#');
                }
            }
            (None, c) => out.push(c),
        }
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("ffx"))
        {
            out.push(path);
        }
    }
}
