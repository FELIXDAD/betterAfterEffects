"""What extension panels do with Node, in the real BAE with the system's WebView (Windows; macOS too).

    python tools/windows/panel_checks.py path/to/bae.exe out_folder [project.aep] [name of a check]...

Puts the extension crates/bae-cep/tests/panel into BAE's folder for them. It starts with BAE, without a window,
and does what panels do: programs, files, ciphers, HTTP. What came of it is compared with what After Effects
gave (expected.json). Unsigned extensions load as in After Effects only with PlayerDebugMode on, which is put
back afterwards.
"""

import json
import os
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
PANEL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "crates", "bae-cep", "tests", "panel")
KEY = r"Software\Adobe\CSXS.12"


def unsigned(on):
    """Lets unsigned extensions load, or puts back what was there: (before)."""
    if sys.platform != "win32":
        # (Theirs to say on a Mac: `defaults write com.adobe.CSXS.12 PlayerDebugMode 1`.)
        return None
    import winreg

    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, KEY) as key:
        try:
            before = winreg.QueryValueEx(key, "PlayerDebugMode")[0]
        except OSError:
            before = None
        if on is None:
            winreg.DeleteValue(key, "PlayerDebugMode")
        else:
            winreg.SetValueEx(key, "PlayerDebugMode", 0, winreg.REG_SZ, on)
    return before


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    home, temp = os.path.join(out, "home"), os.path.join(out, "temp")
    for folder in (home, temp):
        shutil.rmtree(folder, ignore_errors=True)
        os.makedirs(folder)
    panel = os.path.join(home, "data", "CEP", "extensions", "org.bae.checks")
    shutil.copytree(PANEL, panel)
    # (run_all.py gives a project, too.)
    only = [name for name in sys.argv[3:] if not name.endswith(".aep")]
    if only:
        with open(os.path.join(panel, "only.js"), "w", encoding="utf-8") as file:
            file.write(f"window.BAE_PANEL_ONLY = {json.dumps(only)};")
    said = os.path.join(temp, "bae-panel-checks.json")
    env = {**os.environ, "BAE_HOME": home, "TEMP": temp, "TMP": temp, "TMPDIR": temp}
    before = unsigned("1")
    log = open(os.path.join(out, "bae.txt"), "wb")
    bae = subprocess.Popen([exe, "--log", "info"], stdout=log, stderr=log, env=env)
    try:
        began = time.time()
        while not os.path.exists(said) and bae.poll() is None and time.time() - began < 240:
            time.sleep(0.5)
    finally:
        bae.kill()
        bae.wait()
        log.close()
        unsigned(before)
    with open(log.name, encoding="utf-8", errors="replace") as file:
        print("".join(line for line in file if "CEP panel" in line or "org.bae.checks" in line))
    if not os.path.exists(said):
        print("RESULT BAD the panel says nothing")
        sys.exit(1)
    with open(said, encoding="utf-8") as file:
        found = json.load(file)
    with open(os.path.join(PANEL, "expected.json"), encoding="utf-8") as file:
        wanted = {name: value for name, value in json.load(file).items() if not only or name in only}
    bad = [name for name in wanted if found.get(name) != wanted[name]]
    for name in bad:
        print(f"{name}\n  After Effects: {json.dumps(wanted[name], ensure_ascii=False)[:900]}\n  BAE:           {json.dumps(found.get(name), ensure_ascii=False)[:900]}")
    with open(said.replace("checks", "times"), encoding="utf-8") as file:
        times = sorted(json.load(file).items(), key=lambda one: -one[1])
    print("the slowest:", ", ".join(f"{name} {ms} ms" for name, ms in times[:8]))
    print(f"RESULT {'BAD' if bad else 'ok '} {len(wanted) - len(bad)} of {len(wanted)} as in After Effects" + (f"; not: {', '.join(bad)}" if bad else ""))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
