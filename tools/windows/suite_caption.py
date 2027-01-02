"""Check the caption drag and every resize direction on an isolated Windows runner."""
from pathlib import Path
import time,os,ctypes as C
from PIL import ImageGrab
from bae_window import Bae,U,W
from use_mouse import Hand

out = Path("out").resolve()
os.environ["HOME"] = str(out/"home")
bae = Bae(str(Path("target/debug/better.exe").resolve()), str(out))
hand = Hand()
hwnd = bae.window

def rect():
    r = W.RECT()
    assert U.GetWindowRect(hwnd, C.byref(r))
    return (r.left, r.top, r.right, r.bottom)

def grab(name):
    ImageGrab.grab(bbox=rect()).save(out/(name+".png"))

def place():
    U.ShowWindow(hwnd, 9)
    time.sleep(0.5)
    w,h = hand.size
    assert U.SetWindowPos(hwnd, 0, 98, 62, min(1440,w-190), min(900,h-138), 0x0040)
    U.SetForegroundWindow(hwnd)
    time.sleep(1.6)
    assert U.GetForegroundWindow()==hwnd, "not foreground"
    return rect()


from bae_window import press, CTRL
def visit(n):
    press(CTRL,0x12,ord(str(n)))
    time.sleep(4)
    name=C.create_unicode_buffer(256)
    U.GetWindowTextW(hwnd,name,256)
    print(n,name.value,flush=True)
    assert bae.process.poll() is None
    grab("desktop"+str(n))
    return name.value
try:
    bae.prepared(150)
    bae.front()
    place()
    time.sleep(5)
    grab("initial")
    names=[visit(n) for n in (2,1,4,3,5,6)]
    print("WebView2 next to exe:", Path("target/debug/better.exe.WebView2").exists(), flush=True)
    assert len(set(names))==6
finally:
    bae.process.kill()
