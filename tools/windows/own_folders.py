"""BAE's own folders for plug-ins and scripts, and those of After Effects, in the real window (Windows).

    python tools/windows/own_folders.py path/to/bae.exe out_folder project.aep

On a computer without After Effects: a plug-in, a script and a panel are put into the folders beside
bae.exe, and one plug-in beside bae.exe itself, where BAE does not look. The first are in the menus and
work, for the last there is a line with a link that opens the folder. The package is unpacked once more
over it all: what was put in is still there. Then two After Effects are "installed", 2025 and 2026, each
with a plug-in and a script of its own: both are found, and 2025's also once 2026 is only empty folders.

BAE_PACKAGE names the package (BAE-*-windows.zip); without it the folder of bae.exe is copied, and
nothing is unpacked again. Needs rustc for the plug-ins (test_plug_in.rs). See bae_window.py: only for a
computer nobody uses.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import ESC, HOME_NEW_PROJECT, U, Results, click, press, start, until  # noqa: E402
from quiet_scripts import windows  # noqa: E402
from use_mouse import Mouse  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
ADOBE = os.path.join(os.environ.get("ProgramFiles", r"C:\Program Files"), "Adobe")
CATEGORY = "BAE Test"
SCRIPT = 'app.project.items.addComp("MADE BY A SCRIPT", 100, 80, 1, 2, 25);'
PANEL = "var w = this; w.add('statictext', undefined, 'The panel is open'); w.layout.layout(true);"
# A layer that fills the comp, selected: the menu puts the effect on it.
SCENE = """var c = app.project.items.addComp("OWN", 640, 360, 1, 5, 30);
var l = c.layers.addSolid([0, 0, 0], "Solid", 640, 360, 1); c.openInViewer(); l.selected = true; c.name;"""


def plug_in(name, color, to, *more):
    """A plug-in with an effect called `name` that paints in `color`, as the file `to`; `more` for rustc."""
    os.makedirs(os.path.dirname(to), exist_ok=True)
    # (Not in the repo: there rustc is the one of rust-toolchain.toml, which would be fetched first.)
    work = tempfile.mkdtemp()
    subprocess.run(["rustc", "--edition", "2024", "--crate-type", "cdylib", "-C", "panic=abort", *more, "-o", "made.aex",
                    os.path.join(HERE, "test_plug_in.rs")], cwd=work, check=True,
                   env={**os.environ, "PLUG_IN_NAME": name, "PLUG_IN_COLOR": ",".join(map(str, color))})
    shutil.copy(os.path.join(work, "made.aex"), to)
    shutil.rmtree(work, ignore_errors=True)


def put(to, text):
    os.makedirs(os.path.dirname(to), exist_ok=True)
    with open(to, "w", encoding="utf-8") as file:
        file.write(text)


def unpack(package, to):
    """As a person does it, over what is there. Ends the test where it fails."""
    # (Started from PowerShell 7 this one would load that one's modules, which it cannot run.)
    own = {name: value for name, value in os.environ.items() if name.upper() != "PSMODULEPATH"}
    subprocess.run(["powershell", "-NoProfile", "-Command",
                    "$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; "
                    f"Expand-Archive -Force -LiteralPath '{package}' -DestinationPath '{to}'"], check=True, env=own)


def contents(files):
    return {name: open(name, "rb").read() if os.path.isfile(name) else None for name in files}


class Person:
    """Someone at the window of a BAE that was started with a new project."""

    def __init__(self, exe, out, settings=None):
        self.bae = start(exe, out, settings)
        self.mouse = Mouse(self.bae, "")

    def items(self, *path):
        """What the menu at `path` has, from the top: (name, left, top, right, bottom)."""
        self.mouse.menu(*path)
        time.sleep(1.5)
        # A menu in a menu is farther to the right than it.
        menus = [m for m in map(self.mouse.inside, self.mouse.menus()) if m]
        found = max(menus, key=lambda m: min(n[1] for n in m), default=[])
        self.bae.shot("menu " + " ".join(path))
        for _ in range(4):
            press(ESC)
            time.sleep(0.3)
        return sorted(found, key=lambda n: n[2])

    def effects(self, wanted):
        """The effects of the test's category, once they are the `wanted` ones or after a while: plug-ins
        are read while BAE goes on."""
        seen = []

        def there():
            seen[:] = []
            if any(n[0] == CATEGORY for n in self.items("Effect")):
                seen[:] = sorted(n[0] for n in self.items("Effect", CATEGORY))
            return seen == wanted

        until(there, 60, None)
        return seen

    def scripts(self):
        """File > Scripts, in its sections."""
        sections, below = [], None
        for name, _, top, _, bottom in self.items("File", "Scripts"):
            # (A line between two items is as high as a third of one.)
            if below is None or top - below > 2:
                sections.append([])
            sections[-1].append(name)
            below = bottom
        return sections

    def end(self):
        self.bae.process.kill()
        self.bae.process.wait(30)
        time.sleep(2)


def painted(color):
    """How much of the middle of the screen has `color`."""
    from PIL import ImageGrab

    picture = ImageGrab.grab().convert("RGB")
    w, h = picture.size
    part = picture.crop((w // 4, h // 6, w * 3 // 4, h // 2))
    near = sum(1 for p in part.getdata() if all(abs(a - b) < 12 for a, b in zip(p, color)))
    return near / (part.size[0] * part.size[1])


def without_after_effects(results, program, package, out):
    beside = lambda *path: os.path.join(program, *path)  # noqa: E731
    color = (230, 40, 200)
    plug_in("BAE Own", color, beside("Plug-ins", "own.aex"))
    plug_in("BAE Astray", (10, 200, 40), beside("astray.aex"))
    put(beside("Plug-ins", "README.txt"), "of a plug-in the user put there")
    put(beside("Scripts", "own script.jsx"), SCRIPT)
    put(beside("Scripts", "ScriptUI Panels", "own panel.jsx"), PANEL)
    mine = [beside("Plug-ins", "own.aex"), beside("Plug-ins", "README.txt"), beside("astray.aex"),
            beside("Scripts", "own script.jsx"), beside("Scripts", "ScriptUI Panels", "own panel.jsx")]
    before = contents(mine)

    me = Person(beside("bae.exe"), os.path.join(out, "own"))
    bae, mouse = me.bae, me.mouse
    # The line comes when the welcome page goes.
    there = set(windows())
    click(*bae.at_points(HOME_NEW_PROJECT))
    link = until(lambda: mouse.rects("^Show the Folder$"), 40, None)
    said = [n[0] for n in mouse.panels.read() if "beside the BAE program" in n[0]]
    bae.shot("astray")
    results.add(bool(link) and any("1 plug-in" in s for s in said), f"a plug-in beside bae.exe is told: {said}")
    if link:
        left, top, right, bottom = link[0]
        mouse.hand.click(((left + right) / 2, (top + bottom) / 2))

        def explorer():
            return [(w, *what) for w, what in windows().items() if w not in there and what[0] == "CabinetWClass"]

        shown = until(explorer, 30, None) or []
        time.sleep(2)
        bae.shot("folder")
        name = os.path.basename(program)
        results.add(any(name in title for *_, title in shown), f"its link opens the folder {name}: {shown}")
        for window, *_ in shown:
            U.PostMessageW(window, 0x0010, 0, 0)
        time.sleep(1)
        bae.front()
    bae.prepared()

    print("scene:", bae.tool("script_run", source=SCENE)[:200], flush=True)
    mouse.settle()
    names = me.effects(["BAE Own"])
    results.add(names == ["BAE Own"], f"Effect > {CATEGORY} has the plug-in of Plug-ins, not the one beside bae.exe: {names}")
    results.add(painted(color) < 0.01, "nothing is painted yet")
    if "BAE Own" in names:
        mouse.menu("Effect", CATEGORY, "BAE Own")
        until(lambda: painted(color) > 0.2, 60, None)
        bae.shot("painted")
        results.add(painted(color) > 0.2, f"its effect paints the layer: {painted(color):.0%} of the middle")

    sections = me.scripts()
    results.add([s for s in sections if "own script.jsx" in s] == [["own script.jsx"]],
                f"File > Scripts has the script, in a section of its own: {sections}")
    mouse.menu("File", "Scripts", "own script.jsx")
    made = until(lambda: "MADE BY A SCRIPT" in bae.tool("stage_describe", root="/", detail="full", max_chars=60000), 30, None)
    results.add(bool(made), "it runs from there")
    names = [n[0] for n in me.items("Window")]
    results.add(names.count("own panel.jsx") == 1, "Window has the panel once")
    mouse.menu("Window", "own panel.jsx")
    shown = until(lambda: mouse.rects("^The panel is open$"), 30, None)
    bae.shot("panel")
    results.add(bool(shown), "it opens")
    me.end()

    if not package:
        results.skipped("no BAE_PACKAGE: not unpacked again")
        return
    put(beside("LICENSE"), "old")
    unpack(package, program)
    results.add(open(beside("LICENSE"), encoding="utf-8").read() != "old", "the package was unpacked over it")
    lost = [os.path.relpath(n, program) for n, was in before.items() if contents([n])[n] != was]
    results.add(not lost, f"what was put in is still there: lost {lost}")


def with_two_after_effects(results, program, out):
    apps = {year: os.path.join(ADOBE, f"Adobe After Effects {year}") for year in (2025, 2026)}
    found = [n for n in (os.listdir(ADOBE) if os.path.isdir(ADOBE) else []) if n.startswith("Adobe After Effects")]
    if found:
        results.skipped(f"After Effects is installed here ({found}): not tried with others")
        return
    try:
        for year, app in apps.items():
            inside = os.path.join(app, "Support Files")
            put(os.path.join(inside, "AfterFX.exe"), "")
            plug_in(f"BAE {year}", (year % 100, 0, 0), os.path.join(inside, "Plug-ins", f"of {year}.aex"))
            put(os.path.join(inside, "Scripts", f"of {year}.jsx"), "1")
        for both in (True, False):
            if not both:
                # As it is uninstalled: its folders stay, with nothing in them.
                for folder, _, files in os.walk(apps[2026]):
                    for file in files:
                        os.remove(os.path.join(folder, file))
            what = "two After Effects" if both else "2026 is only empty folders"
            me = Person(os.path.join(program, "bae.exe"), os.path.join(out, "both" if both else "one"))
            click(*me.bae.at_points(HOME_NEW_PROJECT))
            time.sleep(4)
            me.bae.prepared()
            print("scene:", me.bae.tool("script_run", source=SCENE)[:200], flush=True)
            me.mouse.settle()
            years = [2025, 2026] if both else [2025]
            wanted = [*(f"BAE {y}" for y in years), "BAE Own"]
            names = me.effects(wanted)
            results.add(names == wanted, f"{what}: their plug-ins are in the menu: {names}")
            sections = me.scripts()
            of_ae = [sorted(s) for s in sections if "of 2025.jsx" in s]
            results.add(of_ae == [[f"of {y}.jsx" for y in years]], f"{what}: their scripts have a section: {sections}")
            me.end()
    finally:
        for app in apps.values():
            shutil.rmtree(app, ignore_errors=True)


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    results, package = Results(), os.environ.get("BAE_PACKAGE")
    # (A copy: this fills its folders.)
    program = os.path.join(out, "BAE of its own")
    shutil.rmtree(program, ignore_errors=True)
    if package:
        unpack(package, program)
    else:
        shutil.copytree(os.path.dirname(exe), program)
    if not os.path.isfile(os.path.join(program, "bae.exe")):
        sys.exit(f"RESULT BAD no bae.exe in {program}: {os.listdir(program)}; nothing was tried")
    for folder in ("Plug-ins", os.path.join("Scripts", "ScriptUI Panels")):
        results.add(os.path.isdir(os.path.join(program, folder)), f"the package has the folder {folder}")
    without_after_effects(results, program, package, out)
    with_two_after_effects(results, program, out)
    print("RESULT failed:", results.failed, flush=True)
    sys.exit(1 if results.failed else 0)


if __name__ == "__main__":
    main()
