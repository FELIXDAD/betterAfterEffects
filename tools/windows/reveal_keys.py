"""U, UU, E and EE pressed for real in BAE's Timeline: what it lists, and that the text of long
expressions stays away until it is asked for (Windows).

    python tools/windows/reveal_keys.py path/to/bae.exe out_folder project.aep

What After Effects lists is in docs/reference/ae/interaction/reveal-keys.md. Takes the keyboard and the
pointer: only for a computer nobody uses. Prints a RESULT line for each key; ends with 1 where one is
not as it should be.
"""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import Bae, Results, click, until  # noqa: E402
from press_keys import Desk, press  # noqa: E402

LONG = "\\n".join(f"line{i} = {i};" for i in range(12)) + "\\nvalue"
SCENE = f"""
var c = app.project.items.addComp("KEYS", 400, 300, 1, 4, 25);
var s = c.layers.addSolid([1, 0, 0], "Solid", 100, 80, 1, 4), t = s.property("Transform");
t.property("Position").setValueAtTime(1, [100, 100]); t.property("Position").setValueAtTime(2, [300, 200]);
t.property("Rotation").setValueAtTime(1, 0); t.property("Rotation").setValueAtTime(2, 90); t.property("Rotation").expression = "{LONG}";
t.property("Scale").expression = "value";
var b = s.property("Effects").addProperty("ADBE Fill"); b.property(3).setValueAtTime(1, [0, 1, 0, 1]);
var e = c.layers.addSolid([0, 0, 1], "Still", 60, 60, 1, 4); e.property("Transform").property("Opacity").expression = "50";
c.openInViewer(); c.time = 1.2; "made";
"""
# (Opacity is under the long text of Rotation, where the Timeline of the default workspace ends.)
ALL = ("Position", "Rotation", "Scale", "Anchor Point", "Color", "Fill")
# The keys, what is selected, what is listed of ALL, the expressions whose text is there.
CASES = [
    ("U", "Solid", ("Position", "Rotation", "Color", "Fill"), ()),
    ("U U", "Solid", ("Position", "Rotation", "Scale", "Color", "Fill"), ("Rotation", "Scale")),
    ("E", "Solid", ("Fill",), ()),
    ("E E", "Solid", ("Rotation", "Scale"), ("Rotation", "Scale")),
    ("U", "Still", (), ()),
]


def main():
    exe, out, project = sys.argv[1:4]
    out = os.path.abspath(out)
    os.makedirs(out, exist_ok=True)
    bae = Bae(os.path.abspath(exe), out)
    until(bae.endpoint, 60, "endpoint")
    bae.prepared()
    bae.front()
    desk, results = Desk(bae, "timeline"), Results()
    desk.open(os.path.abspath(project))
    bae.front()
    print("scene:", desk.script(SCENE)[:300])
    time.sleep(3)

    below = desk.tab("timeline")[1]

    def named(layer, what):
        """Where the Timeline has something of the layer that is called so."""
        there = (n for n in desk.panels.read() if n[2] > below and f"\u201c{layer}\u201d" in n[0])
        return next((n[1:] for n in there if n[0].endswith(f"\u00b7 {what}")), None)

    def listed(layer):
        """The properties and effects under the layer, and the fields of their expressions."""
        rows = tuple(p for p in ALL if named(layer, p))
        return rows, tuple(p for p in ALL if named(layer, f"{p} \u00b7 Expression"))

    for keys, layer, want, open_texts in CASES:
        desk.ready(f'c.layer("{layer}").selected = true', 1.2)
        time.sleep(1.5)  # (Not the second press of the key before.)
        press(keys)
        good = until(lambda: listed(layer) == (want, open_texts), 8, None)
        bae.shot("_".join(keys.split()) + "_" + layer)
        rows, texts = listed(layer)
        results.add(bool(good), f"{keys} on {layer}: lists {', '.join(rows) or 'nothing'}; text of {', '.join(texts) or 'none'}")
    # The arrow of the expression.
    desk.ready('c.layer("Solid").selected = true', 1.2)
    time.sleep(1.5)
    press("U")
    arrow = until(lambda: named("Solid", "Rotation \u00b7 Expression Text"), 8, "arrow of the expression")
    for there in ((("Rotation",), "opens"), ((), "closes")) if arrow else ():
        click((arrow[0] + arrow[2]) / 2, (arrow[1] + arrow[3]) / 2)
        good = until(lambda: listed("Solid")[1] == there[0], 8, None)
        bae.shot(f"arrow_{there[1]}")
        results.add(bool(good), f"a click on the arrow of the expression {there[1]} its text: {listed('Solid')[1]}")
    results.end(bae)


if __name__ == "__main__":
    main()
