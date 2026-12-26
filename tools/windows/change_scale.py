"""The display's scale changed while BAE runs: nothing old stays below the menu bar (#227).

    python tools/windows/change_scale.py path/to/bae.exe out_folder [project.aep, not used]

Starts BAE at 150 %, then 100, 125 and 150 % again, as Settings > Display > Scale does. After each step
the maximized window must fill the screen above the taskbar, and the rows between the menu bar and the content (the system leaves one or two there, and once the bar got
lower the old letters stood in them) must be of one colour. Pictures of the bar, four times as large, are
in the output folder. Changes the scale of this computer's display and puts it back: only for a computer
nobody uses.
"""

import ctypes as C
import os
import sys
import time
from ctypes import wintypes as W

from bae_window import U, Bae, Results, until

SCALES = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500]


class Path(C.Structure):
    _fields_ = [("source_adapter", C.c_int64), ("source", W.UINT), ("a", W.UINT), ("b", W.UINT),
                ("target", C.c_ubyte * 48), ("flags", W.UINT)]
    _pack_ = 4


class Scale(C.Structure):
    """What Settings asks for and sets (types -3 and -4, not in the documentation): steps from the
    recommended scale."""

    _fields_ = [("type", C.c_int), ("size", W.UINT), ("adapter", C.c_int64), ("id", W.UINT),
                ("least", C.c_int), ("now", C.c_int), ("most", C.c_int)]
    _pack_ = 4


class Bar(C.Structure):
    _fields_ = [("size", W.DWORD), ("r", W.RECT), ("menu", W.HANDLE), ("window", W.HWND), ("flags", W.DWORD)]


def display():
    """The first display in use."""
    paths, modes = W.UINT(), W.UINT()
    assert U.GetDisplayConfigBufferSizes(2, C.byref(paths), C.byref(modes)) == 0
    path, mode = (Path * paths.value)(), (C.c_ubyte * (64 * modes.value))()
    assert C.sizeof(Path) == 72
    assert U.QueryDisplayConfig(2, C.byref(paths), path, C.byref(modes), mode, None) == 0
    return path[0].source_adapter, path[0].source


def scale(per_cent=None):
    """The display's scale; with `per_cent`, after setting that."""
    adapter, source = display()
    asked = Scale(-3, C.sizeof(Scale), adapter, source)
    assert U.DisplayConfigGetDeviceInfo(C.byref(asked)) == 0
    if per_cent is not None:
        # (`least` is 100 %: how many steps the recommended one is above it.)
        told = Scale(-4, 24, adapter, source, SCALES.index(per_cent) + asked.least)
        failed = U.DisplayConfigSetDeviceInfo(C.byref(told))
        assert failed == 0, f"{per_cent} % is not possible here: {failed}, {asked.least} .. {asked.most}"
        return per_cent
    return SCALES[asked.now - asked.least]


def below_the_bar(window):
    """The menu bar and the first row of the content, on the screen."""
    bar = Bar(C.sizeof(Bar))
    assert U.GetMenuBarInfo(W.HWND(window), C.c_long(-3), 0, C.byref(bar)), C.get_last_error()
    top = W.POINT(0, 0)
    U.ClientToScreen(W.HWND(window), C.byref(top))
    return bar.r, top.y


def outside(window):
    """How many pixels the maximized window's contents end from the screen above the taskbar: left, right and
    bottom."""
    work, inside, corner = W.RECT(), W.RECT(), W.POINT(0, 0)
    assert U.SystemParametersInfoW(0x30, 0, C.byref(work), 0)
    U.GetClientRect(W.HWND(window), C.byref(inside))
    U.ClientToScreen(W.HWND(window), C.byref(corner))
    frame = W.RECT()
    U.GetWindowRect(W.HWND(window), C.byref(frame))
    print("window", *(getattr(frame, e) for e in EDGES), "screen above the taskbar", *(getattr(work, e) for e in EDGES), flush=True)
    return corner.x - work.left, corner.x + inside.right - work.right, corner.y + inside.bottom - work.bottom


EDGES = ("left", "top", "right", "bottom")


def main():
    from PIL import Image, ImageGrab

    U.SetProcessDpiAwarenessContext(C.c_void_p(-4))
    exe, out = os.path.abspath(sys.argv[1]), sys.argv[2]
    os.makedirs(out, exist_ok=True)
    before, results = scale(), Results()
    print("scale before:", before, flush=True)
    try:
        scale(150)
        time.sleep(3)
        bae = Bae(exe, out)
        time.sleep(20)
        bae.front()
        for step, per_cent in enumerate((150, 100, 125, 150)):
            if step:
                scale(per_cent)
            dpi = lambda: U.GetDpiForWindow(W.HWND(bae.window)) == per_cent * 96 // 100
            if not until(dpi, 30, f"window at {per_cent} %"):
                results.add(False, f"{per_cent} %: the window did not follow")
                continue
            time.sleep(8)
            bae.front()
            time.sleep(4)
            if step == 0:
                U.ShowWindow(W.HWND(bae.window), 3)
                time.sleep(2)
            off = outside(bae.window)
            results.add(off == (0, 0, 0), f"{per_cent} %: the maximized window's contents end {off} pixels from the left, right and bottom")
            bar, content = below_the_bar(bae.window)
            screen = ImageGrab.grab()
            shown = screen.crop((bar.left, bar.top, min(bar.left + 900, bar.right), content + 6))
            shown.resize((shown.width * 4, shown.height * 4), Image.NEAREST).save(os.path.join(out, f"{step}_{per_cent}.png"))
            screen.save(os.path.join(out, f"{step}_{per_cent}_screen.png"))
            # (A maximized window goes a little beyond the screen.)
            edge = min(bar.right, screen.width) - 8
            rows = screen.crop((max(bar.left, 0) + 8, bar.bottom, edge, content)).convert("RGB")
            colours = sorted(rows.getcolors(1 << 20) or [], reverse=True)
            others = sum(n for n, _ in colours[1:])
            print(f"{per_cent} %: bar {bar.top}..{bar.bottom}, content from {content}, colours {colours[:4]}", flush=True)
            results.add(others == 0, f"{per_cent} %: {rows.height} rows below the menu bar, {others} pixels of another colour")
    finally:
        scale(before)
    results.end(bae)


if __name__ == "__main__":
    main()
