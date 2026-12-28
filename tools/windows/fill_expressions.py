"""An expression written with the keyboard alone in BAE's Timeline (Windows): the list of names that
opens while one writes, filled in with Enter or Tab, walked with the arrows, closed with Escape.

    python tools/windows/fill_expressions.py path/to/bae.exe out_folder project.aep [--ime]

What After Effects writes for the same keys is in docs/reference/ae/interaction/expression-completion.md.
`--ime`: with Microsoft's Pinyin on. Takes the keyboard and the pointer: only for a computer nobody
uses. Prints a RESULT line for each; ends with 1 where one is not as it should be.
"""

import argparse
import ctypes as C
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import Bae, Input, Key, Results, U, click, until  # noqa: E402
from press_keys import FIND, Desk, layout, press  # noqa: E402

SCENE = """
var c = app.project.items.addComp("KEYS", 400, 300, 1, 4, 25);
var s = c.layers.addSolid([1, 0, 0], "Solid", 100, 80, 1, 4); s.property("Transform").property("Rotation").expression = "0";
c.openInViewer(); "made";
"""
ROTATION = 'c.layer("Solid").property("Transform").property("Rotation")'
# What is pressed (letters are keys of their own), and the expression afterwards.
CASES = [
    ("L O O Enter X", "lookAt(x)"),
    ("L O O Tab X", "lookAt(x)"),
    ("L O O PadEnter X", "lookAt(x)"),
    ("L O O Down Enter X", "loopIn(x)"),
    # (AE writes `floor`, which is nothing there: BAE says whose it is.)
    ("L O O Up Enter X", "Math.floor(x)"),
    ("L O O P O Enter", "loopOut()"),
    ("W I Enter X", "widthx"),
    ("T I M E Enter 2", "time2"),
    ("L O O Esc X", "loox"),
    ("L O O Esc Enter X", "loo\nx"),
    ("L O O Left Enter X", "lo\nxo"),
    ("1 2 Enter X", "12\nx"),
    ("2 Enter X", "2\nx"),
    ("L O O Enter Ctrl+Z", "loo"),
    ("T Down Down Down Down Down Down Down Down Down Down Down Down Enter", "timeRemap"),
]
# With Pinyin: the first Enter is the input method's, and writes the letters as they are.
PINYIN = [("L O O Enter X", "loox"), ("L O O Enter Enter", "lookAt()"), ("1 2 Enter 3", "12\n3")]


def pad_enter():
    for flags in (1, 3):
        one = Input(1, Key(0x0D, U.MapVirtualKeyW(0x0D, 0), flags, 0, 0))
        U.SendInput(1, C.byref(one), C.sizeof(one))
        time.sleep(0.03)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument("out")
    p.add_argument("project")
    p.add_argument("--ime", action="store_true")
    a = p.parse_args()
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    bae = Bae(os.path.abspath(a.exe), out)
    until(bae.endpoint, 60, "endpoint")
    bae.prepared()
    bae.front()
    desk, results = Desk(bae, "timeline"), Results()
    desk.open(os.path.abspath(a.project))
    bae.front()
    print("scene:", desk.script(SCENE)[:300])
    time.sleep(3)
    tab = desk.tab("timeline")

    def there(what):
        """Whether the Timeline has something of the layer that is called so."""
        return any(n[2] > tab[1] and "\u201cSolid\u201d" in n[0] and n[0].endswith(f"\u00b7 {what}") for n in desk.panels.read())

    # (With the American keyboard: R lists Rotation, whose expression is written.)
    layout(bae.window, False)
    desk.ready('c.layer("Solid").selected = true', 1)
    press("R")
    if not until(lambda: there("Rotation"), 20, None):
        bae.shot("no_rotation")
        results.add(False, "R does not list Rotation")
        results.end(bae)
    if not layout(bae.window, a.ime):
        results.add(False, "the keyboard layout is not to be had here")

    def expression():
        got = json.loads(desk.script(FIND + f"{ROTATION}.expression;"))["output"]
        return str(got["result"] if got.get("error") is None else got["error"]).replace("\r", "\n")

    for keys, want in PINYIN if a.ime else CASES:
        # A new expression has the focus, its text selected: the first letter replaces it.
        desk.script(FIND + f'{ROTATION}.expression = "";')
        desk.ready(f"{ROTATION}.selected = true", 1)
        press("Alt+Shift+=")
        if not until(lambda: there("Rotation \u00b7 Expression"), 15, None):
            # (Nothing is written then: every letter would be a shortcut.)
            results.add(False, f"{keys}: no field to write in after Alt+Shift+=")
            bae.shot("no_field")
            continue
        for one in keys.split(" "):
            if one == "PadEnter":
                pad_enter()
            else:
                press(one)
            time.sleep(0.4)
        bae.shot(keys.replace(" ", "_").replace("+", "_")[:40])
        # A click elsewhere ends the writing.
        click(*tab)
        got = want if until(lambda: expression() == want, 5, None) else expression()
        results.add(got == want, f"{keys}: {got!r}{'' if got == want else f' instead of {want!r}'}")
    results.end(bae)


if __name__ == "__main__":
    main()
