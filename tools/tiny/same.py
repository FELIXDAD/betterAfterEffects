#!/usr/bin/env python3
"""What agents do, in two BAE programs: the same answers, files and pictures.

    same.py <bae> <other bae> [--quick]

Part of compare.py, which sees only the lists (tools, effects, script interface): here scripts
open, change, render and save projects in English and Chinese, every After Effects project of
the tests is read as JSON, one with effects and their expressions goes to .aep and .bae and
back, and what fails says the same. Answers are compared as text, pictures byte for byte."""
import argparse, concurrent.futures, gzip, json, os, re, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
AEP = sorted((ROOT / "crates/bae-interop-ae/tests/aep").glob("*.aep.gz"))

PREFERENCES = {"kind": "bae-preferences", "version": 1, "data": {"scripting_expressions.allow_scripts_to_write_files": True}}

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
    "sampleImage": """var t = app.project.item(1).layer(1), p = t.property("ADBE Transform Group").property("ADBE Position");
        p.expression = 'c = thisComp.layer("Blurred").sampleImage([80, 45], [2, 2], true, time); [60 + 100 * c[0], 100 + 40 * c[1]]';
        [p.valueAtTime(0.25, false), p.expressionError]""",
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
                       capture_output=True, timeout=120, cwd=home)

    def clean(raw):
        text = raw.decode("utf-8", "replace")
        # (JSON has the backslashes of a Windows path twice.)
        for path, name in ((home, "HOME"), (program.parent, "PROGRAM")):
            for shown in {str(path), str(path).replace("\\", "\\\\"), path.as_posix()}:
                text = text.replace(shown, name)
        # What is never the same twice: times, and the name a file found on this computer gets.
        text = re.sub(r"\d{4}-\d\d-\d\dT[\d:.]+Z", "<time>", text)
        text = re.sub(r"\b(eval|render) [\d.]+ (ms|s)\b", r"\1 <time>", text)
        text = re.sub(r'("file:mtime":\{"value":\{"type":"int","value":)\d+', r"\1<time>", text)
        text = re.sub(r"\blocal:[0-9a-f]{16}/", "local:<file>/", text)
        return re.sub(r"\bbae_cli::", "bae::", text)
    return p.returncode, clean(p.stdout), clean(p.stderr)


def scripts(program, home, lang):
    out = home / "OUT"
    out.mkdir()
    (home / "config").mkdir(exist_ok=True)
    (home / "config" / "preferences.json").write_text(json.dumps(PREFERENCES))
    messages = [{"id": 0, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "same", "version": "1"}}},
                {"method": "notifications/initialized"}]
    for n, source in enumerate(SCRIPTS.values(), 1):
        messages.append({"id": n, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": source.replace("OUT/", out.as_posix() + "/")}}})
    data = b"".join((json.dumps({"jsonrpc": "2.0", **m}) + "\n").encode() for m in messages)
    code, said, err = run(program, home, lang, "mcp", "--permission", "any-layer", "--no-autosave", data=data)
    replies = {m["id"]: m for m in map(json.loads, said.splitlines()) if "id" in m}
    found = {f"{lang} script: {name}": json.dumps(replies.get(n), ensure_ascii=False, sort_keys=True) for n, name in enumerate(SCRIPTS, 1)}
    found[f"{lang} mcp ends"] = f"{code} {err}"
    found[f"{lang} files"] = sorted(f.name for f in out.iterdir())
    # What was saved, read again and drawn.
    for name in ("saved.aep", "saved.bae", "saved.baez"):
        found[f"{lang} {name} read again"] = "\n".join(map(str, run(program, home, lang, "export-json", out / name, "--compact")))
        picture = out / f"{name}.png"
        found[f"{lang} {name} drawn, what it says"] = "\n".join(map(str, run(program, home, lang, "render", out / name, "--comp", "Main", "--frame", "12", "-o", picture)))
        found[f"{lang} {name} drawn"] = picture.read_bytes() if picture.exists() else "no picture"
    found[f"{lang} saveFrameToPng"] = (out / "frame.png").read_bytes() if (out / "frame.png").exists() else "no picture"
    return found


def reads(program, home, files):
    found = {}
    for gz in files:
        file = home / gz.name[:-3]
        file.write_bytes(gzip.decompress(gz.read_bytes()))
        found[f"export-json {file.name}"] = "\n".join(map(str, run(program, home, "en", "export-json", file, "--compact")))
        file.unlink()
    return found


def commands(program, home):
    # Subcommands only: anything else opens the full version's window.
    found = {}
    for lang in ("en", "zh"):
        for args in (["render", "none.bae"], ["export-json", "none.aep"], ["pack", "none.bae"], ["mcp", "none.aep"], ["mcp", "--attach"],
                     ["plugin", "list"], ["gpu-info", "--json"], ["render"], ["--version"]):
            found[f"{lang} {' '.join(args)}"] = "\n".join(map(str, run(program, home, lang, *args)))
    return found


def behaviour(programs, folder, quick=False):
    """What each of the two programs did."""
    if len(AEP) < 50:
        raise ValueError(f"only {len(AEP)} After Effects projects to read, the tests have about 100")
    aep = AEP[::max(1, len(AEP) // 4)] if quick else AEP
    sides = [{}, {}]
    with concurrent.futures.ThreadPoolExecutor(3) as pool, \
            concurrent.futures.ThreadPoolExecutor(1) as drawing:  # (One at a time: they use the GPU.)
        jobs = []
        for side, program in enumerate(programs):
            def job(name, work, *args):
                # (Paths of the same length on both sides: messages may be cut.)
                home = Path(folder).resolve() / f"side{side}" / name
                home.mkdir(parents=True)
                jobs.append((side, (pool if work is reads else drawing).submit(work, Path(program).resolve(), home, *args)))
            for lang in ("en", "zh"): job(lang, scripts, lang)
            job("commands", commands)
            for i in range(3): job(f"aep{i}", reads, aep[i::3])
        for side, future in jobs: sides[side].update(future.result())
    # What the full version must do, or the comparison says nothing.
    for lang in ("en", "zh"):
        scene, back = sides[0][f"{lang} script: scene"], sides[0][f"{lang} saved.aep read again"]
        if '[2,24,' not in scene or "ADBE Gaussian Blur 2" not in back:
            raise ValueError(f"the first program does not evaluate or keep the test scene ({lang})")
        if not isinstance(sides[0][f"{lang} saved.bae drawn"], bytes):
            raise ValueError(f"the first program does not draw the test scene ({lang})")
    return sides


def where(one, two):
    """The two around the first place where they differ."""
    if not (isinstance(one, str) and isinstance(two, str)):
        kind = lambda v: f"{len(v)} bytes" if isinstance(v, bytes) else repr(v)
        return [kind(one), kind(two)]
    i = next((i for i, (x, y) in enumerate(zip(one, two)) if x != y), min(len(one), len(two)))
    return [f"…{one[max(0, i - 80):i + 200]}…", f"…{two[max(0, i - 80):i + 200]}…"]


def main():
    a = argparse.ArgumentParser()
    a.add_argument("one", type=Path)
    a.add_argument("two", type=Path)
    a.add_argument("--quick", action="store_true", help="four of the After Effects projects only")
    a.add_argument("--errors", action="store_true", help="also list what fails in the first program")
    a = a.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        left, right = behaviour((a.one, a.two), folder, a.quick)
    different = [k for k in sorted(left.keys() | right.keys()) if left.get(k) != right.get(k)]
    for key in different:
        one, two = where(left.get(key), right.get(key))
        print(f"## {key}\n  one: {one}\n  two: {two}")
    if a.errors:
        for key, value in left.items():
            if "script:" in key and re.search(r'"isError": true|\\"error\\":', value): print(f"fails: {key}: {value[-300:]}")
    print(f"{len(left)} compared, {len(different)} different")
    return bool(different)


if __name__ == "__main__":
    sys.exit(main())
