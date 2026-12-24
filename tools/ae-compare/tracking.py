#!/usr/bin/env python3
"""How long the tracking effects take, Warp Stabilizer and 3D Camera Tracker, in After Effects and in BAE (macOS).

    tracking.py --bae 0.2.3=/path/to/bae       in BAE's window, as its user sees it
    tracking.py --ae                           in After Effects, driven by ../ae/aectl

The clip is that of score_depth.js: 100 frames, 1920x1080, a camera that shakes past pictures at many depths. Counted are the
seconds from adding the effect until its result is there. What is printed goes into tracking.json by hand.

Roto Brush is not among them: no script can paint its first stroke in After Effects."""
import argparse, json, os, pathlib, shutil, subprocess, time

HERE = pathlib.Path(__file__).resolve().parent
WORK = pathlib.Path("/private/tmp/bae-compare")  # Where run.py has its still.png.
TRACKING = {"stabilizer": "ADBE SubspaceStabilizer", "camera": "ADBE 3D Tracker"}
# In After Effects: puts one of them on the clip and looks every 50 ms whether its labels show a result.
TRACK = """(function () {
    var g = $.global, m, c, l; app.newProject(); g.said = {}; g.left = LIST;
    m = app.project.importFile(new ImportOptions(new File(FOLDER + '/depth.mov')));
    g.next = function () {
        if (!g.left.length) { g.over = true; return; }
        app.purge(PurgeTarget.ALL_CACHES); c = app.project.items.addComp(g.left[0][0], 1920, 1080, 1, 100 / 30, 30); l = c.layers.add(m); c.openInViewer(); l.selected = true;
        app.scheduleTask('$.global.start()', 3000, false);
    };
    g.start = function () { g.since = new Date().getTime(); g.fx = l.property('ADBE Effect Parade').addProperty(g.left[0][1]); app.scheduleTask('$.global.look()', 50, false); };
    g.look = function () {
        var done;
        try { done = g.left[0][0] === 'camera' ? /[0-9]/.test(g.fx.property('ADBE 3D Tracker-0311').name) : /[0-9]/.test(g.fx.property('ADBE SubspaceStabilizer-0017').name); } catch (error) { g.over = error.message; return; }
        g.label = g.fx.property(1).name + ' ' + g.fx.property(2).name;
        if (done) { (g.said[g.left[0][0]] = g.said[g.left[0][0]] || []).push((new Date().getTime() - g.since) / 1000); g.left.shift(); g.next(); } else { app.scheduleTask('$.global.look()', 50, false); }
    };
    g.next(); return 'started';
}());
"""


class Agent:
    """A BAE through its agent interface; `attach`: the window that is open."""

    def __init__(self, program, home, *mode):
        self.p = subprocess.Popen([program, "mcp", *mode], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=dict(os.environ, BAE_HOME=str(home)))
        self.n = 0
        self.ask("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "score", "version": "1"}})
        self.tell({"method": "notifications/initialized", "params": {}})

    def tell(self, what):
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", **what}) + "\n")
        self.p.stdin.flush()

    def ask(self, method, params):
        self.n += 1
        self.tell({"id": self.n, "method": method, "params": params})
        for line in self.p.stdout:
            said = json.loads(line)
            if said.get("id") == self.n:
                return said["result"]
        raise ConnectionError

    def tool(self, name, **arguments):
        return "".join(c.get("text", "") for c in self.ask("tools/call", {"name": name, "arguments": arguments})["content"])

    def script(self, source):
        return json.loads(self.tool("script_run", source=source))

    def close(self):
        self.p.stdin.close()
        self.p.wait(60)


def clip(program):
    """depth.mov, once."""
    if (WORK / "depth.mov").exists():
        return
    project = WORK / f"depth-{int(time.time())}.bae"
    b = Agent(program, WORK / "home-clip", "--permission", "any-layer", "--create", str(project))
    b.script(f"var FOLDER = {json.dumps(str(WORK))};\n" + (HERE / "score_depth.js").read_text())
    b.close()
    subprocess.run([program, "render", str(project), "--comp", "depth", "--frames", "all", "-f", "prores422", "-o", str(WORK / "depth.mov")],
                   check=True, stdout=subprocess.DEVNULL, env=dict(os.environ, BAE_HOME=str(WORK / "home-clip")))


def track_ae(rounds, aectl, clean):
    ask = lambda source: json.loads(subprocess.run([aectl, "eval", source, "--timeout", "60"], capture_output=True, text=True).stdout)["value"]
    (WORK / "track-ae.jsx").write_text(f"var FOLDER = {json.dumps(str(WORK))}, LIST = {json.dumps([t for t in TRACKING.items() for _ in range(rounds)])};\n" + TRACK)
    if clean:
        subprocess.run([clean], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([aectl, "start"], check=True, capture_output=True)
    try:
        subprocess.run([aectl, "run", str(WORK / "track-ae.jsx"), "--timeout", "60"], check=True, capture_output=True)
        for _ in range(60):
            time.sleep(5)
            over = ask("$.global.over + ' | ' + $.global.label")
            if not over.startswith("undefined"):
                break
        assert over.startswith("true"), over
        said = json.loads(ask("JSON.stringify($.global.said)"))
        ask("app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); 1")
    finally:
        subprocess.run([aectl, "stop"], capture_output=True)
    print("After Effects", said, flush=True)
    return said


def track_bae(program, name, rounds, front):
    """In BAE's window, as its user sees it: from adding the effect until the document holds the result."""
    out, home = {}, WORK / f"home-{name}"
    for test, match in TRACKING.items():
        project = WORK / f"track-{name}-{test}-{int(time.time())}.bae"
        for old in home.glob("*"):  # (But for what it knows of plug-ins and shaders.)
            if old.name != "cache":
                shutil.rmtree(old) if old.is_dir() else old.unlink()
        b = Agent(program, home, "--permission", "any-layer", "--create", str(project))
        b.script(f"var m = app.project.importFile(new ImportOptions(new File({json.dumps(str(WORK / 'depth.mov'))}))), i; for (i = 1; i <= {rounds}; i += 1) {{ app.project.items.addComp('t' + i, 1920, 1080, 1, 100 / 30, 30).layers.add(m); }}")
        b.close()
        app = subprocess.Popen([program, str(project)], env=dict(os.environ, BAE_HOME=str(home)), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(60):
                time.sleep(1)
                try:
                    b = Agent(program, home, "--attach")
                    break
                except (ConnectionError, BrokenPipeError):
                    pass
            comp = "var i, c; for (i = 1; i <= app.project.numItems; i += 1) { if (app.project.item(i).name === 't%d') { c = app.project.item(i); } } "
            for k in range(1, rounds + 1):
                b.script(comp % k + "c.openInViewer(); c.layer(1).selected = true; 1")
                time.sleep(3)
                if k == 1:  # The camera tracker begins when its controls are to be seen: their panel has to be in front.
                    subprocess.run([*front.split(), str(app.pid)], check=True) if front else time.sleep(10)
                    time.sleep(1)
                began = time.time()
                changed = b.script(comp % k + f"c.layer(1).property('ADBE Effect Parade').addProperty('{match}'); 1")["changed"]
                effect = min((p for p in changed if "/effects/" in p), key=len)
                while len(b.tool("prim_get", path=effect)) < 20000:
                    assert time.time() - began < 120, "no result"
                    time.sleep(0.01)
                out.setdefault(test, []).append(round(time.time() - began, 3))
        finally:
            app.terminate()
            app.wait(20)
    print(name, out, flush=True)
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--bae", action="append", default=[], metavar="NAME=PROGRAM")
    p.add_argument("--ae", action="store_true")
    p.add_argument("--rounds", type=int, default=1)
    p.add_argument("--aectl", default=str(HERE.parent / "ae" / "aectl"))
    p.add_argument("--clean", help="a program that empties After Effects' disk cache")
    p.add_argument("--front", help="a program that brings the Effect Controls panel of the BAE with this process number to the front; without one there are ten seconds to click it")
    a = p.parse_args()
    for name, program in (b.split("=", 1) for b in a.bae):
        program = str(pathlib.Path(program).resolve())
        clip(program)
        track_bae(program, name, a.rounds, a.front)
    if a.ae:
        track_ae(a.rounds, a.aectl, a.clean)


if __name__ == "__main__":
    main()
