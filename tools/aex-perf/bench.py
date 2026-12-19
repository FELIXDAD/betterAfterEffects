#!/usr/bin/env python3
"""AE plug-in effects in After Effects and in BAE: the same comp, timed.

For each size, depth, effect (and the comp without effect) and round, renders
the comp's frames to an 8-bit TIFF sequence in each app, alternating the order
every round, from cold caches:

  ae       AE render queue, Multi-Frame Rendering on, Mercury GPU (Metal)
  aeoff    the same with Multi-Frame Rendering off
  aesw     AE, MFR on, Mercury Software Only
  aeswoff  AE, MFR off, software
  bae      `bae render` (one process per render: runners start every time)

Writes one JSON line per render (time, per-frame completion from the files'
times, the load on the machine before and after) and, in the last round, the
pixel difference of frames 0, mid and last between AE and BAE. Waits for the
machine to be quiet before each round and repeats a round that was not.

Run the whole thing inside `tools/ae/aectl lock -- …` (After Effects is
shared). See README.md.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
SELF = {"top", "After Effects", "aectl", "osascript"}


def others_cpu():
    """Summed %CPU over one second of everything but top and AE."""
    out = subprocess.run(["top", "-l", "2", "-s", "1", "-n", "25", "-o", "cpu", "-stats", "pid,cpu,command"],
                         capture_output=True, text=True).stdout
    total, busy = 0.0, []
    for line in out.split("\nPID")[-1].splitlines()[1:]:
        parts = line.split(None, 2)
        if len(parts) < 3:
            continue
        try:
            cpu = float(parts[1])
        except ValueError:
            continue
        name = parts[2].strip()
        if name in SELF:
            continue
        total += cpu
        if cpu > 50:
            busy.append("%s:%.0f" % (name, cpu))
    return round(total, 1), busy


def wait_quiet(limit, max_wait):
    t0 = time.time()
    while True:
        cpu, busy = others_cpu()
        if cpu <= limit or time.time() - t0 > max_wait:
            return cpu, busy, round(time.time() - t0, 1)
        time.sleep(15)


def completion_times(folder):
    names = sorted(f for f in os.listdir(folder) if f.endswith(".tif"))
    return [os.stat(os.path.join(folder, f)).st_mtime_ns / 1e6 for f in names]


def steady_ms(ts):
    """Per-frame time from the 5th frame on (files' completion times)."""
    if len(ts) < 10:
        return None
    ts = sorted(ts)
    return round((ts[-1] - ts[4]) / (len(ts) - 5), 2)


def mcp_script(bae, project, source, env):
    """Runs `source` with BAE's script_run in a `bae mcp` session on `project`."""
    # Its log (and its plug-in runners') is not read: a pipe nobody reads would fill and stall them.
    p = subprocess.Popen([bae, "mcp", project, "--create", "--permission", "any-layer"], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)

    def send(m):
        p.stdin.write(json.dumps(m) + "\n")
        p.stdin.flush()

    def recv(want):
        while True:
            line = p.stdout.readline()
            if not line:
                raise RuntimeError("bae mcp ended before it answered")
            try:
                m = json.loads(line)
            except ValueError:
                continue
            if m.get("id") == want:
                return m

    send({"jsonrpc": "2.0", "id": 1, "method": "initialize",
          "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "aex-perf", "version": "1"}}})
    recv(1)
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    # Into the project's own (root) layer, not an agent proposal layer: the
    # UI's edits must not be masked by a stronger agent sublayer.
    send({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
          "params": {"name": "sublayer_set_edit_target", "arguments": {"id": "root"}}})
    recv(3)
    send({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
          "params": {"name": "script_run", "arguments": {"source": source, "time_limit": 600}}})
    reply = recv(2)
    p.stdin.close()
    try:
        p.wait(60)
    except subprocess.TimeoutExpired:
        p.kill()
    if not reply.get("result", {}).get("structuredContent", {}).get("ok"):
        raise RuntimeError("BAE could not build the comp: " + json.dumps(reply)[:1500])


class Bench:
    def __init__(self, a):
        self.a = a
        self.work = os.path.realpath(a.work)
        self.env = dict(os.environ)
        if a.bae_home:
            self.env["BAE_HOME"] = a.bae_home

    def footage(self, size):
        folder = os.path.join(self.work, "footage", str(size))
        if not os.path.exists(os.path.join(folder, "frame_%04d.png" % (self.a.frames - 1))):
            w, h = (1920, 1080) if size == 1080 else (3840, 2160)
            subprocess.run([sys.executable, os.path.join(HERE, "gen_footage.py"), folder, str(w), str(h),
                            str(self.a.frames)], check=True)
        return os.path.join(folder, "frame_0000.png")

    def perf(self, size, bpc, effect, animated):
        w, h = (1920, 1080) if size == 1080 else (3840, 2160)
        return {"name": "perf", "w": w, "h": h, "bpc": bpc, "fps": 30, "frames": self.a.frames,
                "footage": self.footage(size), "match": effect["match"] if effect else "",
                "anim": effect.get("anim") if (effect and animated) else None}

    def run_ae(self, p, mfr, gpu, out):
        shutil.rmtree(out, ignore_errors=True)
        q = dict(p, out=out, mfr=mfr, gpu=gpu, build=os.path.join(HERE, "build_comp.jsx"))
        script = os.path.join(self.work, "ae_render_%d.jsx" % os.getpid())
        with open(script, "w") as f:
            f.write("var PERF = %s;\n%s" % (json.dumps(q), open(os.path.join(HERE, "ae_render.jsx")).read()))
        t0 = time.time()
        r = subprocess.run([self.a.aectl, "run", "--timeout", str(self.a.ae_timeout), script],
                           capture_output=True, text=True)
        wall = (time.time() - t0) * 1000
        try:
            j = json.loads(r.stdout.strip().splitlines()[-1])
        except (ValueError, IndexError):
            return {"ok": False, "error": (r.stdout + r.stderr)[-800:], "wall_ms": wall}
        if not j.get("ok"):
            return {"ok": False, "error": json.dumps(j)[:800], "wall_ms": wall}
        v = {}
        for kv in j["value"].strip("({})").split(", "):
            k, _, val = kv.partition(":")
            v[k.strip()] = val.strip().strip('"')
        ts = completion_times(out) if os.path.isdir(out) else []
        return {"ok": v.get("done") == "true" and len(ts) == p["frames"], "render_ms": float(v["render_ms"]),
                "gpu": v.get("gpu"), "bpc": int(v.get("bpc", 0)), "frames_written": len(ts),
                "steady_ms": steady_ms(ts), "wall_ms": round(wall, 1)}

    def build_bae(self, p, project):
        shutil.rmtree(project, ignore_errors=True)
        source = "var PERF = %s;\n%s" % (json.dumps(p), open(os.path.join(HERE, "build_comp.jsx")).read())
        mcp_script(self.a.bae, project, source, self.env)

    def run_bae(self, p, project, out):
        shutil.rmtree(out, ignore_errors=True)
        os.makedirs(out)
        t0 = time.time()
        log = open(os.path.join(self.work, "bae_render.log"), "w")
        r = subprocess.run([self.a.bae, "render", project, "--comp", "perf", "--frames", "all", "-o",
                            out + "/f_####.tif", "--format", "tiff", "--depth", str(p["bpc"]), "--json"],
                           stdout=subprocess.PIPE, stderr=log, text=True, env=self.env)
        wall = (time.time() - t0) * 1000
        try:
            j = json.loads(r.stdout)
        except ValueError:
            return {"ok": False, "error": r.stdout[-400:] + open(log.name).read()[-1200:], "wall_ms": wall}
        ts = completion_times(out)
        return {"ok": r.returncode == 0 and len(ts) == p["frames"], "render_ms": round(j["total_ms"], 1),
                "stages": {k: round(v, 1) for k, v in j.get("stages", {}).items()},
                "frame_ms": [round(f["render_ms"], 1) for f in j.get("frames", [])],
                "frames_written": len(ts), "steady_ms": steady_ms(ts), "wall_ms": round(wall, 1)}

    def diff(self, a, b):
        r = subprocess.run([sys.executable, os.path.join(HERE, "tiffdiff.py"), a, b, "4"],
                           capture_output=True, text=True)
        return (r.stdout + r.stderr).strip()[-300:]

    def main(self):
        a = self.a
        os.makedirs(self.work, exist_ok=True)
        effects = json.load(open(a.effects)) if a.effects else []
        if a.only:
            effects = [e for e in effects if e["match"] in a.only.split(",")]
        apps = a.apps.split(",")
        out = open(a.out, "a")
        for size in [int(s) for s in a.sizes.split(",")]:
            for bpc in [int(d) for d in a.depths.split(",")]:
                todo = ([(None, False)] if not a.no_baseline else [])
                todo += [(e, v == "anim") for e in effects for v in a.variants.split(",")]
                for effect, animated in todo:
                    p = self.perf(size, bpc, effect, animated)
                    name = effect["match"] if effect else "none"
                    variant = "anim" if animated else "default"
                    project = os.path.join(self.work, "proj", "%s_%d_%d_%s.bae" % (name, size, bpc, variant))
                    if "bae" in apps:
                        self.build_bae(p, project)
                    for rnd in range(a.rounds):
                        for attempt in range(3):
                            cpu0, busy0, waited = wait_quiet(a.quiet_cpu, a.max_wait)
                            load0 = os.getloadavg()
                            recs = []
                            for app in (apps if rnd % 2 == 0 else list(reversed(apps))):
                                folder = os.path.join(self.work, "out_" + app)
                                if app == "bae":
                                    r = self.run_bae(p, project, folder)
                                elif name in a.ae_no_mfr.split(",") and app in ("ae", "aesw"):
                                    r = {"ok": False, "error": "skipped: AE deadlocks with MFR on"}
                                else:
                                    r = self.run_ae(p, app in ("ae", "aesw"), "software" if app.startswith("aesw") else "metal",
                                                    folder)
                                r.update({"app": app, "effect": name, "size": size, "bpc": bpc, "variant": variant,
                                          "round": rnd, "attempt": attempt, "tag": a.tag})
                                recs.append(r)
                            cpu1, busy1 = others_cpu()
                            load1 = os.getloadavg()
                            noisy = max(cpu0, cpu1) > a.noisy_cpu
                            pixels = None
                            if rnd == a.rounds - 1 and "bae" in apps:
                                ref = next((x for x in ("ae", "aeoff") if x in apps), None)
                                if ref:
                                    last = a.frames - 1
                                    pixels = {f: self.diff(os.path.join(self.work, "out_" + ref, "f_%04d.tif" % f),
                                                           os.path.join(self.work, "out_bae", "f_%04d.tif" % f))
                                              for f in (0, last // 2, last)}
                            for r in recs:
                                r.update({"load_before": [round(x, 2) for x in load0],
                                          "load_after": [round(x, 2) for x in load1], "others_cpu": [cpu0, cpu1],
                                          "busy": busy0 + busy1, "waited_s": waited, "noisy": noisy,
                                          "pixel_diff": pixels, "t": time.time()})
                                out.write(json.dumps(r) + "\n")
                            out.flush()
                            print("%s %d %d-bit %s round %d%s: %s" % (
                                name, size, bpc, variant, rnd, " (noisy)" if noisy else "",
                                " ".join("%s=%s" % (r["app"], r.get("render_ms")) for r in recs)), flush=True)
                            if not noisy:
                                break
        for app in apps:
            shutil.rmtree(os.path.join(self.work, "out_" + app), ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bae", required=True, help="the bae executable (bae-aex-runner next to it)")
    ap.add_argument("--bae-home", help="BAE_HOME for bae (its own plug-in cache per build)")
    ap.add_argument("--aectl", default=os.path.join(REPO, "tools", "ae", "aectl"))
    ap.add_argument("--work", default="/private/tmp/aex-perf", help="footage, projects and output (real path)")
    ap.add_argument("--effects", help='JSON: [{"match": "S_Glow", "anim": {"match": "S_Glow-0050", "from": 2, "to": 3}}]')
    ap.add_argument("--only", help="only these effect matchNames (comma-separated)")
    ap.add_argument("--no-baseline", action="store_true", help="skip the comp without effect")
    ap.add_argument("--sizes", default="1080", help="1080 and/or 2160")
    ap.add_argument("--depths", default="8", help="8, 16, 32")
    ap.add_argument("--variants", default="default", help="default and/or anim (one parameter keyframed)")
    ap.add_argument("--frames", type=int, default=30)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--apps", default="ae,aeoff,bae", help="ae, aeoff, aesw, aeswoff, bae")
    ap.add_argument("--ae-no-mfr", default="", help="effects AE deadlocks on with MFR on (rendered with it off only)")
    ap.add_argument("--ae-timeout", type=int, default=2400)
    ap.add_argument("--quiet-cpu", type=float, default=160, help="others' %%CPU to wait under before a round")
    ap.add_argument("--max-wait", type=float, default=900)
    ap.add_argument("--noisy-cpu", type=float, default=300, help="others' %%CPU over which a round is repeated")
    ap.add_argument("--tag", default="")
    ap.add_argument("--out", default="aex-perf.jsonl")
    Bench(ap.parse_args()).main()


if __name__ == "__main__":
    main()
