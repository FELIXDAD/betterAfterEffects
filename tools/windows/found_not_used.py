"""A plug-in that is there and cannot be used says why, in the real window (Windows).

    python tools/windows/found_not_used.py path/to/bae.exe out_folder project.aep

A plug-in that lacks a DLL is put into BAE's folder: the line in the corner leads to the reason, the page
Plug-in & Script Folders of Preferences has it too, with the DLL's name. Once that is beside the plug-in,
Search Again takes it, and it paints a layer. Meanwhile an After Effects that nobody wrote down is found
where people put programs, and one that is only what opens a .aep.

Needs rustc for the plug-ins (test_plug_in.rs). See bae_window.py: only for a computer nobody uses, and
without After Effects.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import winreg

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import ESC, HOME_NEW_PROJECT, Results, click, press, until  # noqa: E402
from own_folders import ADOBE, CATEGORY, SCENE, Person, painted, plug_in, put  # noqa: E402

DISK = "D:\\" if os.path.isdir("D:\\") else "C:\\"
# Where BAE looks when it knows of no After Effects, and where it does not.
ON_DISK = os.path.join(DISK, "Adobe After Effects 2023")
OPENS_AEP = os.path.join(DISK, "BAE test", "copied AE")
CLASSES = "Software\\Classes"
KIND = "BAE.Test.Project"
PAGE = "Plug-in & Script Folders..."
MISSING = "bae_beside.dll"
COLOR = (20, 120, 250)


def after_effects(app, name):
    """What is in the folder of an After Effects, with a plug-in `name` in it."""
    inside = os.path.join(app, "Support Files")
    put(os.path.join(inside, "AfterFX.exe"), "")
    plug_in(name, (200, 100, 0), os.path.join(inside, "Plug-ins", "Vendor", "its.aex"))
    return os.path.join(inside, "AfterFX.exe")


def library(to):
    """The DLL that is missing."""
    work = tempfile.mkdtemp()
    put(os.path.join(work, "beside.rs"), '#[unsafe(no_mangle)] pub extern "C" fn beside() {}')
    subprocess.run(["rustc", "--edition", "2024", "--crate-type", "cdylib", "-C", "panic=abort", "-o", "made.dll",
                    "beside.rs"], cwd=work, check=True)
    shutil.copy(os.path.join(work, "made.dll"), to)
    shutil.rmtree(work, ignore_errors=True)


def aep_opens_with(program):
    """Has Windows open a .aep with `program`; with None as before."""
    if program is None:
        for key in (f"{CLASSES}\\{KIND}\\shell\\open\\command", f"{CLASSES}\\{KIND}\\shell\\open",
                    f"{CLASSES}\\{KIND}\\shell", f"{CLASSES}\\{KIND}"):
            try:
                winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)
            except OSError:
                pass
        with winreg.CreateKey(winreg.HKEY_CURRENT_USER, f"{CLASSES}\\.aep") as key:
            winreg.SetValueEx(key, "", 0, winreg.REG_SZ, "")
        return
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, f"{CLASSES}\\.aep") as key:
        winreg.SetValueEx(key, "", 0, winreg.REG_SZ, KIND)
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, f"{CLASSES}\\{KIND}\\shell\\open\\command") as key:
        winreg.SetValueEx(key, "", 0, winreg.REG_SZ, f'"{program}" "%1"')


def names(me, *patterns):
    """Whether each of `patterns` names something in the window."""
    return all(me.mouse.rects(p) for p in patterns)


def try_it(results, program, out):
    plugin = os.path.join(program, "Plug-ins", "needs.aex")
    plug_in("BAE Needs", COLOR, plugin, "--cfg", "needs")
    after_effects(ON_DISK, "BAE On Disk")
    me = Person(os.path.join(program, "bae.exe"), os.path.join(out, "needs"))
    bae, mouse = me.bae, me.mouse
    click(*bae.at_points(HOME_NEW_PROJECT))
    link = until(lambda: mouse.rects("^Show Why$"), 60, None)
    bae.shot("the line")
    results.add(bool(link), "a line says that a plug-in could not be loaded")
    if link:
        why = lambda: mouse.rects(f"needs\\.aex[\\s\\S]*missing: {MISSING}")  # noqa: E731
        said = None
        # (A click can be lost while it still prepares things.)
        for _ in range(3):
            there = mouse.rects("^Show Why$")
            if said or not there:
                break
            left, top, right, bottom = there[0]
            mouse.hand.click(((left + right) / 2, (top + bottom) / 2))
            said = until(why, 20, None)
        said = said or until(why, 20, None)
        mouse.settle()
        bae.shot("why")
        results.add(bool(said), f"its link says that {MISSING} is missing")
        if not said:
            print("the window has:", [n[0] for n in mouse.panels.read()][:60], flush=True)
        press(ESC)
    bae.prepared()
    print("scene:", bae.tool("script_run", source=SCENE)[:200], flush=True)
    mouse.settle()
    seen = me.effects(["BAE On Disk"])
    results.add(seen == ["BAE On Disk"], f"Effect > {CATEGORY} has the plug-in of an After Effects nobody wrote down: {seen}")

    mouse.menu("Edit", "Preferences", PAGE)
    listed = until(lambda: names(me, "^Found, but not used:$", "^needs\\.aex$", f"missing: {MISSING}"), 30, None)
    mouse.settle()
    bae.shot("the page")
    results.add(bool(listed), "Preferences has it too, with the reason")
    library(os.path.join(os.path.dirname(plugin), MISSING))
    aep_opens_with(after_effects(OPENS_AEP, "BAE Opens"))
    mouse.hand.click(mouse.middle("^Search Again$"))
    gone = until(lambda: not mouse.rects("^Found, but not used:$"), 60, None)
    mouse.settle()
    bae.shot("searched again")
    results.add(bool(gone), "with the DLL there and Search Again it is not in the list any more")
    press(ESC)
    mouse.settle()
    wanted = ["BAE Needs", "BAE Opens"]
    seen = me.effects(wanted)
    results.add(seen == wanted, f"it is in the menu, with the plug-in of the After Effects that opens a .aep: {seen}")
    if "BAE Needs" in seen:
        mouse.menu("Effect", CATEGORY, "BAE Needs")
        until(lambda: painted(COLOR) > 0.2, 60, None)
        bae.shot("painted")
        results.add(painted(COLOR) > 0.2, f"its effect paints the layer: {painted(COLOR):.0%} of the middle")
    me.end()


def in_chinese(results, program, out):
    """The page once more as most people see it."""
    os.remove(os.path.join(program, "Plug-ins", MISSING))
    me = Person(os.path.join(program, "bae.exe"), os.path.join(out, "chinese"), {"appearance.language": "zh-CN"})
    click(*me.bae.at_points(HOME_NEW_PROJECT))
    me.bae.prepared()
    me.mouse.settle()
    me.mouse.menu("编辑\\(E\\)", "首选项(F)", "插件和脚本文件夹...")
    listed = until(lambda: names(me, "^找到了，但没用上：$", "^needs\\.aex$", f"文件不在：{MISSING}"), 60, None)
    me.mouse.settle()
    me.bae.shot("the page")
    results.add(bool(listed), "the page says it in Chinese")
    me.end()


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out, results = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), Results()
    if os.path.isdir(ADOBE) and any(n.startswith("Adobe After Effects") for n in os.listdir(ADOBE)):
        sys.exit("RESULT BAD After Effects is installed here: nothing was tried")
    program = os.path.join(out, "BAE of its own")
    shutil.rmtree(program, ignore_errors=True)
    shutil.copytree(os.path.dirname(exe), program)
    try:
        try_it(results, program, out)
        in_chinese(results, program, out)
    finally:
        aep_opens_with(None)
        for folder in (ON_DISK, os.path.dirname(OPENS_AEP)):
            shutil.rmtree(folder, ignore_errors=True)
    print("RESULT failed:", results.failed, flush=True)
    sys.exit(1 if results.failed else 0)


if __name__ == "__main__":
    main()
