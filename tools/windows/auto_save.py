"""Nothing a user made is lost through auto-save (Windows).

    python tools/windows/auto_save.py path/to/bae.exe out_folder

What happened with 0.2.6, done again in the real window. A project that was never saved is copied by
auto-save and BAE is ended by force. The next start has to say so and offer the copy; not answered, the
copy stays, however many copies of other new projects come. Opened, it is a project without a file: Ctrl+S
asks where it goes, and what was saved is there after three more copies of the next new project. (0.2.6 said
nothing, saved into the copy, and removed it as an old one.) Waits a minute for each copy: about ten
minutes. See bae_window.py: only for a computer nobody uses.
"""

import ctypes as C
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import CTRL, ENTER, ESC, HOME_NEW_PROJECT, U, Bae, Results, click, press, until, write  # noqa: E402
from press_keys import Panels  # noqa: E402

OPEN = r"Open Copy|打开副本"
RING = (0x37, 0x8E, 0xF0)  # `ALERT_RING` in bae-ui's dialog.rs
ASKED = re.compile("did not quit normally|没有正常退出")
MADE = re.compile(r"auto-saved (.*?)\s*$", re.M)
COMP = 'var c = app.project.items.addComp("%s", 640, 360, 1, 5, 25); c.layers.addSolid([1, 0, 0], "red", 90, 90, 1); c.name;'


def is_seen(button):
    """Whether the default button's blue ring is on the screen around `button`; None without Pillow."""
    try:
        from PIL import ImageGrab
    except ImportError:
        return None
    _, left, top, right, bottom = button
    place = ImageGrab.grab((int(left) - 6, int(top) - 6, int(right) + 6, int(bottom) + 6)).convert("RGB")
    data = place.tobytes()
    colors = zip(data[::3], data[1::3], data[2::3])
    ring = sum(all(abs(c - want) < 24 for c, want in zip(color, RING)) for color in colors)
    print("the ring around the button:", ring, "pixels", flush=True)
    return ring > 20


class Session:
    """BAE from its start until it is ended by force; all of them have the same settings and data."""

    home, count, seen = None, 0, False

    def __init__(self, exe, out):
        Session.count += 1
        folder = os.path.join(out, f"start {Session.count}")
        os.makedirs(folder, exist_ok=True)
        self.bae = bae = Bae(exe, folder, {"project.auto_save_interval_minutes": 1}, home=Session.home)
        Session.home = bae.home
        until(bae.endpoint, 60, "endpoint")
        time.sleep(5)
        bae.front()
        self.panels = Panels(bae.window)

    def copies(self):
        with open(self.bae.log.name, encoding="utf-8", errors="replace") as log:
            return MADE.findall(re.sub(r"\x1b\[[0-9;]*m", "", log.read()))

    def question(self, seconds=12):
        found = until(lambda: [n for n in self.panels.read() if ASKED.search(n[0])], seconds, None)
        self.bae.shot("question")
        if not found:
            return None
        # A screen reader hears what is covered as well: a person has to see it.
        buttons = [n for n in self.panels.read() if re.fullmatch(OPEN, n[0])]
        self.seen = bool(buttons) and is_seen(buttons[-1])
        return found[0][0]

    def button(self, name):
        found = [n for n in self.panels.read() if re.fullmatch(name, n[0])]
        if found:
            _, left, top, right, bottom = found[-1]
            click((left + right) / 2, (top + bottom) / 2)
        return bool(found)

    def new_project(self):
        click(*self.bae.at_points(HOME_NEW_PROJECT))
        time.sleep(3)

    def works(self, name, copies):
        """Makes comps called `name`, one after each copy, until auto-save made `copies` more; the last."""
        for n in range(copies):
            had = len(self.copies())
            print(self.bae.tool("script_run", source=COMP % f"{name} {n}")[:160], flush=True)
            if not until(lambda had=had: len(self.copies()) > had, 100, "copy after a change"):
                return None
        return self.copies()[-1]

    def title(self):
        text = C.create_unicode_buffer(300)
        U.GetWindowTextW(self.bae.window, text, 300)
        return text.value

    def kill(self):
        self.bae.process.kill()
        self.bae.process.wait(30)


def holds(exe, project, name):
    """Whether the file is there and has the comp."""
    if not os.path.isfile(project):
        return False
    read = project + ".json"
    subprocess.run([exe, "--safe-mode", "export-json", project, "-o", read], timeout=120, check=False)
    with open(read, encoding="utf-8") as text:
        found = name in text.read()
    os.remove(read)
    return found


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out, r = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), Results()
    first = Session(exe, out)
    first.new_project()
    lost = first.works("LOST", 1)
    first.kill()
    r.add(bool(lost) and holds(exe, lost, "LOST 0"), f"a project that was never saved is copied: {lost}")

    second = Session(exe, out)
    asked = second.question()
    r.add(bool(asked), f"the start after BAE was ended by force says so: {asked}")
    r.add(second.seen is not False, "where it can be seen, over the welcome page")
    r.add(bool(asked) and os.path.basename(lost) in asked and bool(re.search(r"\d\d:\d\d", asked)),
          "and names the copy and when it was made")
    press(ESC)  # Not now.
    time.sleep(1)
    second.new_project()
    next_ = second.works("NEXT", 4)
    r.add(holds(exe, lost, "LOST 0"), f"not answered: the copy is there after four of another new project ({next_})")
    second.kill()

    third = Session(exe, out)
    asked = third.question()
    r.add(bool(asked) and bool(next_) and os.path.basename(next_) in asked, f"the newest is asked about: {asked}")
    r.add(third.button("Not Needed|不用了"), "its button for not needed")
    time.sleep(1)
    third.kill()

    fourth = Session(exe, out)
    asked = fourth.question()
    r.add(bool(asked) and os.path.basename(lost) in asked, f"then the one before: {asked}")
    if asked:
        press(ENTER)
    else:
        # (As with 0.2.6: the user looks for it.)
        press(CTRL, ord("O"))
        until(fourth.bae.dialog, 30, "window to open a file")
        time.sleep(1.5)
        write(lost)
        time.sleep(0.5)
        press(ENTER)
    r.add(bool(until(lambda: any("LOST" in c for c in fourth.bae.comps()), 60, None)), "the copy opens")
    time.sleep(3)
    fourth.bae.shot("recovered")
    title = fourth.title()
    r.add(bool(re.search(r"\(recovered\)|（恢复）", title)), f"as a project of its own: {title}")
    print(fourth.bae.tool("script_run", source=COMP % "WORK")[:160], flush=True)
    time.sleep(1)
    mine = os.path.join(out, "mine.bae")
    if os.path.exists(mine):
        os.remove(mine)
    fourth.bae.front()
    press(CTRL, ord("S"))
    dialog = until(fourth.bae.dialog, 20, None)
    fourth.bae.shot("save")
    r.add(bool(dialog), "Ctrl+S asks where it goes")
    if dialog:
        time.sleep(1.5)
        write(mine)
        time.sleep(0.5)
        press(ENTER)
    else:
        mine = lost
    r.add(bool(until(lambda: holds(exe, mine, "WORK"), 30, None)), f"it is saved: {mine}")
    fourth.bae.front()
    press(CTRL, 0x12, ord("N"))
    new = until(lambda: not fourth.bae.comps(), 20, None)
    r.add(bool(new) or fourth.bae.comps() == [], f"Ctrl+Alt+N, a new project: {fourth.title()}")
    fourth.works("LATER", 4)
    r.add(holds(exe, mine, "WORK"), "what the user saved is there after four copies of the next new project")
    r.end(fourth.bae)


if __name__ == "__main__":
    main()
