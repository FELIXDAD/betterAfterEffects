#!/usr/bin/env python3
"""Which functions the time goes to in what agents do (macOS `sample`), of a released program
and the list of its symbols: nothing has to be built for it.

    sample.py <bae-cli> <symbols.tsv.gz of it> [--share 0.97] [--json out.json] > functions.txt

For each job the functions that together have that share of its time; readable names, for
tools/tiny/hot.txt. symbols.tsv.gz is `symdump`'s list (the builds on GitHub keep it)."""
import argparse, bisect, collections, gzip, json, re, subprocess, sys, tempfile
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


def main():
    a = argparse.ArgumentParser()
    a.add_argument("program", type=Path); a.add_argument("symbols", type=Path)
    a.add_argument("--share", type=float, default=0.97); a.add_argument("--json", type=Path)
    a = a.parse_args()
    program, symbols = str(a.program.resolve()), Symbols(a.symbols)
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve(); home = root / "home"; home.mkdir()
        subprocess.run(["cc", "-O1", "-o", root / "susp", HERE / "susp.c"], check=True)
        scene, big, stills = root / "scene.bae", root / "big.bae", root / "stills.bae"
        speed.script(program, home, scene, speed.SCENE)
        speed.script(program, home, big, speed.BIG.replace("c < 40", "c < 120"))
        for kind in ("exr", "png", "tiff", "jpeg"):
            (root / kind).mkdir()
            speed.whole(program, home, "render", scene, "-c", "Main", "--frames", "0-79", "-f", kind, "-o", root / kind / f"s_####.{kind}")
        speed.script(program, home, stills, speed.FOOTAGE.replace("FILES", json.dumps([str(root / k / f"s_0000.{k}") for k in ("exr", "png", "tiff", "jpeg")])))
        fixtures = []
        for name in ("real_size", "lumetri", "puppet", "text_settings", "long_lists"):
            packed = HERE.parents[1] / f"crates/bae-interop-ae/tests/aep/{name}.aep.gz"
            (root / f"{name}.aep").write_bytes(gzip.decompress(packed.read_bytes())); fixtures.append(root / f"{name}.aep")
        call = lambda id, source: {"id": id, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": source}}}
        tool = lambda id, name, arguments: {"id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
        steps = [tool(1, "comp_create", {"name": "Main", "width": 1920, "height": 1080, "fps": 25})]
        for i in range(2, 9000):
            steps.append(tool(i, "attr_set", {"path": f"/comps/Main/layers/L{i - 1}", "attr": "transform:position", "value": {"type": "vec3", "value": [i, 2, 0]}}) if i % 2
                         else tool(i, "layer_create", {"comp": "/comps/Main", "kind": "solid", "name": f"L{i}"}))
        save = 'app.open(new File("%s")); app.project.item(1).name = "x"; app.project.save(new File("%s")); app.project.numItems'
        jobs = {  # name: (arguments, input, how often)
            "json": (["export-json", big, "--compact", "-o", root / "o.json"], b"", 4),
            "open": (["render", big, "-c", "Comp 0", "--frame", "10", "-o", root / "b.png"], b"", 6),
            "stills": (["render", stills, "-c", "Film", "--frames", "0-79", "-f", "h264", "-o", root / "s.mp4"], b"", 4),
            "write stills": (["render", scene, "-c", "Main", "--frames", "0-79", "-f", "exr", "-o", root / "w_####.exr"], b"", 2),
            "write png": (["render", scene, "-c", "Main", "--frames", "0-79", "-o", root / "w_####.png"], b"", 2),
            "script": (["mcp", "--permission", "any-layer"], speed.requests(call(1, speed.LOOP.replace("150000", "900000").replace("i < 60", "i < 600"))), 2),
            "commands": (["mcp", "--permission", "any-layer"], speed.requests(*steps), 2),
            "save .aep": (["mcp", "--permission", "any-layer", "--no-autosave"], speed.requests(*(call(i, save % (f, root / f"saved{i}.aep")) for i, f in enumerate(fixtures * 3, 1))), 2),
            "start": (["mcp"], speed.requests(), 14),
            "tools": (["mcp"], speed.requests({"id": 5, "method": "tools/list"}), 8),
        }
        for f in fixtures: jobs[f"read {f.stem}"] = (["export-json", f, "--compact", "-o", root / "o.json"], b"", 4)
        total, hot, report = collections.Counter(), {}, {}
        for name, (arguments, data, times) in jobs.items():
            own = collections.Counter()
            for _ in range(times):
                given = root / "input"; given.write_bytes(data)
                out = root / "sample.txt"
                subprocess.run([root / "susp", out, "6", program, "--safe-mode", *map(str, arguments)], env=speed.environment(home), stdin=open(given), cwd=root)
                if out.exists(): own.update(own_time(out.read_text(errors="replace"), a.program.name, symbols)); out.unlink()
            all_, so_far, mine = sum(own.values()), 0, []
            for f, n in own.most_common():
                if so_far >= a.share * all_ or n < 2: break
                so_far += n; mine.append(f)
            total.update(own); report[name] = own.most_common(400)
            for f in mine: hot.setdefault(f, []).append(name)
            print(f"{name}: {all_} ms in {len(own)} functions, {len(mine)} of them are hot; {', '.join(f'{100 * n / max(1, all_):.0f}% {f[:50]}' for f, n in own.most_common(3))}", file=sys.stderr, flush=True)
        if a.json: a.json.write_text(json.dumps(report))
        for f in sorted(hot): print(f)
        print(f"{len(hot)} functions", file=sys.stderr)


main()
