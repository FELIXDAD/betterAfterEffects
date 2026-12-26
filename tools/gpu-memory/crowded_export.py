#!/usr/bin/env python3
"""Exports a comp while another program holds the graphics card's memory (Windows, NVIDIA).

    python crowded_export.py <bae.exe> <project> <comp> [--hold 0 6144 10240 14336] [--grab 6144]

One export for each amount of `--hold`, and one during which `--grab` MB are taken in the middle.
Every export has to finish with all of its frames. How long it takes, how much BAE had at most,
how much of that Windows moved into the computer's memory, and how long the desktop's own drawing
had to wait at most are in the table. Run it before a release, on a computer nobody works at: it
fills the card. It stops at once when an export does not get on for `--patience` seconds.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HOLD = Path(__file__).with_name("hold.py")


def hold(megabytes):
    """The program that holds the memory, once it does."""
    held = subprocess.Popen([sys.executable, str(HOLD), str(megabytes)], stdout=subprocess.PIPE, text=True)
    if "holds" not in held.stdout.readline():
        held.kill()
        sys.exit(f"{megabytes} MB of the card are not to be had: nothing measured")
    return held


def card_used():
    """MB of the card that all programs have."""
    asked = ["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"]
    return int(subprocess.run(asked, capture_output=True, text=True, check=True).stdout.split()[0])


def desktop_waits(stop, longest):
    """How long the window manager takes for one picture of the desktop, the longest in ms."""
    import ctypes

    flush = ctypes.WinDLL("dwmapi").DwmFlush
    while not stop.is_set():
        start = time.perf_counter()
        flush()
        longest[0] = max(longest[0], (time.perf_counter() - start) * 1000)
        time.sleep(0.01)


def export(bae, project, comp, patience, grab=0):
    with tempfile.TemporaryDirectory(prefix="bae-crowded-") as folder:
        movie, errors = Path(folder, "out.mp4"), Path(folder, "err.txt")
        command = [bae, "render", project, "-c", comp, "--frames", "all", "-f", "h264", "--bitrate", "15"]
        command += ["--json", "--log", "warn,bae_media::memory=debug", "-o", str(movie)]
        most, longest, stop, grabbed = 0, [0.0], threading.Event(), None
        watch = threading.Thread(target=desktop_waits, args=(stop, longest), daemon=True)
        watch.start()
        before = card_used()
        start = moved = time.monotonic()
        size, stuck = 0, False
        with open(Path(folder, "report.json"), "wb") as report, open(errors, "wb") as said:
            run = subprocess.Popen(command, stdout=report, stderr=said)
            while run.poll() is None:
                time.sleep(0.5)
                most = max(most, card_used() - before)
                now = os.path.getsize(movie) if movie.exists() else 0
                if now != size:
                    size, moved = now, time.monotonic()
                if grab and grabbed is None and size > 5_000_000:
                    grabbed = hold(grab)
                if time.monotonic() - moved > patience:
                    stuck = True
                    run.kill()
        seconds = time.monotonic() - start
        stop.set()
        if grabbed:
            grabbed.kill()
        text = errors.read_text(encoding="utf-8", errors="replace")
        away = max([int(n) for n in re.findall(r"away_mib=(\d+)", text)] or [0])
        warning = next((line for line in text.splitlines() if "other programs have" in line and "warning" in line), "")
        frames = 0
        if not stuck and run.returncode == 0:
            frames = len(json.loads(Path(folder, "report.json").read_text(encoding="utf-8"))["frames"])
        return dict(seconds=seconds, frames=frames, most=most, away=away, desktop=longest[0], stuck=stuck,
                    code=run.returncode, warning=warning)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("bae")
    parser.add_argument("project")
    parser.add_argument("comp")
    parser.add_argument("--hold", type=int, nargs="*", default=[0, 6144, 10240, 14336])
    parser.add_argument("--grab", type=int, default=6144)
    parser.add_argument("--patience", type=float, default=60)
    a = parser.parse_args()
    failed = False
    print("| held by others | seconds | frames | BAE and the hold at most | moved away | desktop waited |  |")
    print("| --- | --- | --- | --- | --- | --- | --- |")
    for megabytes, grab in [(m, 0) for m in a.hold] + ([(0, a.grab)] if a.grab else []):
        held = hold(megabytes) if megabytes else None
        r = export(a.bae, a.project, a.comp, a.patience, grab)
        if held:
            held.kill()
        failed |= not r["frames"]
        name = f"{grab} MB in the middle" if grab else f"{megabytes} MB"
        end = "stood still" if r["stuck"] else "" if r["frames"] else f"ended with {r['code']}"
        print(f"| {name} | {r['seconds']:.1f} | {r['frames']} | {r['most']} MB | {r['away']} MB "
              f"| {r['desktop']:.0f} ms | {end} {r['warning']} |", flush=True)
        time.sleep(2)
        if r["stuck"]:
            break
    sys.exit(failed)


if __name__ == "__main__":
    main()
