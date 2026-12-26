#!/usr/bin/env python3
"""What Premiere said (the results folder that run.ps1 leaves) against BAE.

  compare.py RESULTS PACKAGE --bae target/debug/bae [--work DIR]

PACKAGE is the folder pack.py made. Imports the projects Premiere saved, renders the frames
Premiere rendered and prints how far apart they are (mean and largest difference, of 255, at a
quarter of the size). A picture of both and their difference is kept for every frame that is
more than 4 off. Needs ffmpeg."""
import argparse, concurrent.futures as cf, gzip, json, re, shutil, subprocess, sys
from pathlib import Path

RATE = 25
SMALL = (480, 270)


def tool(bae, file, out):
    """timeline.import through BAE's MCP server; what did not come over."""
    out.unlink(missing_ok=True)
    p = subprocess.Popen([bae, "mcp", "--create", "--permission", "any-layer", str(out)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, text=True)

    def say(what, params, number=None):
        message = {"jsonrpc": "2.0", "method": what, "params": params}
        if number:
            message["id"] = number
        p.stdin.write(json.dumps(message) + "\n")
        p.stdin.flush()
        while number:
            line = p.stdout.readline()
            if not line:
                sys.exit("BAE ended")
            reply = json.loads(line)
            if reply.get("id") == number:
                return reply

    say("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "compare", "version": "1"}}, 1)
    say("notifications/initialized", {})
    reply = say("tools/call", {"name": "timeline_import", "arguments": {"file": str(file)}}, 2)
    p.stdin.close()
    p.wait(30)
    answer = json.loads(reply["result"]["content"][0]["text"])
    if "output" not in answer:
        return None, json.dumps(answer)[:300]
    return out, [f"{e['location']}: {e['what']}: {e['detail']}" for e in answer["output"]["entries"]]


def local(project, package, work):
    """The project with its footage where it is on this computer."""
    data = project.read_bytes()
    text = (gzip.decompress(data) if data[:2] == b"\x1f\x8b" else data).decode("utf-8")
    here = str((package / "files").resolve())
    text = re.sub(r"(?:\\\\\?\\)?[A-Za-z]:[^<]*?\\files\\([^<]*)", lambda m: here + "/" + m[1].replace("\\", "/"), text)
    out = work / (project.stem + "-here.prproj")
    out.write_bytes(gzip.compress(text.encode("utf-8")))
    return out


def small(args):
    out = subprocess.run(["ffmpeg", "-v", "error", *args, "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"], capture_output=True).stdout
    return out if len(out) == SMALL[0] * SMALL[1] * 3 else None


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("results", type=Path)
    p.add_argument("package", type=Path)
    p.add_argument("--bae", required=True)
    p.add_argument("--work", type=Path, default=Path("compare"))
    a = p.parse_args()
    if shutil.which("ffmpeg") is None:
        sys.exit("ffmpeg is missing")
    a.work.mkdir(parents=True, exist_ok=True)
    result = a.results / "RESULT.txt"
    if result.exists():
        print(result.read_text(encoding="utf-8-sig"))

    def step(name):
        f = a.results / "steps" / (name + ".json")
        return json.loads(f.read_text(encoding="utf-8")) if f.exists() else {}

    # What was rendered, the project it was rendered from, the sequence, and the step that has the frames.
    ours = a.work / "ours"
    ours.mkdir(exist_ok=True)
    for f in ("base", "Main"):
        text = (a.package / "files" / f"{f}.prproj.template").read_text(encoding="utf-8")
        (ours / f"{f}.prproj").write_bytes(gzip.compress(text.replace("@ROOT@", "C:\\x").encode("utf-8")))
    sets = [("base", ours / "base.prproj", "Check", "frames_base", "base"), ("check", a.results / "check.prproj", "Check", "frames_check", "check"),
            ("prproj", ours / "Main.prproj", "Main", "frames_comp", "prproj"), ("xml", ours / "Main.prproj", "Main", "frames_xml", "xml"),
            ("otio", ours / "Main.prproj", "Main", "frames_otio", "otio"), ("basexml", ours / "base.prproj", "Check", "frames_base_xml", "basexml")]
    for name, project, comp, frames, movie in sets:
        if not project.exists():
            print(f"{name}: no {project.name}")
            continue
        stage, notes = tool(a.bae, local(project, a.package, a.work), a.work / f"{name}.bae")
        print(f"\n{name}: BAE's report: {notes or 'nothing left out'}")
        if not stage:
            continue
        films = [f for f in a.results.glob(movie + ".*") if f.suffix in (".mov", ".mp4", ".mxf")]
        told = [f for f in step(frames).get("result", []) if "file" in f]
        times = [f["at"] for f in told] or {"Check": [0.5, 1.76, 2, 2.24, 6, 9, 11, 12.96, 13.96, 14.52, 18.5, 20.5, 21.5, 22.5, 24.5], "Main": [0, 1.2, 2.4, 3.2, 5.2, 6.8, 8.8, 10.4, 16]}[comp]
        stills = {f["at"]: a.results / "frames" / f["file"] for f in told}

        def one(at):
            frame = round(at * RATE)
            mine = a.work / f"{name}-{frame}.png"
            subprocess.run([a.bae, "render", str(stage), "--comp", comp, "--frame", str(frame), "--alpha", "background", "-o", str(mine)], capture_output=True)
            scale = f"scale={SMALL[0]}:{SMALL[1]}:flags=area"
            left = small(["-i", str(mine), "-vf", scale]) if mine.exists() else None
            if at in stills:
                theirs = ["-i", str(stills[at])]
                # (Premiere writes what is transparent there with its color.)
                right = small(theirs + ["-vf", "format=gbrap,premultiply=inplace=1," + scale])
            elif films:
                theirs = ["-i", str(films[0]), "-vf", f"select=eq(n\\,{frame})"]
                right = small(theirs[:3] + [theirs[3] + "," + scale + ":in_color_matrix=bt709"])
            else:
                return at, "Premiere rendered nothing"
            if not left or not right:
                return at, "no picture of " + ("BAE" if not left else "Premiere")
            off = [abs(x - y) for x, y in zip(left, right)]
            mean = sum(off) / len(off)
            if mean > 4:
                raw = ["-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{SMALL[0]}x{SMALL[1]}"]
                l, r = (a.work / f"{name}-{frame}-{s}.raw" for s in "lr")
                l.write_bytes(left), r.write_bytes(right)
                subprocess.run(["ffmpeg", "-v", "error", "-y", *raw, "-i", str(l), *raw, "-i", str(r), "-filter_complex",
                                "[0]split[a][b];[1]split[c][d];[b][d]blend=all_mode=difference[e];[a][c][e]hstack=3", str(a.work / f"{name}-{frame}-off.png")])
                l.unlink(), r.unlink()
            return at, f"{mean:.2f} / {max(off)}"

        with cf.ThreadPoolExecutor(3) as pool:
            for at, said in pool.map(one, times):
                print(f"  {at:6.2f} s  {said}")


main()
