"""A package of a pack to try, on a computer that has BAE (Windows): it keeps to itself.

    python tools/windows/trial_beside_bae.py path/to/bae.exe path/to/BPR-package bpr 2026-12-27 out

`bae.exe` is a released one. It gets settings and saves a project, in the folders BAE really has
(not in a BAE_HOME). Then the package opens that project: nothing in BAE's folders and in the project
is another afterwards, what it saves goes where it is told, and all else is in folders of its own.
At last both run at the same time, with the same project. See bae_window.py: only for a computer
nobody uses, and that had no BAE before.
"""

import hashlib
import json
import os
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import C, CTRL, ENTER, ESC, U, Bae, Results, press, until, write  # noqa: E402

ROAMING, LOCAL = os.environ["APPDATA"], os.environ["LOCALAPPDATA"]
SETTINGS = {
    "scripting_expressions.allow_scripts_to_write_files": True,
    "project.collaborator_name": "Somebody",
    "appearance.language": "en",
}
MAKE = """var c = app.project.items.addComp("Scene", 640, 360, 1, 5, 30);
c.layers.addSolid([1, 0, 0], "Red", 100, 100, 1); app.project.save(new File("%s")); "saved";"""


class Program(Bae):
    """One with the folders it has when a person starts it."""

    def __init__(self, exe, out, folder, *arguments, **environment):
        os.makedirs(out, exist_ok=True)
        self.out, self.shots, self.session, self.n = out, 0, None, 0
        self.home = os.path.join(LOCAL, folder)
        self.log = open(os.path.join(out, "log.txt"), "wb")
        env = {k: v for k, v in os.environ.items() if not k.startswith("BAE_")}
        self.process = subprocess.Popen(
            [exe, "--log", "info", *arguments], stdout=self.log, stderr=self.log, env={**env, **environment})
        self.window = until(self.find, 120, None)
        assert self.window, f"no window; ended with {self.process.poll()}"

    def title(self):
        text = C.create_unicode_buffer(400)
        U.GetWindowTextW(self.window, text, 400)
        return text.value

    def close(self):
        """As the cross of its window does."""
        U.PostMessageW(self.window, 0x0010, 0, None)
        ended = until(lambda: self.process.poll() is not None, 60, None)
        if not ended:
            self.shot("does_not_end")
            self.process.kill()
        return bool(ended)


def files(*folders):
    """What is in the folders, by content; a folder is there, too."""
    found = {}
    for top in folders:
        for folder, _, names in os.walk(top):
            found[folder] = "folder"
            for name in names:
                path = os.path.join(folder, name)
                with open(path, "rb") as file:
                    found[path] = hashlib.sha256(file.read()).hexdigest()
        if os.path.isfile(top):
            with open(top, "rb") as file:
                found[top] = hashlib.sha256(file.read()).hexdigest()
    return found


def differences(before, after):
    return sorted(p for p in before.keys() | after.keys() if before.get(p) != after.get(p))


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    bae_exe, package, app, day, out = sys.argv[1:6]
    bae_exe, out = os.path.abspath(bae_exe), os.path.abspath(out)
    exe, name = os.path.join(os.path.abspath(package), app + ".exe"), app.upper()
    results = Results()
    for folder in (ROAMING, LOCAL):
        assert not os.path.exists(os.path.join(folder, "BAE")), "BAE was here before: not on this computer"

    # BAE, as somebody has it: its settings, a project.
    os.makedirs(os.path.join(ROAMING, "BAE"))
    with open(os.path.join(ROAMING, "BAE", "preferences.json"), "w") as file:
        json.dump({"kind": "bae-preferences", "version": 1, "data": SETTINGS}, file)
    work = os.path.join(out, "work")
    os.makedirs(work)
    film = os.path.join(work, "Film.bae")
    bae = Program(bae_exe, os.path.join(out, "bae"), "BAE")
    until(bae.endpoint, 90, "endpoint of BAE")
    print(bae.tool("script_run", source=MAKE % film.replace("\\", "/"))[:300])
    results.add(until(lambda: os.path.exists(film), 30, None), "BAE saved a project")
    time.sleep(3)
    print("BAE ended by itself:", bae.close())
    time.sleep(2)

    # The package, with that project.
    said = subprocess.run([exe, "--version"], capture_output=True, text=True, timeout=60).stdout.strip()
    results.add(day in said, f"it says which day it is of: {said}")
    others = {f: set(os.listdir(f)) for f in (ROAMING, LOCAL)}
    before = files(os.path.join(ROAMING, "BAE"), os.path.join(LOCAL, "BAE"), work)
    trial = Program(exe, os.path.join(out, app), f"{name} Trial", film, BAE_LANG="zh_CN")
    until(trial.endpoint, 90, "endpoint of the package")
    results.add(day in trial.title() and name in trial.title(), f"its window says what it is: {trial.title()}")
    time.sleep(12)
    trial.front()
    trial.shot("a_copy_is_open")
    comps = until(trial.comps, 60, None)
    results.add(comps, f"the project of BAE is open: {comps}")
    press(ENTER)
    time.sleep(2)
    # Save asks where: it is a copy, in no place.
    press(CTRL, ord("S"))
    dialog = until(trial.dialog, 40, None)
    trial.shot("save_asks_where")
    results.add(dialog, "Save asks where")
    mine = os.path.join(work, f"Mine.{app}")
    if dialog:
        time.sleep(2)
        press(CTRL, ord("A"))
        write(os.path.splitext(mine)[0])
        time.sleep(1)
        press(ENTER)
        results.add(until(lambda: os.path.exists(mine), 60, None), f"what it saves is a project of its own: {os.listdir(work)}")
        time.sleep(3)
        trial.shot("saved")
    else:
        press(ESC)
    results.add(trial.close(), "it ends")
    time.sleep(3)
    changed = differences(before, files(os.path.join(ROAMING, "BAE"), os.path.join(LOCAL, "BAE"), work))
    changed = [p for p in changed if not p.startswith(mine)]
    results.add(not changed, f"BAE's folders and its project are as they were: {changed[:12]}")
    new = {f: sorted(set(os.listdir(f)) - others[f]) for f in others}
    results.add(all(n == [f"{name} Trial"] for n in new.values()), f"new folders: {new}")
    known = subprocess.run(["reg", "query", r"HKCU\Software\Classes", "/s", "/d", "/f", f"{app}.exe"], capture_output=True, text=True)
    results.add(known.returncode == 1, f"no kind of file opens in it: {known.stdout[:300]}")

    # Both at once.
    bae = Program(bae_exe, os.path.join(out, "bae2"), "BAE", film)
    until(bae.endpoint, 90, "endpoint of BAE")
    trial = Program(exe, os.path.join(out, app + "2"), f"{name} Trial", film, BAE_LANG="zh_CN")
    until(trial.endpoint, 90, "endpoint of the package")
    time.sleep(10)
    trial.shot("both")
    results.add(bae.process.poll() is None and trial.process.poll() is None, "both run at the same time")
    results.add(until(bae.comps, 60, None) and until(trial.comps, 60, None), "both have the project open")
    trial.close()
    results.add(bae.process.poll() is None and bae.comps(), "BAE goes on when the other one ends")
    results.end(bae)


if __name__ == "__main__":
    main()
