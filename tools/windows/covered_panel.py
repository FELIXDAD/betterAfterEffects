"""A floating panel, a menu or a dialog over an extension panel: only what is under it goes (Windows, #2273).

    python tools/windows/covered_panel.py path/to/bae.exe out_folder [project.aep]

Two extension panels, one green and one blue, are opened as a person does. They float in BAE's window, the
second over the first. What is to be seen of each is counted on the screen, and each counts the clicks it
gets: a click where the other one lies is the other one's, and none reaches a page while a dialog is open.
See bae_window.py: only for a computer nobody uses.
"""

import os
import shutil
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import HOME_NEW_PROJECT, U, Bae, Results, click, until  # noqa: E402
from panel_checks import unsigned  # noqa: E402
from press_keys import press  # noqa: E402
from use_mouse import Mouse  # noqa: E402

COLORS = {"green": (0, 255, 0), "blue": (0, 0, 255)}
SIDE = 260
MANIFEST = """<?xml version="1.0" encoding="UTF-8"?>
<ExtensionManifest Version="7.0" ExtensionBundleId="org.bae.cover" ExtensionBundleVersion="1.0.0">
  <ExtensionList>{list}</ExtensionList>
  <ExecutionEnvironment>
    <HostList><Host Name="AEFT" Version="[16.0,99.9]"/></HostList><LocaleList><Locale Code="All"/></LocaleList>
    <RequiredRuntimeList><RequiredRuntime Name="CSXS" Version="9.0"/></RequiredRuntimeList>
  </ExecutionEnvironment>
  <DispatchInfoList>{info}</DispatchInfoList>
</ExtensionManifest>"""
INFO = """<Extension Id="org.bae.cover.{name}"><DispatchInfo>
  <Resources><MainPath>./{name}.html</MainPath></Resources><Lifecycle><AutoVisible>true</AutoVisible></Lifecycle>
  <UI><Type>Panel</Type><Menu>Cover {name}</Menu><Geometry><Size><Height>{side}</Height><Width>{side}</Width></Size></Geometry></UI>
</DispatchInfo></Extension>"""
PAGE = """<!doctype html><meta charset="utf-8"><style>html, body {{ margin: 0; height: 100%; background: rgb{color}; }}</style>
<script>var n = 0, file = {file}; cep.fs.writeFile(file, "0");
addEventListener("mousedown", function () {{ cep.fs.writeFile(file, String(++n)); }});</script>"""


def make(home):
    folder = os.path.join(home, "data", "CEP", "extensions", "org.bae.cover")
    os.makedirs(os.path.join(folder, "CSXS"))
    with open(os.path.join(folder, "CSXS", "manifest.xml"), "w", encoding="utf-8") as file:
        file.write(MANIFEST.format(list="".join(f'<Extension Id="org.bae.cover.{n}" Version="1.0.0"/>' for n in COLORS),
                                   info="".join(INFO.format(name=n, side=SIDE) for n in COLORS)))
    for name, color in COLORS.items():
        with open(os.path.join(folder, f"{name}.html"), "w", encoding="utf-8") as file:
            file.write(PAGE.format(color=color, file=repr(os.path.join(folder, name + ".txt"))))
    return folder


class Screen:
    """What is to be seen of the two pages."""

    def __init__(self):
        from PIL import ImageGrab

        self.picture = ImageGrab.grab().convert("RGB")

    def of(self, name):
        """The box around the page's color (left, top, right, bottom), and how many pixels have it."""
        r, g, b = self.picture.split()
        wanted = COLORS[name]
        is_it = [channel.point(lambda v, w=w: 255 if v == w else 0) for channel, w in zip((r, g, b), wanted)]
        from PIL import ImageChops

        both = ImageChops.multiply(ImageChops.multiply(is_it[0], is_it[1]), is_it[2])
        return both.getbbox(), both.histogram()[255]

    def is_at(self, name, at):
        return self.picture.getpixel((int(at[0]), int(at[1]))) == COLORS[name]


def common(a, b):
    """How many pixels two boxes have in common."""
    return max(0, min(a[2], b[2]) - max(a[0], b[0])) * max(0, min(a[3], b[3]) - max(a[1], b[1]))


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    results, out = Results(), os.path.abspath(sys.argv[2])
    kept = os.path.join(out, "home")
    shutil.rmtree(kept, ignore_errors=True)
    os.makedirs(os.path.join(kept, "config"))
    folder = make(kept)
    before = unsigned("1")
    try:
        bae = Bae(os.path.abspath(sys.argv[1]), out, home=kept)
        until(bae.endpoint, 60, "endpoint")
        bae.prepared()
        bae.front()
        click(*bae.at_points(HOME_NEW_PROJECT))
        time.sleep(6)
        look(bae, results, folder)
    finally:
        unsigned(before)
    results.end(bae)


def look(bae, results, folder):
    mouse, scale = Mouse(bae, ""), bae.scale()
    whole = (SIDE * scale) ** 2

    def clicks(name):
        with open(os.path.join(folder, name + ".txt"), encoding="utf-8") as file:
            return int(file.read() or 0)

    def seen(shot):
        time.sleep(2)
        mouse.settle()
        bae.shot(shot)
        return Screen()

    for name in COLORS:
        mouse.menu("Window", "Extensions", f"Cover {name}")
        assert until(lambda n=name: Screen().of(n)[1] > 1000, 60, None), f"the {name} page is not there"
    screen = seen("the second over the first")
    (green, greens), (blue, blues) = screen.of("green"), screen.of("blue")
    print("green", green, greens, "blue", blue, blues, "of", whole, flush=True)
    results.add(abs(blues - whole) < whole * 0.1, f"the panel on top is whole: {blues} of {whole:.0f} pixels")

    # The one on top by its title bar, so that it has a corner of the other.
    def move(page, dx, dy):
        """By its window's title bar, which is above the row of tabs above the page."""
        title = (page[2] - 40 * scale, page[1] - 41 * scale)
        mouse.hand.drag(title, (title[0] + dx, title[1] + dy))

    move(blue, green[0] + SIDE * scale / 2 - blue[0], green[1] + SIDE * scale / 2 - blue[1])
    screen = seen("over a corner")
    (green, greens), (blue, blues) = screen.of("green"), screen.of("blue")
    side = SIDE * scale
    green = (green[0], green[1], green[0] + side, green[1] + side)
    hidden = whole - greens
    print("green", green, greens, "blue", blue, blues, flush=True)
    results.add(blues > whole * 0.9, f"the panel on top is whole: {blues} of {whole:.0f} pixels")
    # (The title bar and the tab above the blue page are over the green one, too.)
    least = common(green, blue)
    results.add(least > whole * 0.05 and least * 0.95 <= hidden <= least + side * 90 * scale,
                f"the one below misses what is under it, and no more: {hidden:.0f} pixels, {least} under the page")

    free, over = (green[0] + 20 * scale, green[1] + 20 * scale), (green[2] - 20 * scale, green[3] - 20 * scale)
    results.add(screen.is_at("green", free) and screen.is_at("blue", over), "each has its place on the screen")
    click(*over)
    time.sleep(2)
    results.add((clicks("green"), clicks("blue")) == (0, 1), f"a click where both are is the upper one's: green {clicks('green')}, blue {clicks('blue')}")
    click(*free)
    time.sleep(2)
    results.add((clicks("green"), clicks("blue")) == (1, 1), f"a click beside it is the lower one's: green {clicks('green')}, blue {clicks('blue')}")

    # The menu of the upper panel, which lies over its page.
    screen = seen("before the menu")
    top = "blue" if screen.of("blue")[1] > whole * 0.9 else "green"
    full = screen.of(top)[1]
    mouse.hand.click(mouse.middle(f"^Cover {top} · Panel Menu$"))
    screen = seen("a menu over the page")
    left = screen.of(top)[1]
    results.add(full * 0.1 < left < full - 500, f"under a menu: {left} of {full} pixels of the page are left")
    press("Esc")
    results.add(seen("the menu is gone").of(top)[1] == full, "without the menu it is whole again")

    # A dialog in the middle of the window, which has a part of each page.
    screen, middle = Screen(), bae.at((0.5, 0.5))[0]
    for name, side in (("blue", 1), ("green", -1)):
        page = screen.of(name)[0]
        page = (page[0], page[1], page[0] + SIDE * scale, page[1] + SIDE * scale)
        move(page, middle + side * 330 * scale - (page[0] + page[2]) / 2, 0)
        time.sleep(1)
    counted = clicks("green"), clicks("blue")
    press("Ctrl+N")
    assert until(lambda: [n for n in mouse.panels.once() if n[0] == "Composition Settings"], 30, None), "no dialog"
    screen = seen("a dialog")
    there = {n: screen.of(n) for n in COLORS}
    results.add(all(count > 1000 for _, count in there.values()), f"with a dialog open the pages stay in sight: {there}")
    for name, (box, _) in there.items():
        at = next(((x, y) for y in range(box[1] + 5, box[3], 9) for x in range(box[0] + 5, box[2], 9) if screen.is_at(name, (x, y))), None)
        click(*at)
        time.sleep(1)
    results.add((clicks("green"), clicks("blue")) == counted, "a page takes no click under a dialog")
    results.add(bool([n for n in mouse.panels.once() if n[0] == "Composition Settings"]), "the dialog is still open")
    press("Esc")
    time.sleep(2)
    screen = seen("the dialog is gone")
    at = next((x, y) for y in range(green_top(screen), green_top(screen) + 200, 9) for x in range(screen.of("green")[0][0] + 5, screen.of("green")[0][2], 9)
              if screen.is_at("green", (x, y)))
    click(*at)
    time.sleep(2)
    results.add(clicks("green") == counted[0] + 1, "and takes them again without it")


def green_top(screen):
    return screen.of("green")[0][1] + 5


if __name__ == "__main__":
    main()
