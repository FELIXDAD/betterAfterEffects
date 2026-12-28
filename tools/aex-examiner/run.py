#!/usr/bin/env python3
"""Runs the examiner (crates/bae-aex-runner/examples/examiner) in After Effects and in BAE
and says where their answers differ.

    run.py ae <library>                   After Effects' answers (macOS, no window: tools/ae/ae_script)
    run.py bae <library> <bae> <runner>   BAE's
    run.py used <library> <tests> <runner>  BAE's while the user changes a parameter (after `bae`; the tests of apps/bae)
    run.py diff [part of a name ...]      where they differ (known.tsv: what was looked at)
    run.py keep                           After Effects' answers to tests/examiner/ae-26.2.1.tsv

`<library>`: the examiner as cargo built it. Answers go to $EXAMINER_WORK (target/examiner).
"""
import collections
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import threading
import wave

here = pathlib.Path(__file__).resolve().parent
root = here.parent.parent
work = pathlib.Path(os.environ.get("EXAMINER_WORK", root / "target" / "examiner")).resolve()
kept = root / "crates/bae-aex-runner/tests/examiner/ae-26.2.1.tsv"
NAME = "BAE Examiner"


def pascal(s):
    return bytes([len(s)]) + s.encode()


def flags():
    """out_flags and out_flags2 of the examiner's GLOBAL_SETUP: a PiPL says the same."""
    # DEEP_COLOR_AWARE | SEND_UPDATE_PARAMS_UI; SUPPORTS_SMART_RENDER | FLOAT_COLOR_AWARE
    return 1 << 25 | 1 << 26, 1 << 10 | 1 << 12


def resources():
    one, two = flags()
    properties = [
        (b"kind", b"eFKT"), (b"name", pascal(NAME)), (b"catg", pascal("BAE")),
        (b"ma64", pascal("EffectMain")), (b"mi64", pascal("EffectMain")), (b"8664", pascal("EffectMain")),
        (b"ePVR", struct.pack(">HH", 2, 0)), (b"eSVR", struct.pack(">HH", 13, 28)),
        (b"eVER", struct.pack(">I", 1 << 19)), (b"eINF", b"\0\0"), (b"eGLO", struct.pack(">I", one)),
        (b"eGL2", struct.pack(">I", two)), (b"eMNA", pascal(NAME)), (b"aeFL", bytes(4)),
    ]
    pipl = struct.pack(">II", 0, len(properties))
    for key, value in properties:
        pipl += b"8BIM" + key + struct.pack(">II", 0, len(value)) + value + bytes(-len(value) % 4)
    data = struct.pack(">I", len(pipl)) + pipl
    types = struct.pack(">H", 0) + b"PiPL" + struct.pack(">HH", 0, 10) + struct.pack(">HHII", 16000, 0xFFFF, 0, 0)
    table = bytes(24) + struct.pack(">HH", 28, 28 + len(types)) + types
    return struct.pack(">IIII", 256, 256 + len(data), len(data), len(table)) + bytes(240) + data + table


def bundle(library):
    folder = work / "plug-ins"
    shutil.rmtree(folder, ignore_errors=True)
    inside = folder / f"{NAME}.plugin" / "Contents"
    (inside / "MacOS").mkdir(parents=True)
    (inside / "Resources").mkdir()
    shutil.copy(library, inside / "MacOS" / NAME)
    (inside / "Resources" / f"{NAME}.rsrc").write_bytes(resources())
    (inside / "PkgInfo").write_text("eFKTFXTC")
    keys = {"CFBundleExecutable": NAME, "CFBundleIdentifier": "org.bae.examiner", "CFBundlePackageType": "eFKT", "CFBundleSignature": "FXTC", "CFBundleVersion": "1"}
    said = "".join(f"<key>{k}</key><string>{v}</string>" for k, v in keys.items())
    head = '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
    (inside / "Info.plist").write_text(f'{head}<plist version="1.0"><dict>{said}</dict></plist>')
    if sys.platform == "darwin":
        subprocess.run(["codesign", "-s", "-", "-f", str(inside.parent)], check=True, capture_output=True)
    return folder


def answers(host):
    folder = work / host
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    return folder


def scene(window, draw):
    sound = work / "tone.wav"
    with wave.open(str(sound), "wb") as w:
        w.setnchannels(2), w.setsampwidth(2), w.setframerate(44100)
        w.writeframes(b"".join(struct.pack("<hh", i % 3000, -(i % 3000)) for i in range(44100)))
    source = f"var WAVE = {json.dumps(str(sound))};\n"
    # In a window the hook for idle time runs between two scripts; there each change is one.
    source += "function CHANGE(fx, n) { try { fx.property(2).setValue(n); } catch (e) { say(e.message); } say('change ' + n); }\n"
    source += """function DRAW(name, c, times) {
    for (var t = 0; t < times.length; t += 1) {
        var f = new File(OUT + name + t + ".png"), w = 0;
        try { c.saveFrameToPng(times[t], f); while (!f.exists && w < 100) { $.sleep(50); w += 1; } say(name + times[t] + (f.exists ? " drawn" : " not drawn")); }
        catch (e) { say(e.message); }
    }
}
""" if draw else "function DRAW() {}\n"
    source += (here / "scene.js").read_text()
    if draw:
        source += "\n$.sleep(1000);\n"
    return source


def ae(library):
    plug_ins, folder = bundle(library), answers("ae")
    (plug_ins / "examiner-folder.txt").write_text(str(folder))
    script = work / "ae.jsx"
    script.write_text(f"var OUT = {json.dumps(str(folder) + '/')};\n" + scene(False, True))
    done = subprocess.run([root / "tools/ae/ae_script", "--seconds", "90", "--plug-ins", str(plug_ins), str(script)], capture_output=True, text=True)
    print(done.stdout[-2500:], done.stderr[-1500:])
    counted(folder)


def counted(folder):
    file = folder / "answers.tsv"
    lines = file.read_text().splitlines() if file.exists() else []
    print(len(lines), "answers; asked last:", (folder / "at").read_text() if (folder / "at").exists() else "nothing")
    for when, n in sorted(collections.Counter(line.split("\t")[2] for line in lines).items()):
        print(f"  {n:5} {when}")


def bae(library, program, runner):
    if sys.platform != "win32":
        plug_ins = bundle(library)
    else:
        plug_ins = work / "plug-ins"
        shutil.rmtree(plug_ins, ignore_errors=True)
        plug_ins.mkdir(parents=True)
        shutil.copy(library, plug_ins / f"{NAME}.aex")
    folder, project = answers("bae"), work / "examiner.bae"
    project.unlink(missing_ok=True)
    home = work / "home"
    home.mkdir(exist_ok=True)
    env = dict(os.environ, BAE_AEX_ONLY_PLUGIN_PATH="1", BAE_AEX_PLUGIN_PATH=str(plug_ins), BAE_AEX_RUNNER=str(runner), BAE_EXAMINER=str(folder))
    p = subprocess.Popen([program, "mcp", "--permission", "any-layer", "--create", str(project)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(work / "bae.log", "w"), text=True, env=env, encoding="utf-8")
    late = threading.Timer(240, p.kill)
    late.daemon = True
    late.start()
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
            line = p.stdout.readline()
            if not line:
                sys.exit("BAE ended: " + (work / "bae.log").read_text()[-3000:])
            answer = json.loads(line)
            if answer.get("id") == sent:
                return answer.get("result", answer.get("error"))

    call("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "examiner", "version": "1"}})
    call("notifications/initialized", {}, wait=False)
    source = "var SAID = []; function say(t) { SAID.push(t); }\ntry {\n" + scene(False, False) + "\n} catch (e) { say('line ' + e.line + ': ' + e.message); }\nSAID.join('; ');"
    print(json.dumps(call("tools/call", {"name": "script_run", "arguments": {"source": source}})["structuredContent"]["output"], ensure_ascii=False)[:4000])
    p.stdin.close()
    p.wait(60)
    for comp, times in (("first", (0, 1)), ("drop", (0.5,)), ("moving", (1,))):
        for t in times:
            out = folder / f"{comp}{t}.png"
            q = subprocess.run([program, "render", project, "--comp", comp, "--time", str(t), "-o", out], capture_output=True, text=True, env=env, encoding="utf-8", errors="replace")
            print(comp, t, q.returncode, q.stderr[-300:] if q.returncode else "")
    counted(folder)


def used(library, program, runner):
    """The rest: what is asked while the user changes a parameter (`program`: the tests of apps/bae)."""
    plug_ins, folder = bundle(library), work / "bae"
    folder.mkdir(parents=True, exist_ok=True)
    text = scene(False, False)
    (work / "scene.js").write_text("\n".join(line for line in text.splitlines() if not line.startswith("function CHANGE") and not line.startswith("function DRAW")), encoding="utf-8")
    env = dict(os.environ, BAE_AEX_ONLY_PLUGIN_PATH="1", BAE_AEX_PLUGIN_PATH=str(plug_ins), BAE_AEX_RUNNER=str(runner), BAE_EXAMINER=str(folder), EXAMINER_SCENE=str(work / "scene.js"))
    p = subprocess.run([program, "the_examiner_is_answered_while_the_user_works", "--ignored", "--nocapture"], capture_output=True, text=True, env=env, encoding="utf-8", errors="replace")
    print(p.stdout[-3000:], p.stderr[-3000:] if p.returncode else "")
    counted(folder)


def read(path, last=False):
    """Everything that was answered, by question; `last`: only what was answered last."""
    said = collections.defaultdict(set)
    for line in pathlib.Path(path).read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            name, about, when, err, value = (line.split("\t") + [""] * 5)[:5]
            for one in when.split(", "):
                if last:
                    said[name, about, one].clear()
                said[name, about, one].add((err, value))
    return said


def looked_at():
    lines = (here / "known.tsv").read_text(encoding="utf-8").splitlines()
    return [re.compile(line.split("\t")[0]) for line in lines if line and not line.startswith("#")]


def diff(*parts):
    ours = read(work / "bae/answers.tsv", last=True)
    theirs = read(work / "ae/answers.tsv" if (work / "ae/answers.tsv").exists() else kept)
    same, known = collections.Counter(), looked_at()
    different = collections.defaultdict(list)
    for key, said in theirs.items():
        if parts and not any(p.lower() in " ".join(key).lower() for p in parts):
            continue
        name = f"{key[0]} {key[1].split()[0] if key[1] else ''}"
        if key not in ours:
            same[name, "not asked in BAE"] += 1
        elif said & ours[key]:
            same[name, "same"] += 1
        elif not parts and any(k.match(f"{key[0]} {key[1]} [{key[2]}]") for k in known):
            same[name, "known"] += 1
        else:
            different[name].append((key, said, ours[key]))
    names = sorted({n for n, _ in same} | set(different))
    print(f"{'same':>6} {'differ':>6} {'known':>6} {'absent':>6}")
    for n in names:
        print(f"{same[n, 'same']:6} {len(different[n]):6} {same[n, 'known']:6} {same[n, 'not asked in BAE']:6}  {n}")
        for key, a, b in different[n][: 400 if parts else 3]:
            print(f"          {key[1]} | {key[2]}\n             AE  {sorted(a)}\n             BAE {sorted(b)}")
    count = lambda kind: sum(v for (_, k), v in same.items() if k == kind)
    print(count("same"), "the same,", sum(map(len, different.values())), "different,", count("known"), "in known.tsv,", count("not asked in BAE"), "not asked in BAE")


def keep():
    """One line for what is said the same way in several commands."""
    lines = collections.OrderedDict()
    for line in (work / "ae/answers.tsv").read_text(encoding="utf-8").splitlines():
        name, about, when, err, value = line.split("\t")
        lines.setdefault((name, about, err, value), []).append(when)
    kept.parent.mkdir(parents=True, exist_ok=True)
    head = "# What After Effects 26.2.1 answered the examiner (tools/aex-examiner/run.py ae): whose, what, in which commands, error, value.\n"
    kept.write_text(head + "".join(f"{n}\t{a}\t{', '.join(w)}\t{e}\t{v}\n" for (n, a, e, v), w in lines.items()), encoding="utf-8")
    print(kept.stat().st_size, "bytes")


if __name__ == "__main__":
    work.mkdir(parents=True, exist_ok=True)
    {"ae": ae, "bae": bae, "used": used, "diff": diff, "keep": keep}[sys.argv[1]](*sys.argv[2:])
