"""After Effects' everyday shortcuts pressed for real in BAE's window (Windows).

    python tools/windows/press_keys.py path/to/bae.exe out_folder project.aep [--often] [--focus timeline] [--ime] [--only P,S,...]

Opens the project with Ctrl+O as a person does, makes a comp with a few layers in it, and presses each
key with SendInput: the focus where it was clicked, layers or keyframes selected. Says of every key
whether the project or the window is as it should be afterwards and whether Ctrl+Z takes it back. The
project and the selection are asked for over BAE's agent port, what the panels show over Windows'
accessibility (needs comtypes). Takes the keyboard, the pointer and the clipboard: only for a computer
nobody uses. Prints a RESULT line for each key; ends with 1 where one is not as it should be.
"""

import argparse
import ctypes as C
import difflib
import json
import os
import re
import sys
import time
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import HOME_OPEN_PROJECT, Bae, Input, Key, Results, U, W, click, until, write  # noqa: E402

# A computer without a graphics card draws slowly, and answers as slowly.
quick = urllib.request.urlopen
urllib.request.urlopen = lambda request, timeout=0: quick(request, timeout=180)

VK = {
    "Win": 0x5B, "Ctrl": 0x11, "Shift": 0x10, "Alt": 0x12, "Space": 0x20, "Enter": 0x0D, "Esc": 0x1B, "Tab": 0x09, "Delete": 0x2E,
    "Backspace": 0x08, "Home": 0x24, "End": 0x23, "PageUp": 0x21, "PageDown": 0x22, "Left": 0x25, "Up": 0x26,
    "Right": 0x27, "Down": 0x28, "[": 0xDB, "]": 0xDD, ";": 0xBA, "\\": 0xDC, "=": 0xBB, "-": 0xBD, ",": 0xBC,
    ".": 0xBE, "`": 0xC0, "'": 0xDE, "/": 0xBF, "Pad0": 0x60, "Pad+": 0x6B, "Pad-": 0x6D, "Pad*": 0x6A, "Pad.": 0x6E,
}
VK.update({f"F{i}": 0x6F + i for i in range(1, 13)})
VK.update({c: ord(c) for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"})
# The keys apart from the number pad's, which send the same codes.
APART = {0x5B, 0x2E, 0x2D, 0x24, 0x23, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28}


def send(vk, up):
    flags = (2 if up else 0) | (1 if vk in APART else 0)
    one = Input(1, Key(vk, U.MapVirtualKeyW(vk, 0), flags, 0, 0))
    assert U.SendInput(1, C.byref(one), C.sizeof(one)) == 1, C.get_last_error()
    time.sleep(0.03)


def press(keys):
    """`Ctrl+Shift+D`; `U U`: one after the other."""
    for chord in keys.split(" "):
        codes = [VK[k] for k in re.findall(r"Pad[+\-*.]|[^+]+", chord)]
        for vk in codes:
            send(vk, False)
        for vk in reversed(codes):
            send(vk, True)


class Panels:
    """What the window shows, as a screen reader hears it."""

    def __init__(self, window):
        import comtypes.client

        comtypes.client.GetModule("UIAutomationCore.dll")
        from comtypes.gen import UIAutomationClient as A

        self.a = comtypes.client.CreateObject("{ff48dba4-60ef-4201-aa87-54103eef594e}", interface=A.IUIAutomation)
        self.window = window
        self.request = self.a.CreateCacheRequest()
        for prop in (30005, 30001, 30003):
            self.request.AddProperty(prop)

    def read(self):
        """`(name, left, top, right, bottom)` of everything with a name."""
        for i in range(6):
            try:
                return self.once()
            except Exception as e:  # noqa: BLE001 (what was there is gone again)
                if i == 5:
                    raise
                print("panels:", repr(e)[:80])
                time.sleep(1)

    def once(self):
        root = self.a.ElementFromHandle(self.window)
        found = root.FindAllBuildCache(4, self.a.CreateTrueCondition(), self.request)
        out = []
        for i in range(found.Length):
            e = found.GetElement(i)
            r = e.CachedBoundingRectangle
            # (What it says of our own questions comes and goes.)
            if e.CachedName and not e.CachedName.startswith("paste-keys"):
                out.append((e.CachedName, r.left, r.top, r.right, r.bottom))
        return out


# The comp the keys are pressed in: over the .aep's own.
SCENE = """
var c = app.project.items.addComp("KEYS", 400, 300, 1, 4, 25);
var n = c.layers.addNull(4); n.name = "Null";
var s = c.layers.addSolid([1, 0, 0], "Solid", 100, 80, 1, 4);
var p = s.property("Transform").property("Position"); p.setValueAtTime(1, [100, 100]); p.setValueAtTime(2, [300, 200]);
var fx = s.property("Effects").addProperty("ADBE Fill"); fx.property(3).setValue([0, 1, 0, 1]);
var m = s.property("Masks").addProperty("ADBE Mask Atom"); m.property("ADBE Mask Feather").setValue([5, 5]);
var t = c.layers.addText("Words"); t.name = "Words";
var o = c.layers.addSolid([0, 0, 1], "Other", 60, 60, 1, 4);
o.inPoint = 0.4; o.outPoint = 3;
c.openInViewer(); c.time = 1.2; "made";
"""
FIND = """var c = null; for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name == "KEYS") c = app.project.item(i);
function none() { for (var i = 1; i <= c.numLayers; i++) c.layer(i).selected = false; }
"""


EASED = FIND + """var o = [], l = c.layer("Solid"), p = l ? l.property("Transform").property("Position") : null;
for (var k = 1; p && k <= p.numKeys; k++) o.push(k + (p.keyInInterpolationType(k) == KeyframeInterpolationType.BEZIER ? " eased" : " as it was")); o.join(", ");"""


class Desk:
    """BAE with the scene in it."""

    def __init__(self, bae, focus):
        self.bae, self.focus = bae, focus
        self.panels, self.root, self.tabs = Panels(bae.window), "/", {}

    def script(self, source):
        return self.bae.tool("script_run", source=source)

    def project(self):
        """The scene's comp and what else is in the project."""
        text = self.bae.tool("stage_describe", root=self.root, detail="full", max_chars=60000)
        # (It counts the keyframes; how they are eased the script says.)
        eased = self.script(EASED).partition('"result":')[2].partition("}")[0]
        return text + "\n" + "\n".join([*self.bae.comps(), "Position " + eased])

    def selection(self):
        return self.bae.tool("selection_get")

    def rows(self):
        """What the Timeline names, and the names of small windows over it."""
        named = self.panels.read()
        r = W.RECT()
        U.GetWindowRect(self.bae.window, C.byref(r))
        return named

    def bars(self):
        """Where the layers' bars begin and how wide they are."""
        return {n: (left, right - left) for n, left, _, right, _ in self.panels.read() if n.endswith("Duration Bar")}

    def time(self):
        return json.loads(self.selection())["time_seconds"]

    def place(self, name):
        """The middle of what is called `name`, on the screen."""
        for n, left, top, right, bottom in self.panels.read():
            if n == name and right > left:
                return (left + right) / 2, (top + bottom) / 2
        return None

    def open(self, project):
        """Opens `project` as a person does: Ctrl+O on the welcome page, else its button."""
        press("Ctrl+O")
        dialog = until(self.bae.dialog, 8, None)
        print("RESULT", "ok " if dialog else "BAD", "Ctrl+O (opens a project) on the welcome page", flush=True)
        if not dialog:
            where = self.place("Open project")
            click(*(where or self.bae.at_points(HOME_OPEN_PROJECT)))
            dialog = until(self.bae.dialog, 20, "window to open a project")
        time.sleep(2)
        write(project)
        time.sleep(1)
        self.bae.shot("open")
        press("Enter")
        comps = until(self.bae.comps, 60, "comp in the project")
        time.sleep(5)
        for _ in range(8):  # What it says of the project (missing fonts …) is read and closed.
            if not any(n[0] in ("Resolve Fonts", "OK", "Close Window") for n in self.panels.read()):
                break
            press("Esc")
            time.sleep(2)
        self.bae.shot("opened")
        return comps

    def view(self):
        """The picture of the composition's panel."""
        r = W.RECT()
        U.GetWindowRect(self.bae.window, C.byref(r))
        w, h = r.right - r.left, r.bottom - r.top
        return picture().crop((r.left + int(w * 0.18), r.top + int(h * 0.12), r.left + int(w * 0.82), r.top + int(h * 0.64)))

    def tab(self, focus):
        """The middle of the panel's tab: a click there takes the keys to it, and changes nothing else."""
        panel = {"composition": "Composition KEYS", "timeline": "Timeline KEYS"}[focus]

        def menu():
            for n, left, top, right, bottom in self.panels.read():
                if n.startswith(panel) and n.endswith("Panel Menu"):
                    return left, (top + bottom) / 2
            return None

        found = until(menu, 40, f"tab of the {focus}")
        if not found:
            print("panels:", [n[0] for n in self.panels.read() if "Panel Menu" in n[0]])
            raise RuntimeError(f"no tab of the {focus}")
        # The name is just before the tab's menu.
        return found[0] - 18, found[1]

    def ready(self, select, at):
        """The focus where it belongs, then what is selected and the time: `at` in seconds."""
        if self.focus not in self.tabs:
            self.tabs[self.focus] = self.tab(self.focus)
        click(*self.tabs[self.focus])
        time.sleep(0.5)
        for _ in range(3):
            got = self.script(FIND + f"c.openInViewer(); none(); c.time = {at}; {select}; 'set';")
            time.sleep(0.4)
            now = json.loads(self.selection())
            chosen = any(now[k] for k in ("layers", "effects", "keyframes", "properties"))
            if chosen == bool(select) and abs(now["time_seconds"] - at) < 0.001:
                return
        print("setup:", got[:200], now)


def lines(before, after):
    """What went and what came, a line moved as well."""
    found = difflib.unified_diff(before.splitlines(), after.splitlines(), n=0, lineterm="")
    return [x[0] + x[1:].strip() for x in found if x[:2] not in ("--", "++", "@@")]


def names(before, after):
    a, b = {n[0] for n in before}, {n[0] for n in after}
    return [f"-{x}" for x in sorted(a - b)] + [f"+{x}" for x in sorted(b - a)]


ALL = "for (var i = 1; i <= c.numLayers; i++) c.layer(i).selected = true"
SOLID, OTHER, WORDS = ('c.layer("%s").selected = true' % n for n in ("Solid", "Other", "Words"))
KEYS = 'var P = c.layer("Solid").property("Transform").property("Position"); P.setSelectedAtKey(1, true); P.setSelectedAtKey(2, true)'
EFFECT = 'c.layer("Solid").property("Effects").property(1).selected = true'
MASK = 'c.layer("Solid").property("Masks").property(1).selected = true'

# key, what it does in After Effects, what is selected, the time, what must change (`project`, `selection`,
# `panels`; a word that must be in what changed after the colon).
CASES = [
    ("P", "shows Position", SOLID, 1.2, "panels:Position"),
    ("S", "shows Scale", SOLID, 1.2, "panels:Scale"),
    ("R", "shows Rotation", SOLID, 1.2, "panels:Rotation"),
    ("T", "shows Opacity", SOLID, 1.2, "panels:Opacity"),
    ("A", "shows Anchor Point", SOLID, 1.2, "panels:Anchor"),
    ("U", "shows what has keyframes", SOLID, 1.2, "panels:Position"),
    ("U U", "shows what was changed", SOLID, 1.2, "panels:Fill"),
    ("E", "shows the effects", SOLID, 1.2, "panels:Fill"),
    ("F", "shows the mask feather", SOLID, 1.2, "panels:Feather"),
    ("M", "shows the mask paths", SOLID, 1.2, "panels:Mask Path"),
    ("M M", "shows everything of the masks", SOLID, 1.2, "panels:Mask Opacity"),
    ("Space", "plays", SOLID, 1.2, "plays"),
    ("Pad0", "plays the preview", SOLID, 1.2, "plays"),
    ("B", "starts the work area here", SOLID, 1.2, "project:work"),
    ("N", "ends the work area here", SOLID, 2, "project:work"),
    ("J", "goes to the keyframe before", SOLID, 1.6, "selection:25"),
    ("K", "goes to the next keyframe", SOLID, 1.6, "selection:50"),
    ("I", "goes to the in point", OTHER, 1.2, "selection:10"),
    ("O", "goes to the out point", OTHER, 1.2, "selection:74"),
    ("[", "moves the layer to start here", OTHER, 1.2, "project"),
    ("]", "moves the layer to end here", OTHER, 1.2, "project"),
    ("Alt+[", "cuts the start off here", OTHER, 1.2, "project"),
    ("Alt+]", "cuts the end off here", OTHER, 1.2, "project"),
    ("Ctrl+[", "a layer down", OTHER, 1.2, "project"),
    ("Ctrl+]", "a layer up", SOLID, 1.2, "project"),
    ("Ctrl+D", "duplicates the layer", SOLID, 1.2, "project"),
    ("Ctrl+Shift+D", "splits the layer", SOLID, 1.2, "project"),
    ("Ctrl+Z", "undoes", SOLID, 1.2, "undo"),
    ("Ctrl+A", "selects all layers", "", 1.2, "selection"),
    ("F2", "selects nothing", ALL, 1.2, "selection"),
    ("Delete", "deletes the layer", OTHER, 1.2, "project"),
    ("Home", "goes to the start", SOLID, 1.2, "selection"),
    ("End", "goes to the end", SOLID, 1.2, "selection:99"),
    ("PageDown", "a frame on", SOLID, 1.2, "selection:31"),
    ("PageUp", "a frame back", SOLID, 1.2, "selection:29"),
    ("Shift+PageDown", "ten frames on", SOLID, 1.2, "selection:40"),
    ("Shift+PageUp", "ten frames back", SOLID, 1.2, "selection:20"),
    ("Left", "a pixel to the left", OTHER, 1.2, "project"),
    ("Right", "a pixel to the right", OTHER, 1.2, "project"),
    ("Up", "a pixel up", OTHER, 1.2, "project"),
    ("Down", "a pixel down", OTHER, 1.2, "project"),
    ("Shift+Right", "ten pixels to the right", OTHER, 1.2, "project"),
    ("Shift+Up", "ten pixels up", OTHER, 1.2, "project"),
    ("Ctrl+Shift+C", "asks about the pre-comp", SOLID, 1.2, "dialog"),
    ("Ctrl+K", "asks for the comp's settings", SOLID, 1.2, "dialog"),
    ("Ctrl+Y", "asks about the solid", SOLID, 1.2, "dialog"),
    ("Ctrl+N", "asks about the new comp", SOLID, 1.2, "dialog"),
    ("F9", "eases the keyframes", KEYS, 1.2, "project"),
    ("F3", "the effect controls", SOLID, 1.2, "panels"),
    ("=", "zooms the time in", SOLID, 1.2, "zoom:wider"),
    ("-", "zooms the time out", SOLID, 1.2, "zoom:narrower"),
    (";", "zooms to frames and back", SOLID, 1.2, "zoom"),
    ("\\", "between timeline and viewer", SOLID, 1.2, "other"),
    ("Ctrl+Alt+Home", "centres the anchor point", WORDS, 1.2, "project"),
    ("Ctrl+Alt+F", "fits the layer to the comp", OTHER, 1.2, "project"),
    ("Ctrl+Alt+Shift+T", "a new text layer", "", 1.2, "project"),
    # What was copied comes with the paste.
    ("Ctrl+C|Ctrl+V", "copies and pastes the layer", SOLID, 1.2, "project"),
    ("Ctrl+X|Ctrl+V", "cuts and pastes the layer", SOLID, 1.2, "project"),
    ("Ctrl+C|Ctrl+Alt+V", "pastes the layer at this time", OTHER, 2, "project"),
    ("Ctrl+C|Ctrl+V", "copies and pastes keyframes", KEYS, 3, "project"),
    ("Ctrl+C|Ctrl+V", "copies and pastes the effect", EFFECT, 1.2, "project"),
    ("Ctrl+C|Ctrl+V", "copies and pastes the mask", MASK, 1.2, "project"),
    ("Ctrl+C|Ctrl+V", "copies and pastes the text layer", WORDS, 1.2, "project"),
]


# The ones pressed all day: what a release is tried with (`--often`).
OFTEN = {
    "P", "S", "R", "T", "U", "Space", "B", "N", "J", "K", "[", "]", "Alt+[", "Alt+]", "Ctrl+D", "Ctrl+Shift+D", "Ctrl+Z",
    "Ctrl+A", "Delete", "PageDown", "Ctrl+Shift+C", "Ctrl+K", "Ctrl+N", "F9", "copies and pastes the layer",
}


def picture():
    from PIL import ImageGrab

    return ImageGrab.grab()


def changed(before, after):
    from PIL import ImageChops

    box = ImageChops.difference(before.convert("RGB"), after.convert("RGB")).getbbox()
    return "" if box is None else f"pixels in {box}"


def layout(window, ime):
    """The keyboard: American, or Microsoft's Pinyin with Chinese on. Whether it is so."""
    U.GetKeyboardLayout.restype = C.c_void_p
    thread = U.GetWindowThreadProcessId(window, None)
    want = 0x804 if ime else 0x409
    for _ in range(4):
        now = (U.GetKeyboardLayout(thread) or 0) & 0xFFFFFFFF
        if now & 0xFFFF == want:
            break
        press("Win+Space")  # As a person changes it: the input method comes with it.
        time.sleep(1.5)
    print(f"keyboard layout {now:08x}", flush=True)
    return now & 0xFFFF == want


def main():
    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument("out")
    p.add_argument("project")
    p.add_argument("--often", action="store_true", help="the most used keys alone, in the timeline")
    p.add_argument("--focus", help="timeline,composition (both if not said)")
    p.add_argument("--ime", action="store_true")
    p.add_argument("--only")
    p.add_argument("--part", help="2/3: the second third of the keys")
    a = p.parse_args()
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    bae = Bae(os.path.abspath(a.exe), out)
    until(bae.endpoint, 60, "endpoint")
    bae.prepared()
    bae.front()
    keyboard, foci = "pinyin" if a.ime else "us", (a.focus or ("timeline" if a.often else "timeline,composition")).split(",")
    if not layout(bae.window, a.ime):
        print("RESULT BAD the keyboard layout is not to be had here", flush=True)
    desk, results = Desk(bae, foci[0]), Results()
    print("comps:", desk.open(os.path.abspath(a.project)))
    bae.front()
    layout(bae.window, a.ime)
    print("scene:", desk.script(SCENE)[:300])
    time.sleep(3)
    desk.root = next((c for c in bae.comps() if "KEYS" in c), "/")
    print("root:", desk.root)
    desk.tab("timeline")  # (Once it shows.)
    if a.ime:
        # In a text field the input method is at work.
        field = desk.place("Search")
        if field:
            click(*field)
            time.sleep(1)
            press("N I")
            time.sleep(3)
            bae.shot("typing_ni")
            press("Esc")
            time.sleep(0.5)
            press("Ctrl+A Backspace Enter")
            time.sleep(0.5)
    desk.ready(SOLID, 1.2)
    bae.shot("scene")
    first = desk.rows()
    print("panels name", len(first), "things:", [n[0] for n in first][:400])
    print(desk.project()[:6000])
    print("selection:", desk.selection()[:1500], flush=True)
    home = desk.project()
    cases = [c for c in CASES if not a.only or c[0] in a.only.split(",")]
    if a.often:
        cases = [c for c in cases if c[0] in OFTEN or c[1] in OFTEN]
    if a.part:
        i, n = map(int, a.part.split("/"))
        cases = cases[len(cases) * (i - 1) // n : len(cases) * i // n]
    for (keys, does, select, at, want), focus in [(c, f) for f in foci for c in cases]:
        desk.focus, where = focus, f"{focus}, {keyboard}"
        want, _, word = want.partition(":")
        try:
            desk.ready(select, at)
            if want == "undo":
                desk.script(FIND + 'c.layer("Solid").name = "Another";')
                time.sleep(0.5)
            was, picked = desk.project(), desk.selection()
            if want == "plays":
                # The playhead has moved when it is stopped again. (The picture says nothing: without a graphics card
                # it comes long after; and asked while it plays, BAE has no time to answer.)
                press(keys)
                time.sleep(5)
                now = at
                for _ in range(6):
                    press("Space")
                    time.sleep(3)
                    one = desk.time()
                    time.sleep(2)
                    now = desk.time()
                    if one == now:
                        break
                bae.shot(re.sub(r"\W+", "_", does))
                good = abs(now - at) > 0.03 and desk.project() == home
                results.add(good, f"{keys} ({does}) in the {where} | the playhead from {at} to {now:.2f} s | -")
                continue
            if want in ("zoom", "other"):
                bars, rows = desk.bars(), desk.rows()
                for one in [keys] + (["="] if want == "other" else []):
                    press(one)
                    time.sleep(1.5)
                time.sleep(1.5)
                now = desk.bars()
                wide = [now[n][1] - bars[n][1] for n in bars if n in now]
                other = names(rows, desk.rows())
                if want == "other":  # `=` was for the other panel.
                    good = bool(bars) and (focus == "timeline") == (now == bars)
                else:
                    good = now != bars and (not word or any(w > 1 if word == "wider" else w < -1 for w in wide))
                still = abs(desk.time() - at) < 0.001 and desk.project() == home
                bae.shot(re.sub(r"\W+", "_", does))
                results.add(good and still, f"{keys} ({does}) in the {where} | bars wider by {wide[:4]} {other[:4]} | -")
                continue
            rows = desk.rows() if want in ("panels", "dialog") else []
            for one in keys.split("|"):
                press(one)
                if "|" in keys:
                    time.sleep(1)
            end = time.time() + 4
            while True:
                now, picks = desk.project(), desk.selection()
                if now != was or (want == "selection" and picks != picked) or time.time() > end:
                    break
                if want in ("panels", "dialog") and time.time() > end - 3:
                    break
                time.sleep(0.2)
            time.sleep(0.4)
            now, picks = desk.project(), desk.selection()
            of = {"project": lines(was, now), "selection": lines(picked, picks)}
            if want in ("panels", "dialog"):
                of["panels"] = names(rows, desk.rows())
            seen = {"undo": "project", "dialog": "panels"}.get(want, want)
            good = bool(of[seen]) and (not word or any(word in x and x[0] == "+" for x in of[seen]))
            if want in ("panels", "selection", "dialog") and of["project"]:
                good = False
            if want == "undo":
                good = now == home
            back = "-"
            bae.shot(re.sub(r"\W+", "_", f"{does}"))
            if want == "dialog":
                press("Esc")
                time.sleep(0.8)
                left = names(rows, desk.rows())
                back = "Esc closes it" if not left else f"Esc leaves {left[:4]}"
                good = good and not left
            if now != home:
                for i in range(1, 6):
                    press("Ctrl+Z")
                    time.sleep(0.9)
                    if desk.project() == home:
                        break
                same = desk.project() == home
                back = f"{i} undo" if same else "undo does not bring it back"
                good = good and same and i <= keys.count("|") + 1
            text = "; ".join(f"{k}: {v[:6]}" for k, v in of.items() if v)
            results.add(good, f"{keys} ({does}) in the {where} | {text[:700] or 'nothing changed'} | {back}")
            if desk.project() != home:
                home = desk.project()
        except Exception as e:  # noqa: BLE001
            results.add(False, f"{keys} ({does}) in the {where} | {repr(e)[:300]}")
            if bae.process.poll() is not None:
                results.add(False, f"BAE ended with {bae.process.poll()}")
                break
    results.end(bae)


if __name__ == "__main__":
    main()
