"""Paired launches on an isolated Windows CI desktop. Requires psutil."""
import ctypes as C
from ctypes import wintypes as W
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

import psutil

user = C.WinDLL("user32", use_last_error=True)
kernel = C.WinDLL("kernel32", use_last_error=True)
kernel.GetCompressedFileSizeW.restype = W.DWORD
user.GetWindowThreadProcessId.argtypes = (W.HWND, C.POINTER(W.DWORD))
user.GetWindowRect.argtypes = (W.HWND, C.POINTER(W.RECT))
user.IsWindowVisible.argtypes = (W.HWND,)
user.PostMessageW.argtypes = (W.HWND, W.UINT, W.WPARAM, W.LPARAM)


def physical(path):
    high = W.DWORD()
    low = kernel.GetCompressedFileSizeW(str(path), C.byref(high))
    if low == 0xffffffff and C.get_last_error():
        raise C.WinError(C.get_last_error())
    return (high.value << 32) | low


def first_window(exe, home, *, log=subprocess.DEVNULL, observe=None):
    start = time.perf_counter()
    proc = subprocess.Popen([exe], env=dict(os.environ, BAE_HOME=str(home)),
                            stdout=log, stderr=log)
    parent = psutil.Process(proc.pid)
    processes = [parent]
    windows = []

    @C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def visit(handle, _):
        pid = W.DWORD()
        user.GetWindowThreadProcessId(handle, C.byref(pid))
        if any(pid.value == p.pid for p in processes) and user.IsWindowVisible(handle):
            rect = W.RECT()
            user.GetWindowRect(handle, C.byref(rect))
            if rect.right - rect.left > 500:
                windows.append(handle)
                return False
        return True

    try:
        while not windows:
            if proc.poll() is not None or time.perf_counter() - start > 120:
                raise RuntimeError("no BAE window")
            if len(processes) == 1 and (exe.parent / "program").is_dir():
                processes += parent.children()
            user.EnumWindows(visit, 0)
            if not windows:
                time.sleep(.002)
        elapsed = (time.perf_counter() - start) * 1000
        if observe:
            observe(proc, start)
        time.sleep(1)
        rss = sum(p.memory_info().rss for p in [parent] + parent.children(recursive=True))
        user.PostMessageW(windows[0], 0x0010, 0, 0)
        if proc.wait(timeout=60):
            raise RuntimeError("BAE did not close cleanly")
        return elapsed, rss
    finally:
        if proc.poll() is None:
            for child in parent.children(recursive=True):
                child.kill()
            proc.kill()
            proc.wait()


def main(base, candidate):
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("only for an isolated GitHub runner")
    for exe in [base, candidate]:
        files = [p for p in exe.parent.rglob("*") if p.is_file()]
        archive = shutil.make_archive(str(exe.parent), "zip", exe.parent)
        print("logical bytes", sum(f.stat().st_size for f in files),
              "GetCompressedFileSizeW", sum(physical(f) for f in files),
              "repacked ZIP", Path(archive).stat().st_size)
    samples = {"base": [], "candidate": []}
    with tempfile.TemporaryDirectory() as folder:
        for i in range(3):
            for label, path in [("base", base), ("candidate", candidate)]:
                ms, rss = first_window(path, Path(folder) / f"{label}{i}")
                samples[label].append((ms, rss))
                print(label, f"{ms:.2f} ms", rss, "B RSS at +1 s", flush=True)
    for metric in (0, 1):
        a, b = [statistics.median(x[metric] for x in rows) for rows in samples.values()]
        print(["window time", "RSS"][metric], f"{b / a - 1:+.2%}",
              "regression" if b > a * 1.02 else "within margin")


if __name__ == "__main__":
    main(*(Path(p).resolve(strict=True) for p in sys.argv[1:]))
