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
    assert U.SetWindowPos(hwnd, 0, 98, 94, min(1440,w-190), min(808,h-190), 0x0040)
    U.SetForegroundWindow(hwnd)
    time.sleep(1.6)
    assert U.GetForegroundWindow()==hwnd, "not foreground"
    return rect()

def drag(which):
    start=place()
    l,t,r,b=start
    scale=bae.scale()
    i=max(2,round(2*scale))
    if which=="caption":
        p=(round(r-241*scale),round(t+15*scale))
        d=(53,43)
        want=[1,1,1,1]
    else:
        p=(l+i if "w" in which else r-i if "e" in which else (l+r)//2,
           t+i if "n" in which else b-i if "s" in which else (t+b)//2)
        d=(-44 if "w" in which else 44 if "e" in which else 0,
           -39 if "n" in which else 39 if "s" in which else 0)
        want=[-int("w" in which),-int("n" in which),int("e" in which),int("s" in which)]
    hand.go(p)
    time.sleep(0.8)
    hand.press()
    try:
        time.sleep(0.8)
        for f in (0.18,0.40,0.67,1.0):
            hand.go((p[0]+round(d[0]*f),p[1]+round(d[1]*f)),5)
            time.sleep(0.7)
    finally:
        hand.release()
    time.sleep(1)
    end=rect()
    delta=[a-b for a,b in zip(end,start)]
    ok=all(abs(v)<=2 if direction==0 else v*direction>=10 for v,direction in zip(delta,want))
    if which=="caption":
        ok=ok and abs(delta[2]-delta[0])<=2 and abs(delta[3]-delta[1])<=2
    print(which,p,start,end,delta,"PASS" if ok else "FAIL",flush=True)
    grab(which)
    return ok

try:
    bae.prepared(150)
    bae.front()
    place()
    grab("before")
    failed=[name for name in ("caption","n","nw","ne","sw","se","w","e","s") if not drag(name)]
    if failed:
        raise SystemExit("Failed: "+", ".join(failed))
finally:
    bae.process.kill()
