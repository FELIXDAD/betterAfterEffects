"""BAE's real window, used as a person uses it (Windows): what the tests in this folder share.

Starts bae.exe, brings its window to the front, presses keys and clicks with SendInput, puts things on
the clipboard of this computer as another program does, and asks the running BAE for its project over
its agent endpoint. Takes the clipboard, the keyboard and the pointer: only for a computer nobody uses
(a CI machine). README.md says how a test is written; run_all.py runs them all.
"""

import ctypes as C
import glob
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import urllib.request
from ctypes import wintypes as W

U = C.WinDLL("user32", use_last_error=True)
K = C.WinDLL("kernel32", use_last_error=True)
K.GlobalAlloc.restype = K.GlobalLock.restype = C.c_void_p
K.GlobalAlloc.argtypes = [W.UINT, C.c_size_t]
K.GlobalLock.argtypes = K.GlobalUnlock.argtypes = [C.c_void_p]
U.GetDpiForWindow.argtypes = [W.HWND]
U.SetProcessDpiAwarenessContext.argtypes = [C.c_void_p]
# Places are pixels of the screen, whatever the system's scale, as in what the window tells of itself.
U.SetProcessDpiAwarenessContext(C.c_void_p(-4))
U.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, C.c_void_p]
U.SetClipboardData.argtypes = [W.UINT, C.c_void_p]
U.SetClipboardData.restype = C.c_void_p
U.DefWindowProcW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
U.DefWindowProcW.restype = C.c_ssize_t
U.CreateWindowExW.restype = U.FindWindowExW.restype = W.HWND
U.FindWindowExW.argtypes = [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]
CF_TEXT, CF_UNICODETEXT = 1, 13


class Clipboard(threading.Thread):
    """The program that copied: its window owns the clipboard and answers for what it promised."""

    def __init__(self):
        super().__init__(daemon=True)
        self.ready, self.asked = threading.Event(), []
        self.start()
        self.ready.wait()

    def run(self):
        proc = C.WINFUNCTYPE(C.c_ssize_t, W.HWND, W.UINT, W.WPARAM, W.LPARAM)

        def answer(window, message, w, l):
            if message == 0x0305:  # WM_RENDERFORMAT: it has nothing to give.
                self.asked.append(w)
                return 0
            return U.DefWindowProcW(window, message, w, l)

        class Class(C.Structure):
            _fields_ = [("style", W.UINT), ("proc", proc), ("a", C.c_int), ("b", C.c_int),
                        ("instance", W.HINSTANCE), ("icon", W.HICON), ("cursor", W.HANDLE),
                        ("brush", W.HBRUSH), ("menu", W.LPCWSTR), ("name", W.LPCWSTR)]

        self.keep = proc(answer)
        U.RegisterClassW(C.byref(Class(0, self.keep, 0, 0, None, None, None, None, None, "Copied")))
        self.window = U.CreateWindowExW(0, "Copied", "Copied", 0, 0, 0, 0, 0, None, None, None, None)
        self.ready.set()
        m = W.MSG()
        while U.GetMessageW(C.byref(m), None, 0, 0) > 0:
            U.TranslateMessage(C.byref(m))
            U.DispatchMessageW(C.byref(m))

    def put(self, kinds):
        """`kinds`: a format's name or number and its data; `None`: promised, never given."""
        for _ in range(200):
            if U.OpenClipboard(self.window):
                break
            time.sleep(0.01)
        else:
            raise SystemExit("the clipboard is held by another program")
        U.EmptyClipboard()
        for kind, data in kinds:
            number = kind if isinstance(kind, int) else U.RegisterClipboardFormatW(kind)
            handle = None
            if data is not None:
                handle = K.GlobalAlloc(2, len(data))
                C.memmove(K.GlobalLock(handle), data, len(data))
                K.GlobalUnlock(handle)
            U.SetClipboardData(number, handle)
        U.CloseClipboard()


def wide(text):
    return (text + "\0").encode("utf-16-le")


class Key(C.Structure):
    _fields_ = [("vk", W.WORD), ("scan", W.WORD), ("flags", W.DWORD), ("time", W.DWORD),
                ("extra", C.c_size_t), ("pad", C.c_ubyte * 8)]


class Input(C.Structure):
    _fields_ = [("type", W.DWORD), ("key", Key)]


SHIFT, CTRL, INSERT, ENTER, ESC = 0x10, 0x11, 0x2D, 0x0D, 0x1B


def key(vk, up=False):
    extended = 1 if vk == INSERT else 0
    one = Input(1, Key(vk, U.MapVirtualKeyW(vk, 0), (2 if up else 0) | extended, 0, 0))
    assert U.SendInput(1, C.byref(one), C.sizeof(one)) == 1, C.get_last_error()


def press(*keys):
    """All down one after the other, and up again."""
    for up, order in ((False, keys), (True, keys[::-1])):
        for vk in order:
            key(vk, up)
            time.sleep(0.03)


def tap(at):
    """A click, and on at once."""
    U.SetCursorPos(int(at[0]), int(at[1]))
    time.sleep(0.05)
    U.mouse_event(2, 0, 0, 0, 0)
    U.mouse_event(4, 0, 0, 0, 0)


def click(x, y, times=1):
    # From somewhere else, as a hand does: where the pointer is already nothing tells a window that it is there.
    U.SetCursorPos(int(x) + 40, int(y) - 40)
    time.sleep(0.05)
    U.SetCursorPos(int(x), int(y))
    time.sleep(0.15)
    for _ in range(times):
        U.mouse_event(2, 0, 0, 0, 0)
        time.sleep(0.04)
        U.mouse_event(4, 0, 0, 0, 0)
        time.sleep(0.04)
    time.sleep(0.3)


# Buttons of the welcome page, in points from the corner below the menu bar.
HOME_OPEN_PROJECT = (107, 181)
HOME_NEW_PROJECT = (104, 134)
NEW_COMP = """var c = app.project.items.addComp("New", 640, 360, 1, 5, 30);
c.layers.addSolid([0, 0, 1], "Solid", 100, 100, 1); c.name;"""
OPEN_FIRST_COMP = """for (var i = 1; i <= app.project.numItems; i++) {
  var c = app.project.item(i); if (c instanceof CompItem) { c.openInViewer(); c.name; break; } }"""
# Where in the window, in parts of its size: empty places of the panels in the default workspace.
PLACES = {"the composition": (0.5, 0.35), "the timeline": (0.2, 0.93), "a layer in the timeline": (0.09, 0.795), "the project": (0.08, 0.4)}


def use_chinese(window):
    """Gives the window the Chinese keyboard, if the system has it; whether it is on."""
    U.LoadKeyboardLayoutW.restype = C.c_void_p
    layout = U.LoadKeyboardLayoutW("00000804", 1)
    if not layout:
        return False
    U.PostMessageW(window, 0x0050, 0, C.c_void_p(layout))  # WM_INPUTLANGCHANGEREQUEST
    time.sleep(1.5)
    U.GetKeyboardLayout.restype = C.c_void_p
    thread = U.GetWindowThreadProcessId(window, None)
    return (U.GetKeyboardLayout(thread) or 0) & 0xFFFF == 0x0804


class Bae:
    def __init__(self, exe, out, settings=None, log="info", home=None):
        """`settings`: preferences that are not as they come (bae-prefs' keys); `log`: what BAE_LOG takes;
        `home`: the settings and data of an earlier one (`Bae.home`), as if it was started again."""
        self.out, self.shots, self.session, self.n = out, 0, None, 0
        # Settings of its own: BAE is ended at once after a test, and would ask about the crash.
        self.home = home or os.path.join(out, "home")
        if not home:
            shutil.rmtree(self.home, ignore_errors=True)
            os.makedirs(os.path.join(self.home, "config"))
        if settings:
            with open(os.path.join(self.home, "config", "preferences.json"), "w") as file:
                json.dump({"kind": "bae-preferences", "version": 1, "data": settings}, file)
        self.log = open(os.path.join(out, "bae.txt"), "wb")
        self.process = subprocess.Popen([exe, "--log", log], stdout=self.log, stderr=self.log,
                                        env={**os.environ, "BAE_HOME": self.home})
        self.window = None
        for _ in range(600):
            self.window = self.find()
            if self.window or self.process.poll() is not None:
                break
            time.sleep(0.2)
        assert self.window, f"no window; ended with {self.process.poll()}"

    def find(self):
        found = []

        def each(window, _):
            pid = W.DWORD()
            U.GetWindowThreadProcessId(window, C.byref(pid))
            r = W.RECT()
            U.GetWindowRect(window, C.byref(r))
            if pid.value == self.process.pid and U.IsWindowVisible(window) and r.right - r.left > 500:
                found.append(window)
            return True

        U.EnumWindows(C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)(each), 0)
        return found[0] if found else None

    def prepared(self, seconds=240):
        """Waits until it has prepared what it prepares after its start. It stops for whoever uses the
        mouse: without a graphics card the window would be behind by minutes for as long as a test lasts."""
        def done():
            with open(self.log.name, encoding="utf-8", errors="replace") as log:
                return "warm-up done" in log.read()

        began = time.time()
        found = until(done, seconds, None)
        print(f"prepared after {time.time() - began:.0f} s" if found else "still preparing", flush=True)

    def dialog(self):
        """The system's window for choosing a file, once BAE shows it."""
        window = None
        while True:
            window = U.FindWindowExW(None, window, "#32770", None)
            if not window:
                return None
            pid = W.DWORD()
            U.GetWindowThreadProcessId(window, C.byref(pid))
            if pid.value == self.process.pid and U.IsWindowVisible(window):
                return window

    def front(self):
        U.ShowWindow(self.window, 3)
        for _ in range(20):
            U.SetForegroundWindow(self.window)
            time.sleep(0.2)
            if U.GetForegroundWindow() == self.window:
                break
            # Windows lets a program to the front that has had the last key.
            press(0x12)
        r = W.RECT()
        U.GetWindowRect(self.window, C.byref(r))
        print("window", r.left, r.top, r.right, r.bottom, "in front:", U.GetForegroundWindow() == self.window)

    def at(self, part):
        r = W.RECT()
        U.GetWindowRect(self.window, C.byref(r))
        return r.left + (r.right - r.left) * part[0], r.top + (r.bottom - r.top) * part[1]

    def scale(self):
        """Pixels for a point: 1.5 where the system's scale is 150 %."""
        return U.GetDpiForWindow(self.window) / 96

    def at_points(self, place):
        """Where a place is that is given in points from the corner below the menu bar."""
        corner = W.POINT(0, 0)
        U.ClientToScreen(self.window, C.byref(corner))
        return corner.x + place[0] * self.scale(), corner.y + place[1] * self.scale()

    def shot(self, name):
        try:
            from PIL import ImageGrab
        except ImportError:
            return
        self.shots += 1
        ImageGrab.grab().save(os.path.join(self.out, f"{self.shots:02}_{name}.png"))

    def endpoint(self):
        for file in glob.glob(os.path.join(self.home, "**", "mcp-endpoint.json"), recursive=True):
            there = json.load(open(file, encoding="utf-8"))
            if there["pid"] == self.process.pid:
                return there
        return None

    def ask(self, method, params):
        for _ in range(100):
            at = self.endpoint()
            if at:
                break
            time.sleep(0.2)
        self.n += 1
        note = method.startswith("notifications/")
        body = {"jsonrpc": "2.0", "method": method, "params": params}
        if not note:
            body["id"] = self.n
        head = {"Authorization": "Bearer " + at["token"], "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream"}
        if self.session:
            head["Mcp-Session-Id"] = self.session
        request = urllib.request.Request(at["url"], json.dumps(body).encode(), head)
        with urllib.request.urlopen(request, timeout=30) as answer:
            self.session = answer.headers.get("Mcp-Session-Id") or self.session
            data = answer.read()
        return json.loads(data) if data.strip() else None

    def tool(self, name, **arguments):
        if not self.session:
            self.ask("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                    "clientInfo": {"name": "paste-keys", "version": "1"}})
            self.ask("notifications/initialized", {})
        got = self.ask("tools/call", {"name": name, "arguments": arguments})
        result = got.get("result", got)
        return "".join(c.get("text", "") for c in result.get("content", [])) or json.dumps(got)

    def layers(self):
        """The paths of all layers in the project."""
        text = self.tool("prim_find", prim_type="Layer", limit=500)
        try:
            found = json.loads(text)
        except ValueError:
            return [text]
        return sorted(m["path"] for m in found["matches"])

    def comps(self):
        text = self.tool("prim_find", prim_type="Comp", limit=100)
        try:
            found = json.loads(text)
        except ValueError:
            return []
        return [m["path"] for m in found.get("matches", [])]

    def settled(self, before, seconds):
        """The layers once they are others than `before`, or after `seconds`."""
        end = time.time() + seconds
        while time.time() < end:
            now = self.layers()
            if now != before:
                time.sleep(0.7)
                return self.layers()
            time.sleep(0.25)
        return self.layers()


def until(there, seconds, what):
    """Drawing goes slowly on a machine without a graphics card: waits for things, not for times."""
    end = time.time() + seconds
    while time.time() < end:
        found = there()
        if found:
            time.sleep(1)
            return found
        time.sleep(0.3)
    if what:
        print("RESULT BAD no", what, flush=True)
    return None


def write(text):
    data = text.encode("utf-16-le")
    for i in range(0, len(data), 2):
        for flags in (4, 6):
            one = Input(1, Key(0, data[i] | data[i + 1] << 8, flags, 0, 0))
            U.SendInput(1, C.byref(one), C.sizeof(one))
        time.sleep(0.01)


def start(exe, out, settings=None):
    """A new BAE, in front, on its welcome page."""
    os.makedirs(out, exist_ok=True)
    bae = Bae(os.path.abspath(exe), out, settings)
    until(bae.endpoint, 60, "endpoint")
    time.sleep(6)
    bae.front()
    bae.shot("start")
    return bae


def open_project(bae, project):
    """`project` in BAE and its first comp in the viewer. False: no window to choose a file came, and
    a new project is there instead. Ends the test where that does not work either."""
    project = os.path.abspath(project)
    # As a person opens a project: from the welcome page, in the system's window. (Ctrl+O there
    # is press_keys.py's.)
    opened = False
    for ask in (lambda: click(*bae.at_points(HOME_OPEN_PROJECT)), lambda: press(CTRL, ord("O"))):
        ask()
        dialog = until(bae.dialog, 30, None)
        if dialog:
            time.sleep(2)
            write(project)
            time.sleep(1)
            bae.shot("open")
            press(ENTER)
            opened = True
            break
    if not opened:
        bae.shot("no_dialog")
        print("no window to open a project; a new one instead")
        click(*bae.at_points(HOME_NEW_PROJECT))
        time.sleep(6)
        print(bae.tool("script_run", source=NEW_COMP)[:200])
    comps = until(bae.comps, 90, "comp in the project")
    time.sleep(8)
    bae.shot("opened")
    # What it says of the project is read and closed.
    for _ in range(2):
        press(ESC)
        time.sleep(2)
    bae.front()
    print("comps:", comps, "layers:", len(bae.layers()))
    print("opened:", bae.tool("script_run", source=OPEN_FIRST_COMP)[:300])
    time.sleep(8)
    bae.shot("project")
    if not comps:
        bae.process.kill()
        sys.exit("RESULT BAD no project: nothing was measured")
    return opened


class Results:
    """The RESULT lines of a test, and whether all is as it should be."""

    def __init__(self):
        self.failed = 0

    def add(self, good, text):
        self.failed += not good
        print("RESULT", "ok " if good else "BAD", text, flush=True)

    def skipped(self, text):
        print("RESULT --  ", text, flush=True)

    def end(self, bae):
        """Closes BAE and ends the program: with 1 where something is not as it should be."""
        print("RESULT failed:", self.failed, flush=True)
        bae.process.kill()
        sys.exit(1 if self.failed else 0)
