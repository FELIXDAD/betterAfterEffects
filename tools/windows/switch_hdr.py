"""HDR of the display goes on and off while BAE runs: its window changes to the other format and nobody
sees it (#2505, #2554).

    python tools/windows/switch_hdr.py path/to/debug/bae.exe out_folder project.aep

A debug build only: what it is told of the display comes from a file (BAE_PRETEND_DISPLAY), as no display
of a CI machine has HDR and nobody's settings are changed. White is given 80 nits, which is what an
ordinary display shows as white: then the window has the same colours in both formats. The screen is
recorded all the while, with a 32-bit comp in the viewer, and no picture of it may differ from the first,
but for the green line of the cached frames: they are made again in the other format. Before that, white at 240 nits: the recording has to find that. Not in run_all.py,
which gets release builds.
"""

import os
import sys
import threading
import time

from bae_window import C, U, W, Bae, Results, open_project, until
from use_mouse import Hand

COMP = """app.project.bitsPerChannel = 32;
var c = app.project.items.addComp("HDR", 640, 360, 1, 5, 25);
c.layers.addSolid([0.8, 0.4, 0.1], "Orange", 640, 360, 1);
var s = c.layers.addSolid([0.1, 0.3, 0.7], "Blue", 200, 200, 1); s.opacity.setValue(50);
c.openInViewer(); c.time = 1; "made";"""
SECONDS = 12
# Where that line is, on a screen of 1920 points.
CACHED = (540, 806, 1600, 815)


class Recording(threading.Thread):
    """The screen again and again, each picture against the first."""

    def __init__(self, box):
        super().__init__(daemon=True)
        self.box, self.go, self.others, self.taken, self.longest = box, True, [], 0, 0.0
        self.first = self.picture()
        self.start()

    def picture(self):
        from PIL import ImageGrab

        picture = ImageGrab.grab(self.box).convert("RGB")
        picture.paste((0, 0, 0), CACHED)
        return picture

    def run(self):
        from PIL import ImageChops

        last = time.time()
        while self.go:
            now = self.picture()
            self.taken += 1
            self.longest, last = max(self.longest, time.time() - last), time.time()
            off = ImageChops.difference(self.first, now)
            most = max(high for _, high in off.getextrema())
            if most > 3:
                self.others.append((most, off.point(lambda v: 255 * (v > 3)).getbbox(), now, last))

    def end(self, out, name):
        """What differed: how many pictures, by how much at most, where. The worst one is kept."""
        self.go = False
        self.join()
        print(f"{name}: {self.taken} pictures, at most {self.longest * 1000:.0f} ms between two", flush=True)
        self.first.save(os.path.join(out, f"{name}_first.png"))
        for i, (most, where, picture, _) in enumerate(self.others[:3]):
            print(f"  other by {most} in {where}", flush=True)
            picture.save(os.path.join(out, f"{name}_other{i}.png"))
        return len(self.others)


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out, results = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), Results()
    os.makedirs(out, exist_ok=True)
    told = os.path.join(out, "display.txt")

    def display(what):
        # (At once: half a file would be a display without HDR.)
        with open(told + ".new", "w") as file:
            file.write(what)
        os.replace(told + ".new", told)

    def formats():
        """How often the window took each format, as the log says."""
        with open(bae.log.name, encoding="utf-8", errors="replace") as log:
            text = log.read()
        return [text.count(f"the window is drawn in {name} now") for name in ("Rgba16Float", "Bgra8Unorm")]

    display("sdr")
    os.environ["BAE_PRETEND_DISPLAY"] = told
    bae = Bae(exe, out)
    until(bae.endpoint, 60, "endpoint")
    time.sleep(6)
    bae.front()
    open_project(bae, sys.argv[3])
    bae.prepared()
    print(bae.tool("script_run", source=COMP)[:200], flush=True)
    time.sleep(5)
    # (Nothing is under the pointer, and nothing blinks.)
    hand = Hand()
    hand.go((hand.size[0] // 2, hand.size[1] - 3))
    time.sleep(8)
    bae.shot("before")
    r = W.RECT()
    U.GetWindowRect(bae.window, C.byref(r))
    box = (max(r.left, 0), max(r.top, 0), min(r.right, hand.size[0]), min(r.bottom, hand.size[1]) - 48)

    still = Recording(box)
    time.sleep(SECONDS)
    results.add(still.end(out, "still") == 0, "nothing on the screen moves by itself")

    bright = Recording(box)
    display("hdr 240")
    time.sleep(SECONDS)
    display("sdr")
    time.sleep(SECONDS)
    results.add(bright.end(out, "bright") > 0, "a window that gets three times as bright is seen in the recording")
    seen = formats()
    results.add(min(seen) == 1, f"the window went to floats and back: {seen}")

    steady = Recording(box)
    for _ in range(4):
        # And what a display says for a moment while it wakes or its driver starts again: nothing, or
        # the wrong thing. The window stays as it is.
        for what, other in (("hdr 80", "sdr"), ("sdr", "hdr 80")):
            display(what)
            time.sleep(SECONDS)
            display("unknown")
            time.sleep(5)
            display(what)
            time.sleep(3)
            display(other)
            time.sleep(0.3)
            display(what)
            time.sleep(3)
    others = steady.end(out, "steady")
    now = [b - a for a, b in zip(seen, formats())]
    results.add(now == [4, 4], f"the window went to floats and back four times: {now}")
    results.add(others == 0, f"{others} of {steady.taken} pictures of that differ from the first")
    bae.shot("after")
    results.end(bae)


if __name__ == "__main__":
    main()
