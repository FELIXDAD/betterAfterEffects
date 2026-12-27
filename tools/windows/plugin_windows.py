"""Windows of plug-ins in BAE's real window (Windows): those they open by themselves are not seen and
take nothing, those that wait for the user can be opened, answered and closed, and both go on.

    python tools/windows/plugin_windows.py path/to/bae.exe out_folder [project.aep] --plugin path/to/opens_windows.aex

The plug-in is one of BAE's own: `cargo build -p bae-aex-runner --examples` makes
`target/debug/examples/opens_windows.dll`, to be called `.aex`. It opens a window whenever it is asked
for anything, and asks something when it starts. Takes the keyboard and the pointer: only for a computer
nobody uses. Prints a RESULT line for each thing; ends with 1 where one is not as it should be.
"""

import argparse
import ctypes as C
import json
import os
import shutil
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import CTRL, ESC, Results, U, W, click, press, start, until, write  # noqa: E402

COMP = """var c = app.project.items.addComp("Film", 320, 180, 1, 5, 25), l = c.layers.addSolid([1, 0, 0], "Red", 320, 180, 1);
l.property("ADBE Effect Parade").addProperty("BAE Opens Windows"); c.openInViewer(); l.selected = true; "made";"""
NAME = """app.project.activeItem.comment = "another"; "changed";"""
STATE = """var n = 0, said = ""; for (var i = 1; i <= app.project.numItems; i++) { var c = app.project.item(i); said += c.comment;
if (c instanceof CompItem) for (var k = 1; k <= c.numLayers; k++) n += c.layer(k).property("ADBE Effect Parade").numProperties; } "effects " + n + " " + said;"""


def about(window):
    pid, title = W.DWORD(), C.create_unicode_buffer(200)
    U.GetWindowThreadProcessId(window, C.byref(pid))
    U.GetWindowTextW(window, title, 200)
    return pid.value, title.value


class Front(threading.Thread):
    """What has been in front, one after the other."""

    def __init__(self):
        super().__init__(daemon=True)
        self.seen, self.began = [], time.time()
        self.start()

    def run(self):
        U.GetForegroundWindow.restype = W.HWND
        while True:
            now = about(U.GetForegroundWindow())
            if not self.seen or self.seen[-1][1:] != now:
                self.seen.append((round(time.time() - self.began, 1), *now))
            time.sleep(0.002)

    def others(self, since, pid):
        """What else than `pid` was there after the first `since` changes. (None is there for a moment while the front changes hands.)"""
        return [s for s in self.seen[since:] if s[1] not in (pid, 0)]


class Names:
    """What the window shows, by Windows' accessibility."""

    def __init__(self, window):
        import comtypes.client

        comtypes.client.GetModule("UIAutomationCore.dll")
        from comtypes.gen import UIAutomationClient as A

        self.a = comtypes.client.CreateObject("{ff48dba4-60ef-4201-aa87-54103eef594e}", interface=A.IUIAutomation)
        self.window = window

    def find(self, part, whole=False):
        """The name that has `part` in it, or that is it, and its middle."""
        root = self.a.ElementFromHandle(self.window)
        found = root.FindAll(4, self.a.CreateTrueCondition())
        for i in range(found.Length):
            e = found.GetElement(i)
            name = e.CurrentName or ""
            if name == part if whole else part in name:
                r = e.CurrentBoundingRectangle
                return name, ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
        return None


def child(window, kind):
    """The middle of the form's control of class `kind`."""
    r = W.RECT()
    U.GetWindowRect(U.FindWindowExW(window, None, kind, None), C.byref(r))
    return (r.left + r.right) / 2, (r.top + r.bottom) / 2


def main():
    a = argparse.ArgumentParser()
    a.add_argument("exe")
    a.add_argument("out")
    a.add_argument("project", nargs="?")
    a.add_argument("--plugin", required=True)
    a = a.parse_args()
    out = os.path.abspath(a.out)
    results, front = Results(), Front()
    for what in ("form", "box", "closed"):
        folder = os.path.join(out, what)
        shutil.rmtree(folder, ignore_errors=True)
        plugins = os.path.join(folder, "Plug-ins")
        os.makedirs(plugins)
        shutil.copy(a.plugin, os.path.join(plugins, "opens_windows.aex"))
        asks, log = os.path.join(folder, "asks.txt"), os.path.join(folder, "plugin.txt")
        with open(asks, "w") as file:
            file.write("box" if what == "box" else "form")
        os.environ.update(BAE_AEX_PLUGIN_PATH=plugins, BAE_AEX_ONLY_PLUGIN_PATH="1", BAE_OPENS_WINDOWS_ASKS=asks,
                          BAE_OPENS_WINDOWS_LOG=log)
        bae = start(a.exe, folder)
        since = max(0, len(front.seen) - 1)
        one(results, front, bae, what, log, asks, since)
        if what != "closed":
            bae.process.kill()
            bae.process.wait()
            time.sleep(1)
    results.end(bae)


def one(results, front, bae, what, log, asks, since):
    def said():
        text = open(log, encoding="utf-8").read() if os.path.exists(log) else ""
        return text.splitlines()

    def bae_said(text):
        with open(bae.log.name, encoding="utf-8", errors="replace") as file:
            return text in file.read()

    def ours():
        return U.GetForegroundWindow() == bae.window

    pid, names = bae.process.pid, Names(bae.window)
    waits = until(lambda: names.find("opens_windows"), 240, "line that says that the plug-in waits")
    text = waits[0] if waits else ""
    asked = "Is it all right?" if what == "box" else "BAE Registration"
    results.add(asked in text, f"{what}: the line says what it asks: {text!r}")
    time.sleep(3)
    others = front.others(since, pid)
    results.add(not others, f"{what}: nothing came before BAE while it was read: {others}")
    bae.shot("waits")
    link = names.find("Open Window") or names.find("打开窗口")
    results.add(bool(link), f"{what}: a link opens the window")
    if not link:
        return
    click(*link[1])
    title = "BAE asks" if what == "box" else "BAE Registration"
    window = until(lambda: about(U.GetForegroundWindow())[1] == title and U.GetForegroundWindow(), 60, None)
    results.add(bool(window), f"{what}: the window is in front: {about(U.GetForegroundWindow())}")
    bae.shot("open")
    if not window:
        return
    if what == "form":
        # Without a name "OK" does nothing: it is there until the user is done.
        click(*child(window, "Button"))
        results.add(bool(U.IsWindow(window)), "form: it stays until it is filled in")
        click(*child(window, "Edit"))
        write("Ann 安")
        time.sleep(0.5)
        bae.shot("filled")
        click(*child(window, "Button"))
        answer = "registered Ann 安"
    elif what == "box":
        press(ord("Y"))
        answer = "answered 6"
    else:
        press(0x12, 0x73)  # Alt+F4
        answer = "closed"
    got = until(lambda: answer in said(), 30, None)
    results.add(bool(got), f"{what}: the plug-in got the answer: {said()[-3:]}")
    results.add(bool(until(ours, 10, None)), f"{what}: BAE is in front again: {about(U.GetForegroundWindow())}")
    if what == "closed":
        failed = until(lambda: bae_said("AE plug-in not loaded"), 60, None)
        results.add(bool(failed), "closed: BAE notes that the plug-in is not there")
    else:
        effects = until(lambda: bae_said("AE plug-ins: 1 effects"), 60, None)
        results.add(bool(effects), f"{what}: its effect is there")
        gone = until(lambda: not names.find("opens_windows"), 30, None)
        results.add(bool(gone), f"{what}: the line is gone")
    # BAE goes on, and so does the plug-in. (Its first page takes the keys while it is there.)
    def new_project():
        return names.find("New project") or names.find("新建项目")

    new = new_project()
    if new:
        click(*new[1])
    left = until(lambda: not new_project(), 30, None)
    results.add(bool(new and left), f"{what}: the first page is gone after a click on {new}")
    if not (new and left):
        bae.shot("first_page")
        return
    since = max(0, len(front.seen) - 1)
    if what != "closed":
        print(bae.tool("script_run", source=COMP)[:300])
        drew = until(lambda: "draws" in said(), 120, None)
        results.add(bool(drew), f"{what}: it draws")
        time.sleep(3)
        bae.shot("drawn")
        others = front.others(since, pid)
        results.add(not others, f"{what}: nothing came before BAE while it drew: {others}")
        if what == "form":
            asked_later(results, front, bae, names, said, ours, asks)
    else:
        print(bae.tool("script_run", source=COMP.replace("BAE Opens Windows", "ADBE Fill"))[:300])
    def state():
        """The project, as far as the scripts here change it."""
        return json.loads(bae.tool("script_run", source=STATE))["output"]["result"]

    before = state()
    click(*bae.at((0.2, 0.93)))
    press(CTRL, ord("Z"))
    after = until(lambda: state() != before and state(), 30, None)
    bae.shot("undone")
    results.add(bool(after), f"{what}: BAE takes keys: {before!r}, after Ctrl+Z {after!r}")
    results.add(bae.process.poll() is None, f"{what}: BAE is there")
    press(ESC)


def asked_later(results, front, bae, names, said, ours, asks):
    """What the plug-in asks once it is in use, each time in a box that belongs to the window it has for BAE's."""
    pid = bae.process.pid

    def seen():
        window = U.GetForegroundWindow()
        return about(window)[1] == "BAE asks" and window

    def answered(what, wait=0):
        time.sleep(wait)
        bae.shot(what)
        press(ord("Y"))
        got = until(lambda: f"{what} answered 6" in said(), 30, None)
        results.add(bool(got), f"{what}: the plug-in got the answer: {said()[-3:]}")
        owned = f"asks for {what} in AE's window"
        results.add(owned in said(), f"{what}: it had a window to ask in front of")
        results.add(bool(until(ours, 15, None)), f"{what}: BAE is in front again: {about(U.GetForegroundWindow())}")

    # The user changes something of the effect's: what that opens is for them, and there at once.
    press(0x72)  # F3: the effect's controls.
    time.sleep(2)
    # (F3 closes them, too, where they were open.)
    box = until(lambda: names.find("Asks", True), 20, None)
    if not box:
        press(0x72)
        box = until(lambda: names.find("Asks", True), 20, None)
    print("checkbox", box)
    bae.shot("controls")
    if box:
        click(*box[1])
    found = until(seen, 60, None)
    bae.shot("clicked")
    results.add(bool(found), f"change: the question is in front: {about(U.GetForegroundWindow())}")
    if found:
        answered("change")

    # What it asks when it only updates its controls, which show one more effect of its, or in its idle time, is said in the corner first.
    for what, script in (("update", COMP), ("idle", NAME)):
        starts = len([line for line in said() if line.startswith("starts")])
        with open(asks, "w") as file:
            file.write(what)
        since = max(0, len(front.seen) - 1)
        print(bae.tool("script_run", source=script)[:200])
        line = until(lambda: names.find("Is it all right?"), 60, None)
        results.add(bool(line), f"{what}: the line says what it asks: {line}")
        others = front.others(since, pid)
        results.add(not others, f"{what}: nothing came before BAE by itself: {others}")
        link = line and (names.find("Open Window") or names.find("打开窗口"))
        if not link:
            continue
        click(*link[1])
        found = until(seen, 60, None)
        results.add(bool(found), f"{what}: the question is in front: {about(U.GetForegroundWindow())}")
        if not found:
            print("still said:", names.find("Is it all right?"), said()[-3:])
            bae.shot(f"{what}_not_seen")
            continue
        if what == "update":
            answered(what)
        else:
            # (Longer than an idle hook without a question may take.)
            answered(what, 12)
            time.sleep(5)
            now = len([line for line in said() if line.startswith("starts")])
            results.add(now == starts + 1, f"{what}: it started once more: {starts}, then {now}")


if __name__ == "__main__":
    main()
