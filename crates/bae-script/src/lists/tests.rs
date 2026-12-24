use std::sync::Arc;

use bae_app::{Owner, Registry};
use bae_model::{AuthorId, CommandRegistry, EffectDef, Op, Stage, Sublayer, SublayerId};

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
            let layers = query::comp_layers(stage, &comp);
            let layers: Vec<Json> = (layers.iter())
                .map(|p| {
                    let v = stage.prim(p).unwrap();
                    let source = v.value("source").and_then(Value::as_prim_ref);
                    json!({ "path": p, "kind": query::layer_kind(stage, p), "name": query::display_name(&v),
                        "solo": bool_attr(&v, "solo", false), "audio": bool_attr(&v, "audio_enabled", true),
                        "source": source, "matte": matte_of(stage, &layers, p) })
                })
                .collect();
            json!({ "path": comp, "layers": layers })
        })
        .collect();
    json!({ "items": items, "comps": comps })
}

/// The effective track matte of a layer (`track_matte_layer`, else the layer
/// above), when its type is not `none`.
fn matte_of(stage: &Stage, layers: &[PrimPath], layer: &PrimPath) -> Option<PrimPath> {
    let v = stage.prim(layer)?;
    if query::static_value(&v, "track_matte").and_then(|t| t.as_str().map(|t| t == "none"))
        != Some(false)
    {
        return None;
    }
    v.value("track_matte_layer")
        .and_then(Value::as_prim_ref)
        .cloned()
        .or_else(|| {
            let i = layers.iter().position(|l| l == layer)?;
            layers.get(i.checked_sub(1)?).cloned()
        })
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
            rows.push(json!({ "path": path, "type": kind, "name": query::display_name(&v), "parent": parent,
                "audio": bool_attr(&v, "has_audio", false) }));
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
    var P = app.project, seed = SEED, made = 0, did = "", refused = 0, runs = 0, held = [];
    var NAMES = ["a", "b", "Null 1", "1", "Film", ""];
    var KINDS = { text: TextLayer, shape: ShapeLayer, camera: CameraLayer, light: LightLayer };
    function dice(n) { seed = (seed * 16807) % 2147483647; return seed % n; }
    function one(list) { return list[dice(list.length)]; }
    function run(id, params) { return bae.commands.invoke(id, params); }
    function idOf(layer) { return host("primId", { path: layer.primPath }); }
    function hold(layer) { if (layer) held.push({ layer: layer, id: idOf(layer), run: runs }); }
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
    function heard(all, path) {
        path = host("pathNow", { path: path });
        var item = all.items[placeOf(all.items, path)];
        if (!item) return host("item", { path: path });
        if (item.type !== "comp") return item.audio;
        var rows = those(all.comps, function (row) { return row.path === path; })[0].layers;
        for (var i = 0; i < rows.length; i++) if (rows[i].audio && rows[i].source && heard(all, rows[i].source)) return true;
        return false;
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
            switch (dice(10)) {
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
                case 6: same("hasAudio of " + of.path, told(function () { return comp.hasAudio; }), told(function () { return heard(all, of.path); })); break;
                case 7:
                    var solo = those(rows, function (row) { return row.solo; }).length > 0, t = dice(3), camera = null;
                    for (i = 0; i < n; i++) {
                        var layer = comp.layer(i + 1), shown = layer.enabled && t >= layer.inPoint && t < layer.outPoint && (rows[i].solo || !solo);
                        same("layer " + (i + 1) + " active", layer.activeAtTime(t), shown);
                        if (!camera && rows[i].kind === "camera" && layer.active) camera = rows[i].path;
                    }
                    same("activeCamera", (comp.activeCamera || { primPath: null }).primPath, camera);
                    break;
                case 8: case 9:
                    if (!n) break;
                    i = dice(n); layer = comp.layer(i + 1);
                    if (!(layer instanceof AVLayer)) break;
                    // (The chosen one may be gone.)
                    same("the matte of " + rows[i].path, told(function () { var matte = layer.trackMatteLayer; return matte && matte.primPath; }),
                        told(function () { if (rows[i].matte) host("layer", { path: rows[i].matte }); return rows[i].matte; }));
                    same(rows[i].path + " is a matte", layer.isTrackMatte, those(rows, function (row) { return row.matte === rows[i].path; }).length > 0);
                    same("layerByID", P.layerByID(host("primId", { path: rows[i].path })).primPath, rows[i].path);
                    break;
                case 5: i = 1 + dice(n + 1); sameLayer("one of the layers", comp.layer(i), rows[i - 1]); sameLayer("the next", comp.layer(i + 1), rows[i]); break;
            }
        }
        if (all.items.length) {
            var item = one(all.items), users = [];
            for (k = 0; k < all.comps.length; k++) if (those(all.comps[k].layers, function (row) { return row.source === item.path; }).length) users.push(all.comps[k].path);
            var got = item.type === "folder" ? [] : P.item(placeOf(all.items, item.path) + 1).usedIn;
            for (k = 0; k < got.length; k++) got[k] = got[k].primPath;
            same("usedIn of " + item.path, got.join(), users.join());
            var id = host("primId", { path: item.path });
            same("itemByID", P.itemByID(id).primPath, item.path);
        }
        // What the script still has of a layer that moved or is gone.
        for (k = 0; k < 4 && held.length; k++) {
            var had = one(held), layer = had.layer, at = told(function () { return layer.primPath; });
            // (Another one came to where it was.)
            if (/does not exist/.test(at)) { same("a layer that is gone", told(function () { return layer.name; }), at); continue; }
            var path = { path: at }, info = told(function () { return host("layer", path); });
            // It never becomes another one. (Between two runs anything may change.)
            if (info.comp && had.run === runs) same("the id of a held layer", idOf(layer), had.id);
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
        var all = host("allAnew", {}), kind = dice(33), n = ++made;
        did += " " + kind;
        var of = all.comps.length ? one(all.comps) : null, comp = of && compAt(all, of.path);
        if (kind > 25) kind = -kind;
        if (!comp && kind < 16) kind = 16;
        var layers = comp ? comp.layers : null, count = comp ? comp.numLayers : 0;
        var layer = count ? comp.layer(1 + dice(count)) : null;
        if (!layer && (kind < 0 || kind > 3 && kind < 16)) kind = 0;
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
            case -26: layer.solo = !layer.solo; break;
            case -27: layer.enabled = !layer.enabled; layer.inPoint = dice(2); break;
            case -28: layer.audioEnabled = !layer.audioEnabled; break;
            case -29: case -30: if (count > 1 && dice(4)) layer.setTrackMatte(comp.layer(1 + dice(count)), TrackMatteType.LUMA); else layer.trackMatteType = one([TrackMatteType.ALPHA, TrackMatteType.NO_TRACK_MATTE]); break;
            case -31: hold(layers.add(P.item(1 + dice(all.items.length)))); break;
            case -32:
                var footage = those(all.items, function (row) { return row.type === "footage"; });
                if (footage.length) run("attr.set", { path: one(footage).path, attr: "has_audio", value: { type: "bool", value: !!dice(3) } });
                break;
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
        runs++;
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
        let blur = EffectDef {
            match_name: "ADBE Gaussian Blur 2".into(),
            name: "Gaussian Blur".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        };
        defs.register(Owner::Core, "ADBE%20Gaussian%20Blur%202", blur)
            .unwrap();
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

/// Two people can each put one of two comps into the other.
#[test]
fn comps_in_each_other_have_an_end() {
    let _turn = COLLECTING.read().unwrap_or_else(|e| e.into_inner());
    let script = Script::new();
    let mut stage = Stage::new();
    let run = |stage: &mut Stage, source| script.run(stage, json!({ "source": source }));
    let made = "var P = app.project, a = P.items.addComp('a', 64, 64, 1, 2, 25), \
                b = P.items.addComp('b', 64, 64, 1, 2, 25), s = [1, 0, 0]; a.layers.add(b); \
                [a.primPath, b.layers.addSolid(s, 's', 64, 64, 1).primPath, b.layers.addNull().primPath]";
    let made = run(&mut stage, made);
    let path = |i: usize| PrimPath::new(made[i].as_str().unwrap()).unwrap();
    let source = stage.prim(&path(1)).unwrap().value("source").cloned();
    let solid = source.unwrap().as_prim_ref().unwrap().clone();
    let set = |stage: &mut Stage, path: PrimPath, attr: &str, value| {
        let (attr, value) = (attr.to_owned(), Some(value));
        let op = Op::SetValue { path, attr, value };
        let done = stage.transact(&script.author, "set", |tx| tx.apply(op));
        done.unwrap();
    };
    set(&mut stage, path(2), "kind", Value::Enum("pre_comp".into()));
    set(&mut stage, path(2), "source", Value::PrimRef(path(0)));
    let look = "var P = app.project, out = []; for (var i = 1; i <= P.numItems; i++) { \
                var c = P.item(i); if (c instanceof CompItem) out.push(c.hasAudio, c.usedIn.length); } out";
    assert_eq!(run(&mut stage, look), json!([false, 1, false, 1]));
    set(&mut stage, solid, "has_audio", Value::Bool(true));
    assert_eq!(run(&mut stage, look), json!([true, 1, true, 1]));
}

/// Random edits of one layer's effects, masks, shapes, animators, keyframes and markers, and after
/// each some of them by number and of those the script holds, against all of them.
const PARTS: &str = r#"
    var host = typeof __hostValue === "function" ? __hostValue
        : function (method, args) { return JSON.parse(__host(method, JSON.stringify(args))); };
    var seed = SEED, did = "", refused = 0, held = [];
    function dice(n) { seed = (seed * 16807) % 2147483647; return seed % n; }
    function one(list) { return list[dice(list.length)]; }
    function told(f) { try { return f(); } catch (e) { return e.message; } }
    function same(what, got, want) {
        if (got !== want) throw new Error("WRONG: " + what + " is " + got + ", not " + want + ", after steps" + did);
    }
    function whole(method, path) { return host(method, { path: path, count: 1e9 }).rows; }
    var c = app.project.items.addComp("C", 64, 64, 1, 100, 25), shapes = c.layers.addShape(), text = c.layers.addText("T");
    var contents = shapes.property("Contents"), animators = text.property("Text").property("Animators");
    // The groups there are, and how the host lists what is in them.
    function groups() {
        var out = [[contents, "aeItems", shapes.primPath + "/contents"], [animators, "aeItems", text.primPath + "/animators"],
            [shapes.property("Effects"), "effects", shapes.primPath], [shapes.property("Masks"), "masks", shapes.primPath]];
        for (var i = 1; i <= contents.numProperties; i++) {
            var item = contents.property(i);
            if (item.matchName === "ADBE Vector Group") { out.push([item.property("Contents"), "aeItems", item._path + "/contents"]); break; }
        }
        return out;
    }
    function sameMember(what, member, row, place) {
        if (!row) return same(what, member, null);
        same(what, member && member._path, row.path);
        same(what + "'s name", member.name, row.name);
        same(what + "'s place", member.propertyIndex, place);
        if (dice(6) === 0) held.push([member, what]);
    }
    function look() {
        var all = groups(), i;
        for (var k = 0; k < 2; k++) {
            var of = one(all), rows = whole(of[1], of[2]), n = rows.length, what = of[0].name + " ";
            switch (dice(5)) {
                case 0: same(what + "count", of[0].numProperties, n); break;
                case 1: case 2: i = dice(n + 3) - 1; sameMember(what + i, of[0].property(i), rows[i - 1], i); break;
                case 3: for (i = 1; i <= of[0].numProperties; i++) sameMember(what + i, of[0].property(i), rows[i - 1], i); same(what + "count", i - 1, n); break;
                case 4: for (i = of[0].numProperties; i >= 0; i--) sameMember(what + i, of[0].property(i), rows[i - 1], i); break;
            }
        }
        if (held.length) {
            var member = one(held)[0], place = 0, parent = member.parentProperty;
            for (i = 1; i <= parent.numProperties; i++) if (parent.property(i)._path === member._path) place = i;
            same("a held one's place", member.propertyIndex, place);
        }
        var keys = (host("keys", { path: shapes.primPath, attr: "transform:opacity", count: 1e9 }) || { rows: [] }).rows, p = shapes.opacity;
        var marks = whole("markers", shapes.primPath), m = shapes.property("Marker");
        for (k = 0; k < 2; k++) switch (dice(5)) {
            case 0: same("numKeys", p.numKeys + " " + m.numKeys, keys.length + " " + marks.length); break;
            case 1:
                i = dice(keys.length + 3) - 1;
                var key = keys[i - 1], none = "keyframe index " + i + " is out of range";
                same("key " + i, told(function () { return p.keyTime(i); }), key ? key.time : none);
                same("value " + i, told(function () { return p.keyValue(i); }), key ? key.value : none);
                break;
            case 2: for (i = p.numKeys; i > 0; i--) same("key back " + i, p.keyTime(i) + " " + p.keyValue(i), keys[i - 1].time + " " + keys[i - 1].value); break;
            case 3:
                i = dice(marks.length + 3) - 1;
                same("marker " + i, told(function () { return m.keyTime(i) + m.keyValue(i).comment; }), marks[i - 1] ? marks[i - 1].time + marks[i - 1].value.comment : "invalid marker index");
                break;
            case 4: for (i = 1; i <= m.numKeys; i++) same("markers " + i, m.keyTime(i), marks[i - 1].time); break;
        }
    }
    function step() {
        var kind = dice(16), group = one(groups())[0], count = group.numProperties;
        var member = count ? group.property(1 + dice(count)) : null, p = shapes.opacity, m = shapes.property("Marker");
        did += " " + kind;
        if (!member && kind > 4 && kind < 10) kind = 0;
        switch (kind) {
            case 0: case 1:
                for (var i = 0; i < 4; i++) group.addProperty(group.matchName === "ADBE Mask Parade" ? "Mask" : group.matchName === "ADBE Effect Parade" ? "ADBE Gaussian Blur 2"
                    : group.matchName === "ADBE Text Animators" ? "ADBE Text Animator" : one(["ADBE Vector Group", "ADBE Vector Shape - Rect", "ADBE Vector Graphic - Fill"]));
                break;
            case 2: contents.addProperty("ADBE Vector Group"); break;
            case 5: member.remove(); break;
            case 6: member.moveTo(1 + dice(count)); break;
            case 7: held.push([member.duplicate()]); break;
            case 8: member.name = one(["a", "b", "x y"]); break;
            case 9: member.enabled = !member.enabled; break;
            case 10: case 11: for (var i = 0; i < 5; i++) p.setValueAtTime(dice(400) / 25, dice(100)); break;
            case 12: if (p.numKeys) p.removeKey(1 + dice(p.numKeys)); break;
            case 13: if (p.numKeys) p.setValueAtKey(1 + dice(p.numKeys), dice(100)); break;
            case 3: case 14: for (var i = 0; i < 3; i++) m.setValueAtTime(dice(400) / 25, new MarkerValue("m" + dice(100))); break;
            case 4: case 15: if (m.numKeys) m.removeKey(1 + dice(m.numKeys)); break;
        }
    }
    look();
    for (var turn = 0; turn < 40; turn++) {
        try { step(); } catch (e) { refused++; did += "!"; if (/^WRONG/.test(e.message)) throw e; }
        look();
    }
    refused
"#;

#[test]
fn parts_by_number_are_those_of_all() {
    let _turn = COLLECTING.read().unwrap_or_else(|e| e.into_inner());
    let script = Script::new();
    let mut refused = 0;
    for seed in 1..=12 {
        let source = PARTS.replace("SEED", &(seed * 100).to_string());
        let params = json!({ "source": source, "name": "parts", "time_limit": 300.0 });
        refused += script.run(&mut project(seed), params).as_f64().unwrap() as u32;
    }
    assert!(refused < 12 * 40 / 4, "{refused} steps refused");
}

/// What a run of a session reads, or a window's button, is what there is now, also when it makes
/// as many edits as the one before.
#[test]
fn each_run_reads_its_own_edits() {
    let _turn = COLLECTING.read().unwrap_or_else(|e| e.into_inner());
    let script = Script::new();
    let mut stage = Stage::new();
    let functions = r#"
        var c = app.project.items.addComp("Film", 64, 64, 1, 4, 24);
        function same(is, wanted) { if (is !== wanted) throw new Error("reads " + is + ", not " + wanted); }
        function wider() { var was = c.width; c.width = was + 8; same(c.width, was + 8); }
        function more() { var was = c.numLayers; c.layers.addNull(); same(c.numLayers, was + 1); }
    "#;
    for source in [
        functions, "wider()", "wider()", "wider()", "more()", "more()", "more()",
    ] {
        script.run(&mut stage, json!({ "source": source, "session": "main" }));
    }

    let window = r#"var w = new Window("palette", "T");
        w.add("button", undefined, "Wider").onClick = wider;
        w.add("button", undefined, "More").onClick = more;
        w.show();"#;
    let source = format!("{functions}{window}");
    script.run(&mut stage, json!({ "source": source, "interactive": true }));
    let window = script.windows.windows().remove(0);
    for button in [0, 0, 0, 1, 1, 1] {
        let id = &window.tree["children"][button]["id"];
        let event = json!({ "id": id, "kind": "onClick", "value": null });
        script.run(&mut stage, json!({ "window": window.id, "event": event }));
    }
    script.windows.dismiss(window.id);
}
