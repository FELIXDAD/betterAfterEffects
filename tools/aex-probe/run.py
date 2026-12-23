#!/usr/bin/env python3
"""Runs the probe in BAE and in After Effects and compares what they answered.

    python3 tools/aex-probe/run.py bae     # builds, then BAE's answers (macOS and Windows)
    python3 tools/aex-probe/run.py ae      # AE's (macOS, through tools/ae/aectl)
    python3 tools/aex-probe/run.py diff [name ...]

`bae` and `ae` ask only the groups named after them, if any: `ae callbacks events`.

Answers and pictures go to target/aex-probe/. `ae` puts one plug-in into AE's
MediaCore folder, restarts the AE that aectl started, and takes it out again.
On Windows the plug-in is an `.aex` (its PiPLs come from build.rs) and cargo
builds; BAE_PROBE_BUILT=1 uses what is built already.
"""
import collections
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import threading

here = pathlib.Path(__file__).resolve().parent
root = here.parent.parent
work = root / "target" / "aex-probe"
WINDOWS = os.name == "nt"
CARGO = os.environ.get("BAE_CARGO", "cargo" if WINDOWS else str(pathlib.Path.home() / "orca/bae-leader/tools/bcargo"))
MEDIACORE = pathlib.Path.home() / "Library/Application Support/Adobe/Common/Plug-ins/7.0/MediaCore"
DEPTHS = (8, 16, 32)


def flags():
    text = (here / "src" / "flags.rs").read_text()
    return {k: [int(x.replace("_", ""), 16) for x in v.split(",")] for k, v in re.findall(r"const (\w+): \[u32; 2\] = \[([^\]]+)\]", text)}


def pascal(s):
    return bytes([len(s)]) + s.encode()


def pipl(name, entry, declared):
    props = [
        (b"kind", b"eFKT"), (b"name", pascal(name)), (b"catg", pascal("BAE")),
        (b"ma64", pascal(entry)), (b"mi64", pascal(entry)), (b"8664", pascal(entry)),
        (b"ePVR", struct.pack(">HH", 2, 0)), (b"eSVR", struct.pack(">HH", 13, 28)),
        (b"eVER", struct.pack(">I", 1 << 19)), (b"eINF", b"\0\0"),
        (b"eGLO", struct.pack(">I", declared[0])), (b"eGL2", struct.pack(">I", declared[1])),
        (b"eMNA", pascal(name)), (b"aeFL", b"\0" * 4),
    ]
    out = struct.pack(">II", 0, len(props))
    for key, value in props:
        out += b"8BIM" + key + struct.pack(">II", 0, len(value)) + value + b"\0" * (-len(value) % 4)
    return out


def resources(pipls):
    """A resource file with a PiPL for each effect."""
    data = b"".join(struct.pack(">I", len(p)) + p for p in pipls)
    refs, at = b"", 0
    for i, p in enumerate(pipls):
        refs += struct.pack(">HHII", 16000 + i, 0xFFFF, at, 0)
        at += 4 + len(p)
    types = struct.pack(">H", 0) + b"PiPL" + struct.pack(">HH", len(pipls) - 1, 10) + refs
    names = 28 + len(types)
    table = bytes(24) + struct.pack(">HH", 28, names) + types
    head = struct.pack(">IIII", 256, 256 + len(data), len(data), len(table))
    return head + bytes(240) + data + table


def exe(name):
    return root / "target" / "debug" / (name + (".exe" if WINDOWS else ""))


def build(crates=("bae", "bae-aex-runner", "bae-aex-probe")):
    if not os.environ.get("BAE_PROBE_BUILT"):
        subprocess.run([CARGO, "build", *(a for c in crates for a in ("-p", c))], check=True, cwd=root)
    if WINDOWS:
        folder = work / "plug-ins" / "BAE Probe"
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
        shutil.copy(root / "target/debug/bae_aex_probe.dll", folder / "BAE Probe.aex")
        (folder / "bae-probe-dir.txt").write_text(str(work))
        return folder
    bundle = work / "plug-ins" / "BAE Probe" / "BAE Probe.plugin"
    shutil.rmtree(bundle, ignore_errors=True)
    inside = bundle / "Contents"
    (inside / "MacOS").mkdir(parents=True)
    (inside / "Resources").mkdir()
    shutil.copy(root / "target/debug/libbae_aex_probe.dylib", inside / "MacOS" / "BAE Probe")
    f = flags()
    pipls = [pipl("BAE Probe", "EffectMain", f["SMART"]), pipl("BAE Probe Legacy", "LegacyMain", f["LEGACY"])]
    (inside / "Resources" / "BAE Probe.rsrc").write_bytes(resources(pipls))
    (inside / "PkgInfo").write_text("eFKTFXTC")
    (inside / "Info.plist").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
        '<plist version="1.0"><dict><key>CFBundleExecutable</key><string>BAE Probe</string><key>CFBundleIdentifier</key><string>org.bae.probe</string>'
        '<key>CFBundlePackageType</key><string>eFKT</string><key>CFBundleSignature</key><string>FXTC</string><key>CFBundleVersion</key><string>1</string></dict></plist>'
    )
    subprocess.run(["codesign", "-s", "-", "-f", str(bundle)], check=True, capture_output=True)
    (bundle.parent / "bae-probe-dir.txt").write_text(str(work))
    return bundle


def fresh(host):
    for end in ("txt", "at"):
        (work / f"{host}.{end}").unlink(missing_ok=True)
    pictures = work / host
    shutil.rmtree(pictures, ignore_errors=True)
    pictures.mkdir(parents=True)
    return pictures


def script(project, source):
    """Runs `source` in a new BAE project through its MCP server."""
    env = dict(os.environ, BAE_AEX_PLUGIN_PATH=str(work / "plug-ins"), BAE_AEX_RUNNER=str(exe("bae-aex-runner")), BAE_PROBE_DIR=str(work))
    p = subprocess.Popen([exe("bae"), "mcp", "--permission", "any-layer", "--create", str(project)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(work / "mcp.log", "w"), text=True, encoding="utf-8", env=env)
    threading.Timer(200, p.kill).start()
    sent = 0

    def call(method, params, wait=True):
        nonlocal sent
        message = {"jsonrpc": "2.0", "method": method, "params": params}
        if wait:
            sent += 1
            message["id"] = sent
        p.stdin.write(json.dumps(message) + "\n")
        p.stdin.flush()
        while wait:
            answer = json.loads(p.stdout.readline())
            if answer.get("id") == sent:
                return answer.get("result", answer.get("error"))

    call("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "probe", "version": "1"}})
    call("notifications/initialized", {}, wait=False)
    result = call("tools/call", {"name": "script_run", "arguments": {"source": source}})
    p.stdin.close()
    p.wait(60)
    said = json.loads(result["content"][0]["text"])
    if said["output"].get("error"):
        sys.exit(f"the scenes were not built: {said['output']['error']}")
    return said["output"]["result"], env


def bae():
    build()
    pictures = fresh("bae")
    scene = (here / "scene.js").read_text(encoding="utf-8")
    jobs = []
    for depth in DEPTHS:
        project = work / f"probe{depth}.bae"
        project.unlink(missing_ok=True)
        listed = "var said = []; for (var i = 0; i < scenes.length; i += 1) said.push(scenes[i].name + ' ' + scenes[i].times.join(' ')); said.join('|');"
        said, env = script(project, f"app.project.bitsPerChannel = {depth};\n{scene}\n{listed}")
        for line in said.split("|"):
            name, *times = line.split()
            jobs += [(project, depth, name, time) for time in times]

    def frame(job):
        project, depth, name, time = job
        out = pictures / f"{name}-{depth}-{time}.png"
        q = subprocess.run([exe("bae"), "render", project, "--comp", name, "--time", time, "-o", out, "--json", "--log", "error"], capture_output=True, text=True, env=env)
        return f"{out.name}: {q.stderr[-200:]}" if q.returncode else None

    with concurrent.futures.ThreadPoolExecutor(5) as pool:
        failed = [f for f in pool.map(frame, jobs) if f]
    print(len(jobs), "frames,", len(failed), "failed", *failed[:5], sep="\n")
    count("bae")


def ae():
    """Only what this needs of AE: aectl's own lock, start and stop."""
    bundle = work / "plug-ins" / "BAE Probe"
    build(["bae-aex-probe"])
    pictures = fresh("ae")
    scene = (here / "scene.js").read_text(encoding="utf-8")
    draw = """
var bad = [], i, t, f, w, n, c;
for (i = 0; i < scenes.length; i += 1) for (t = 0; t < scenes[i].times.length; t += 1) {
  c = null; for (n = 1; n <= app.project.numItems; n += 1) if (app.project.item(n).name === scenes[i].name) c = app.project.item(n);
  f = new File(OUT + scenes[i].name + "-" + DEPTH + "-" + scenes[i].times[t] + ".png");
  try { c.saveFrameToPng(scenes[i].times[t], f); w = 0; while (!f.exists && w < 80) { $.sleep(50); w += 1; } if (!f.exists) bad.push("no " + f.name); } catch (e) { bad.push(f.name + ": " + e.message); }
}
"""
    jsx = work / "ae.jsx"
    body = "(function () { app.beginSuppressDialogs(); var all = [];\n"
    for depth in DEPTHS:
        body += f"(function () {{ app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject(); app.project.bitsPerChannel = {depth}; var DEPTH = {depth}, OUT = {json.dumps(str(pictures) + '/')};\n{scene}\n{draw}\nall.push(DEPTH + ': ' + scenes.length + ' scenes ' + bad.join('; ')); }}());\n"
    body += "app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject(); app.endSuppressDialogs(false); return all.join(' | '); }())"
    jsx.write_text(body)
    # Events come while AE draws its panels: a comp stays open, its effect
    # selected, between two scripts. Then what the data is made into by a copy.
    (work / "ae-open.jsx").write_text(
        "(function () { app.beginSuppressDialogs(); app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject();\n"
        f"{scene}\n"
        "var i, c, l, fx; for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === 'c18') c = app.project.item(i);\n"
        "c.openInViewer(); l = c.layer(1); l.selected = true; fx = l.property('ADBE Effect Parade').property(1); fx.selected = true;\n"
        "i = app.findMenuCommandId('Effect Controls') || app.findMenuCommandId('效果控件'); if (i) app.executeCommand(i); c.time = 0.4; return 'open'; }())"
    )
    (work / "ae-close.jsx").write_text(
        "(function () { var c = app.project.activeItem, l = c.layer(1); l.duplicate(); c.time = 1.2; app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject(); app.endSuppressDialogs(false); return 'closed'; }())"
    )
    aectl = str(root / "tools/ae/aectl")
    there = MEDIACORE / "BAE Probe"
    # Folders that are only made for this go again.
    made = [p for p in (MEDIACORE, *MEDIACORE.parents) if not p.exists()]
    away = "".join(f"rmdir '{p}'; " for p in made)
    steps = f"""
set -u
'{aectl}' free || exit 6
'{aectl}' stop
leave() {{ rm -rf '{there}'; {away}'{aectl}' stop; '{aectl}' start; }}
trap leave EXIT
mkdir -p '{MEDIACORE}' && cp -R '{bundle}' '{there}' || exit 8
'{aectl}' start || {{ echo "AE did not start with the probe"; exit 7; }}
'{aectl}' run '{jsx}' --timeout 400 &
R=$!
# A question AE does not come back from (its own thread waits for the render's).
while kill -0 $R 2>/dev/null; do
  sleep 2
  if [ -f '{work}/ae.at' ] && [ $(( $(date +%s) - $(stat -f %m '{work}/ae.at') )) -gt 45 ]; then
    echo "AE does not come back from: $(cat '{work}/ae.at')"; kill $R; exit 9
  fi
done
wait $R
'{aectl}' run '{work}/ae-open.jsx' --timeout 120
sleep 6
'{aectl}' run '{work}/ae-close.jsx' --timeout 60
"""
    q = subprocess.run([aectl, "lock", "--lock-timeout", "1500", "--", "/bin/bash", "-c", steps], cwd=root, capture_output=True, text=True)
    print(q.stdout[-1500:], q.stderr[-1500:])
    if there.exists():
        sys.exit("the probe is still in AE's folder")
    count("ae")


def read(host):
    said = collections.defaultdict(set)
    for line in (work / f"{host}.txt").read_text(encoding="utf-8").splitlines():
        name, condition, err, value = (line.split("\t") + ["", "", ""])[:4]
        said[name, condition].add((err, value))
    return said


def count(host):
    said = read(host)
    print(host, len(said), "answers,", len({k[0] for k in said}), "names")


def diff(only):
    a, b = read("ae"), read("bae")
    names = collections.defaultdict(lambda: [0, []])
    for key in sorted(set(a) | set(b)):
        if only and not any(key[0].startswith(o) for o in only):
            continue
        same = a.get(key) == b.get(key)
        names[key[0]][0] += same
        if not same:
            names[key[0]][1].append(key[1])
    show = lambda s: " or ".join(f"{e}: {v}" for e, v in sorted(s)) if s else "not asked"
    for name, (same, other) in names.items():
        for condition in other[: None if only else 3]:
            print(f"{name}  [{condition}]\n    AE  {show(a.get((name, condition)))[:300]}\n    BAE {show(b.get((name, condition)))[:300]}")
        if len(other) > 3 and not only:
            print(f"{name}  … {len(other) - 3} more")
    different = sum(1 for v in names.values() if v[1])
    print(f"{len(names)} names compared: {len(names) - different} the same, {different} not")


if __name__ == "__main__":
    work.mkdir(parents=True, exist_ok=True)
    mode, *rest = sys.argv[1:] or ["help"]
    if mode in ("bae", "ae"):
        (work / "only.txt").write_text(" ".join(rest))
    {"bae": bae, "ae": ae, "diff": lambda: diff(rest), "build": build}.get(mode, lambda: print(__doc__))()
