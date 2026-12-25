"""Pasting from an Illustrator that takes its time (Windows): BAE fetches what was copied while its window
is in front, before the keys are pressed.

    python tools/windows/fetch_ahead.py path/to/bae.exe out_folder project.aep

A second program, named Illustrator.exe as the real one is, copies artwork as Illustrator does: it makes
its data only when somebody asks for them, and that takes it 4 seconds: longer than the real one takes,
but a machine without a graphics card hears of a key a second late. The windows are clicked as a person
goes from one to the other. See bae_window.py: only for a computer nobody uses.
"""

import os
import re
import shutil
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import CTRL, PLACES, C, K, Results, U, W, open_project, press, start, tap  # noqa: E402

TAKES = 4
AT = (1500, 860, 380, 140)
SQUARE = "0 0 0 0 1 0 0 Xa|0 1 0 0 0 Xy|100 100 m|100 300 L|300 300 L|300 100 L|100 100 L|f"
NATIVE = (
    "%!PS-Adobe-3.0|%%BeginSetup|%AI9_ColorModel: 1|%%EndSetup|%AI5_BeginLayer|"
    "1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb|(Art) Ln|0 A|0 Xw|" + SQUARE + "|LB|"
    "%AI5_EndLayer--|%%Trailer|"
).replace("|", "\r").encode()


def illustrator():
    """The other program. A line on its input has it copy; it says what it is asked for."""
    kinds = {U.RegisterClipboardFormatW(n): n for n in ("Adobe Illustrator PGF 14.0", "Portable Document Format")}
    proc = C.WINFUNCTYPE(C.c_ssize_t, W.HWND, W.UINT, W.WPARAM, W.LPARAM)

    def answer(window, message, w, l):
        if message == 0x8001:  # A line came: copy.
            while not U.OpenClipboard(window):
                time.sleep(0.005)
            U.EmptyClipboard()
            for kind in kinds:
                U.SetClipboardData(kind, None)
            U.CloseClipboard()
            print("copied", U.GetClipboardSequenceNumber(), flush=True)
            return 0
        if message == 0x0305 and w in kinds:  # WM_RENDERFORMAT
            print("asked", kinds[w], flush=True)
            time.sleep(TAKES)
            handle = K.GlobalAlloc(2, len(NATIVE))
            C.memmove(K.GlobalLock(handle), NATIVE, len(NATIVE))
            K.GlobalUnlock(handle)
            U.SetClipboardData(w, handle)
            print("gave", U.GetClipboardSequenceNumber(), flush=True)
            return 0
        return U.DefWindowProcW(window, message, w, l)

    class Class(C.Structure):
        _fields_ = [("style", W.UINT), ("proc", proc), ("a", C.c_int), ("b", C.c_int),
                    ("instance", W.HINSTANCE), ("icon", W.HICON), ("cursor", W.HANDLE),
                    ("brush", W.HBRUSH), ("menu", W.LPCWSTR), ("name", W.LPCWSTR)]

    keep = proc(answer)
    U.RegisterClassW(C.byref(Class(0, keep, 0, 0, None, None, None, 5, None, "Other")))
    # Over all others, so that it can be clicked; an ordinary window with a title.
    window = U.CreateWindowExW(8, "Other", "Illustrator", 0x10CF0000, *AT, None, None, None, None)

    def lines():
        for _ in sys.stdin:
            U.PostMessageW(window, 0x8001, 0, None)

    threading.Thread(target=lines, daemon=True).start()
    print("ready", flush=True)
    m = W.MSG()
    while U.GetMessageW(C.byref(m), None, 0, 0) > 0:
        U.TranslateMessage(C.byref(m))
        U.DispatchMessageW(C.byref(m))


class Illustrator:
    def __init__(self):
        # (Beside python.exe, whose files it needs.)
        name = os.path.join(os.path.dirname(sys.executable), "Illustrator.exe")
        shutil.copy(sys.executable, name)
        self.process = subprocess.Popen([name, os.path.abspath(__file__), "--illustrator"], text=True,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.said = []
        threading.Thread(target=self.hear, daemon=True).start()
        self.wait_for("ready")

    def hear(self):
        for line in self.process.stdout:
            self.said.append(line.strip())

    def wait_for(self, word, after=0):
        end = time.time() + 20
        while time.time() < end:
            if any(s.startswith(word) for s in self.said[after:]):
                return
            time.sleep(0.02)
        sys.exit(f"RESULT BAD the other program did not say {word}: {self.said}")

    def copy(self):
        n = len(self.said)
        self.process.stdin.write("copy\n")
        self.process.stdin.flush()
        self.wait_for("copied", n)

    def asked(self):
        return sum(s.startswith("asked") for s in self.said)


def main():
    exe, out, project = sys.argv[1:4]
    out, results, other = os.path.abspath(out), Results(), Illustrator()
    bae = start(exe, out)
    results.add(open_project(bae, project), "a project is opened from the welcome page")
    there, here = (AT[0] + 200, AT[1] + 80), bae.at(PLACES["the composition"])

    def logged():
        with open(os.path.join(out, "bae.txt"), encoding="utf-8", errors="replace") as log:
            return log.read()

    def case(name, wait, fetched, comes=1):
        """Copies there, comes here, waits `wait` seconds and pastes; `fetched`: what BAE may say of it."""
        tap(there)
        time.sleep(1)
        other.copy()
        time.sleep(0.3)
        asked, before, log = other.asked(), bae.layers(), len(logged())
        tap(here)
        time.sleep(wait)
        if comes:
            press(CTRL, ord("V"))
            came = len(bae.settled(before, 20)) - len(before)
            time.sleep(0.5)
        else:
            tap(there)
            time.sleep(2.5)
            came = len(bae.layers()) - len(before)
        new = logged()[log:]
        bae.shot(name.replace(" ", "_").replace(",", ""))
        how = re.search(r"Paste: (\S+) ms after the window came to the front, fetched before: (.*)", new)
        ms = re.search(r"on the screen, (\d+) ms after", new)
        asks = other.asked() - asked
        good = came == comes and asks == (1 if comes else 0)
        good = good and (not comes or bool(how and re.match(fetched, how[2])))
        results.add(good, f"{name} | layers came: {came}, Illustrator was asked {asks} times, "
                          f"{how[0] if how else 'no paste'}, on the screen after {ms[1] if ms else '?'} ms")
        if came:
            press(CTRL, ord("Z"))
            bae.settled(before + ["?"], 5)

    case("pasted once it is there", 6.5, "yes, and read")
    case("pasted while it is fetched", 1.5, "under way")
    case("pasted at once", 0.0, "no|under way")
    case("only passed by", 0.0, "", comes=0)
    print("the clipboard's number:", [s for s in other.said if s.startswith(("copied", "gave"))][:6])
    other.process.kill()
    results.end(bae)


if __name__ == "__main__":
    if sys.argv[1:] == ["--illustrator"]:
        illustrator()
    else:
        main()
