"""What people do with the mouse in After Effects all day, done for real in BAE's window (Windows).

    python tools/windows/use_mouse.py path/to/bae.exe out_folder project.aep [--often] [--part 1/2] [--only drag,menu]

Opens the project with Ctrl+O as a person does, makes a comp with a few layers in it, and clicks, drags
and scrolls with SendInput. Things are found by the names a screen reader hears. Says of everything it
does whether the project (or the window) is as it should be afterwards and whether one Ctrl+Z takes it
back. Takes the keyboard, the pointer and the clipboard: only for a computer nobody uses. Prints a RESULT
line for each; ends with 1 where one is not as it should be.
"""

import argparse
import ctypes as C
import json
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import Bae, Results, U, W, until, write  # noqa: E402
from press_keys import VK, Desk, Panels, lines, names, press, send  # noqa: E402


class MouseInput(C.Structure):
    _fields_ = [("dx", W.LONG), ("dy", W.LONG), ("data", W.DWORD), ("flags", W.DWORD), ("time", W.DWORD),
                ("extra", C.c_size_t)]


class Event(C.Structure):
    _fields_ = [("type", W.DWORD), ("mouse", MouseInput)]


DOWN = {"left": 0x2, "right": 0x8, "middle": 0x20}


class Hand:
    """The pointer, moved and pressed as a hand does."""

    # How long the window takes to follow (`Mouse.pace`): without a graphics card a press and its release
    # would fall into one frame, which no hand on a desk does.
    frame = 0.1

    def __init__(self):
        self.size = U.GetSystemMetrics(0), U.GetSystemMetrics(1)
        self.at = (self.size[0] // 2, self.size[1] // 2)

    def event(self, flags, data=0, x=0, y=0):
        one = Event(0, MouseInput(int(x), int(y), data & 0xFFFFFFFF, flags, 0, 0))
        assert U.SendInput(1, C.byref(one), C.sizeof(one)) == 1, C.get_last_error()

    def put(self, x, y):
        w, h = self.size
        self.event(0x8001, x=round(x * 65535 / (w - 1)), y=round(y * 65535 / (h - 1)))
        self.at = (x, y)

    def go(self, to, steps=10):
        (x, y), (tx, ty) = self.at, to
        for i in range(1, steps + 1):
            self.put(x + (tx - x) * i / steps, y + (ty - y) * i / steps)
            time.sleep(0.015)
        time.sleep(0.12)

    def press(self, button="left"):
        self.event(DOWN[button])
        time.sleep(0.06)

    def release(self, button="left"):
        self.event(DOWN[button] * 2)
        time.sleep(0.06)

    def click(self, at, button="left", times=1, keys=()):
        self.go(at)
        for k in keys:
            send(VK[k], False)
            time.sleep(2 * self.frame)
        for _ in range(times):
            self.press(button)
            self.release(button)
        if keys:
            time.sleep(2 * self.frame)
        for k in reversed(keys):
            send(VK[k], True)
        time.sleep(0.25)

    def drag(self, start, end, button="left", keys=(), hold=0.35):
        """Presses at `start`, moves a little, then on to `end`, stays there for a moment and lets go."""
        self.go(start)
        for k in keys:
            send(VK[k], False)
            time.sleep(2 * self.frame)
        self.press(button)
        time.sleep(0.1 + 2 * self.frame)
        dx, dy = end[0] - start[0], end[1] - start[1]
        far = max(abs(dx), abs(dy), 1)
        self.go((start[0] + dx / far * min(5, far), start[1] + dy / far * min(5, far)), 3)
        time.sleep(2 * self.frame)
        self.go(end, 16)
        time.sleep(max(hold, 3 * self.frame))
        self.release(button)
        for k in reversed(keys):
            send(VK[k], True)
        time.sleep(0.25)

    def wheel(self, at, notches, keys=()):
        self.go(at)
        for k in keys:
            send(VK[k], False)
        for _ in range(abs(notches)):
            self.event(0x800, 120 if notches > 0 else -120)
            time.sleep(0.12)
        for k in reversed(keys):
            send(VK[k], True)
        time.sleep(0.3)


# Its layers do not cover one another, and the one that is blue says where the comp is on the screen.
SCENE = """
var file = new File(%(picture)s);
var shot = app.project.importFile(new ImportOptions(file)); shot.name = "Picture";
app.project.items.addFolder("Folder");
var c = app.project.items.addComp("MOUSE", 400, 300, 1, 4, 25);
function solid(color, name, w, h, x, y) {
  var s = c.layers.addSolid(color, name, w, h, 1, 4); s.property("Transform").property("Position").setValue([x, y]); return s;
}
var green = solid([0, 1, 0], "Green", 80, 60, 300, 230);
var m = green.property("Masks").addProperty("ADBE Mask Atom"); var shape = new Shape();
shape.vertices = [[15, 15], [65, 15], [65, 45], [15, 45]]; shape.closed = true; m.property("ADBE Mask Shape").setValue(shape);
var red = solid([1, 0, 0], "Red", 100, 80, 300, 80);
var p = red.property("Transform").property("Position"); p.setValueAtTime(1, [300, 80]); p.setValueAtTime(2, [300, 120]);
var tint = red.property("Effects").addProperty("ADBE Brightness & Contrast 2");
var fill = red.property("Effects").addProperty("ADBE Fill");
var t = c.layers.addText("Words"); t.name = "Words"; t.property("Transform").property("Position").setValue([30, 240]);
var blue = solid([0, 0, 1], "Blue", 60, 60, 100, 80); blue.inPoint = 0.4; blue.outPoint = 3;
c.openInViewer(); c.time = 0.6; "made";
"""
FIND = """var c = null; for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name == "MOUSE") c = app.project.item(i);
for (var i = 1; i <= c.numLayers; i++) c.layer(i).selected = false;
"""


EMPTY = """for (var i = app.project.numItems; i > 0; i--) {
  try { var it = app.project.item(i); if (!/^Eyes/.test(it.name)) it.remove(); } catch (gone) {} }
"""
SEEN = """var s = []; for (var i = 1; i <= app.project.numItems; i++) { var it = app.project.item(i);
s.push("item " + it.name + " in " + it.parentFolder.name);
if (it.name == "MOUSE") { for (var k = 1; k <= it.numLayers; k++) s.push("order " + k + " " + it.layer(k).name + " parent " + (it.layer(k).parent ? it.layer(k).parent.name : "-"));
s.push("work area " + it.workAreaStart.toFixed(2) + " to " + (it.workAreaStart + it.workAreaDuration).toFixed(2)); s.push("comp markers " + it.markerProperty.numKeys); } }
"\\n" + s.join("\\n");"""


class Mouse(Desk):
    def __init__(self, bae, picture):
        super().__init__(bae, "composition")
        self.hand, self.picture, self.folder = Hand(), picture, os.path.dirname(picture)

        # A menu inside a menu is a window of its own to Windows.
        once = self.panels.once
        self.panels.once = lambda: once() + [n for w in self.menus() for n in self.inside(w)]

    def menus(self):
        """The menus of the menu bar that are open."""
        found, window = [], None
        while window := U.FindWindowExW(None, window, "#32768", None):
            pid = W.DWORD()
            U.GetWindowThreadProcessId(window, C.byref(pid))
            if pid.value == self.bae.process.pid and U.IsWindowVisible(window):
                found.append(window)
        return found

    def inside(self, window):
        a = self.panels
        found = a.a.ElementFromHandle(window).FindAllBuildCache(4, a.a.CreateTrueCondition(), a.request)
        things = [found.GetElement(i) for i in range(found.Length)]
        places = [(e.CachedName, e.CachedBoundingRectangle) for e in things if e.CachedName]
        return [(name, r.left, r.top, r.right, r.bottom) for name, r in places]

    def scene(self):
        """The comp the mouse works in, new: whatever was left of the one before is gone."""
        self.view = None
        print("scene:", self.script(EMPTY + SCENE % {"picture": json.dumps(self.picture.replace("\\", "/"))})[:300], flush=True)

    def project(self):
        """All of it as text, and what a person sees of it: folders, the order of the layers, the work area."""
        return self.bae.tool("stage_describe", root="/", detail="full", max_chars=200000) + self.script(SEEN)

    def ready(self, select="", at=0.6):
        got = self.script(FIND + f"c.openInViewer(); c.time = {at}; {select}; 'set';")
        if "set" not in got:
            print("setup:", got[:200])
        self.settle()

    def settle(self, seconds=6):
        """Waits until the window has taken everything it was sent, and has stopped changing."""
        from PIL import ImageChops, ImageGrab

        # It answers between two pictures: what was clicked or typed before the first of these is in the
        # second one, however slow it draws.
        for _ in range(3):
            self.selection()
        time.sleep(0.3)
        before, end = ImageGrab.grab(), time.time() + seconds
        while time.time() < end:
            time.sleep(0.4)
            now = ImageGrab.grab()
            # (Above the taskbar with its clock.)
            if not ImageChops.difference(now, before).crop((0, 0, now.size[0], now.size[1] - 60)).getbbox():
                return
            before = now

    def rects(self, pattern, inside=None):
        """The places of what has a name like `pattern`, from the top, in the part of the window `inside`."""
        found, inside = [], inside and self.part(inside)
        for name, *r in self.panels.read():
            if re.search(pattern, name) and r[2] > r[0] and r[3] > r[1]:
                if inside is None or (inside[0] <= r[0] < inside[2] and inside[1] <= r[1] < inside[3]):
                    found.append((r[1], r[0], r))
        return [r for *_, r in sorted(found)]

    def part(self, inside):
        """The part of the window `inside`, given for one of 1920 x 1032 points at 100 %: the bars at the top
        keep their size in points, the panels share what there is."""
        w, h = U.GetSystemMetrics(0) / 1920, (U.GetSystemMetrics(1) - 48 * self.bae.scale()) / 1032
        s, (left, top, right, bottom) = self.bae.scale(), inside
        if bottom <= 80:
            return left * s, top * s, right * s, bottom * s
        return left * w, top * h, right * w, bottom * h

    def rect(self, pattern, inside=None, which=0):
        found = until(lambda: self.rects(pattern, inside)[which:], 6, None)
        assert found, f"nothing is named “{pattern}”" + (f" in {inside}" if inside else "")
        return found[0]

    def middle(self, pattern, inside=None, which=0):
        left, top, right, bottom = self.rect(pattern, inside, which)
        return (left + right) / 2, (top + bottom) / 2

    def row(self, item):
        """An item's row in the Project panel."""
        left, top, right, bottom = self.rect(f"^{item}$", PROJECT)
        return left + min(60, (right - left) / 2), (top + bottom) / 2

    def bar(self, layer):
        return self.rect(f"“{layer}” · Duration Bar$")

    def layer(self, layer):
        """Its name in the Timeline."""
        left, top, right, bottom = self.rect(f"^Layer \\d+ “{layer}”$")
        return left + min(40, (right - left) / 2), (top + bottom) / 2

    def comp(self, x, y):
        """Where a place in the comp is on the screen."""
        if not self.view:
            self.look()
        cx, cy, scale = self.view
        return cx + (x - 100) * scale, cy + (y - 80) * scale

    def look(self):
        from PIL import ImageGrab

        left, top, right, bottom = self.rect("^Composition$", VIEWER)
        seen = ImageGrab.grab((left, top, right, bottom)).convert("RGB")
        w, pixels = seen.size[0], list(seen.getdata())

        def around(color):
            places = [i for i, p in enumerate(pixels) if color(*p)]
            xs, ys = [i % w for i in places], [i // w for i in places]
            return (min(xs), min(ys), max(xs) + 1, max(ys) + 1) if places else None

        # Where its black ground is: that does not move with a layer, whose picture can be an old one on a
        # slow machine (a drag that was taken back).
        x0, y0, x1, y1 = around(lambda r, g, b: r == g == b == 0) or (0, 0, 1, 1)
        scale = (x1 - x0) / COMP[0]
        if abs((y1 - y0) / COMP[1] - scale) < 0.02:
            self.view = left + x0 + 100 * scale, top + y0 + 80 * scale, scale
        else:
            # (Zoomed in: not all of it is there.)
            blue = around(lambda r, g, b: b > 200 and r < 60 and g < 60)
            assert blue, "the blue layer is not to be seen"
            x0, y0, x1, y1 = blue
            self.view = left + (x0 + x1) / 2, top + (y0 + y1) / 2, (x1 - x0) / 60
        print("the comp:", [round(v, 2) for v in self.view], flush=True)

    view = None

    def pace(self):
        """How long the window takes to show a tool under the pointer as such, in seconds."""
        from PIL import ImageChops, ImageGrab

        took = []
        for tool in ("^Hand Tool", "^Brush Tool", "^Pen Tool"):
            left, top, right, bottom = self.rect(tool, (0, 45, 700, 80))
            self.hand.put(960, 600)
            self.settle()
            before = ImageGrab.grab((left, top, right, bottom)).convert("RGB")
            started = time.time()
            self.hand.put((left + right) / 2, (top + bottom) / 2)
            while time.time() < started + 5:
                now = ImageGrab.grab((left, top, right, bottom)).convert("RGB")
                if ImageChops.difference(now, before).getbbox():
                    break
            took.append(time.time() - started)
        Hand.frame = min(1.0, sorted(took)[1])
        print("the window follows after", [round(t, 2) for t in took], "s", flush=True)

    def show(self, layer, key, row):
        """Shows a property of a layer in the Timeline with its key; the places of what has a name like `row`."""
        row = f"“{layer}” · {row}"
        if not self.rects(row, TIMELINE):
            self.hand.click(self.layer(layer))
            self.settle()
            press(key)
        found = until(lambda: self.rects(row, TIMELINE), 8, None)
        if not found:
            print("the Timeline names:", [n[0] for n in self.panels.read() if TIMELINE[1] <= n[2]][:80])
        assert found, f"{key} shows nothing named “{row}” in the Timeline"
        return found

    def number(self, layer, key, name):
        """The number of a property in the Timeline: the thing of its row that begins furthest to the right of the name."""
        _, top, _, bottom = self.show(layer, key, f"{name}$")[0]
        y, high = (top + bottom) / 2, 24 * self.bae.scale()
        first, _, last, _ = self.part((262, 735, 540, 1035))
        row = [n for n in self.panels.read() if n[2] <= y <= n[4] and n[4] - n[2] < high and first <= n[1] < last]
        print("the row of", name, "names:", row, flush=True)
        assert row, f"no number beside {name}"
        return (row[0][1] + row[0][3]) / 2, y

    def tool(self, name):
        self.hand.click(self.middle(f"^{name}", (0, 45, 700, 80)))
        self.settle()

    def menu(self, *path):
        """Clicks through a menu of the menu bar: `Edit`, `Duplicate`."""
        x, y = self.middle(f"^{path[0]}$", (0, 20, 700, 50))
        self.hand.click((x, y))
        for depth, name in enumerate(path[1:]):
            self.settle()
            item = f"^{re.escape(name)}(…|\\.\\.\\.)?(\\t.*)?$"
            found = until(lambda: [n for w in self.menus() for n in self.inside(w) if re.search(item, n[0])], 6, None)
            if not found:
                self.bae.shot("menu without " + name)
                print("the menus name:", [n[0] for w in self.menus() for n in self.inside(w)], flush=True)
            assert found, f"no {name} in the menu"
            _, left, top, right, bottom = found[-1]
            # As a hand goes: straight down from the menu bar, along its line into a menu of a menu. Whatever
            # lies on another way would open instead.
            self.hand.go((left + 30, y) if depth else (x, (top + bottom) / 2))
            x, y = (left + right) / 2, (top + bottom) / 2
            self.hand.click((x, y))
        self.settle()


PROJECT = (0, 262, 320, 690)
VIEWER = (321, 100, 1600, 730)
# The size of the comp it looks at.
COMP = (400, 300)
TIMELINE = (0, 735, 1600, 1035)
CASES = []


def case(group, does, ae, want="project", select="", at=0.6, undos=1):
    """`want`: what must change: `project`, `selection`, `panels`, `picture`; a word that must come after the colon."""

    def add(do):
        CASES.append((group, does, ae, want, select, at, undos, do))
        return do

    return add


def picked(layer):
    return f'c.layer("{layer}").selected = true'


# ---- The Project panel


@case("project", "an item dragged into the composition", "a new layer on top", "project:(Layer")
def _(d):
    d.hand.drag(d.row("Picture"), d.comp(200, 150))


@case("project", "an item dragged into the timeline", "a new layer where it is dropped", "project:(Layer")
def _(d):
    x, y = d.layer("Red")
    d.hand.drag(d.row("Picture"), (x, y - 8))


@case("project", "an item dragged onto New Composition", "a comp of its size with it in", "project:(Comp")
def _(d):
    d.hand.drag(d.row("Picture"), d.middle("New Composition", (0, 680, 330, 730)))


@case("project", "an item dragged into a folder", "it is in the folder")
def _(d):
    d.hand.drag(d.row("Picture"), d.row("Folder"))


def from_explorer(d, to):
    """Drags the one file of a folder's window in the Explorer to `to`."""
    subprocess.Popen(["explorer.exe", os.path.join(d.folder, "drop")])
    explorer = until(lambda: U.FindWindowW("CabinetWClass", None), 30, "window of the Explorer")
    U.MoveWindow(explorer, 1100, 100, 780, 420, True)
    U.SetWindowPos(explorer, -1, 0, 0, 0, 0, 3)
    time.sleep(2)
    seen = until(lambda: [r for r in Panels(explorer).read() if r[0].startswith("dropped")], 20, "file in the Explorer")
    _, left, top, right, bottom = seen[-1]
    try:
        d.hand.drag(((left + right) / 2, (top + bottom) / 2), to, hold=1.0)
        d.bae.shot("dropped")
        time.sleep(1.5)
    finally:
        U.PostMessageW(explorer, 0x10, 0, 0)
        time.sleep(1)


@case("project", "a file dragged from the Explorer", "an item of the project", "project:dropped")
def _(d):
    from_explorer(d, (160, 600))


@case("project", "a file dragged from the Explorer into the composition", "an item and a layer", "project:(Layer")
def _(d):
    from_explorer(d, d.comp(200, 150))


@case("project", "a file dragged from the Explorer into the timeline", "an item and a layer", "project:(Layer")
def _(d):
    from_explorer(d, d.layer("Red"))


@case("project", "a comp double-clicked", "opens in the viewer and the timeline", "selection:Second",
      select='app.project.items.addComp("Second", 200, 100, 1, 2, 25).layers.addNull(2).name = "In the second"')
def _(d):
    d.hand.click(d.row("Second"), times=2)


# ---- The Timeline


@case("timeline", "a layer's bar dragged", "the layer is later")
def _(d):
    left, top, right, bottom = d.bar("Blue")
    y = (top + bottom) / 2
    d.hand.drag(((left + right) / 2, y), ((left + right) / 2 + 60, y))


@case("timeline", "a layer's start dragged", "it starts later, its end stays")
def _(d):
    left, top, right, bottom = d.bar("Blue")
    y = (top + bottom) / 2
    d.hand.drag((left + 1, y), (left + 70, y))


@case("timeline", "a layer's end dragged", "it ends sooner")
def _(d):
    left, top, right, bottom = d.bar("Blue")
    y = (top + bottom) / 2
    d.hand.drag((right - 2, y), (right - 70, y))


@case("timeline", "a layer dragged above another", "their order changes")
def _(d):
    x, y = d.layer("Green")
    _, to = d.layer("Red")
    d.hand.drag((x, y), (x, to - 9))


@case("timeline", "a keyframe dragged", "it is at another time", select=picked("Red"))
def _(d):
    left, top, right, bottom = d.show("Red", "U", "Position · Keyframe")[0]
    x, y = (left + right) / 2, (top + bottom) / 2
    d.hand.drag((x, y), (x + 60, y))


@case("timeline", "keyframes in a frame drawn with the mouse", "both are selected", "selection", select=picked("Red"))
def _(d):
    keys = d.show("Red", "U", "Position · Keyframe")
    assert len(keys) == 2, keys
    # Within the row: the layer's bar is above it.
    (x0, y0, _, y1), (_, _, x1, _) = keys
    y = (y0 + y1) / 2
    d.hand.drag((x0 - 25, y - 5), (x1 + 25, y + 5))


@case("timeline", "the start of the work area dragged", "the work area starts later", "project:work")
def _(d):
    left, top, right, bottom = d.rect("^Work Area$")
    y = (top + bottom) / 2
    d.hand.drag((left - 4, y), (left - 4 + 120, y))


def end_of_work_area(d, by):
    """Drags the end, a handle of its own right of what is called the work area (in the middle of the bar a
    drag moves the area, or the time where the area is the whole comp), and looks at the start and the markers."""
    left, top, right, bottom = d.rect("^Work Area$")
    y = (top + bottom) / 2
    d.hand.drag((right + 4, y), (right + 4 - by, y))
    d.settle()
    now = d.rect("^Work Area$")
    assert abs(now[0] - left) < 2, f"the start moved, too: {left} to {now[0]}"
    assert "comp markers 0" in d.project(), "there is a marker now"


@case("timeline", "the end of the work area dragged from the end of the comp", "the work area ends sooner", "project:work area")
def _(d):
    end_of_work_area(d, 120)


@case("timeline", "the end of the work area dragged in the middle", "the work area ends sooner", "project:work area", select="c.workAreaDuration = 2.5")
def _(d):
    end_of_work_area(d, 120)


@case("timeline", "the time dragged in the ruler", "the picture of that time", "selection")
def _(d):
    left, top, right, bottom = d.rect("^Time Ruler$")
    x0, _, x1, _ = d.bar("Red")
    y = (top + bottom) / 2
    d.hand.drag((x0 + (x1 - x0) * 0.15, y), (x0 + (x1 - x0) * 0.6, y))


@case("timeline", "a stopwatch clicked", "a keyframe at this time", "project", select=picked("Blue"))
def _(d):
    d.show("Blue", "S", "Scale$")
    d.hand.click(d.middle("“Blue” · Scale.*Stopwatch", TIMELINE))


# (Two steps here; how many in After Effects is still to be counted.)
@case("timeline", "a stopwatch clicked with Alt, an expression typed", "the expression drives it", "project:45", select=picked("Blue"), undos=2)
def _(d):
    d.show("Blue", "R", "Rotation$")
    d.hand.click(d.middle("“Blue” · Rotation.*Stopwatch", TIMELINE), keys=("Alt",))
    d.settle()
    d.bae.shot("expression")
    press("Ctrl+A")
    write("time*45")
    # A click elsewhere takes it.
    d.hand.click(d.comp(200, 290))


@case("timeline", "an eye clicked", "the layer is off")
def _(d):
    d.hand.click(d.middle("“Blue” · Video"))


@case("timeline", "Inverted clicked in a mask's row", "the mask is inverted", "project:inverted", select=picked("Green"))
def _(d):
    d.show("Green", "M", "Mask 1 · Inverted$")
    d.hand.click(d.middle("“Green” · Mask 1 · Inverted$", TIMELINE))


@case("timeline", "the mode of a mask picked in its row", "the mask subtracts", "project:subtract", select=picked("Green"))
def _(d):
    d.show("Green", "M", "Mask 1 · Mode")
    d.hand.click(d.middle("“Green” · Mask 1 · Mode", TIMELINE))
    d.settle()
    d.bae.shot("mask modes")
    d.hand.click(d.middle("^Subtract$"))


@case("timeline", "the pick whip dragged to a layer", "that is its parent", "project:parent")
def _(d):
    d.hand.drag(d.middle("“Words” · Parent Pick Whip"), d.layer("Blue"))


@case("timeline", "a value dragged", "it follows the mouse", select=picked("Blue"))
def _(d):
    x, y = d.number("Blue", "T", "Opacity")
    d.hand.drag((x, y), (x - 40, y))


@case("timeline", "a value clicked and typed over", "the number typed", "project:37", select=picked("Blue"))
def _(d):
    d.hand.click(d.number("Blue", "T", "Opacity"))
    d.settle()
    press("Ctrl+A")
    # (As a hand types: the window draws between two keys.)
    for digit in "37":
        write(digit)
        d.settle(2)
    press("Enter")


@case("timeline", "a layer clicked with the right button", "its menu", "panels:Transform")
def _(d):
    before = d.panels.read()
    d.hand.click(d.layer("Blue"), "right")
    time.sleep(0.8)
    print("the layer's menu:", [n[1:] for n in names(before, d.panels.read()) if n[0] == "+"], flush=True)


@case("timeline", "a line of the right button's menu that lies over the Project panel", "the layers have it", "project:guide",
      select=picked("Blue") + "; " + picked("Green"))
def _(d):
    d.hand.click(d.layer("Blue"), "right")
    at = d.middle("^Guide Layer$")
    left, top, right, bottom = d.part(PROJECT)
    assert left <= at[0] < right and top <= at[1] < bottom, f"the line is at {at}, not over the Project panel"
    d.hand.click(at)


@case("menu", "Layer ▸ Guide Layer after a click on the composition's tab", "the layer has it", "project:guide", select=picked("Blue"))
def _(d):
    d.hand.click(d.middle("^Composition MOUSE$", (321, 80, 1600, 125)))
    d.menu("Layer", "Guide Layer")


def closes(d, close):
    """Opens the layer's menu, lets `close` close it."""
    d.hand.click(d.layer("Blue"), "right")
    assert until(lambda: d.rects("^Pre-compose"), 6, None), "no menu"
    d.settle()
    close()
    started = time.time()
    while d.rects("^Pre-compose"):
        assert time.time() < started + 10, "the menu is still there after 10 seconds"
        time.sleep(0.2)
    print(f"the menu is gone after {time.time() - started:.1f} s", flush=True)


@case("timeline", "Esc in a menu of the right button", "closes it", "selection:Blue")
def _(d):
    closes(d, lambda: press("Esc"))


@case("timeline", "a click beside a menu of the right button", "closes it", "selection:Blue")
def _(d):
    closes(d, lambda: d.hand.click(d.middle("^Preview$", (1600, 80, 1920, 120))))


# ---- Empty places (docs/reference/ae/interaction/empty-places.md)


def clicked_empty(d, select, places):
    """A click on each of these places, from the same selection: nothing in the comp may be selected after it."""
    for what, at in places:
        d.script(FIND + select + "; 'set';")
        d.settle(2)
        before = json.loads(d.selection())
        assert before["layers"], f"nothing was selected before {what}"
        d.hand.click(at)
        left = until(lambda: not any(json.loads(d.selection())[k] for k in ("layers", "properties", "keyframes")), 4, None)
        assert left, f"still selected after a click on {what} {at}: {json.loads(d.selection())}"


def middle(box):
    left, top, right, bottom = box
    return (left + right) / 2, (top + bottom) / 2


POSITION = 'var l = c.layer("Red"), p = l.property("Transform").property("Position"); l.selected = true; p.setSelectedAtKey(1, true)'


@case("empty", "the empty parts of a property's row clicked", "nothing is selected", "selection", select=picked("Red"))
def _(d):
    left, top, right, bottom = d.show("Red", "P", "Position$")[0]
    y, unit = (top + bottom) / 2, d.bae.scale()
    parent, graph = d.rect("“Red” · Parent & Link$"), d.bar("Red")
    clicked_empty(d, POSITION, [
        # (The arrows of its keyframes are in the columns of the eye, the speaker and the solo switch.)
        ("the lock's column", (middle(d.rect("“Red” · Lock$"))[0], y)), ("the number's column", (left - 45 * unit, y)),
        ("the parent's column", (middle(parent)[0], y)), ("the top of the row there", (middle(parent)[0], top + 2 * unit)),
        ("the end of the outline", (parent[2] + 8 * unit, y)), ("the time graph", (graph[2] - 30 * unit, y))])


@case("empty", "a frame drawn from the empty part of a property's row", "the property and its keyframes are selected", "selection:keyframes", select=picked("Blue"))
def _(d):
    left, top, right, bottom = d.show("Red", "P", "Position$")[0]
    d.script(FIND + picked("Blue") + "; 'set';")
    d.settle(2)
    x, y = middle(d.rect("“Red” · Parent & Link$"))[0], (top + bottom) / 2
    d.hand.drag((x, y), (x - 60 * d.bae.scale(), y + 3))
    now = json.loads(d.selection())
    assert len(now["layers"]) == 1 and len(now["properties"]) == 1 and len(now["keyframes"]) == 2, now
    print("selected by the frame:", now, flush=True)


@case("empty", "the empty parts of a layer's row clicked", "nothing is selected", "selection", select=picked("Red"))
def _(d):
    unit, box = d.bae.scale(), d.bar("Blue")
    y, eye, solo, parent = middle(box)[1], d.rect("“Blue” · Video$"), d.rect("“Blue” · Solo$"), d.rect("“Blue” · Parent & Link$")
    clicked_empty(d, picked("Red"), [
        ("no speaker there", ((eye[2] + solo[0]) / 2, y)), ("the end of the outline", (parent[2] + 8 * unit, y)),
        ("the time graph behind the bar", (box[2] + 40 * unit, y))])


@case("empty", "below the layers clicked", "nothing is selected", "selection", select=picked("Red"))
def _(d):
    lowest = max(r[3] for r in d.rects(" · Duration Bar$"))
    unit, parent = d.bae.scale(), d.rect("“Red” · Parent & Link$")
    clicked_empty(d, picked("Red"), [
        ("the names", (d.layer("Red")[0], lowest + 25 * unit)), ("the parent's column", (middle(parent)[0], lowest + 25 * unit)),
        ("the time graph", (middle(d.bar("Red"))[0], lowest + 25 * unit))])


@case("empty", "beside the composition clicked", "nothing is selected", "selection", select=picked("Red"))
def _(d):
    left, top, right, bottom = d.rect("^Composition$", VIEWER)
    clicked_empty(d, POSITION, [("the grey on the left", ((left + d.comp(0, 0)[0]) / 2, (top + bottom) / 2)), ("in the comp", d.comp(200, 160))])


# ---- Effects


@case("effects", "an effect double-clicked", "the selected layer has it", "project:Tint", select=picked("Blue"))
def _(d):
    d.find_effect("Tint")
    d.hand.click(d.middle("Tint$", RIGHT), times=2)


@case("effects", "an effect dragged onto a layer in the timeline", "that layer has it", "project:Tint")
def _(d):
    d.find_effect("Tint")
    d.hand.drag(d.middle("Tint$", RIGHT), d.layer("Blue"))


@case("effects", "an effect dragged onto a layer in the composition", "that layer has it", "project:Tint")
def _(d):
    d.find_effect("Tint")
    d.hand.drag(d.middle("Tint$", RIGHT), d.comp(100, 80))


@case("effects", "a number of an effect dragged", "the effect follows", "project", select=picked("Red"))
def _(d):
    d.effect_controls()
    _, y = d.middle("^Opacity$", (0, 100, 320, 725), -1)
    x, wide = d.part((196, 100, 320, 725))[0], 30 * d.bae.scale()
    d.hand.drag((x, y), (x - wide, y))


@case("effects", "a color swatch clicked, a color typed", "the effect has that color", "project", select=picked("Red"))
def _(d):
    d.effect_controls()
    # The swatch is right of the name, in the column of the values.
    _, y = d.middle("^Color$", (0, 100, 320, 725), -1)
    before = d.panels.read()
    d.hand.click((d.part((196, 100, 320, 725))[0], y))
    d.settle()
    d.bae.shot("color picker")
    print("the picker names:", [n[1:] for n in names(before, d.panels.read()) if n[0] == "+"], flush=True)
    d.hand.click(d.middle("^Hex Color$"))
    press("Ctrl+A")
    write("00ff80")
    press("Tab")
    time.sleep(0.4)
    d.hand.click(d.middle("^OK$"))


@case("effects", "the switch of an effect clicked", "the effect is off", "project", select=picked("Red"))
def _(d):
    d.effect_controls()
    d.hand.click(d.middle("Fill · Effect$"))


# ---- The Composition panel


@case("viewer", "a layer dragged", "it is moved")
def _(d):
    d.hand.drag(d.comp(100, 80), d.comp(140, 110))


@case("viewer", "a corner dragged", "the layer is larger", select=picked("Blue"))
def _(d):
    d.hand.drag(d.comp(130, 110), d.comp(150, 130))


@case("viewer", "turned with the rotation tool", "the layer is turned", select=picked("Blue"))
def _(d):
    d.tool("Rotation Tool")
    try:
        d.hand.drag(d.comp(115, 80), d.comp(100, 105))
    finally:
        d.tool("Selection Tool")


@case("viewer", "a point of a mask dragged", "the mask has another shape", "project", select='c.layer("Green").property("Masks").property(1).selected = true')
def _(d):
    # The mask begins 15 pixels inside of the layer.
    d.hand.drag(d.comp(275, 215), d.comp(268, 208))


@case("viewer", "a text layer double-clicked and typed", "the text is another", "project:Hello")
def _(d):
    before = d.panels.read()
    d.hand.click(d.comp(45, 235), times=2)
    d.settle(20)
    d.bae.shot("text double-clicked")
    print("the double-click names:", names(before, d.panels.read())[:30], flush=True)
    press("Ctrl+A")
    write("Hello")
    d.tool("Selection Tool")


@case("viewer", "the wheel", "zooms at the pointer", "picture")
def _(d):
    d.hand.wheel(d.comp(200, 150), 2)


@case("viewer", "Space held and dragged", "moves the view", "picture")
def _(d):
    d.hand.drag(d.comp(200, 150), d.comp(230, 190), keys=("Space",))
    # (While it plays it is not asked: without a graphics card it has no time to answer.)
    from PIL import ImageChops, ImageGrab

    clock = tuple(map(int, d.part((0, 760, 95, 792))))
    before = ImageGrab.grab(clock)
    time.sleep(1.5)
    if ImageChops.difference(before, ImageGrab.grab(clock)).getbbox():
        press("Space")
        time.sleep(3)
        raise AssertionError("it plays")


@case("viewer", "the middle button dragged", "moves the view", "picture")
def _(d):
    d.hand.drag(d.comp(200, 150), d.comp(230, 190), "middle")


@case("viewer", "a rectangle drawn with nothing selected", "a shape layer", "project:Shape Layer")
def _(d):
    d.tool("Rectangle Tool")
    try:
        d.hand.drag(d.comp(160, 130), d.comp(230, 180))
    finally:
        d.tool("Selection Tool")


# ---- Menus


@case("menu", "Edit ▸ Duplicate", "a copy of the layer", select=picked("Blue"))
def _(d):
    d.menu("Edit", "Duplicate")


@case("menu", "Edit ▸ Split Layer", "two layers", select=picked("Blue"), at=1.2)
def _(d):
    d.menu("Edit", "Split Layer")


@case("menu", "Edit ▸ Select All", "all layers are selected", "selection")
def _(d):
    d.hand.click(d.layer("Blue"))
    d.menu("Edit", "Select All")


@case("menu", "Edit ▸ Cut", "the layer is gone", select=picked("Blue"))
def _(d):
    d.menu("Edit", "Cut")


@case("menu", "Edit ▸ Clear", "the layer is gone", select=picked("Blue"))
def _(d):
    d.menu("Edit", "Clear")


@case("menu", "Layer ▸ New ▸ Null Object", "a null", "project:Null")
def _(d):
    d.menu("Layer", "New", "Null Object")


@case("menu", "Composition ▸ Add to Render Queue, then Render", "a file is written", "rendered")
def _(d):
    d.menu("Composition", "Add to Render Queue")
    time.sleep(2)
    d.bae.shot("render queue")
    d.hand.click(d.middle("^Render$"))


RIGHT = (1600, 140, 1920, 1035)


def find_effect(self, name):
    """Opens Effects & Presets at the right and types into its search field, which is under the name."""
    header = self.rect("^Effects & Presets$", RIGHT)
    if not self.rects("^. Animation Presets|^3D Channel", RIGHT):
        self.hand.click((header[0] + 60, (header[1] + header[3]) / 2))
        self.settle()
        header = self.rect("^Effects & Presets$", RIGHT)
    self.hand.click((header[0] + 60, header[3] + 14))
    self.settle()
    press("Ctrl+A")
    write(name)
    self.settle()
    self.bae.shot("found effects")
    print("the panel names:", [n[0] for n in self.panels.read() if n[1] >= RIGHT[0] and n[2] > header[3]][:20], flush=True)


def effect_controls(self):
    """Has the Effect Controls in front."""
    inside = (0, 100, 320, 725)
    if not self.rects("· Effect$", inside):
        press("F3")
        until(lambda: self.rects("· Effect$", inside), 8, None)
    if not self.rects("· Effect$", inside):
        press("F3")
        until(lambda: self.rects("· Effect$", inside), 8, None)
    print("Effect Controls names:", [n[0] for n in self.panels.read() if n[1] < 320 and 100 <= n[2] < 725][:60], flush=True)


Mouse.find_effect, Mouse.effect_controls = find_effect, effect_controls


# What everybody does all day: what a release is tried with (`--often`).
OFTEN = {
    "an item dragged into the timeline", "an item dragged into a folder", "a file dragged from the Explorer",
    "a comp double-clicked", "a layer's bar dragged", "a layer's end dragged", "a layer dragged above another",
    "a keyframe dragged", "the end of the work area dragged from the end of the comp", "the time dragged in the ruler",
    "a stopwatch clicked", "an eye clicked", "Inverted clicked in a mask's row", "a value dragged", "a value clicked and typed over",
    "a click beside a menu of the right button", "a line of the right button's menu that lies over the Project panel",
    "an effect dragged onto a layer in the timeline",
    "a color swatch clicked, a color typed", "a layer dragged", "a text layer double-clicked and typed",
    "the wheel", "Space held and dragged", "the middle button dragged", "Layer ▸ New ▸ Null Object",
}


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument("out")
    p.add_argument("project")
    p.add_argument("--often", action="store_true", help="what is done most alone")
    p.add_argument("--only", help="groups or words of what is done, with commas")
    p.add_argument("--part", help="2/3: the second third")
    a = p.parse_args()
    out = os.path.abspath(a.out)
    os.makedirs(os.path.join(out, "drop"), exist_ok=True)
    from PIL import Image, ImageChops, ImageGrab

    picture = os.path.join(out, "picture.png")
    Image.new("RGB", (120, 90), (255, 140, 0)).save(picture)
    Image.new("RGB", (64, 64), (0, 200, 200)).save(os.path.join(out, "drop", "dropped.png"))
    # (Without a graphics card it would draw frames for the memory for minutes, whenever nothing happens.)
    bae = Bae(os.path.abspath(a.exe), out, {"previews.cache_frames_when_idle": False}, "info,bae::clicks=debug,bae::viewer::input=debug")
    until(bae.endpoint, 60, "endpoint")
    bae.prepared()
    bae.front()
    d = Mouse(bae, picture)
    print("comps:", d.open(os.path.abspath(a.project)))
    bae.front()
    d.scene()
    until(lambda: d.rects("“Blue” · Duration Bar$"), 30, "layer in the Timeline")
    d.ready()
    bae.shot("scene")
    named = d.panels.read()
    print("the window names", len(named), "things:")
    for n in named:
        print("   ", n)
    d.pace()
    results = Results()
    print(d.project()[:5000], flush=True)
    cases = [c for c in CASES if not a.only or any(w in (c[0], *c[1].split()) or w in c[1] for w in a.only.split(","))]
    if a.often:
        assert OFTEN <= {c[1] for c in CASES}, OFTEN - {c[1] for c in CASES}
        cases = [c for c in cases if c[1] in OFTEN]
    if a.part:
        i, n = map(int, a.part.split("/"))
        cases = cases[len(cases) * (i - 1) // n : len(cases) * i // n]
    for group, does, ae, want, select, at, undos, do in cases:
        want, _, word = want.partition(":")
        good, back, text, began = False, "-", "", time.time()
        try:
            d.view = None
            d.ready(select, at)
            was, before, rows, shown = d.project(), d.selection(), d.panels.read(), ImageGrab.grab()
            do(d)
            end = time.time() + (25 if want == "rendered" else 5)
            while time.time() < end and want in ("project", "selection"):
                if (d.project(), d.selection())[want == "selection"] != (was, before)[want == "selection"]:
                    break
                time.sleep(0.25)
            d.settle(3)
            now, picks = d.project(), d.selection()
            bae.shot(re.sub(r"\W+", "_", does))
            of = {"project": lines(was, now), "selection": lines(before, picks)}
            if want == "panels":
                of["panels"] = names(rows, d.panels.read())
            if want == "picture":
                # (What is on the screen is seconds old without a graphics card.)
                left, top, right, bottom = d.rect("^Composition$", VIEWER)
                box = (left, top, right, bottom)

                def changed():
                    return ImageChops.difference(shown.crop(box).convert("RGB"), ImageGrab.grab(box).convert("RGB")).getbbox()

                other = until(changed, 20, None)
                of["picture"] = [f"pixels in {other}"] if other else []
            if want == "rendered":
                time.sleep(15)
                bae.shot("rendered")
                of["rendered"] = [x for x in d.selection().splitlines()[:3]]
                print("the window names:", [n[0] for n in d.panels.read()][:300])
            seen = of[want]
            good = bool(seen) and (not word or any(word in x and x[0] == "+" for x in seen))
            if want != "project" and want != "rendered" and of["project"] and "Second" not in does:
                good = good and not of["project"]
            text = "; ".join(f"{k}: {v[:6]}" for k, v in of.items() if v) or "nothing changed"
            if now != was:
                for i in range(1, 7):
                    press("Ctrl+Z")
                    # (A slow machine is given time: a second press would count as a step.)
                    if until(lambda: d.project() == was, 5, None):
                        break
                    print(f"not as before after {i} times Ctrl+Z:", lines(was, d.project())[:6], flush=True)
                same = d.project() == was
                back = f"{i} undo" if same else "undo does not bring it back"
                good = good and same and i <= undos
                if not same:
                    # Another panel may have the keys: does it then?
                    press("Esc")
                    d.hand.click(d.middle("^Preview$", (1600, 80, 1920, 120)))
                    press("Ctrl+Z")
                    d.settle(2)
                    back += ", but from another panel" if d.project() == was else ""
                    d.scene()
        except Exception as e:  # noqa: BLE001
            text += " | " + repr(e)[:300]
            bae.shot("error_" + re.sub(r"\W+", "_", does))
        results.add(good, f"{group} | {does} | After Effects: {ae} | {back} | {time.time() - began:.0f} s | {text[:700]}")
        if bae.process.poll() is not None:
            results.add(False, f"BAE ended with {bae.process.poll()}")
            break
        press("Esc")
        if d.rects("^Pre-compose"):
            d.hand.click(d.middle("^Preview$", (1600, 80, 1920, 120)))
    results.end(bae)


if __name__ == "__main__":
    main()
