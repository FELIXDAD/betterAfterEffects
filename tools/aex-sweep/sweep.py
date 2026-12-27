#!/usr/bin/env python3
"""Every parameter of an AE effect plug-in, drawn by After Effects and by BAE, and what differs (macOS).

    python3 tools/aex-sweep/sweep.py --effect "VIDEOCOPILOT LightSaber" --plug-ins <folder> --bae <bae> --out <folder>

It makes one composition for each choice of each menu, both states of each checkbox and a few values of each number,
everything else at its default; After Effects draws one frame of each (once: what is there is kept, `--again` draws it
anew) and saves the project; BAE opens that project and draws the same frames. The table is sorted by difference.
Without `--bae` it only does After Effects' part: a trial runs out, BAE does not.

--effect     the effect's match name; `--list` prints those of the plug-ins there are
--plug-ins   a folder of plug-ins After Effects and BAE have besides the installed ones
--setup      a script with `function setup(comp, layer, effect) {}` for what the effect needs: a mask, a text layer, lights
--start      parameters set in every composition: `{"Core Type": 2, "Glow Intensity": 20}` (names or match names)
--only       a part of a parameter's name
--time       the second that is drawn (1); with more of them (`1,0.2,3`) the default is drawn at the others, too
--presets    a folder with presets (.ffx): each of them is drawn instead of the parameters
--back       a second step, after `--bae` has drawn: BAE saves the projects as .aep, After Effects draws them, and its two
             pictures are compared (what the plug-in keeps besides its parameters has to come back whole)
--speed      how long a frame takes at 1920 x 1080 with everything at its default, instead of the pictures: After Effects'
             render queue and `bae render`, the start left out
--app        After Effects with its window (`tools/ae/aectl`), for plug-ins that find no licence without one
--depth      8 or 16 bits per channel (8). Not 32: `saveFrameToPng` of AE 26.2.1 writes a tenth of the light then; compare
             numbers of `sampleImage` instead
--adjust     the effect is on an adjustment layer over a picture instead of a layer of its own

Needs numpy and Pillow. Nothing of a plug-in is changed, copied elsewhere or sent anywhere.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
AE_SCRIPT = os.path.join(HERE, "..", "ae", "ae_script")
AECTL = os.path.join(HERE, "..", "ae", "aectl")
W, H = 480, 270

LIST = "for (var i = 0; i < app.effects.length; i++) { var f = app.effects[i]; if (!/^(ADBE|CC )/.test(f.matchName)) say(f.matchName + '\\t' + f.displayName + '\\t' + f.category); }"

# What both scripts begin with: a composition with the effect on it.
SCENE = r"""
var S = %(settings)s, W = %(w)d, H = %(h)d;
%(setup)s
app.project.bitsPerChannel = S.depth;
// For setups: what an effect may need besides its layer.
function put(l, name, v) { l.property("ADBE Transform Group").property("ADBE " + name).setValue(v); return l; }
function outline(l, x, y, r, open) {
    var m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape(), k = r * 0.5523;
    s.vertices = [[x, y - r], [x + r, y], [x, y + r], [x - r, y]]; s.inTangents = [[-k, 0], [0, -k], [k, 0], [0, k]]; s.outTangents = [[k, 0], [0, k], [-k, 0], [0, -k]];
    s.closed = !open; m.property("ADBE Mask Shape").setValue(s); m.maskMode = MaskMode.NONE; return m;
}
function words(c, t, size) {
    var l = c.layers.addText(t), p = l.property("ADBE Text Properties").property("ADBE Text Document"), d = p.value;
    d.resetCharStyle(); d.font = "ArialMT"; d.fontSize = size; d.fillColor = [1, 0.8, 0.3]; d.justification = ParagraphJustification.CENTER_JUSTIFY; p.setValue(d);
    return put(l, "Position", [W / 2, H / 2 + size / 3]);
}
function camera(c) {
    var l = c.layers.addCamera("camera", [W / 2, H / 2]), p = l.property("ADBE Transform Group").property("ADBE Position");
    p.setValueAtTime(0, [W * 0.2, H * 0.2, -500]); p.setValueAtTime(3, [W * 0.9, H * 0.7, -350]); return l;
}
function light(c, name, type, x, y, z) {
    var l = c.layers.addLight(name, [W / 2, H / 2]); l.lightType = type;
    return type === LightType.AMBIENT ? l : put(l, "Position", [x, y, z]);
}
function find(e, name) {
    for (var i = 1; i <= e.numProperties; i++) { var p = e.property(i); if (p.matchName === name || p.name === name) return p; }
    throw new Error("no parameter " + name);
}
function scene(name) {
    var c = app.project.items.addComp(name, W, H, 1, 4, 25);
    var a = c.layers.addSolid([0.15, 0.25, 0.4], "back", W, H, 1);
    var b = c.layers.addSolid([0.9, 0.6, 0.2], "disc", 150, 150, 1), m = b.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape();
    s.vertices = [[75, 5], [145, 75], [75, 145], [5, 75]]; s.inTangents = [[-39, 0], [0, -39], [39, 0], [0, 39]]; s.outTangents = [[39, 0], [0, 39], [-39, 0], [0, -39]];
    m.property("ADBE Mask Shape").setValue(s);
    var p = b.property("ADBE Transform Group").property("ADBE Position"); p.setValueAtTime(0, [120, 160]); p.setValueAtTime(3, [360, 110]);
    var l = c.layers.addSolid([0.5, 0.5, 0.5], "effect", W, H, 1);
    if (S.adjust) l.adjustmentLayer = true;
    var e = l.property("ADBE Effect Parade").addProperty(S.effect);
    if (typeof setup === "function") setup(c, l, e);
    for (var k in S.start) find(e, k).setValue(S.start[k]);
    return [c, l, e];
}
"""

PARAMETERS = r"""
// (AE reads `a ? b : c ? d : e` from the left.)
function named(kind) {
    var T = PropertyValueType;
    if (kind === T.NO_VALUE) return "none";
    if (kind === T.OneD) return "number";
    if (kind === T.COLOR) return "color";
    if (kind === T.TwoD_SPATIAL || kind === T.ThreeD_SPATIAL) return "point";
    if (kind === T.LAYER_INDEX) return "layer";
    return kind === T.MASK_INDEX ? "mask" : "other";
}
var e = scene("p")[2], q = '"';
function text(v) { return q + String(v).replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/[\r\n]/g, " ") + q; }
for (var i = 1; i <= e.numProperties; i++) {
    var p = e.property(i), kind = p.propertyValueType, menu = null, v = null;
    if (p.matchName === "ADBE Effect Built In Params") continue;
    try { menu = p.propertyParameters; } catch (x) {}
    try { v = p.value; } catch (x) {}
    var name = named(kind);
    var out = ['"i":' + i, '"match":' + text(p.matchName), '"name":' + text(p.name), '"kind":' + text(name)];
    if (v !== null && (typeof v === "number" || v instanceof Array)) out.push('"value":' + (v instanceof Array ? "[" + v.join(",") + "]" : v));
    if (p.hasMin) out.push('"min":' + p.minValue); if (p.hasMax) out.push('"max":' + p.maxValue);
    if (menu) { var m = []; for (var k = 0; k < menu.length; k++) m.push(text(menu[k])); out.push('"menu":[' + m.join(",") + "]"); }
    say("{" + out.join(",") + "}");
}
"""

DRAW = r"""
var all = %(all)s, made = [];
for (var i = 0; i < all.length; i++) {
    var s = scene(all[i].id);
    try {
        if (all[i].preset) {
            s[1].property("ADBE Effect Parade").property(s[2].propertyIndex).remove(); s[1].selected = true;
            s[1].applyPreset(new File(all[i].preset));
        }
        if (all[i].mask) outline(s[1], W / 2, H / 2, H / 3);
        if (all[i].match) find(s[2], all[i].match).setValue(all[i].value); made.push([s[0], all[i].id, all[i].time]); }
    catch (x) { say("refused " + all[i].id + ": " + x.message); s[0].remove(); }
}
app.project.save(new File(%(project)s));
for (var i = 0; i < made.length; i++) made[i][0].saveFrameToPng(made[i][2], new File(%(folder)s + made[i][1] + ".png"));
for (var n = 0; n < 200; n++) {
    var left = 0;
    for (var i = 0; i < made.length; i++) { var f = new File(%(folder)s + made[i][1] + ".png"); if (!f.exists || !f.length) left++; }
    if (!left) break;
    $.sleep(100);
}
$.sleep(300); say("drawn " + made.length);
"""


REDRAW = r"""
app.open(new File(%(project)s));
var all = %(all)s, want = [];
for (var i = 1; i <= app.project.numItems; i++) {
    var c = app.project.item(i);
    if (!(c instanceof CompItem) || all[c.name] === undefined) continue;
    var f = new File(%(folder)s + c.name + ".png"); want.push(f); c.saveFrameToPng(all[c.name], f);
}
for (var n = 0; n < 200; n++) {
    var left = 0;
    for (var i = 0; i < want.length; i++) if (!want[i].exists || !want[i].length) left++;
    if (!left) break;
    $.sleep(100);
}
$.sleep(300); say("drawn " + want.length);
"""


SPEED = r"""
var c = scene("speed")[0], took = [];
app.project.save(new File(%(project)s));
// (Ten frames and fifty: what the start takes is in both.)
for (var i = 0; i < 2; i++) {
    var item = app.project.renderQueue.items.add(c), file = new File(%(folder)s + "speed" + i + ".mov");
    item.timeSpanStart = 0; item.timeSpanDuration = (i ? 50 : 10) / 25; item.outputModule(1).file = file;
    var from = new Date().getTime(); app.project.renderQueue.render(); took.push(new Date().getTime() - from); item.remove();
    // (After Effects gives it the ending of its format.)
    var made = file.parent.getFiles("speed" + i + ".*"); for (var k = 0; k < made.length; k++) made[k].remove();
}
say(took.join(" "));
"""


class Ended(Exception):
    """After Effects did not come to the script's end."""


def ae(source, folder, name, plug_ins, seconds, app=False):
    """Runs a script in After Effects without a window, or in the one with it; its lines."""
    path = os.path.join(folder, name)
    if app:
        # (A project of a part before is in the way.)
        source = "var SAID = []; function say(x) { SAID.push(String(x)); }\napp.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject();\n" + source + "\nSAID.join('\\n');"
        with open(path, "w") as f:
            f.write(source)
        run = subprocess.run([AECTL, "run", path, "--timeout", str(seconds)], capture_output=True, text=True)
        try:
            told = json.loads(run.stdout.strip().splitlines()[-1])
        except (IndexError, ValueError):
            raise Ended(run.stdout[-800:] + run.stderr[-800:])
        if not told.get("ok"):
            raise Ended(told.get("error"))
        return str(told.get("value") or "").splitlines()
    with open(path, "w") as f:
        f.write(source)
    command = [AE_SCRIPT, "--seconds", str(seconds)] + (["--plug-ins", plug_ins] if plug_ins else []) + [path]
    run = subprocess.run(command, capture_output=True, text=True)
    if run.returncode:
        raise Ended(run.stdout[-800:] + run.stderr[-800:])
    return run.stdout.splitlines()


def variants(parameters, only, times, presets):
    """What is drawn: everything at its default, then one parameter after the other, or one preset."""
    yield {"id": "default", "time": times[0]}
    for time in times[1:]:
        yield {"id": f"default-{time:g}s", "name": "default", "shown": f"{time:g} s", "time": time}
    if presets:
        files = sorted(os.path.join(at, f) for at, _, names in os.walk(presets) for f in names if f.endswith(".ffx"))
        for i, path in enumerate(files):
            name = os.path.relpath(path, presets)[:-4]
            if not only or only.lower() in name.lower():
                yield {"id": f"p{i:03d}-{re.sub(r'[^A-Za-z0-9]+', '', name)[-24:]}", "preset": path, "name": "preset", "shown": name, "time": times[0]}
        return
    for p in parameters:
        if only and only.lower() not in (p["name"] + p["match"]).lower():
            continue
        value = p.get("value")
        if p.get("menu"):
            tried = [(i + 1, text) for i, text in enumerate(p["menu"]) if i + 1 != value and text.strip(" -()")]
        elif p["kind"] == "number":
            low, high = p.get("min"), p.get("max")
            if (low, high) == (0, 1) and value in (0, 1):
                tried = [(1 - value, None)]
                if value == 0:
                    tried.append((0.5, None))
            else:
                # Not the ends of the range, which often are thousands: what somebody would try.
                around = [value * 0.4, value * 1.8] if value else [15, -15, 60]
                if low is not None and high is not None and high - low <= 200:
                    around = [low + (high - low) * f for f in (0.2, 0.75)]
                tried = [(v, None) for v in around if (low is None or v >= low) and (high is None or v <= high) and v != value]
        elif p["kind"] == "color":
            tried = [([1, 0.25, 0.1, 1], None)]
        elif p["kind"] == "point":
            tried = [([W * 0.3, H * 0.7] + [0] * (len(value or [0, 0]) - 2), None)]
        elif p["kind"] == "layer":
            # (From the top: the effect's own, the disc, the picture behind; a setup's layers come before.)
            tried = [(n, f"layer {n}") for n in (1, 2, 3)]
        elif p["kind"] == "mask":
            tried = [(1, "a mask")]
        else:
            continue
        for n, (value, text) in enumerate(tried):
            shown = text if text else ",".join(f"{v:g}" for v in value) if isinstance(value, list) else f"{value:g}"
            yield {"mask": p["kind"] == "mask", "id": f"{p['i']:03d}-{n}{re.sub(r'[^A-Za-z0-9.]+', '', shown)[:18]}", "match": p["match"], "value": value,
                   "name": p["name"], "shown": shown, "time": times[0]}


def main():
    o = argparse.ArgumentParser(usage=__doc__)
    o.add_argument("--effect")
    o.add_argument("--list", action="store_true")
    o.add_argument("--plug-ins")
    o.add_argument("--bae")
    o.add_argument("--home", help="the home folder BAE is given: settings and caches of its own")
    o.add_argument("--out", default=os.path.expanduser("~/bae-sweep"), help="kept: a trial draws After Effects' pictures once")
    o.add_argument("--setup")
    o.add_argument("--start", default="{}")
    o.add_argument("--only")
    o.add_argument("--time", default="1")
    o.add_argument("--presets")
    o.add_argument("--back", action="store_true")
    o.add_argument("--app", action="store_true")
    o.add_argument("--speed", action="store_true")
    o.add_argument("--depth", type=int, choices=(8, 16), default=8)
    o.add_argument("--adjust", action="store_true")
    o.add_argument("--again", action="store_true")
    o.add_argument("--part", type=int, default=40, help="compositions of one project")
    asked = o.parse_args()
    out = os.path.realpath(asked.out)
    os.makedirs(out, exist_ok=True)
    if asked.list:
        print("\n".join(ae(LIST, out, "list.jsx", asked.plug_ins, 120, asked.app)))
        return
    setup = open(asked.setup).read() if asked.setup else ""
    settings = json.dumps({"effect": asked.effect, "start": json.loads(asked.start), "adjust": asked.adjust, "depth": asked.depth, "out": out})
    times = [float(t) for t in asked.time.split(",")]
    if asked.speed:
        return speed(asked, out, SCENE % {"settings": settings, "w": 1920, "h": 1080, "setup": setup})
    head = SCENE % {"settings": settings, "w": W, "h": H, "setup": setup}
    known = os.path.join(out, "parameters.json")
    if asked.again or not os.path.exists(known):
        parameters = [json.loads(line) for line in ae(head + PARAMETERS, out, "parameters.jsx", asked.plug_ins, 90, asked.app)]
        with open(known, "w") as f:
            json.dump(parameters, f, ensure_ascii=False, indent=1)
    parameters = json.load(open(known))
    todo = list(variants(parameters, asked.only, times, asked.presets))
    folder = os.path.join(out, "ae") + "/"
    os.makedirs(folder, exist_ok=True)
    # Which project each composition is in, of all runs with this folder.
    index = os.path.join(out, "projects.json")
    where = {} if asked.again or not os.path.exists(index) else json.load(open(index))
    new = [v for v in todo if v["id"] not in where]
    parts = [new[i:i + asked.part] for i in range(0, len(new), asked.part)]
    # (One After Effects at a time, and two of BAE: each has a plug-in's process besides.)
    while parts:
        part = parts.pop(0)
        k = 1 + max(where.values(), default=-1)
        project = os.path.join(out, f"part{k}.aep")
        source = head + DRAW % {"all": json.dumps(part), "project": json.dumps(project), "folder": json.dumps(folder)}
        try:
            lines = ae(source, out, f"part{k}.jsx", asked.plug_ins, 170, asked.app)
        except Ended as why:
            # One of them ends After Effects, or they take too long: in halves.
            if len(part) == 1:
                print(f"refused {part[0]['id']}: After Effects ended ({str(why).strip()[-120:]})")
            else:
                parts[:0] = [part[:len(part) // 2], part[len(part) // 2:]]
            continue
        print("".join(line + "\n" for line in lines if line.startswith("refused")), end="")
        where.update({v["id"]: k for v in part})
        with open(index, "w") as f:
            json.dump(where, f)
    todo = [v for v in todo if v["id"] in where]
    if not asked.bae:
        print(f"After Effects drew {len(new)}, had {len(todo) - len(new)}")
        return

    env = home(asked)
    os.makedirs(os.path.join(out, "bae"), exist_ok=True)

    if asked.back:
        back(asked, out, todo, where, folder, env)
        return

    def compare(v):
        k = where[v["id"]]
        mine, theirs = os.path.join(out, "bae", v["id"] + ".png"), folder + v["id"] + ".png"
        if not os.path.exists(theirs):
            return None
        if os.path.exists(mine):
            os.remove(mine)
        command = [asked.bae, "--log", "error", "render", os.path.join(out, f"part{k}.aep"), "-c", v["id"], "--time", str(v["time"]), "-o", mine, "--alpha", "background"]
        run = subprocess.run(command, env=env, capture_output=True, text=True)
        said = " ".join(line for line in (run.stdout + run.stderr).splitlines() if line.startswith(("warning", "error")))
        if not os.path.exists(mine):
            return 999, 255, 100, v, said or "no picture"
        return *differs(theirs, mine), v, said

    with ThreadPoolExecutor(2) as pool:
        rows = [r for r in pool.map(compare, todo) if r]
    table(rows, os.path.join(out, "table.txt"))


def home(asked):
    """What BAE runs with."""
    env = dict(os.environ)
    env.setdefault("BAE_CLIPBOARD", "org.bae.sweep")
    if asked.home:
        env["HOME"] = os.path.abspath(asked.home)
    if asked.plug_ins:
        env.update(BAE_AEX_PLUGIN_PATH=asked.plug_ins, BAE_AEX_ONLY_PLUGIN_PATH="1")
    return env


def speed(asked, out, head):
    kept, project = os.path.join(out, "speed.json"), os.path.join(out, "speed.aep")
    if asked.again or not os.path.exists(kept):
        source = head + SPEED % {"project": json.dumps(project), "folder": json.dumps(out + "/")}
        short, long = map(float, ae(source, out, "speed.jsx", asked.plug_ins, 170, asked.app)[-1].split())
        with open(kept, "w") as f:
            json.dump((long - short) / 40, f)
    theirs = json.load(open(kept))
    if not asked.bae:
        print(f"After Effects: {theirs:.0f} ms a frame")
        return
    folder = os.path.join(out, "speed")
    os.makedirs(folder, exist_ok=True)
    command = [asked.bae, "--log", "error", "render", project, "-c", "speed", "--frames", "0-49", "-f", "tiff", "-o", os.path.join(folder, "f_####.tif"), "--json"]
    run = subprocess.run(command, env=home(asked), capture_output=True, text=True)
    shutil.rmtree(folder)
    try:
        frames = json.loads(run.stdout[run.stdout.index("{"):])["frames"][10:]
    except (ValueError, KeyError):
        sys.exit(f"BAE: {(run.stdout + run.stderr)[-400:]}")
    print(f"After Effects {theirs:.0f} ms a frame, BAE {sum(f['render_ms'] for f in frames) / len(frames):.0f} ms (1920 x 1080, everything at its default)")


def differs(one, other):
    """The mean and the greatest difference of two pictures, and how much of them differs by more than 2 levels."""
    import numpy as np
    from PIL import Image

    a, b = (np.asarray(Image.open(f).convert("RGB")).astype(float) for f in (one, other))
    d = np.abs(a - b)
    return d.mean(), d.max(), (d.max(2) > 2).mean() * 100


def back(asked, out, todo, where, folder, env):
    """The projects through BAE and into After Effects again."""
    again = os.path.join(out, "back") + "/"
    os.makedirs(again, exist_ok=True)
    rows = []
    for k in sorted({where[v["id"]] for v in todo}):
        mine, of = os.path.join(out, f"back{k}.aep"), [v for v in todo if where[v["id"]] == k]
        if os.path.exists(mine):
            os.remove(mine)
        run = subprocess.run([asked.bae, "--log", "error", "export-aep", os.path.join(out, f"part{k}.aep"), "-o", mine], env=env, capture_output=True, text=True)
        if not os.path.exists(mine):
            rows += [(999, 255, 100, v, (run.stdout + run.stderr)[-200:].replace("\n", " ")) for v in of]
            continue
        source = REDRAW % {"all": json.dumps({v["id"]: v["time"] for v in of}), "project": json.dumps(mine), "folder": json.dumps(again)}
        ae(source, out, f"back{k}.jsx", asked.plug_ins, 170, asked.app)
        for v in of:
            one, other = folder + v["id"] + ".png", again + v["id"] + ".png"
            if os.path.exists(one):
                rows.append((*differs(one, other), v, "") if os.path.exists(other) else (999, 255, 100, v, "no picture"))
    table(rows, os.path.join(out, "table-back.txt"))


def table(rows, path):
    rows.sort(key=lambda r: -r[2])
    lines = [f"{mean:7.3f} {most:4.0f} {share:6.2f}%  {v.get('name', 'default')} = {v.get('shown', '')} {said}" for mean, most, share, v, said in rows]
    with open(path, "w") as f:
        f.write("   mean most  over 2  (of 255; over 2: share of the picture)\n" + "\n".join(lines) + "\n")
    print("\n".join(lines[:40]))
    alike = sum(r[2] < 0.1 for r in rows)
    print(f"{alike} of {len(rows)} alike (less than 0.1 % of the picture differs by more than 2 levels); all of them: {path}")


if __name__ == "__main__":
    try:
        main()
    except Ended as why:
        sys.exit(f"After Effects: {why}")
