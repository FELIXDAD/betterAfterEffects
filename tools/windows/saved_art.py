"""An Illustrator file saved while BAE is open, put in the place of another, and let go of (Windows).

    python tools/windows/saved_art.py path/to/bae.exe out_folder project.aep

Footage is an .ai file that fills the comp with one colour: what BAE read last is what the window shows.
It is saved as Illustrator does and written into, replaced thirty times by files of other folders, the
project is closed and opened again, and BAE quits: each within a time, as Windows tells of the folders
itself and nothing may wait for that. See bae_window.py: only for a computer nobody uses. The .aep is
not used (run_all.py gives every test one).
"""

import json
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import OPEN_FIRST_COMP, Bae, Results, until  # noqa: E402
from press_keys import press  # noqa: E402
from use_mouse import VIEWER, Mouse  # noqa: E402

COLOURS = {"red": (255, 0, 0), "green": (0, 255, 0), "blue": (0, 0, 255), "yellow": (255, 255, 0),
           "purple": (255, 0, 255), "cyan": (0, 255, 255)}
SCENE = """var i = app.project.importFile(new ImportOptions(new File(%s))); i.name = "Art";
var c = app.project.items.addComp("ART", 400, 300, 1, 4, 25); c.layers.add(i); c.openInViewer(); "made";"""
REPLACE = """for (var i = 1; i <= app.project.numItems; i++) {
  var f = app.project.item(i); if (f instanceof FootageItem) { f.replace(new File(%s)); f.file.fsName; break; } }"""


def art(colour):
    """An .ai file (a PDF, as far as footage goes) of 400 x 300, all of it in one colour."""
    content = b"%d %d %d rg 0 0 400 300 re f" % tuple(c // 255 for c in COLOURS[colour])
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 300]/Contents 4 0 R/Resources<<>>>>",
        b"<</Length %d>>stream\n%s\nendstream" % (len(content), content),
    ]
    out, at = b"%PDF-1.6\n", []
    for i, o in enumerate(objects):
        at.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (i + 1, o)
    start = len(out)
    out += b"xref\n0 5\n0000000000 65535 f\r\n" + b"".join(b"%010d 00000 n\r\n" % a for a in at)
    return out + b"trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % start


def save(file, colour):
    """As Illustrator does: beside the file, then in its place."""
    beside = os.path.join(os.path.dirname(file), "Acr1.tmp")
    with open(beside, "wb") as f:
        f.write(art(colour))
    os.replace(beside, file)


def seen(colour):
    """Whether the viewer is full of it."""
    from PIL import ImageGrab

    want = COLOURS[colour]
    # (Every fourth pixel is enough.)
    shown = ImageGrab.grab(VIEWER).convert("RGB").resize(((VIEWER[2] - VIEWER[0]) // 4, (VIEWER[3] - VIEWER[1]) // 4), 0)
    return sum(all(abs(a - b) < 12 for a, b in zip(p, want)) for p in shown.getdata()) > 1000


def main():
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    files = [os.path.join(out, "art", n, "art.ai") for n in "abcd"]
    for file in files:
        os.makedirs(os.path.dirname(file), exist_ok=True)
        save(file, "red")
    file, project = files[0], os.path.join(out, "film.bae")
    # (Without a graphics card it would draw frames for the memory for minutes, whenever nothing happens.)
    bae = Bae(exe, out, {"previews.cache_frames_when_idle": False})
    until(bae.endpoint, 60, "endpoint")
    bae.prepared()
    bae.front()
    d, results = Mouse(bae, os.path.join(out, "none.png")), Results()

    def script(source, *files):
        return d.script(source % tuple(json.dumps(f.replace("\\", "/")) for f in files))[:300]

    def shows(colour, what, seconds=60):
        """Waits for the colour in the window; how long it took."""
        began = time.time()
        there = until(lambda: seen(colour), seconds, None)
        took = time.time() - began - (1 if there else 0)
        bae.shot(re.sub(r"\W+", "_", what))
        results.add(bool(there), f"{what} | {f'seen after {took:.1f} s' if there else f'not seen in {seconds} s'}")
        return there

    def answer():
        """What it asks about unsaved changes: they are not wanted."""
        for left, top, right, bottom in d.rects("^Don't Save$"):
            d.hand.click(((left + right) / 2, (top + bottom) / 2))

    def quits():
        answer_after = time.time() + 5
        press("Alt+F4")
        for _ in range(60):
            try:
                return bae.process.wait(1)
            except subprocess.TimeoutExpired:
                if time.time() > answer_after:
                    answer()
        return None

    # (The welcome page is over everything until then.)
    d.hand.click(d.middle("^New project$"))
    until(lambda: not d.rects("^New project$"), 60, "project without the welcome page")
    print("scene:", script(SCENE, file), flush=True)
    if not shows("red", "the footage is in the comp", 120):
        # Then nothing after it says anything.
        results.end(bae)
    d.pace()
    save(file, "green")
    shows("green", "saved beside the file and put in its place")
    with open(file, "wb") as f:
        f.write(art("blue"))
    shows("blue", "written into the file")

    began = time.time()
    for i in range(1, 31):
        file = files[i % len(files)]
        script(REPLACE, file)
    print("replaced:", script("app.project.item(1).name;"), f"{time.time() - began:.1f} s", flush=True)
    shows("red", "the footage is another file, for the thirtieth time")
    save(file, "yellow")
    shows("yellow", "that one saved")

    print("saved:", script("app.project.save(new File(%s));", project), flush=True)
    d.menu("File", "Close Project")
    until(lambda: d.rects("^Don't Save$") or not bae.comps(), 10, None)
    answer()
    closed = until(lambda: not bae.comps(), 30, None)
    bae.shot("closed")
    results.add(closed, "File, Close Project | nothing is open and BAE answers")

    print("comps:", d.open(project), flush=True)
    print("opened:", d.script(OPEN_FIRST_COMP)[:200], flush=True)
    shows("yellow", "the project opened again", 120)
    save(file, "purple")
    shows("purple", "saved after that")

    began = time.time()
    code = quits()
    results.add(code == 0, f"Alt+F4 | BAE ended with {code} after {time.time() - began:.1f} s")
    results.end(bae)


if __name__ == "__main__":
    main()
