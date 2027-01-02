"""Real winit input on an isolated GitHub Windows runner. Only target this app's HWND."""
from pathlib import Path
import ctypes as C
from ctypes import wintypes as W
import json
import math
import os
import subprocess as sp
import sys
import time

out = Path("nav-results").resolve()
out.mkdir(exist_ok=True)
os.environ.update(BAE_HOME=str(out / "home"), BETTER_TOUR=str(out / "event"))
from blend_window import open_scene, view, keys
from transfer_window import send
from cycles_window import capture

u = C.windll.user32
u.SetProcessDPIAware()
with (out / "better.log").open("w") as log:
    app = sp.Popen([sys.argv[1], "--safe-mode"], stdout=log, stderr=sp.STDOUT)

trace = {}
try:
    handles = []

    @C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def find(hwnd, _):
        pid = W.DWORD()
        u.GetWindowThreadProcessId(hwnd, C.byref(pid))
        r = W.RECT()
        u.GetClientRect(hwnd, C.byref(r))
        if pid.value == app.pid and u.IsWindowVisible(hwnd) and r.right > 500:
            handles.append(hwnd)
        return True

    for _ in range(250):
        u.EnumWindows(find, 0)
        if handles or app.poll() is not None:
            break
        time.sleep(.15)
    assert handles, app.poll()
    hwnd = W.HWND(handles[0])
    time.sleep(4)
    base = open_scene()
    x, y = map(round, base["origin"])
    trace["start"] = base
    capture("factory")
    send(f"move {x} {y}")
    front = keys("F27", "F31")
    trace["front"] = front
    s = u.GetDpiForWindow(hwnd) / 96

    def msg(kind, dx=0, dy=0, keys=0):
        p = W.POINT(round(s * (x + dx)), round(s * (y + dy)))
        if kind == 0x20a:
            u.ClientToScreen(hwnd, C.byref(p))
        ok = u.PostMessageW(hwnd, kind, keys, (p.x & 65535) | ((p.y & 65535) << 16))
        assert ok
        time.sleep(.24)

    for label, dx, dy in [("right",100,0),("left",-100,0),("up",0,-100),("down",0,100)]:
        keys("F27", "F31")
        msg(0x200)
        msg(0x207, keys=16)
        msg(0x200, dx, dy, 16)
        msg(0x208, dx, dy)
        trace[label] = view()
    msg(0x200)
    trace["prewheel"] = view()
    for key, amount in [("in",120),("out",-120)]:
        msg(0x20a, keys=amount << 16)
        trace[key] = view()
    capture("after")
    for k,item in trace.items():
        print(k,item["camera"],flush=True)
    for k,sign,i in [("right",1,8),("left",-1,8),("up",-1,9),("down",1,9)]:
        assert abs(trace[k]["camera"][i] - sign*math.sin(math.radians(40))) < .006, k
    centre = base["matrix"][12:15]
    depth = lambda k: math.dist(trace[k]["camera"][12:15],centre)
    assert abs(depth("prewheel") / depth("in") - 1.2) < .012
    assert abs(depth("out") / depth("in") - 1.2) < .012
    print("PASS native middle and wheel")
finally:
    (out/"native.json").write_text(json.dumps(trace))
    app.terminate()
    app.wait(10)
