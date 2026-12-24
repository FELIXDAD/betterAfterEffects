"""Ctrl+V in BAE's window after a copy in Illustrator, pressed for real (Windows).

    python tools/windows/paste_keys.py path/to/bae.exe out_folder project.aep

Puts what Illustrator copies on the clipboard of this computer, presses the keys and counts the layers
of the project. See bae_window.py: only for a computer nobody uses. Prints a RESULT line for each case,
and ends with 1 where one of them is not as it should be. Screenshots go to the folder (needs Pillow).
"""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import (  # noqa: E402, F401  (press_keys.py and use_mouse.py take these from here)
    CF_TEXT, CF_UNICODETEXT, CTRL, ENTER, ESC, INSERT, PLACES, SHIFT, Bae, C, Clipboard, Input, Key, Results, U, W,
    click, key, open_project, press, start, tap, until, use_chinese, wide, write,
)

# A red square as Illustrator writes it, in a layer, and a page with one.
SQUARE = "0 0 0 0 1 0 0 Xa|0 1 0 0 0 Xy|100 100 m|100 300 L|300 300 L|300 100 L|100 100 L|f"
NATIVE = (
    "%!PS-Adobe-3.0|%%BeginSetup|%AI9_ColorModel: 1|%%EndSetup|%AI5_BeginLayer|"
    "1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb|(Art) Ln|0 A|0 Xw|" + SQUARE + "|LB|"
    "%AI5_EndLayer--|%%Trailer|"
).replace("|", "\r").encode()


def page():
    content = b"1 0 0 rg 0 0 200 200 re f"
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<<>>>>",
        b"<</Length %d>>stream\n%s\nendstream" % (len(content), content),
    ]
    out, at = b"%PDF-1.6\n", []
    for i, o in enumerate(objects):
        at.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (i + 1, o)
    start = len(out)
    out += b"xref\n0 5\n0000000000 65535 f\r\n" + b"".join(b"%010d 00000 n\r\n" % a for a in at)
    return out + b"trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % start


ART = [("Adobe Illustrator PGF 14.0", NATIVE), ("Portable Document Format", page()),
       ("ADOBE AI3", NATIVE)]
COPIES = {
    "art": ART,
    # A copied text object: the system can have the text of it ...
    "art+text": ART + [(CF_UNICODETEXT, wide("Hello"))],
    # ... or is promised it and never gets it.
    "art+promised": ART + [(CF_UNICODETEXT, None), (CF_TEXT, None)],
    "text": [(CF_UNICODETEXT, wide("Hello"))],
    "broken": [("Adobe Illustrator PGF 14.0", b"%!PS-Adobe-3.0\r"), ("Portable Document Format", b"%PDF-1.6\nnothing")],
}

PROJECT_SEARCH = (0.08, 0.2315)


def main():
    exe, out, project = sys.argv[1:4]
    clipboard, results = Clipboard(), Results()
    bae = start(exe, os.path.abspath(out))
    results.add(open_project(bae, project), "a project is opened from the welcome page")

    def case(name, copied, keys, comes, focus=None):
        """Presses `keys` (or calls them); `comes`: how many layers there should be more, one undo takes
        them back."""
        clipboard.asked.clear()
        clipboard.put(COPIES[copied])
        time.sleep(0.4)
        if focus:
            focus()
        before = bae.layers()
        keys() if callable(keys) else press(*keys)
        after = bae.settled(before, 25 if comes else 6)
        bae.shot(name.replace(" ", "_").replace(",", "").replace("+", "_"))
        came, back = len(after) - len(before), before
        if came:
            press(CTRL, ord("Z"))
            back = bae.settled(after, 15)
        good = came == comes and back == before
        results.add(good, f"{name} | layers came: {came}, one undo takes them back: {back == before} "
                          f"| promised kinds asked for: {clipboard.asked}")

    paste = (CTRL, ord("V"))
    case("artwork alone", "art", paste, 1)
    case("artwork and its text", "art+text", paste, 1)
    case("artwork, its text promised", "art+promised", paste, 1)
    case("artwork, Shift+Insert", "art", (SHIFT, INSERT), 1)
    for panel, at in PLACES.items():
        case(f"artwork, a click in {panel} before", "art+promised", paste, 1, lambda at=at: click(*bae.at(at)))

    def at_once(later):
        """A click with Ctrl right after it, and V `later` seconds after that."""
        tap(bae.at(PLACES["the composition"]))
        key(CTRL)
        time.sleep(later)
        press(ord("V"))
        key(CTRL, up=True)

    # One of them comes while BAE draws the first frames after the click, however long these take here.
    for ms in (20, 50, 100, 200, 500, 1200):
        case(f"artwork, a click and Ctrl at once and V {ms} ms later", "art", lambda: at_once(ms / 1000), 1)
    case("artwork that cannot be read", "broken", paste, 0)
    # A field that is typed in takes the text, and nothing else is pasted.
    search = lambda: click(*bae.at(PROJECT_SEARCH))
    case("artwork and its text, in a text field", "art+text", paste, 0, search)
    case("artwork alone, in a text field", "art", paste, 0, search)
    press(CTRL, ord("A"))
    press(0x08)
    press(ENTER)
    # With the Chinese keyboard, where this computer has it. (An input method is not tried.)
    if use_chinese(bae.window):
        case("artwork, Chinese keyboard", "art+promised", paste, 1, lambda: click(*bae.at(PLACES["the composition"])))
    else:
        results.skipped("Chinese keyboard | not on this computer")
    # What is copied in BAE itself is pasted, too: the keys arrive, and it is the last copy.
    click(*bae.at(PLACES["the timeline"]))
    press(CTRL, ord("A"))
    time.sleep(1)
    press(CTRL, ord("C"))
    time.sleep(1)
    before = bae.layers()
    press(*paste)
    came = len(bae.settled(before, 25)) - len(before)
    bae.shot("own_layers")
    results.add(came > 0, f"BAE's own layers | layers came: {came}")
    results.end(bae)


if __name__ == "__main__":
    main()
