"""Compare startup and first use of the same solid file with independent frames."""
import argparse
from collections import defaultdict
from compression import zstd
import os
from pathlib import Path
import re
import shutil
import statistics
import struct
import subprocess
import time

from blake3 import blake3

from shaders_bench import ordinal, pack, records

ROOT = Path("trial").resolve()
DIR = ROOT / "test"
TARGET = DIR / "shaders.fxc"
MODES = ("eager", "lazy", "frames")


def solid(entries):
    bodies = sorted({v[32:] for v in entries.values()}, key=ordinal)
    raw = pack(entries, bodies, lambda v: v, b"")
    data = b"BAESOL01" + struct.pack("<I", len(raw)) + zstd.compress(raw, level=22)
    return data + blake3(data).digest()


def prepare():
    # Only modify the disposable checkout in this CI job. No release switch.
    source = Path("crates/bae-fxc/src")
    shutil.copyfile("tools/tiny/fxc_modes.rs", source / "trial.rs")
    with (source / "lib.rs").open("a", encoding="utf-8") as out:
        out.write("\nmod trial;\npub use trial::Trial;\n")
    examples = source.parent / "examples"
    examples.mkdir(exist_ok=True)
    shutil.copyfile("tools/tiny/fxc_access.rs", examples / "fxc_access.rs")
    vendor = Path("vendor/wgpu-hal/src/dx12/fxc_cache.rs")
    code = vendor.read_text(encoding="utf-8")
    start = "    let _ = DIRECTORY.set((path.join(\"v1\"), packaged));"
    old = "use bae_fxc::{Archive, MAX_ENTRY};"
    if code.count(start) != 1 or code.count(old) != 1:
        raise ValueError("test fixture no longer matches the reader")
    code = code.replace(old, "use bae_fxc::{Trial as Archive, MAX_ENTRY};")
    code = code.replace(start, """    if Archive::eager() {
        if let Some(file) = packaged.as_deref() {
            SHIPPED.get_or_init(|| Archive::open(file));
        }
    }
""" + start)
    vendor.write_text(code, encoding="utf-8")
    DIR.mkdir(parents=True)
    package, = Path("reference/dist").glob("*.zip")
    data = solid(records(package))
    (ROOT / "solid").write_bytes(data)
    print("FXC_SOLID_BYTES", len(data))


def select(mode):
    source = ROOT / ("frames" if mode == "frames" else "solid")
    shutil.copyfile(source, TARGET)
    os.environ["TINY_FXC"] = mode


def access():
    print("FXC_FRAMES_BYTES", (ROOT / "frames").stat().st_size, flush=True)
    for _ in range(3):
        for mode in ("eager", "frames"):
            select(mode)
            subprocess.run(["target/release/examples/fxc_access.exe"], check=True)


def run_window(mode, iteration):
    from startup_windows import first_window
    if mode in ("baseline", "release"):
        exe = ROOT / ("base" if mode == "baseline" else "candidate") / "bae.exe"
    else:
        select(mode)
        exe = DIR / "bae.exe"
    home = ROOT / f"{mode}-{iteration}"
    logfile = home.with_suffix(".log")
    warmed = None
    early_rss = None
    peak = 0

    def wait(proc, start):
        nonlocal warmed, early_rss, peak
        import psutil
        visible = time.perf_counter()
        child = psutil.Process(proc.pid)
        with logfile.open("rb") as stream:
            tail = b""
            while proc.poll() is None and time.perf_counter() - start < 300:
                memory = child.memory_info()
                peak = max(peak, memory.peak_wset)
                if early_rss is None and time.perf_counter() - visible >= 1:
                    early_rss = memory.rss
                tail += stream.read()
                if warmed is None and b"warm-up done" in tail:
                    warmed = 1000 * (time.perf_counter() - start)
                if warmed is not None and early_rss is not None:
                    return
                tail = tail[-32:]
                time.sleep(.025)

    with logfile.open("wb") as log:
        window, rss = first_window(exe, home, log=log, observe=wait)
    data = logfile.read_bytes()
    opens = re.findall(rb"FXC_OPEN_US (\d+)", data)
    hits = re.findall(rb"FXC_FIRST_US (\d+)", data)
    if mode in MODES and (len(opens) != 1 or len(hits) != 1):
        raise ValueError(f"{mode}: expected exactly one open and at least one hit")
    cache = sum(f.stat().st_size for f in home.rglob("*.dxbc"))
    if mode not in MODES:
        if opens or hits:
            raise ValueError("release has unexpected trial instrumentation")
        return (window, warmed, early_rss, rss, peak, None, None, cache)
    return (window, warmed, early_rss, rss, peak, int(opens[0]), int(hits[0]), cache)


def windows(modes=MODES):
    os.environ["BAE_LOG"] = "info"
    values = defaultdict(list)
    print("FXC_COLUMNS window_ms prepared_ms early_rss_B rss_B peak_B open_us first_us cache_B")
    for i in range(3):
        for mode in ("baseline",) + modes[i:] + modes[:i]:
            row = run_window(mode, i)
            print("FXC_SAMPLE", mode, i, *row, flush=True)
            values[mode].append(row)
            if row[1] is None or row[2] is None:
                raise ValueError(f"{mode}: incomplete warm-up or memory sample")
    medians = {}
    for mode in values:
        row = [statistics.median(c) if None not in c else None for c in zip(*values[mode])]
        medians[mode] = row
        print("FXC_MEDIAN", mode, *row)
    if "release" in medians:
        failures = []
        for i, label in enumerate(("window", "prepared", "early", "settled", "peak")):
            ratio = medians["release"][i] / medians["baseline"][i]
            print("FXC_CHANGE", label, f"{ratio-1:+.2%}")
            if ratio > 1.02:
                failures.append(label)
        if any(b[-1] > a[-1] for a, b in zip(values["baseline"], values["release"], strict=True)):
            failures.append("new shader cache")
        if failures:
            raise SystemExit("FXC_CHECK_FAILED " + ", ".join(failures))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=["prepare", "access", "windows", "release"])
    if os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Requires a disposable Windows CI machine")
    {"prepare": prepare, "access": access, "windows": windows,
     "release": lambda: windows(("release",))}[parser.parse_args().phase]()
