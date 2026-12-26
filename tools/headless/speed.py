#!/usr/bin/env python3
"""How fast BAE programs do what agents ask, one after the other on this computer.

    speed.py <the program to be as fast as> <other>... [--runs 3] [--only <name>...]

Each job runs the programs in turn, `--runs` times, one process at a time. The best run of each
is compared with the best of the first program, which runs twice in every turn: slower by more
than 3%, and by more than the first program is against itself, is a failure, and the script
ends with 1. The median, in brackets, swings with what else the computer does. Memory is the
most a process had."""
import argparse, gzip, json, os, statistics, subprocess, sys, tempfile, time
from pathlib import Path

SCENE = """(function () {
    var c = app.project.items.addComp("Main", 1920, 1080, 1, 10, 25);
    var back = c.layers.addSolid([0.1, 0.2, 0.4], "Back", 1920, 1080, 1, 10), p = back.property("ADBE Effect Parade");
    p.addProperty("ADBE Fractal Noise");
    p.addProperty("ADBE Gaussian Blur 2").property(1).setValue(12);
    var s = c.layers.addShape(), g = s.property("ADBE Root Vectors Group");
    g.addProperty("ADBE Vector Shape - Star"); g.addProperty("ADBE Vector Graphic - Fill");
    g.addProperty("ADBE Vector Filter - Repeater").property(1).setValue(9);
    s.property("ADBE Transform Group").property("ADBE Rotate Z").expression = "time * 90";
    for (var i = 0; i < 12; i++) {
        var t = c.layers.addText("Line " + i + " 中文字幕测试"), pos = t.property("ADBE Transform Group").property("ADBE Position");
        pos.setValueAtTime(0, [100, 80 + i * 80]); pos.setValueAtTime(4, [900, 80 + i * 80]);
        t.property("ADBE Transform Group").property("ADBE Opacity").expression = 'wiggle(2, 30); 60 + 40 * Math.sin(time * ' + (i + 1) + ')';
        if (i % 3 == 0) t.property("ADBE Effect Parade").addProperty("ADBE Glo2");
        if (i % 3 == 1) t.property("ADBE Effect Parade").addProperty("ADBE Drop Shadow");
        t.threeDLayer = i % 4 == 0; t.motionBlur = i % 2 == 0;
    }
    c.motionBlur = true;
    return c.numLayers;
}())"""
FOOTAGE = """(function () {
    var c = app.project.items.addComp("Film", 1920, 1080, 1, 10, 25), n = 0;
    for (var f = 0; f < FILES.length; f++) {
        var o = new ImportOptions(new File(FILES[f])); o.sequence = /####|0000/.test(FILES[f]);
        var i = app.project.importFile(o), l = c.layers.add(i);
        l.property("ADBE Transform Group").property("ADBE Scale").setValue([50, 50, 100]);
        l.property("ADBE Transform Group").property("ADBE Position").setValue([480 + 960 * (f % 2), 270 + 540 * (f >> 1)]); n++;
    }
    return n;
}())"""


BIG = """(function () {
    var n = 0;
    for (var c = 0; c < 40; c++) {
        var comp = app.project.items.addComp("Comp " + c, 1920, 1080, 1, 10, 25);
        for (var i = 0; i < 60; i++) {
            var l = comp.layers.addText("Layer " + i), t = l.property("ADBE Transform Group"), p = t.property("ADBE Position"), o = t.property("ADBE Opacity");
            for (var k = 0; k < 12; k++) { p.setValueAtTime(k / 2, [k * 90, i * 15]); o.setValueAtTime(k / 2, 10 * (k % 10)); }
            n++;
        }
    }
    return n;
}())"""


LOOP = """(function () {
    var c = app.project.items.addComp("S", 640, 360, 1, 4, 25), s = 0, a = [];
    for (var i = 0; i < 150000; i++) { a.push((i * 7919) % 10007); s += Math.sqrt(a[i]); if (i % 3 == 0) s -= String(a[i]).length; }
    a.sort(function (x, y) { return x - y; });
    for (var i = 0; i < 60; i++) { var l = c.layers.addNull(); l.name = "N" + i; l.property("ADBE Transform Group").property("ADBE Position").setValue([i, i]); s += l.property("ADBE Transform Group").property("ADBE Position").value[0]; }
    return [Math.round(s), a[777], c.numLayers].join();
}())"""


MAY_DIFFER = 3.0  # percent


def environment(home): return dict(os.environ, BAE_HOME=str(home), NO_COLOR="1", BAE_LANG="en")


def requests(*calls):
    first = [{"id": 0, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "speed", "version": "1"}}},
             {"method": "notifications/initialized"}]
    return "".join(json.dumps({"jsonrpc": "2.0", **m}) + "\n" for m in first + list(calls)).encode()


def script(program, home, project, source):
    call = {"id": 1, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": source}}}
    p = subprocess.run(["bae", "--safe-mode", "mcp", "--permission", "any-layer", "--create", str(project)], executable=program, env=environment(home), input=requests(call), capture_output=True, timeout=120)
    answer = [json.loads(l) for l in p.stdout.splitlines()][-1]
    said = answer.get("result", {}).get("structuredContent", {}).get("output", answer)
    if "error" in said or not project.exists(): sys.exit(f"{project.name} was not made: {said.get('error', said)} {p.stderr[-300:]}")


def answers(program, home, call=None):
    """Milliseconds from the start to the first answer (or the one of `call`), then it ends."""
    began = time.perf_counter()
    p = subprocess.Popen(["bae", "--safe-mode", "mcp"], executable=program, env=environment(home), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    p.stdin.write(requests(*([call] if call else []))); p.stdin.flush()
    while True:
        line = p.stdout.readline()
        if not line: sys.exit("no answer")
        if json.loads(line).get("id") == (call["id"] if call else 0): break
    took = (time.perf_counter() - began) * 1e3
    p.stdin.close(); p.wait()
    return took


def commands(program, home, count):
    """Milliseconds for `count` calls in a row in one session, each after the answer to the last."""
    p = subprocess.Popen(["bae", "--safe-mode", "mcp", "--permission", "any-layer"], executable=program, env=environment(home), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    def ask(id, name, arguments):
        p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}) + "\n").encode()); p.stdin.flush()
        while True:
            answer = json.loads(p.stdout.readline())
            if answer.get("id") == id: break
        if answer["result"].get("isError"): sys.exit(f"{name}: {answer}")
        return answer
    p.stdin.write(requests()); p.stdin.flush(); p.stdout.readline()
    began = time.perf_counter()
    ask(1, "comp_create", {"name": "Main", "width": 1920, "height": 1080, "fps": 25})
    for i in range(2, count + 1):
        if i % 2: ask(i, "attr_set", {"path": "/comps/Main/layers/L" + str(i - 1), "attr": "transform:position", "value": {"type": "vec3", "value": [i, 2 * i, 0]}})
        else: ask(i, "layer_create", {"comp": "/comps/Main", "kind": "solid", "name": f"L{i}"})
    took = (time.perf_counter() - began) * 1e3
    p.stdin.close(); p.wait()
    return took


def loop(program, home):
    began = time.perf_counter()
    call = {"id": 1, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": LOOP}}}
    p = subprocess.run(["bae", "--safe-mode", "mcp", "--permission", "any-layer"], executable=program, env=environment(home), input=requests(call), capture_output=True, timeout=120)
    if b'"error' in p.stdout or b"isError\":true" in p.stdout: sys.exit(p.stdout[-400:])
    return (time.perf_counter() - began) * 1e3


def whole(program, home, *args):
    """Milliseconds of a whole process, and its memory."""
    began = time.perf_counter()
    p = subprocess.Popen(["bae", "--safe-mode", *map(str, args)], executable=program, env=environment(home), stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    said = p.stdout.read()
    _, status, use = os.wait4(p.pid, 0)
    p.returncode = status
    if status: sys.exit(f"{args} ended with {status}")
    return (time.perf_counter() - began) * 1e3, use.ru_maxrss / 1e6, said


def main():
    a = argparse.ArgumentParser()
    a.add_argument("programs", nargs="+", type=Path)
    a.add_argument("--runs", type=int, default=3)
    a.add_argument("--only", nargs="*")
    a.add_argument("--json", type=Path)
    a = a.parse_args()
    # (The first one again: how much one program differs from itself just now.)
    a.programs.insert(1, a.programs[0])
    programs = [str(p.resolve()) for p in a.programs]
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        homes = [root / f"home{i}" for i in range(len(programs))]
        for h in homes: h.mkdir()
        scene, film = root / "scene.bae", root / "film.bae"
        script(programs[0], homes[0], scene, SCENE)
        movies = {"h264": root / "a.mp4", "hevc": root / "b.mp4", "prores422": root / "c.mov"}
        for format, to in movies.items(): whole(programs[0], homes[0], "render", scene, "-c", "Main", "--frames", "0-249", "-f", format, "-o", to)
        script(programs[0], homes[0], film, FOOTAGE.replace("FILES", json.dumps([str(m) for m in movies.values()])))
        stills = root / "stills.bae"
        for kind in ("exr", "png"):
            (root / kind).mkdir()
            whole(programs[0], homes[0], "render", scene, "-c", "Main", "--frames", "0-99", "-f", kind, "-o", root / kind / f"s_####.{kind}")
        script(programs[0], homes[0], stills, FOOTAGE.replace("FILES", json.dumps([str(root / k / f"s_0000.{k}") for k in ("exr", "png")])))
        aep = gzip.decompress((Path(__file__).resolve().parents[2] / "crates/bae-interop-ae/tests/aep/real_size.aep.gz").read_bytes())
        (root / "real.aep").write_bytes(aep)
        big = root / "big.bae"
        script(programs[0], homes[0], big, BIG)
        print(f"(the large project: 2400 layers, 57600 keyframes, {big.stat().st_size / 1e6:.1f} MB)\n")
        out = lambda i, name: root / f"out{i}{name}"
        jobs = {
            "start to the first MCP answer": lambda i: (answers(programs[i], homes[i]), 0),
            "start to the list of tools": lambda i: (answers(programs[i], homes[i], {"id": 5, "method": "tools/list"}), 0),
            "open a large project, print it as JSON": lambda i: whole(programs[i], homes[i], "export-json", big, "--compact")[:2],
            "open it and render its first frame": lambda i: whole(programs[i], homes[i], "render", big, "-c", "Comp 0", "--frame", "10", "-o", out(i, "b.png"))[:2],
            "100 commands (of 1000 in one session)": lambda i: (commands(programs[i], homes[i], 1000) / 10, 0),
            "one 1080p frame, whole process": lambda i: whole(programs[i], homes[i], "render", scene, "-c", "Main", "--frame", "30", "-o", out(i, ".png"))[:2],
            "250 frames to PNG": lambda i: whole(programs[i], homes[i], "render", scene, "-c", "Main", "--frames", "0-249", "-o", out(i, "_####.png"))[:2],
            "250 frames to H.264": lambda i: whole(programs[i], homes[i], "render", scene, "-c", "Main", "--frames", "0-249", "-f", "h264", "-o", out(i, ".mp4"))[:2],
            "250 frames to ProRes": lambda i: whole(programs[i], homes[i], "render", scene, "-c", "Main", "--frames", "0-249", "-f", "prores422", "-o", out(i, ".mov"))[:2],
            "100 frames of an EXR and a PNG sequence": lambda i: whole(programs[i], homes[i], "render", stills, "-c", "Film", "--frames", "0-99", "-f", "h264", "-o", out(i, "s.mp4"))[:2],
            "a script: loops, sorting, 60 layers": lambda i: (loop(programs[i], homes[i]), 0),
            "read a large .aep, print it as JSON": lambda i: whole(programs[i], homes[i], "export-json", root / "real.aep", "--compact")[:2],
            "250 frames of three movies to PNG": lambda i: whole(programs[i], homes[i], "render", film, "-c", "Film", "--frames", "0-249", "--compression", "fastest", "-o", out(i, "_####.png"))[:2],
        }
        print("Best of the runs in ms (the median), memory.\n\n| | " + " | ".join(("the same again" if i == 1 else f"{p.parent.name}/{p.name}") + ("" if i == 0 else " | against the first") for i, p in enumerate(a.programs)) + " |")
        print("|---" * (2 * len(programs)) + "|")
        slower = []
        kept = {}
        for name, job in jobs.items():
            if a.only and not any(o in name for o in a.only): continue
            times = [[] for _ in programs]
            for i in range(len(programs)): job(i)  # (Once first: files in the system's cache.)
            for old in root.glob("out*"): old.unlink()
            for run in range(a.runs):
                order = range(len(programs)) if run % 2 == 0 else reversed(range(len(programs)))
                for i in order: times[i].append(job(i))
            row, base = [], None
            for i, t in enumerate(times):
                ms = [x for x, _ in t]; best, middle, memory = min(ms), statistics.median(ms), max(m for _, m in t)
                cell = f"{best:.3g} ({middle:.3g})" if best < 100 else f"{best:.0f} ({middle:.0f})"
                if memory: cell += f", {memory:.0f} MB"
                if base is None: base = best; row.append(cell); continue
                more = 100 * best / base - 100
                if i == 1: swing = abs(more); row += [cell, f"{more:+.1f}%"]; continue
                if more > max(MAY_DIFFER, swing): slower.append(f"{a.programs[i].parent.name}: {name}, {more:+.0f}%")
                row += [cell, f"{more:+.1f}%" + (" **slower**" if more > max(MAY_DIFFER, swing) else "")]
            print(f"| {name} | " + " | ".join(row) + " |", flush=True)
            kept[name] = times
        if a.json: a.json.write_text(json.dumps(kept))
        print("\nSlower: " + "; ".join(slower) if slower else "\nNothing is slower.")
        return bool(slower)


if __name__ == "__main__":
    sys.exit(main())
