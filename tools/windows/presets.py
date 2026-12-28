"""Animation presets used as in After Effects, in BAE's real window (Windows).

    python tools/windows/presets.py path/to/bae.exe out_folder project.aep

A preset After Effects saved lies in its User Presets (made in the documents where there is none, and
taken away again): it is found by its name, double-clicked, dragged onto a layer, and another one is
dragged from the Explorer. A property dragged onto Effects & Presets and Animation ▸ Save Animation
Preset ask for a file, which the panel lists and which gives another layer the same. What was saved is
left in `out_folder/saved`, to be opened in After Effects. Takes the keyboard and the pointer: only for
a computer nobody uses.
"""

import json
import os
import shutil
import subprocess
import sys

from bae_window import Bae, Results, until, write
from use_mouse import FIND, RIGHT, C, Mouse, U, W, from_explorer, picked, press

SAMPLES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "crates", "bae-interop-ae", "tests", "ffx")
# What a layer has, for the script: its rotation, its Position's keys, its effects with their first expression.
HAS = FIND.split("\n")[0] + """
(function (l) { var t = l.property("Transform"), p = t.property("Position"), f = l.property("Effects"), k = [], e = [];
for (var i = 1; i <= p.numKeys; i++) k.push(p.keyTime(i).toFixed(2) + "=" + p.keyValue(i)[0]);
for (i = 1; i <= f.numProperties; i++) e.push(f.property(i).name + (f.property(i).property(1).expression ? "*" : ""));
return [Math.round(t.property("Rotation").value), k.join(), e.join()].join(" | "); })(c.layer("%s"))"""


def documents():
    asked = "[Environment]::GetFolderPath('MyDocuments')"
    return subprocess.run(["powershell", "-NoProfile", "-Command", asked], capture_output=True, text=True).stdout.strip()


def has(d, layer):
    answer = d.script(HAS % layer)
    try:
        return json.loads(answer)["output"]["result"]
    except (ValueError, KeyError, TypeError):
        return answer[:300]


def file_name(dialog):
    """The name the system's window for a file has in its field."""
    found = []

    def each(window, _):
        kind, text = C.create_unicode_buffer(100), C.create_unicode_buffer(500)
        U.GetClassNameW(window, kind, 100)
        if kind.value == "Edit":
            U.SendMessageW(window, 0x0D, 500, text)
            found.append(text.value)
        return True

    U.EnumChildWindows(dialog, C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)(each), 0)
    return next((t for t in found if t), "")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out, project = (os.path.abspath(a) for a in sys.argv[1:4])
    drop, saved = os.path.join(out, "drop"), os.path.join(out, "saved")
    for folder in (drop, saved):
        os.makedirs(folder, exist_ok=True)
    from PIL import Image

    picture = os.path.join(out, "picture.png")
    Image.new("RGB", (120, 90), (255, 140, 0)).save(picture)
    shutil.copy(os.path.join(SAMPLES, "effects.ffx"), os.path.join(drop, "dropped.ffx"))
    own = os.path.join(documents(), "Adobe", "After Effects 2026", "User Presets")
    # (What is there is the user's: only what the test puts in goes again.)
    there = next(p for p in (own, *(os.path.dirname(own),), os.path.dirname(os.path.dirname(own)), documents()) if os.path.isdir(p))
    os.makedirs(own, exist_ok=True)
    before = set(os.listdir(own))
    shutil.copy(os.path.join(SAMPLES, "transform.ffx"), os.path.join(own, "自己存的 BAE.ffx"))
    results = Results()
    bae = Bae(exe, out, {"previews.cache_frames_when_idle": False})
    try:
        steps(bae, project, picture, own, saved, results)
    except BaseException:
        bae.shot("stopped")
        bae.process.kill()
        raise
    finally:
        for name in set(os.listdir(own)) - before:
            os.remove(os.path.join(own, name))
        while own != there:
            os.rmdir(own)
            own = os.path.dirname(own)
    results.end(bae)


def steps(bae, project, picture, own, saved, results):
    until(bae.endpoint, 60, "endpoint")
    bae.prepared()
    bae.front()
    d = Mouse(bae, picture)
    print("comps:", d.open(project))
    bae.front()
    d.scene()
    until(lambda: d.rects("“Blue” · Duration Bar$"), 30, "layer in the Timeline")
    d.ready()
    d.pace()

    def check(what, wanted, now, tell=""):
        good = wanted(now) if callable(wanted) else now == wanted
        results.add(good, f"{what}: {now} {tell}")
        bae.shot(what.split(",")[0].replace(" ", "_"))

    def row(name):
        d.find_effect(name)
        return d.middle(f"^{name}$", RIGHT)

    whole = "30 | 0.60=100,1.60=700 | "
    d.ready(picked("Blue"))
    d.hand.click(row("自己存的 BAE"), times=2)
    d.settle()
    check("double-clicked, the selected layer has it", whole, has(d, "Blue"))
    press("Ctrl+Z")
    d.settle()
    check("one Ctrl+Z takes it back", lambda h: h.startswith("0 | "), has(d, "Blue"))
    d.ready()
    d.hand.drag(row("自己存的 BAE"), d.layer("Green"))
    d.settle()
    check("dragged onto a layer, that layer has it", whole, has(d, "Green"))
    d.ready()
    from_explorer(d, d.layer("Red"))
    d.settle()
    check("dragged from the Explorer, the layer has it", lambda h: h.endswith("| Amount,Gaussian Blur*"), has(d, "Red"))

    def keep(name):
        """Answers the window for the file, which begins in User Presets; what it offered."""
        dialog = until(bae.dialog, 20, None)
        if not dialog:
            return "no window for a file"
        offered = file_name(dialog)
        press("Ctrl+A")
        write(name)
        press("Enter")
        file = os.path.join(own, name + ".ffx")
        if not until(lambda: os.path.isfile(file), 15, None):
            return f"offered {offered}, not saved"
        shutil.copy(file, saved)
        return offered

    d.find_effect("")
    # (In the list, below the field for searching: which rows are there depends on what is open.)
    header = d.rect("^Effects & Presets$", RIGHT)
    to = header[0] + 80, header[3] + 110 * bae.scale()
    left, top, right, bottom = d.show("Green", "R", "Rotation$")[0]
    d.hand.drag((left + 20, (top + bottom) / 2), to, hold=0.8)
    check("a property dragged onto the panel, a file is asked for", lambda n: n.startswith("Untitled"), keep("拖出来的 BAE"))
    d.ready(picked("Blue"))
    d.hand.click(row("拖出来的 BAE"), times=2)
    d.settle()
    check("listed at once and applied, it is the rotation alone", "30 |  | ", has(d, "Blue"))

    d.ready('c.layer("Red").property("Effects").property(1).selected = true; c.layer("Red").property("Effects").property(2).selected = true')
    d.menu("Animation", "Save Animation Preset")
    check("Save Animation Preset in the menu, a file is asked for", lambda n: n.startswith("Untitled"), keep("菜单存的 BAE"))
    d.ready(picked("Blue"))
    d.hand.click(row("菜单存的 BAE"), times=2)
    d.settle()
    check("two effects come back, with the expression", "30 |  | Amount,Gaussian Blur*", has(d, "Blue"))


if __name__ == "__main__":
    main()
