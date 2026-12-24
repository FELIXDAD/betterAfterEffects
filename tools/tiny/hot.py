#!/usr/bin/env python3
"""Which functions the time goes to: samples a program that has its symbols (macOS `sample`)
while it does each of the jobs below. No instrumented build needed.

    hot.py <bae with symbols> <out.tsv> --scenes <scenes.bae> [--aep <file>...] [--only name...]

Output: samples in the function itself <TAB> name, summed over all jobs; per job on standard
output. A function that is in none of them is cold.
"""
import argparse, collections, json, os, pathlib, re, subprocess, sys, tempfile, time

LINE = re.compile(r"^[ +!:|]*(\d+) (.+?)  \(in ([^)]*)\)")


def parse(text, program):
    """Samples per function of `program` with none below it (its own time)."""
    own, stack = collections.Counter(), []
    lines = text.split("Call graph:", 1)[1].split("Total number in stack", 1)[0].splitlines()
    rows = []
    for line in lines:
        m = LINE.match(line)
        if m: rows.append((m.start(1), int(m[1]), m[2], m[3]))
    for i, (depth, count, name, where) in enumerate(rows):
        below = 0
        for d, c, _, _ in rows[i + 1:]:
            if d <= depth: break
            if d == depth + 2: below += c
        if where == program and count > below: own[name] += count - below
    return own


def main():
    p = argparse.ArgumentParser()
    p.add_argument("program"); p.add_argument("out"); p.add_argument("--scenes"); p.add_argument("--aep", nargs="*", default=[])
    p.add_argument("--only", nargs="*"); p.add_argument("--seconds", type=int, default=6)
    a = p.parse_args()
    program = pathlib.Path(a.program).resolve()
    total = collections.Counter()
    with tempfile.TemporaryDirectory() as tmp:
        jobs = {}
        if a.scenes:
            for comp, n in (("video-4k", 60), ("blur-shadow-4k", 48), ("shapes-text", 240), ("blend-100", 40), ("matte-blur", 240), ("nested", 240), ("scene-3d", 150)):
                jobs["render " + comp] = ["render", a.scenes, "--comp", comp, "--frames", f"0-{n - 1}", "-o", f"{tmp}/f_####.png"]
            jobs["movie"] = ["render", a.scenes, "--comp", "shapes-text", "--frames", "0-239", "-f", "h264", "-o", f"{tmp}/m.mp4"]
            jobs["exr"] = ["render", a.scenes, "--comp", "nested", "--frames", "0-60", "-o", f"{tmp}/e_####.exr"]
            jobs["window"] = ["--headless", "--smoke-test", "4000", a.scenes]
        for f in a.aep:
            jobs["open " + pathlib.Path(f).name] = ["--headless", "--smoke-test", "300", f]
        # A big project made by a script, saved, opened again, written as JSON.
        big = f"{tmp}/big.bae"
        source = """(function () { var c = app.project.items.addComp('big', 1920, 1080, 1, 10, 30), i, k, l, p;
            for (i = 0; i < 700; i++) { l = i % 3 ? c.layers.addShape() : c.layers.addText('layer ' + i);
                p = l.property('ADBE Transform Group').property('ADBE Position');
                for (k = 0; k < 6; k++) { p.setValueAtTime(k, [i, k * 10]); }
                if (i % 5 === 0) { l.property('ADBE Effect Parade').addProperty('ADBE Gaussian Blur 2'); } }
            return c.numLayers; }())"""
        ask = "".join(json.dumps({"jsonrpc": "2.0", **m}) + "\n" for m in (
            {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "hot", "version": "1"}}},
            {"method": "notifications/initialized"},
            {"id": 2, "method": "tools/call", "params": {"name": "script_run", "arguments": {"source": source}}}))
        jobs["script"] = ["mcp", "--permission", "any-layer", "--create", big]
        jobs["open big"] = ["--headless", "--smoke-test", "300", big]
        jobs["json"] = ["export-json", big, "-o", f"{tmp}/big.json"]
        for name, args in jobs.items():
            if a.only and not any(o in name for o in a.only): continue
            # Somebody measures on this machine while this file is there.
            while os.path.exists("/private/tmp/bae-locks/QUIET"): time.sleep(5)
            env = dict(os.environ, BAE_HOME=f"{tmp}/home")
            s = time.time()
            run = subprocess.Popen([str(program), *args], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, cwd=tmp, stdin=subprocess.PIPE if name == "script" else None)
            if name == "script": run.stdin.write(ask.encode()); run.stdin.close()
            out = f"{tmp}/sample.txt"
            subprocess.run(["sample", str(run.pid), str(a.seconds), "1", "-mayDie", "-file", out], capture_output=True)
            if run.poll() is None: run.kill()
            run.wait()
            for f in pathlib.Path(tmp).glob("?_*.*"): f.unlink()
            if not os.path.exists(out): print(f"{name}: not sampled"); continue
            own = parse(open(out, errors="replace").read(), program.name)
            os.unlink(out)
            total.update(own)
            print(f"{name}: {time.time() - s:.1f} s, {sum(own.values())} samples in {len(own)} functions: " + "; ".join(f"{c} {n[:60]}" for n, c in own.most_common(4)), flush=True)
    with open(a.out, "w") as f:
        for n, c in total.most_common(): f.write(f"{c}\t{n}\n")
    print(f"{sum(total.values())} samples, {len(total)} functions")


main()
