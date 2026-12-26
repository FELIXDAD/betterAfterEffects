#!/usr/bin/env python3
"""Makes tools/headless/hot.txt: the functions the time goes to in what `bae-cli` is used for,
which stay fast while everything else is compiled for size.

    sample.py <bae-cli> <symbols.tsv.gz of it> [--write] [--only <job>...]

One command, about four minutes, on a Mac nobody measures on: it samples a released program
(macOS `sample`) in every job, nothing has to be built. symbols.tsv.gz is `symdump`'s list; the
builds on GitHub keep it beside the program. Without --write the list goes to standard output.

A line is: the job a function matters most in, its share of that job's time in percent, its
name. hot.py refuses to build with a list whose functions are gone."""
import argparse, bisect, collections, concurrent.futures, gzip, json, re, shutil, subprocess, sys, tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import speed  # noqa: E402

FRAME = re.compile(r"^[ +!:|]*(\d+) (.+?)  \(in ([^)]*)\)(?:  load address 0x[0-9a-f]+ \+ (0x[0-9a-f]+))?")


class Symbols:
    def __init__(self, path):
        rows = sorted((int(a, 16), int(n), name) for a, n, s, name in (l.rstrip("\n").split("\t", 3) for l in gzip.open(path, "rt", errors="replace")) if s == "__text")
        self.starts = [r[0] for r in rows]; self.rows = rows

    def name(self, offset):
        at = 0x100000000 + offset
        i = bisect.bisect_right(self.starts, at) - 1
        return self.rows[i][2] if i >= 0 and at < self.rows[i][0] + self.rows[i][1] else None


def own_time(text, program, symbols):
    rows = []
    if "Call graph:" not in text: return collections.Counter()
    for line in text.split("Call graph:", 1)[1].split("Total number in stack", 1)[0].splitlines():
        m = FRAME.match(line)
        if m: rows.append((m.start(1), int(m[1]), m[3], int(m[4], 16) if m[4] else None))
    own = collections.Counter()
    for i, (depth, count, where, offset) in enumerate(rows):
        if where != program or offset is None: continue
        below = 0
        for d, c, _, _ in rows[i + 1:]:
            if d <= depth: break
            if d == depth + 2: below += c
        name = symbols.name(offset)
        if name and count > below: own[name] += count - below
    return own


# In a job that ends in a moment there are few samples: every function seen counts. In a long one
# those that make up this much of its time.
SHARE, FEW = 0.99, 1500
# What runs once and is long: fast code would only be larger.
ONCE = re.compile(r"(::register_commands|::builtins)$")
# A copy the compiler made of a function, numbered: the number is another one in every build.
COPY = re.compile(r"\.\d+$")
EFFECTS = """(function () {
    var c = app.project.items.addComp("Effects", 320, 180, 1, 2, 25), n = 0;
    for (var i = 0; i < app.effects.length; i++) {
        var l = c.layers.addSolid([(i % 7) / 7, (i % 5) / 5, 0.5], "E" + i, 160, 90, 1, 2);
        l.property("ADBE Transform Group").property("ADBE Position").setValue([20 + i % 28 * 10, 10 + (i / 28 | 0) * 14]);
        try { l.property("ADBE Effect Parade").addProperty(app.effects[i].matchName); n++; } catch (e) { l.remove(); }
    }
    return n;
}())"""
EXPRESSIONS = """(function () {
    var c = app.project.items.addComp("Expressions", 1280, 720, 1, 10, 25), code = [
        "wiggle(3, 40)", "loopOut('cycle')", "var s = 0; for (var i = 0; i < 40; i++) { s += Math.sin(i + time); } [s * 10 + 300, value[1]]",
        "valueAtTime(time - 0.2) + [index, 0]", "ease(time, 0, 5, [0, 0], [600, 300])", "seedRandom(index, true); [random(1280), random(720)]",
        "var p = thisComp.layer(index % 20 + 1).transform.position.valueAtTime(time * 0.5); [p[0] * 0.9 + 20, p[1]]"];
    for (var i = 0; i < 84; i++) {
        var l = c.layers.addSolid([1, 1, 1], "X" + i, 40, 40, 1, 10), p = l.property("ADBE Transform Group").property("ADBE Position");
        p.setValueAtTime(0, [i * 9, 100]); p.setValueAtTime(1, [i * 9, 500]); p.expression = code[i % code.length];
    }
    return c.numLayers;
}())"""


def main():
    a = argparse.ArgumentParser()
    a.add_argument("program", type=Path); a.add_argument("symbols", type=Path)
    a.add_argument("--write", action="store_true"); a.add_argument("--only", nargs="*")
    a = a.parse_args()
    program, symbols, repository = str(a.program.resolve()), Symbols(a.symbols), HERE.parents[1]
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve(); home = root / "home"; home.mkdir()
        subprocess.run(["cc", "-O1", "-o", root / "susp", HERE / "susp.c"], check=True)
        make = lambda name, source: (speed.script(program, home, root / f"{name}.bae", source), root / f"{name}.bae")[1]
        render = lambda *arguments: speed.whole(program, home, "render", *arguments)
        scene = make("scene", speed.SCENE)
        big = make("big", speed.BIG.replace("c < 40", "c < 120"))
        kinds = ("exr", "png", "tiff", "jpeg")
        for kind in kinds:
            (root / kind).mkdir()
            render(scene, "-c", "Main", "--frames", "0-79", "-f", kind, "-o", root / kind / f"s_####.{kind}")
        stills = make("stills", speed.FOOTAGE.replace("FILES", json.dumps([str(root / k / f"s_0000.{k}") for k in kinds])))
        formats = {"h264": "mp4", "hevc": "mp4", "prores422": "mov", "prores4444": "mov", "mov-animation": "mov"}
        for format, end in formats.items(): render(scene, "-c", "Main", "--frames", "0-99", "-f", format, "-o", root / f"{format}.{end}")
        film = make("film", speed.FOOTAGE.replace("FILES", json.dumps([str(root / f"{f}.{e}") for f, e in list(formats.items())[:4]])))
        # The scenes BAE is compared with After Effects in, with footage of our own.
        (root / "footage.mov").write_bytes((root / "prores422.mov").read_bytes()); (root / "still.png").write_bytes((root / "png/s_0000.png").read_bytes())
        scenes = make("scenes", f"var FOLDER = {json.dumps(str(root))};\n" + (repository / "tools/ae-compare/scenes.js").read_text("utf-8").replace("canAddProperty('S_Glow')", "canAddProperty('S_Glow') && false"))
        effects, expressions = make("effects", EFFECTS), make("expressions", EXPRESSIONS)
        models = sorted((repository / "crates/bae-render/tests/models").glob("*.[fg][bl][xb]"))[:12]
        layered = sorted((repository / "crates/bae-interop-psd/tests/fixtures").glob("*.psd"))
        fixtures = []
        for name in ("real_size", "lumetri", "puppet", "text_settings", "long_lists"):
            packed = repository / f"crates/bae-interop-ae/tests/aep/{name}.aep.gz"
            (root / f"{name}.aep").write_bytes(gzip.decompress(packed.read_bytes())); fixtures.append(root / f"{name}.aep")
        call = lambda id, source: {"id": id, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": source}}}
        tool = lambda id, name, arguments: {"id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
        steps = [tool(1, "comp_create", {"name": "Main", "width": 1920, "height": 1080, "fps": 25})]
        for i in range(2, 9000):
            steps.append(tool(i, "attr_set", {"path": f"/comps/Main/layers/L{i - 1}", "attr": "transform:position", "value": {"type": "vec3", "value": [i, 2, 0]}}) if i % 2
                         else tool(i, "layer_create", {"comp": "/comps/Main", "kind": "solid", "name": f"L{i}"}))
        save = 'app.open(new File("%s")); app.project.item(1).name = "x"; app.project.save(new File("%s")); app.project.numItems'
        bring = 'var n = 0, f = %s; for (var i = 0; i < f.length; i++) { app.project.importFile(new ImportOptions(new File(f[i]))); n++; } n' % json.dumps([str(f) for f in [*models, *layered]] * 4)
        mcp = ["mcp", "--permission", "any-layer", "--no-autosave"]
        small = ["--resolution", "8"]  # What is worked out for a frame, not its pixels.
        opened = "var f = %s, n = 0; for (var i = 0; i < 100; i++) { app.open(new File(f[i %% f.length])); n += app.project.numItems; } n" % json.dumps([str(f) for f in fixtures])
        jobs = {  # name: (arguments, input, how often)
            "print a large project": (["export-json", big, "--compact", "-o", root / "o.json"], b"", 6),
            "open a large project": (["render", big, "-c", "Comp 0", "--frame", "10", *small, "-o", root / "b.png"], b"", 6),
            "pack": (["pack", film, "-o", root / "p.baez", "--overwrite", "--trim"], b"", 6),
            "read stills": (["render", stills, "-c", "Film", "--frames", "0-79", *small, "-f", "png", "-o", root / "w_####.png"], b"", 2),
            "read movies": (["render", film, "-c", "Film", "--frames", "0-99", *small, "-f", "png", "-o", root / "w_####.png"], b"", 6),
            "script": (mcp, speed.requests(call(1, speed.LOOP.replace("150000", "900000").replace("i < 60", "i < 600"))), 2),
            "commands": (mcp, speed.requests(*steps), 2),
            "read .aep": (mcp, speed.requests(call(1, opened)), 3),
            "save .aep": (mcp, speed.requests(*(call(i, save % (f, root / f"saved{i}.aep")) for i, f in enumerate(fixtures * 6, 1))), 3),
            "import models and layered files": (mcp, speed.requests(call(1, bring)), 4),
            "start": (["mcp"], speed.requests(), 72),
            "list the tools": (["mcp"], speed.requests(*({"id": i, "method": "tools/list"} for i in range(5, 45))), 3),
            "effects": (["render", effects, "-c", "Effects", "--frames", "0-49", *small, "-o", root / "w_####.png"], b"", 6),
            "expressions": (["render", expressions, "-c", "Expressions", "--frames", "0-249", *small, "-o", root / "w_####.png"], b"", 3),
        }
        for kind in kinds: jobs[f"write {kind}"] = (["render", scene, "-c", "Main", "--frames", "0-79", "-f", kind, "-o", root / f"w_####.{kind}"], b"", 1)
        for f, e in formats.items(): jobs[f"write {f}"] = (["render", scene, "-c", "Main", "--frames", "0-149", "-f", f, "-o", root / f"w.{e}"], b"", 1)
        for comp in ("video-4k", "blur-shadow-4k", "shapes-text", "blend-100", "matte-blur", "nested", "scene-3d"):
            jobs[f"scene {comp}"] = (["render", scenes, "-c", comp, "--frames", "0-47", *small, "-o", root / "w_####.png"], b"", 6)
        best, empty = {}, []
        for name, (arguments, data, times) in jobs.items():
            if a.only and not any(o in name for o in a.only): continue
            own, given = collections.Counter(), root / "input"
            given.write_bytes(data)
            # Several at once, each writing in a folder of its own.
            def once(n):
                place = root / f"at{n}"; place.mkdir()
                here = [str(place / x.name) if isinstance(x, Path) and x.parent == root and not x.exists() else str(x) for x in arguments]
                out = place / "sample.txt"
                subprocess.run([root / "susp", out, "5", program, "--safe-mode", *here], env=speed.environment(home), stdin=open(given), cwd=place)
                text = out.read_text(errors="replace") if out.exists() else ""
                shutil.rmtree(place)
                return own_time(text, a.program.name, symbols)
            with concurrent.futures.ThreadPoolExecutor(6) as pool:
                for seen in pool.map(once, range(times)): own.update(seen)
            whole, so_far, mine = sum(own.values()), 0, 0
            if whole < 5: empty.append(name)
            for f, n in own.most_common():
                if whole > FEW and so_far >= SHARE * whole: break
                so_far += n
                f = COPY.sub("", f)
                # (What is written in C is compiled for speed anyway: these options are for Rust.)
                if ONCE.search(f.split("<")[0]) or "::" not in f and "<" not in f: continue
                mine += 1
                share = 100 * n / whole
                if f not in best or best[f][1] < share: best[f] = (name, share)
            # (Good and Turing: as much of the time is in functions never seen as in those seen once.)
            unseen = 100 * sum(1 for n in own.values() if n == 1) / max(1, whole)
            print(f"{name}: {whole} ms in {len(own)} functions, {mine} hot, about {unseen:.0f}% not seen; " + ", ".join(f"{100 * n / max(1, whole):.0f}% {f[:46]}" for f, n in own.most_common(2)), file=sys.stderr, flush=True)
        if empty: sys.exit(f"nothing was sampled in: {', '.join(empty)}")
        text = "# Made by tools/headless/sample.py: the job a function matters most in, percent of its time there, name.\n" + "".join(f"{job}\t{share:.2f}\t{f}\n" for f, (job, share) in sorted(best.items()))
        if a.write: (HERE / "hot.txt").write_text(text, "utf-8")
        else: sys.stdout.write(text)
        print(f"{len(best)} functions", file=sys.stderr)


main()
