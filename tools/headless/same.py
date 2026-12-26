#!/usr/bin/env python3
"""What agents do, in the full version and in `bae-cli`: the same answers, files and pictures.

    same.py <bae> <bae-cli> [--quick]

Next to tools/tiny/compare.py (help texts, tools, script interface): scripts that open, change,
render and save projects, in English and Chinese, every After Effects project of the tests read
as JSON, and errors. Answers are compared as text, files byte for byte."""
import argparse, concurrent.futures, gzip, json, os, re, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
AEP = sorted((ROOT / "crates/bae-interop-ae/tests/aep").glob("*.aep.gz"))

# Each is one `script_run`; they go on in the same project.
SCRIPTS = {
    "menus": """[app.findMenuCommandId("Save"), app.findMenuCommandId("Solid..."), app.findMenuCommandId("保存"),
        app.findMenuCommandId("纯色..."), app.findMenuCommandId("No Such Item"), app.version, app.buildName, app.isoLanguage]""",
    "menu command": "app.executeCommand(app.findMenuCommandId('Save')); 1",
    "scene": """var c = app.project.items.addComp("Main", 320, 180, 1, 1, 24);
        var a = c.layers.addSolid([0.8, 0.3, 0.1], "Blurred", 160, 90, 1, 1);
        var b = a.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
        b.property(1).setValueAtTime(0, 2); b.property(1).setValueAtTime(1, 22);
        var t = c.layers.addText("Agent 你好");
        t.property("ADBE Transform Group").property("ADBE Rotate Z").expression =
            'thisComp.layer("Blurred").effect("Gaussian Blur")("Blurriness") * 2';
        t.property("ADBE Transform Group").property("ADBE Opacity").expression =
            '50 + thisComp.layer("Blurred").effect("高斯模糊")("模糊度")';
        [c.numLayers, t.property("ADBE Transform Group").property("ADBE Rotate Z").valueAtTime(0.5, false),
         t.property("ADBE Transform Group").property("ADBE Rotate Z").expressionError,
         t.property("ADBE Transform Group").property("ADBE Opacity").valueAtTime(0.5, false),
         t.property("ADBE Transform Group").property("ADBE Opacity").expressionError,
         t.sourceRectAtTime(0, false)]""",
    "effects": """var names = [], c = app.project.item(1), l = c.layer("Blurred"), p = l.property("ADBE Effect Parade");
        for (var i = 0; i < app.effects.length; i++) names.push([app.effects[i].displayName, app.effects[i].category]);
        var e = p.addProperty("ADBE Fractal Noise"), q = [];
        for (var i = 1; i <= e.numProperties; i++) q.push(e.property(i).name);
        e.remove(); [names, q]""",
    "sampleImage": "app.project.item(1).layer('Blurred').sampleImage([80, 45], [2, 2], true, 0.25)",
    "frame": "app.project.item(1).saveFrameToPng(0.5, new File('OUT/frame.png')); 1",
    "active item": "[String(app.project.activeItem), app.project.selection.length, app.project.item(1).selectedLayers.length]",
    "render queue": """var r = app.project.renderQueue.items.add(app.project.item(1)), o = r.outputModule(1);
        [r.templates, o.templates, String(o.file && o.file.name), r.status, r.getSettings(GetSettingsFormat.STRING),
         o.getSettings(GetSettingsFormat.STRING)]""",
    "write a file": "var f = new File('OUT/x.txt'); [f.open('w'), f.write('hello'), f.close(), f.error]",
    "import": "var i = app.project.importFile(new ImportOptions(new File('OUT/frame.png'))); [i.name, i.width, i.height, i.mainSource.alphaMode, i.mainSource.hasAlpha]",
    "import missing": "app.project.importFile(new ImportOptions(new File('OUT/none.png')))",
    "save .aep": "String(app.project.save(new File('OUT/saved.aep')))",
    "save .bae": "String(app.project.save(new File('OUT/saved.bae')))",
    "save .baez": "String(app.project.save(new File('OUT/saved.baez')))",
    "save elsewhere": "app.project.save(new File('OUT/saved.txt'))",
    "open .aep": "app.open(new File('OUT/saved.aep')); [app.project.numItems, String(app.project.file && app.project.file.name), app.project.dirty]",
    "open missing": "app.open(new File('OUT/none.aep'))",
    "dialog": "File.openDialog('x')",
    "quit": "app.quit()",
    "render": "app.project.renderQueue.render()",
    "close": "app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.project.numItems",
    "purge": "app.purge(PurgeTarget.ALL_CACHES); 1",
    "error": "app.project.item(99)",
}


def run(program, home, lang, *args, data=b""):
    env = dict(os.environ, BAE_HOME=str(home), NO_COLOR="1", BAE_LANG=lang)
    p = subprocess.run(["bae", "--safe-mode", *map(str, args)], executable=str(program), env=env, input=data,
                       capture_output=True, timeout=600, cwd=home)
    clean = lambda b: re.sub(r"\d{4}-\d\d-\d\dT[\d:.]+Z", "<time>", b.decode("utf-8", "replace").replace(str(home), "HOME"))
    return p.returncode, clean(p.stdout), clean(p.stderr)


def scripts(program, home, lang):
    (home / "OUT").mkdir()
    messages = [{"id": 0, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "same", "version": "1"}}},
                {"method": "notifications/initialized"}]
    for n, source in enumerate(SCRIPTS.values(), 1):
        messages.append({"id": n, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": source.replace("OUT/", str(home / "OUT") + "/")}}})
    data = b"".join((json.dumps({"jsonrpc": "2.0", **m}) + "\n").encode() for m in messages)
    code, out, err = run(program, home, lang, "mcp", "--permission", "any-layer", "--no-autosave", data=data)
    replies = {m["id"]: m for m in map(json.loads, out.splitlines()) if "id" in m}
    found = {f"{lang} script: {name}": json.dumps(replies.get(n), ensure_ascii=False, sort_keys=True) for n, name in enumerate(SCRIPTS, 1)}
    found[f"{lang} mcp ends"] = f"{code} {err}"
    for f in sorted((home / "OUT").iterdir()):
        found[f"{lang} file {f.name}"] = f.read_bytes() if f.suffix == ".png" else f"{f.stat().st_size > 0}"
    return found


def reads(program, home, files):
    found = {}
    for gz in files:
        file = home / gz.name[:-3]
        file.write_bytes(gzip.decompress(gz.read_bytes()))
        found[f"export-json {file.name}"] = "\n".join(map(str, run(program, home, "en", "export-json", file, "--compact")))
    return found


def commands(program, home):
    # Subcommands only: anything else opens the full version's window.
    found = {}
    for lang in ("en", "zh"):
        for args in (["render", "none.bae"], ["export-json", "none.aep"], ["pack", "none.bae"], ["mcp", "none.aep"], ["mcp", "--attach"],
                     ["plugin", "list"], ["gpu-info", "--json"], ["render"], ["--version"]):
            found[f"{lang} {' '.join(args)}"] = "\n".join(map(str, run(program, home, lang, *args)))
    return found


def main():
    a = argparse.ArgumentParser()
    a.add_argument("full", type=Path)
    a.add_argument("cli", type=Path)
    a.add_argument("--quick", action="store_true", help="four of the After Effects projects only")
    a = a.parse_args()
    aep = AEP[::max(1, len(AEP) // 4)] if a.quick else AEP
    with tempfile.TemporaryDirectory() as tmp, concurrent.futures.ThreadPoolExecutor(3) as pool, \
            concurrent.futures.ThreadPoolExecutor(1) as drawing:  # (One at a time: they use the GPU.)
        # (The same length and depth of path on both sides: messages may be cut.)
        def job(side, program, name, work, *args):
            home = Path(tmp).resolve() / side / name
            home.mkdir(parents=True)
            return side, (pool if work is reads else drawing).submit(work, program.resolve(), home, *args)
        jobs = [j for side, program in (("a", a.full), ("b", a.cli)) for j in (
            job(side, program, "en", scripts, "en"), job(side, program, "zh", scripts, "zh"), job(side, program, "commands", commands),
            *(job(side, program, f"aep{i}", reads, aep[i::3]) for i in range(3)))]
        sides = {"a": {}, "b": {}}
        for side, future in jobs: sides[side].update(future.result())
    left, right = sides["a"], sides["b"]
    bad = 0
    for key in sorted(left.keys() | right.keys()):
        one, two = left.get(key), right.get(key)
        if one == two: continue
        bad += 1
        print(f"## {key}")
        if isinstance(one, str) and isinstance(two, str):
            i = next((i for i, (x, y) in enumerate(zip(one, two)) if x != y), min(len(one), len(two)))
            print(f"  full: …{one[max(0, i - 80):i + 220]!r}\n  cli:  …{two[max(0, i - 80):i + 220]!r}")
        else: print(f"  {type(one).__name__} / {type(two).__name__}: different")
    refused = sum(1 for k, v in left.items() if "script:" in k and ('"isError": true' in str(v) or '"error": "' in str(v) or v == "null"))
    print(f"{len(left)} compared, {bad} different ({refused} of the scripts end in an error in the full version, too)")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
