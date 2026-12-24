"""Ctrl+V in BAE's window after a copy in Illustrator, pressed for real (Windows).

    python tools/windows/paste_keys.py path/to/bae.exe out_folder project.aep

Puts what Illustrator copies on the clipboard of this computer, presses the keys with SendInput and
asks the running BAE for its layers over its agent endpoint. Takes the clipboard, the keyboard and
the pointer: only for a computer nobody uses (a CI machine). Prints a RESULT line for each case, and
ends with 1 where one of them is not as it should be. Screenshots go to the folder (needs Pillow).
"""

import ctypes as C
import glob
import json
import os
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
U.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, C.c_void_p]
U.SetClipboardData.argtypes = [W.UINT, C.c_void_p]
U.SetClipboardData.restype = C.c_void_p
U.DefWindowProcW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
U.DefWindowProcW.restype = C.c_ssize_t
U.CreateWindowExW.restype = U.FindWindowExW.restype = W.HWND
U.FindWindowExW.argtypes = [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]
CF_TEXT, CF_UNICODETEXT = 1, 13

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


class Key(C.Structure):
    _fields_ = [("vk", W.WORD), ("scan", W.WORD), ("flags", W.DWORD), ("time", W.DWORD),
                ("extra", C.c_size_t), ("pad", C.c_ubyte * 8)]


class Input(C.Structure):
    _fields_ = [("type", W.DWORD), ("key", Key)]


SHIFT, CTRL, INSERT, ENTER, ESC = 0x10, 0x11, 0x2D, 0x0D, 0x1B


def press(*keys):
    """All down one after the other, and up again."""
    for flags, order in ((0, keys), (2, keys[::-1])):
        for vk in order:
            extended = 1 if vk == INSERT else 0
            one = Input(1, Key(vk, U.MapVirtualKeyW(vk, 0), flags | extended, 0, 0))
            assert U.SendInput(1, C.byref(one), C.sizeof(one)) == 1, C.get_last_error()
            time.sleep(0.03)


def click(x, y, times=1):
    U.SetCursorPos(int(x), int(y))
    time.sleep(0.15)
    for _ in range(times):
        U.mouse_event(2, 0, 0, 0, 0)
        time.sleep(0.04)
        U.mouse_event(4, 0, 0, 0, 0)
        time.sleep(0.04)
    time.sleep(0.3)


HOME_OPEN_PROJECT = (0.0455, 0.206)
HOME_NEW_PROJECT = (0.0444, 0.165)
NEW_COMP = """var c = app.project.items.addComp("New", 640, 360, 1, 5, 30);
c.layers.addSolid([0, 0, 1], "Solid", 100, 100, 1); c.name;"""
OPEN_FIRST_COMP = """for (var i = 1; i <= app.project.numItems; i++) {
  var c = app.project.item(i); if (c instanceof CompItem) { c.openInViewer(); c.name; break; } }"""
# Where in the window, in parts of its size: empty places of the panels in the default workspace.
PLACES = {"the composition": (0.5, 0.35), "the timeline": (0.2, 0.93), "a layer in the timeline": (0.09, 0.795), "the project": (0.08, 0.4)}


PROJECT_SEARCH = (0.08, 0.2315)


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
    def __init__(self, exe, out):
        self.out, self.shots, self.session, self.n = out, 0, None, 0
        home = os.path.join(out, "home")
        for name in ("APPDATA", "LOCALAPPDATA"):
            os.makedirs(os.path.join(home, name), exist_ok=True)
        self.env = dict(os.environ)
        self.log = open(os.path.join(out, "bae.txt"), "wb")
        self.process = subprocess.Popen([exe, "--log", "info"], stdout=self.log, stderr=self.log, env=self.env)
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

    def shot(self, name):
        try:
            from PIL import ImageGrab
        except ImportError:
            return
        self.shots += 1
        ImageGrab.grab().save(os.path.join(self.out, f"{self.shots:02}_{name}.png"))

    def endpoint(self):
        roots = [os.environ.get("LOCALAPPDATA", ""), os.environ.get("APPDATA", "")]
        for root in roots:
            for file in glob.glob(os.path.join(root, "**", "mcp-endpoint.json"), recursive=True):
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


def main():
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    project = os.path.abspath(sys.argv[3])
    os.makedirs(out, exist_ok=True)
    clipboard = Clipboard()
    bae = Bae(exe, out)
    until(bae.endpoint, 60, "endpoint")
    time.sleep(6)
    bae.front()
    bae.shot("start")
    failed = 0
    # As a person opens a project: from the welcome page, in the system's window. (The keys do
    # nothing on that page.)
    for start in (lambda: click(*bae.at(HOME_OPEN_PROJECT)), lambda: press(CTRL, ord("O"))):
        start()
        dialog = until(bae.dialog, 30, None)
        if dialog:
            time.sleep(2)
            write(project)
            time.sleep(1)
            bae.shot("open")
            press(ENTER)
            break
    else:
        bae.shot("no_dialog")
        print("no window to open a project; a new one instead")
        click(*bae.at(HOME_NEW_PROJECT))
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
        sys.exit("RESULT no project: nothing was measured")

    def case(name, copied, keys, comes, focus=None):
        """Presses `keys`; `comes`: how many layers there should be more, one undo takes them back."""
        nonlocal failed
        clipboard.asked.clear()
        clipboard.put(COPIES[copied])
        time.sleep(0.4)
        if focus:
            focus()
        before = bae.layers()
        press(*keys)
        after = bae.settled(before, 25 if comes else 6)
        bae.shot(name.replace(" ", "_").replace(",", "").replace("+", "_"))
        came, back = len(after) - len(before), before
        if came:
            press(CTRL, ord("Z"))
            back = bae.settled(after, 15)
        good = came == comes and back == before
        failed += not good
        print("RESULT", "ok " if good else "BAD", f"{name} | layers came: {came}, one undo takes them back:",
              back == before, "| promised kinds asked for:", clipboard.asked, flush=True)

    paste = (CTRL, ord("V"))
    case("artwork alone", "art", paste, 1)
    case("artwork and its text", "art+text", paste, 1)
    case("artwork, its text promised", "art+promised", paste, 1)
    case("artwork, Shift+Insert", "art", (SHIFT, INSERT), 1)
    for panel, at in PLACES.items():
        case(f"artwork, a click in {panel} before", "art+promised", paste, 1, lambda at=at: click(*bae.at(at)))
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
        print("RESULT --  Chinese keyboard | not on this computer")
    # What is copied in BAE itself is pasted, too: the keys arrive, and it is the last copy.
    click(*bae.at(PLACES["the timeline"]))
    press(CTRL, ord("A"))
    time.sleep(1)
    press(CTRL, ord("C"))
    time.sleep(1)
    before = bae.layers()
    press(*paste)
    came = len(bae.settled(before, 25)) - len(before)
    failed += came <= 0
    bae.shot("own_layers")
    print("RESULT", "ok " if came > 0 else "BAD", f"BAE's own layers | layers came: {came}")
    print("RESULT failed:", failed)
    bae.process.kill()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
