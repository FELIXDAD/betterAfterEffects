"""What scripts ask the system for opens no window (Windows), and a floating panel can be told from
what is below it.

    python tools/windows/quiet_scripts.py path/to/bae.exe out_folder project.aep

A script runs a program of the command line three times, as panels do every few seconds: until 0.2.5
each opened a black window over whatever was in front, also with BAE minimized. All windows of the
desktop are looked at all the while. First a program that opens such a window shows that they would be
seen. See bae_window.py: only for a computer nobody uses.
"""

import os
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import C, U, W, Bae, Results, open_project, until  # noqa: E402
from use_mouse import Mouse  # noqa: E402

WRITE = {"scripting_expressions.allow_scripts_to_write_files": True}
ASK = "for (var i = 0, t = ''; i < 3; i += 1) { t += system.callSystem('ping -n 2 127.0.0.1'); } t.length;"
# Beside the comp's picture, over the timeline: black on black without its line.
EDGE = (0x6A, 0x6A, 0x6B)


def windows():
    """The visible ones of the desktop: handle, class, title."""
    found = {}

    def each(window, _):
        if U.IsWindowVisible(window):
            kind, title = C.create_unicode_buffer(200), C.create_unicode_buffer(200)
            U.GetClassNameW(window, kind, 200)
            U.GetWindowTextW(window, title, 200)
            found[window] = (kind.value, title.value)
        return True

    U.EnumWindows(C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)(each), 0)
    return found


class Watch(threading.Thread):
    """Every window that was not there before, as long as it runs."""

    def __init__(self):
        super().__init__(daemon=True)
        self.before, self.new, self.go = set(windows()), {}, True
        self.start()

    def run(self):
        while self.go:
            for window, what in windows().items():
                if window not in self.before:
                    self.new[window] = what
            time.sleep(0.01)

    def seen(self):
        self.go = False
        self.join()
        return sorted(set(self.new.values()))


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    results, out = Results(), sys.argv[2]
    watch = Watch()
    subprocess.run("ping -n 2 127.0.0.1", creationflags=subprocess.CREATE_NEW_CONSOLE)
    seen = watch.seen()
    results.add(bool(seen), f"a program with a black window is seen: {seen}")

    os.makedirs(out, exist_ok=True)
    bae = Bae(os.path.abspath(sys.argv[1]), out, WRITE)
    until(bae.endpoint, 60, "endpoint")
    time.sleep(6)
    bae.front()
    open_project(bae, sys.argv[3])
    bae.prepared()
    for how in ("open", "minimized"):
        if how == "minimized":
            U.ShowWindow(bae.window, 6)
            time.sleep(2)
        watch = Watch()
        said = bae.tool("script_run", source=ASK)
        seen = watch.seen()
        ran = any(int(n) > 100 for n in "".join(c if c.isdigit() else " " for c in said).split())
        results.add(ran, f"BAE {how}: the script got what the program wrote: {said[:120]}")
        results.add(not seen, f"BAE {how}: no window while a script asks the system: {seen}")
    U.ShowWindow(bae.window, 9)
    bae.front()

    # As a person opens it: its menu item is only for the window (a script is told so).
    # It opens among the panels on the right; its own menu undocks it.
    mouse = Mouse(bae, "")
    mouse.menu("Window", "Create Nulls From Paths.jsx")
    time.sleep(3)
    mouse.hand.click(mouse.middle("^Create Nulls From Paths · Panel Menu$"))
    mouse.settle()
    bae.shot("panel menu")
    mouse.hand.click(mouse.middle("^Undock Panel$"))
    time.sleep(5)
    bae.shot("floating")
    results.add(edge(), "a floating panel has its line all around")
    results.end(bae)


def edge():
    """Whether there is a rectangle of the line's color, at least 100 pixels wide and high."""
    from PIL import ImageGrab

    picture = ImageGrab.grab().convert("RGB")
    pixels, (wide, high) = picture.load(), picture.size

    def line(x, y, dx, dy):
        n = 0
        while x < wide and y < high and pixels[x, y] == EDGE:
            x, y, n = x + dx, y + dy, n + 1
        return n

    for y in range(high):
        x = 0
        while x < wide:
            if pixels[x, y] == EDGE:
                w, h = line(x, y, 1, 0), line(x, y, 0, 1)
                if w > 100 and h > 100:
                    right, bottom = line(x + w - 1, y, 0, 1), line(x, y + h - 1, 1, 0)
                    print("the line:", x, y, w, h, "right", right, "bottom", bottom, flush=True)
                    return right == h and bottom == w
                x += w
            else:
                x += 1
    return False


if __name__ == "__main__":
    main()
