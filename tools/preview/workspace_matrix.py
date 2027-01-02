"""Audit actual preview-tour windows with no desktop capture or global input.

Run workspace_matrix.py BINARY OUTPUT on X11 with a 5200x3000 desktop, or use
--scale on a desktop at that native scale. Requires Pillow. Every combination
gets a new isolated home. The report includes all suspected text and icon
problems for review, with hard failures for the fixed, non-scrolling controls.
"""
import argparse
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "crates/bae-shell/src/acceptance"))
from suite_preview import Window

FACES = ("motion", "draw", "edit", "photo", "leonardo_color", "blend")
BAR = (("Gallery", "画廊"), ("LUT library", "LUT 库"), ("Media pool", "媒体池"),
       ("Quick export", "快捷导出"), ("Edit timeline", "时间线"), ("Nodes", "节点"),
       ("Effects library", "特效库"), ("Lightbox", "光箱"))
CURVE = (("Curve edit", "编辑"), ("Low soft", "低柔"), ("High soft", "高柔"))


def audit(state, image, face, lang):
    scale = state["pixels_per_point"]
    labels = [(name, box) for (name, _, _), box in zip(state["labels"], state["bounds"]) if name.strip()]
    clipped = [(name, box) for name, box in labels if max(box[-2:]) > 1.1]
    failures = []
    check = []
    gray = image.convert("L")

    def empty(rect):
        # Exclude selection borders and the flyout marker at the bottom right.
        x, y, u, v = rect
        box = (round((x+1)*scale), round((y+1)*scale), round((u-1)*scale), round((v-1)*scale))
        patch = gray.crop(box)
        lo, hi = patch.getextrema()
        return hi - lo < 12

    slots = state["slots"] or []
    if face in ("draw", "photo") and len(slots) < (18 if face == "draw" else 23):
        failures.append(["missing tool slots", len(slots)])
    for i, rect in enumerate(slots):
        if empty(rect):
            failures.append(["empty tool", i+1, rect])
    blank = [box for box in state["icons"] if empty(box)]
    zh = int(lang == "zh")

    def label(pair, top):
        name = pair[zh]
        matches = [box for text, box in labels if text == name and ((box[1] < 94) == top)]
        if not matches:
            failures.append(["missing", name])
            return None
        rect = min(matches, key=lambda a: a[1]) if top else max(matches, key=lambda a: a[0])
        if max(rect[-2:]) > 1.1:
            failures.append(["clipped", name, rect])
        return rect

    if face == "edit":
        label(("Edit workspace", "编辑"), True)
    elif face == "leonardo_color":
        bars = [box for item in BAR if (box := label(item, True))]
        for prev, cur in zip(bars, bars[1:]):
            if prev[2] + 23 > cur[0]:
                failures.append(["toolbar collision", prev, cur])
        for item in CURVE:
            box = label(item, False)
            if box:
                check.append((item[0], box))
                for other, rect in labels:
                    if other != item[zh] and rect[0] >= box[0] and rect[0] < box[2] + 1 and abs(rect[1]-box[1]) < 5:
                        failures.append(["curve collision", item[0], other])
    return dict(face=face, failures=failures, clips=clipped, blank_atlas_regions=blank,
                tool_slots=len(slots), icons=len(state["icons"]), curve_labels=check)


def run(binary, output, size, lang, scale):
    name = f"{size}-{lang}-{scale:g}"
    target = output / name
    target.mkdir()
    with tempfile.TemporaryDirectory(prefix="workspace-") as home:
        tour = Path(home) / "event"
        env = dict(os.environ, HOME=home, BAE_HOME=str(Path(home)/"prefs"), BETTER_TOUR=str(tour),
                   BAE_LANG=lang, BETTER_WIDE=size, WINIT_X11_SCALE_FACTOR=str(scale))
        log = Path(home) / "window.log"
        results = []
        with log.open("wb") as stream:
            process = subprocess.Popen([binary], env=env, stdout=stream, stderr=subprocess.STDOUT)
        try:
            w = Window(tour, process)
            time.sleep(4)
            # An offscreen readback can block a software GPU for seconds.
            # The input file is a single slot. Wait for the application's
            # receipt before overwriting a switch with an inspection.
            w.inspect()
            for i, face in enumerate(FACES, 1):
                for _ in range(3):
                    request = w.send(str(i), .1)
                    deadline = time.monotonic() + 25
                    while f"input {request} viewport" not in log.read_text(errors="replace"):
                        if time.monotonic() > deadline:
                            raise TimeoutError((name, face, request))
                        time.sleep(.08)
                    time.sleep(.85)
                    state = w.inspect()
                    if state["workspace"].startswith(face):
                        break
                assert state["workspace"].startswith(face), (name, face, state["workspace"])
                time.sleep(.5)
                state = w.inspect()
                assert state["language"].lower() == lang, (name, state["language"])
                assert abs(state["pixels_per_point"] - scale) < .01, (name, state["pixels_per_point"])
                w.send("capture", .1)
                capture = tour.with_suffix(".capture.png")
                deadline = time.monotonic()+25
                while not capture.is_file():
                    if time.monotonic() > deadline:
                        raise TimeoutError((name, face))
                    time.sleep(.08)
                saved = target / (face+".png")
                saved.write_bytes(capture.read_bytes())
                capture.unlink()
                with Image.open(saved) as im:
                    assert im.size == tuple(round(int(d)*scale) for d in size.split("x")), (name, im.size)
                    row = audit(state, im, face, lang)
                results.append(row)
                print(name, face, len(row["clips"]), len(row["blank_atlas_regions"]), row["failures"][:3], flush=True)
        except Exception:
            print(log.read_text(errors="replace")[-1700:], flush=True)
            raise
        finally:
            process.terminate()
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        missing = log.read_text(errors="replace").count("Missing texture:")
        (target/"audit.json").write_text(json.dumps(dict(results=results, missing_textures=missing),
                                                    ensure_ascii=False, indent=2), encoding="utf-8")
        return missing == 0 and not any(r["failures"] for r in results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--scale", type=float, choices=(1.,1.5,2.))
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    scales = [args.scale] if args.scale else [1.5, 1., 2.]
    ok = True
    for case in itertools.product(["1440x900", "2560x1440"], ["en","zh"], scales):
        try:
            ok &= run(args.binary.resolve(), args.output, *case)
        except (RuntimeError, TimeoutError, AssertionError) as error:
            print("audit error", case, error, flush=True)
            ok = False
    sys.exit(0 if ok else 1)
