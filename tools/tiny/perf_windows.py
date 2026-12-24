"""Alternating Windows CI samples of open, compositor preview and export."""
import base64
from collections import defaultdict
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

import psutil

from compare import check_png, digest, indexed, mcp, run

COUNT = 8
SCENE = """
(function () {
    var comp = app.project.items.addComp("Grid", 640, 360, 1, 2, 24);
    var seed = 77;
    function random() {
        seed = (seed * 16807) % 2147483647;
        return seed / 2147483647;
    }
    for (var i = 0; i < 128; ++i) {
        var x = (i % 16) * 40 + 20;
        var y = Math.floor(i / 16) * 45 + 22;
        var tile = comp.layers.addSolid([random(), random(), random()], "Tile" + i, 36, 36, 1, 2);
        var pos = tile.property("ADBE Transform Group").property("ADBE Position");
        pos.setValueAtTime(0, [x, y]);
        pos.setValueAtTime(1, [x + random() * 24, y + random() * 24]);
    }
    return comp.numLayers;
}());
"""


def requests(calls):
    messages = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25",
         "capabilities": {}, "clientInfo": {"name": "tiny", "version": "1"}}},
        {"method": "notifications/initialized"},
    ]
    for i, (name, args) in enumerate(calls, start=2):
        messages.append({"id": i, "method": "tools/call",
                         "params": {"name": name, "arguments": args}})
    return b"".join((json.dumps({"jsonrpc": "2.0", **m}) + "\n").encode() for m in messages)


def answers(data, count):
    replies = indexed([json.loads(line) for line in data.splitlines()], "id")
    if set(replies) != set(range(1, count + 2)) or "result" not in replies[1]:
        raise ValueError("incomplete MCP session")
    for i in range(2, count + 2):
        reply = replies[i]["result"]
        if reply.get("isError"):
            raise ValueError(f"MCP tool call {i} failed")
        yield reply["content"]


def image_set(raw, comp):
    images = []
    for i, (image, text) in enumerate(answers(raw, COUNT)):
        meta = json.loads(text["text"])
        if meta.get("placeholder") or meta["frame"] != i or meta["comp"] != comp:
            raise ValueError("invalid preview")
        data = base64.b64decode(image["data"], validate=True)
        check_png(data)
        images.append(data)
    return images


def measure(exe, home, args, request):
    # Regular files avoid blocked pipes when the MCP response includes several PNGs.
    with tempfile.TemporaryFile() as source, tempfile.TemporaryFile() as sink:
        source.write(request)
        source.seek(0)
        env = dict(os.environ, BAE_HOME=str(home))
        start = time.perf_counter_ns()
        with subprocess.Popen([exe, "--safe-mode", *args], stdin=source, stdout=sink,
                              stderr=subprocess.DEVNULL, env=env, cwd=home) as child:
            proc = psutil.Process(child.pid)
            peak = 0
            try:
                while child.poll() is None:
                    try:
                        peak = max(peak, proc.memory_info().peak_wset)
                    except psutil.NoSuchProcess:
                        break
                    if time.perf_counter_ns() - start > 300_000_000_000:
                        raise TimeoutError("sample exceeded five minutes")
                    time.sleep(.005)
                status = child.wait(1)
            finally:
                if child.poll() is None:
                    child.kill()
            elapsed = (time.perf_counter_ns() - start) / 1e6
        if status or not peak:
            raise RuntimeError(f"{args[0]} failed, status {status}, peak {peak}")
        sink.seek(0)
        return elapsed, peak, sink.read()


def compare(root, base, trial):
    project = root / "grid.bae"
    home = root / "generator"
    home.mkdir()
    _, count = mcp(base, home, SCENE, project)
    if count != 128 or not project.is_file():
        raise ValueError("grid fixture missing")
    identity = digest(project)
    print("grid project", count, "layers", project.stat().st_size, "bytes")
    session = ["mcp", "--permission", "any-layer", "--no-autosave", project]
    raw = run(base, home, *session, data=requests([("prim_find", {"prim_type": "Comp"})]))
    info, = answers(raw, 1)
    match, = json.loads(info[0]["text"])["matches"]
    comp = match["path"]
    preview = requests([("render_frame", {"comp": comp, "frame": i, "scale": 0.5})
                        for i in range(COUNT)])
    failures = []
    for name in ["open", "preview", "export"]:
        samples = defaultdict(list)
        reference = None
        for i in range(3):
            for label, exe in [("base", base), ("trial", trial)]:
                home = root / f"{name}-{label}-{i}"
                home.mkdir()
                command, request = {
                    "open": (["--headless", project], b""),
                    "preview": (session, preview),
                    "export": (["render", project, "--comp", comp, "--frames", f"0-{COUNT-1}",
                                "-f", "png", "-o", home / "img_####.png"], b""),
                }[name]
                ms, peak, raw = measure(exe, home, command, request)
                print(f"{name} {label} {i} {ms:.2f} ms {peak} B", flush=True)
                samples[label].append((ms, peak))
                if identity != digest(project):
                    raise ValueError("input changed")
                if name == "open":
                    continue
                if name == "preview":
                    frames = image_set(raw, comp)
                else:
                    frames = [p.read_bytes() for p in sorted(home.glob("img_*.png"))]
                    for data in frames:
                        check_png(data)
                if len(frames) != COUNT or len(set(frames)) != COUNT:
                    raise ValueError(f"missing or duplicate {name} frames")
                if reference is None:
                    reference = frames
                elif frames != reference:
                    raise ValueError(f"{name} bytes differ")
        for j, unit in enumerate(("ms", "peak RSS B")):
            a, b = [statistics.median(p[j] for p in samples[k]) for k in ("base", "trial")]
            print(f"{name} {unit} {a:.2f} -> {b:.2f} ({b/a-1:+.2%})")
            if b > a * 1.02:
                failures.append(f"{name} {unit}")
    if failures:
        raise SystemExit("Over 2%: " + ", ".join(failures))


if __name__ == "__main__":
    if os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Requires an isolated Windows CI machine")
    with tempfile.TemporaryDirectory() as folder:
        compare(Path(folder), *(Path(p).resolve(strict=True) for p in sys.argv[1:]))
