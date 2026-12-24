use std::sync::Arc;

use bae_app::Registry;
use bae_model::{AuthorId, CommandRegistry, EffectDef, Stage, Sublayer, SublayerId};

use super::*;
use crate::callbacks::COLLECTING;
use crate::{RUN_SCRIPT, RunScript, ScriptReport, ScriptWindows, standard_commands};

/// The lists as they were made when each edit made them all anew: the layers of every comp and
/// the project's items.
pub(crate) fn all_anew(stage: &Stage) -> Json {
    let items = all_items(stage);
    let comps: Vec<Json> = items
        .iter()
        .filter(|item| item["type"] == "comp")
        .map(|item| {
            let comp = PrimPath::new(item["path"].as_str().unwrap()).unwrap();
            let layers: Vec<Json> = query::comp_layers(stage, &comp)
                .into_iter()
                .map(|p| {
                    json!({ "path": p, "kind": query::layer_kind(stage, &p),
                        "name": query::display_name(&stage.prim(&p).unwrap()) })
                })
                .collect();
            json!({ "path": comp, "layers": layers })
        })
        .collect();
    json!({ "items": items, "comps": comps })
}

fn all_items(stage: &Stage) -> Vec<Json> {
    let mut rows = Vec::new();
    let mut stack: Vec<_> = stage
        .children(&PrimPath::root())
        .into_iter()
        .rev()
        .map(|p| (p, None::<PrimPath>))
        .collect();
    while let Some((path, parent)) = stack.pop() {
        let Some(v) = stage.prim(&path) else { continue };
        let kind = item_kind(&v);
        let container = crate::host::is_container(&path);
        if let Some(kind) = kind.filter(|_| !container) {
            rows.push(json!({ "path": path, "type": kind, "name": query::display_name(&v), "parent": parent }));
        }
        if kind == Some("comp") || v.is_a(&PrimType::LAYER) {
            continue;
        }
        let folder = (kind == Some("folder") && !container).then_some(&path);
        stack.extend(
            stage
                .children(&path)
                .into_iter()
                .rev()
                .map(|p| (p, folder.cloned())),
        );
    }
    rows
}

/// Random steps of a script, and after each what it reads of the lists against
/// [`all_anew`]: a few members, so that it has some of them and not others when an edit comes.
const SCRIPT: &str = r#"
    var host = typeof __hostValue === "function" ? __hostValue
        : function (method, args) { return JSON.parse(__host(method, JSON.stringify(args))); };
    var P = app.project, seed = SEED, made = 0, did = "", refused = 0, held = [];
    var NAMES = ["a", "b", "Null 1", "1", "Film", ""];
    var KINDS = { text: TextLayer, shape: ShapeLayer, camera: CameraLayer, light: LightLayer };
    function dice(n) { seed = (seed * 16807) % 2147483647; return seed % n; }
    function one(list) { return list[dice(list.length)]; }
    function run(id, params) { return bae.commands.invoke(id, params); }
    function hold(layer) { if (layer) held.push(layer); }
    function told(f) { try { return f(); } catch (e) { return e.message; } }
    function same(what, got, want) {
        if (got !== want) throw new Error("WRONG: " + what + " is " + got + ", not " + want + ", after steps" + did);
    }
    function those(rows, wanted) {
        var out = [];
        for (var i = 0; i < rows.length; i++) if (wanted(rows[i])) out.push(rows[i]);
        return out;
    }
    function isFolder(row) { return row.type === "folder"; }
    function placeOf(rows, path) {
        for (var i = 0; i < rows.length; i++) if (rows[i].path === path) return i;
        return -1;
    }
    function compAt(all, path) { return P.item(placeOf(all.items, path) + 1); }

    function sameLayer(what, layer, row) {
        if (!row) return same(what, layer, null);
        same(what, layer && layer.primPath, row.path);
        same(what + "'s name", layer.name, row.name);
        same(what + "'s kind", layer instanceof (KINDS[row.kind] || AVLayer), true);
        if (dice(8) === 0) hold(layer);
    }
    function sameItem(what, item, row) {
        if (!row) return same(what, item, undefined);
        same(what, item && item.primPath, row.path);
        same(what + "'s name", item.name, row.name);
        same(what + "'s type", item.typeName, { comp: "Composition", folder: "Folder", footage: "Footage" }[row.type]);
        var parent = item.parentFolder;
        same(what + "'s folder", parent.primPath, row.parent || "/");
    }
    function look() {
        var all = host("allAnew", {}), i, k, n;
        for (k = 0; k < 3 && all.comps.length; k++) {
            var of = one(all.comps), rows = of.layers, comp = compAt(all, of.path);
            n = rows.length;
            switch (dice(6)) {
                case 0: same("numLayers", comp.numLayers, n); break;
                case 1: i = dice(n + 3) - 1; sameLayer("layer " + i, comp.layer(i), rows[i - 1]); break;
                case 2:
                    var name = n && dice(4) ? one(rows).name : one(NAMES), first;
                    for (i = 0; i < n && rows[i].name !== name; i++) {}
                    first = rows[i];
                    sameLayer("layer named " + name, comp.layer(name), first);
                    if (first) same("its index", comp.layer(name).index, i + 1);
                    break;
                case 3: for (i = 1; i <= comp.layers.length; i++) sameLayer("layers " + i, comp.layers[i], rows[i - 1]); same("their number", i - 1, n); break;
                case 4: for (i = comp.numLayers; i >= 1; i--) { sameLayer("layer back " + i, comp.layer(i), rows[i - 1]); same("index", comp.layer(i).index, i); } break;
                case 5: i = 1 + dice(n + 1); sameLayer("one of the layers", comp.layer(i), rows[i - 1]); sameLayer("the next", comp.layer(i + 1), rows[i]); break;
            }
        }
        // What the script still has of a layer that moved or is gone.
        for (k = 0; k < 4 && held.length; k++) {
            var layer = one(held), path = { path: layer.primPath }, info = told(function () { return host("layer", path); });
            var place = function () {
                var now = host("pathNow", path);
                for (var c = 0; c < all.comps.length; c++) if (all.comps[c].path === info.comp) return placeOf(all.comps[c].layers, now) + 1;
            };
            if (dice(2)) same("a held layer's name", told(function () { return layer.name; }), info.comp ? info.name : info);
            same("a held layer's index", told(function () { return layer.index; }), info.comp ? place() : info);
        }
        n = all.items.length;
        switch (dice(4)) {
            case 0: same("numItems", P.numItems, n); break;
            case 1: i = 1 + dice(n + 1); sameItem("item " + i, P.item(i), all.items[i - 1]); break;
            case 2: for (i = 1; i <= P.items.length; i++) sameItem("items " + i, P.items[i], all.items[i - 1]); same("their number", i - 1, n); break;
            case 3:
                var folders = [{ path: "/" }].concat(those(all.items, isFolder));
                var folder = one(folders).path, inside = those(all.items, function (row) { return (row.parent || "/") === folder; });
                var it = folder === "/" ? P.rootFolder : P.item(placeOf(all.items, folder) + 1);
                same("numItems of " + folder, it.numItems, inside.length);
                for (i = it.numItems; i >= 0; i--) sameItem("item " + i + " of " + folder, it.item(i), inside[i - 1]);
        }
    }

    function step() {
        var all = host("allAnew", {}), kind = dice(26), n = ++made;
        did += " " + kind;
        var of = all.comps.length ? one(all.comps) : null, comp = of && compAt(all, of.path);
        if (!comp && kind < 16) kind = 16;
        var layers = comp ? comp.layers : null, count = comp ? comp.numLayers : 0;
        var layer = count ? comp.layer(1 + dice(count)) : null;
        if (!layer && kind > 3 && kind < 16) kind = 0;
        var folders = those(all.items, isFolder);
        switch (kind) {
            case 0: layers.addNull(); break;
            case 1: layers.addSolid([1, 1, 1], one(NAMES) || "s", 10, 10, 1); break;
            case 2: one([function () { layers.addText("t"); }, function () { layers.addShape(); }, function () { layers.addCamera("c", [0, 0]); }])(); break;
            case 3: for (var i = 0; i < 6; i++) layers.addNull(); break;
            case 4: case 5: hold(layer.duplicate()); break;
            case 6: hold(layer); layer.remove(); break;
            case 7: hold(layer); layer[one(["moveToBeginning", "moveToEnd", "moveBefore", "moveAfter"])](comp.layer(1 + dice(count))); break;
            case 8: case 9: layer.name = one(NAMES); break;
            case 10: layer.opacity.setValue(dice(100)); layer.label = dice(16); break;
            case 11: layer.property("Masks").addProperty("Mask"); break;
            case 12: hold(layer); var at = [1 + dice(count)]; if (count > 1 && at[0] > 1) at.push(at[0] - 1); layers.precompose(at, one(NAMES) || "pre", at.length > 1 || !!dice(2)); break;
            case 13: layer.splitLayer((layer.inPoint + layer.outPoint) / 2); break;
            // One of them is not there: part of it may be done.
            case 14: run("layer.delete", { layers: [layer.primPath, comp.primPath + "/layers/none"] }); break;
            case 15: run("prim.create", { path: comp.primPath + "/layers/raw" + n, prim_type: one(["Layer", "Folder"]), index: dice(3) }); break;
            case 16: P.items.addComp(one(NAMES) || "c", 64, 64, 1, 2, 25).layers.addNull(); break;
            case 17: P.items.addFolder(one(NAMES) || "f"); break;
            case 18: case 19:
                if (folders.length && all.items.length) P.item(1 + dice(all.items.length)).parentFolder = P.item(placeOf(all.items, one(folders).path) + 1);
                break;
            case 20: if (all.items.length > 3) P.item(1 + dice(all.items.length)).remove(); break;
            case 21: if (all.items.length) P.item(1 + dice(all.items.length)).name = one(NAMES); break;
            case 22: if (comp) hold(comp.duplicate().layer(1)); break;
            case 23: if (comp && dice(3) === 0) run("prim.delete", { path: comp.primPath + "/layers" }); break;
            case 24: if (layer) run("prim.move", { from: layer.primPath, to: one(all.comps).path + "/layers/m" + n, index: dice(3) }); break;
            case 25: if (all.items.length) run("prim.move", { from: one(all.items).path, to: (folders.length && dice(2) ? one(folders).path : "") + "/m" + n, index: dice(3) }); break;
        }
    }
    function go(steps) {
        held = held.slice(-12);
        look();
        for (var i = 0; i < steps; i++) {
            // (Some are refused.)
            try { step(); } catch (e) { refused++; did += "!"; if (/^WRONG/.test(e.message)) throw e; }
            look();
        }
        if (did.length > 400) did = " …" + did.slice(-300);
    }
"#;

struct Script {
    commands: CommandRegistry,
    windows: ScriptWindows,
    author: AuthorId,
}

impl Script {
    fn new() -> Self {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let windows = ScriptWindows::default();
        let mut commands = standard_commands(defs.clone());
        commands
            .register(RunScript {
                windows: Some(windows.clone()),
                ..RunScript::standalone(defs)
            })
            .unwrap();
        let author = AuthorId::new("user:a").unwrap();
        Self {
            commands,
            windows,
            author,
        }
    }

    fn run(&self, stage: &mut Stage, params: Json) -> Json {
        let out = self
            .commands
            .execute(stage, &self.author, RUN_SCRIPT, params)
            .unwrap();
        let report: ScriptReport = serde_json::from_value(out.output).unwrap();
        assert_eq!(report.error, None);
        report.result
    }
}

fn code(seed: u64, then: &str) -> String {
    format!("{}{then}", SCRIPT.replace("SEED", &seed.to_string()))
}

/// A project of one sublayer, or two with the edits in the weaker or the stronger one.
fn project(seed: u64) -> Stage {
    let mut stage = Stage::new();
    if !seed.is_multiple_of(3) {
        let more = SublayerId::new("more").unwrap();
        let first = stage.edit_target().clone();
        stage.create_sublayer(more.clone(), 0).unwrap();
        let target = if seed % 3 == 1 { first } else { more };
        stage.set_edit_target(&target).unwrap();
    }
    stage
}

#[test]
fn members_are_those_of_a_list_made_anew() {
    let _turn = COLLECTING.read().unwrap_or_else(|e| e.into_inner());
    let script = Script::new();
    let mut refused = 0;
    for seed in 1..=12 {
        let mut stage = project(seed);
        for part in 0..2 {
            let source = code(seed * 100 + part, "go(20); refused");
            let params = json!({ "source": source, "name": "random", "time_limit": 300.0 });
            refused += script.run(&mut stage, params).as_f64().unwrap() as u32;
        }
    }
    // (Not all of them.)
    assert!(refused < 12 * 40 / 3, "{refused} steps refused");
}

/// The script keeps its window while the user undoes and redoes and somebody else edits.
#[test]
fn members_follow_undo_and_what_others_do() {
    let _turn = COLLECTING.read().unwrap_or_else(|e| e.into_inner());
    let script = Script::new();
    let other = AuthorId::new("user:b").unwrap();
    for seed in 1..=6 {
        let mut stage = project(seed);
        let button = r#"var w = new Window("palette", "T"), b = w.add("button", undefined, "Go");
            b.onClick = function () { go(3); };
            go(3);
            w.show();"#;
        let source = code(seed, button);
        script.run(&mut stage, json!({ "source": source, "interactive": true }));
        let window = script.windows.windows().remove(0);
        let id = window.tree["children"][0]["id"].clone();
        for turn in 0..15 {
            match (seed + turn) % 5 {
                0 => _ = stage.undo(&script.author),
                1 => _ = stage.redo(&script.author),
                2 => {
                    let ids: Vec<SublayerId> = stage.layer_stack().to_vec();
                    let copy = |id: &SublayerId| {
                        let bytes = stage.sublayer(id).unwrap().export_snapshot().unwrap();
                        Sublayer::from_snapshot(id.clone(), &bytes).unwrap()
                    };
                    let mut theirs = Stage::from_sublayers(ids.iter().map(copy).collect()).unwrap();
                    theirs.set_edit_target(stage.edit_target()).unwrap();
                    let params =
                        json!({ "source": code(seed * 50 + turn, "go(4); 0"), "name": "theirs" });
                    let them = Script {
                        author: other.clone(),
                        ..Script::new()
                    };
                    them.run(&mut theirs, params);
                    for id in ids {
                        let has = stage.sublayer(&id).unwrap().version();
                        let update = theirs.sublayer(&id).unwrap().export_updates(&has).unwrap();
                        stage.import_updates(&id, &update).unwrap();
                    }
                }
                _ => {}
            }
            let event = json!({ "id": id, "kind": "onClick", "value": null });
            script.run(&mut stage, json!({ "window": window.id, "event": event }));
        }
        script.windows.dismiss(window.id);
    }
}
