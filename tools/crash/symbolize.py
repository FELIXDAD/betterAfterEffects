#!/usr/bin/env python3
"""Name the frames of a BAE crash report.

usage: tools/crash/symbolize.py REPORT [--symbols DIR]

Release builds carry no symbol names. Their crash reports list the stack as
`module+0xoffset` frames together with the commit they were built from
(`build:`). The symbols of that build are the `bae-symbols-<target>` artifact
of the commit's "CI full" run: bae.dSYM on macOS, bae.pdb with bae.exe on
Windows. Without --symbols the script downloads it with `gh` into
~/.cache/bae-symbols/<commit>/<target>/. For a local build pass its output
folder (e.g. --symbols target/release, which holds bae.dSYM or bae.pdb next
to the binary).

Needs llvm-symbolizer (Homebrew `llvm`, or any LLVM install); on macOS the
Xcode command-line tools' `atos` works for macOS reports too.
"""

import argparse
import re
import shutil
import subprocess
import sys
from pathlib import Path

# Mach-O executables are linked with __TEXT at this address; frame offsets
# are relative to the loaded image's header, so this plus the offset is the
# address in the dSYM.
MACHO_TEXT_BASE = 0x1_0000_0000
OWN_MODULES = {"bae", "bae.exe"}
FRAME = re.compile(r"^\s*(\d+)\s+(\S+)\+0x([0-9a-fA-F]+)\s*$")


def parse(report: str):
    build = target = None
    frames = []
    in_frames = False
    for line in report.splitlines():
        if line.startswith("build:"):
            build = line.split(":", 1)[1].strip()
        elif line.startswith("os:"):
            words = line.split(":", 1)[1].split()
            os_name, arch = (words + ["", ""])[:2]
            target = {
                ("macos", "aarch64"): "aarch64-apple-darwin",
                ("macos", "x86_64"): "x86_64-apple-darwin",
                ("windows", "x86_64"): "x86_64-pc-windows-msvc",
                ("windows", "aarch64"): "aarch64-pc-windows-msvc",
            }.get((os_name, arch))
        elif line.startswith("frames"):
            in_frames = True
        elif in_frames:
            m = FRAME.match(line)
            if m:
                frames.append((int(m.group(1)), m.group(2), int(m.group(3), 16)))
            elif not line.strip():
                in_frames = False
    return build, target, frames


def download(build: str, target: str) -> Path:
    dest = Path.home() / ".cache" / "bae-symbols" / build / target
    if dest.is_dir() and any(dest.iterdir()):
        return dest
    if not shutil.which("gh"):
        sys.exit("gh (GitHub CLI) is needed to download the symbols; or pass --symbols DIR")
    runs = subprocess.run(
        ["gh", "run", "list", "--workflow", "CI full", "--commit", build,
         "--json", "databaseId,status,conclusion", "--jq",
         '.[] | select(.status == "completed" and .conclusion != "cancelled") | .databaseId'],
        capture_output=True, text=True, check=False,
    ).stdout.split()
    for run in runs:
        dest.mkdir(parents=True, exist_ok=True)
        got = subprocess.run(
            ["gh", "run", "download", run, "-n", f"bae-symbols-{target}", "-D", str(dest)],
            capture_output=True, text=True, check=False,
        )
        if got.returncode == 0:
            return dest
    sys.exit(
        f"no bae-symbols-{target} artifact for {build}: its CI full run was cancelled or "
        "never finished (artifacts expire after 90 days); pass --symbols DIR"
    )


def debug_file(symbols: Path, target: str) -> Path:
    if "apple" in target:
        found = sorted(symbols.rglob("bae.dSYM/Contents/Resources/DWARF/bae"))
        if not found:
            sys.exit(f"no bae.dSYM under {symbols}")
        return found[0]
    found = sorted(symbols.rglob("bae.exe"))
    if not found or not found[0].with_name("bae.pdb").exists():
        sys.exit(f"no bae.exe with bae.pdb beside it under {symbols}")
    return found[0]


def llvm_symbolizer():
    for candidate in ("llvm-symbolizer", "/opt/homebrew/opt/llvm/bin/llvm-symbolizer",
                      "/usr/local/opt/llvm/bin/llvm-symbolizer",
                      "C:/Program Files/LLVM/bin/llvm-symbolizer.exe"):
        path = shutil.which(candidate)
        if path:
            return path
    # `rustup component add llvm-tools` (demangles Rust's v0 names, atos does not).
    rustup = Path.home() / ".rustup" / "toolchains"
    for path in sorted(rustup.glob("*/lib/rustlib/*/bin/llvm-symbolizer*")):
        return str(path)
    return None


def symbolize(obj: Path, target: str, offsets):
    """Function and source line(s) for each frame offset (inlined frames first)."""
    # A frame holds the return address: the call is the instruction before it.
    if "apple" in target:
        addresses = [MACHO_TEXT_BASE + off - 1 for off in offsets]
    else:
        addresses = [off - 1 for off in offsets]
    tool = llvm_symbolizer()
    if tool:
        args = [tool, f"--obj={obj}", "--inlines", "--demangle"]
        if "apple" not in target:
            args.append("--relative-address")
        out = subprocess.run(args, input="".join(f"0x{a:x}\n" for a in addresses),
                             capture_output=True, text=True, check=True).stdout
        results = []
        for block in out.strip("\n").split("\n\n"):
            lines = block.splitlines()
            results.append([f"{fn} ({loc})" for fn, loc in zip(lines[::2], lines[1::2])])
        return results
    if "apple" in target and shutil.which("atos"):
        arch = "arm64" if target.startswith("aarch64") else "x86_64"
        out = subprocess.run(
            ["atos", "-o", str(obj), "-arch", arch, "-l", hex(MACHO_TEXT_BASE)]
            + [hex(MACHO_TEXT_BASE + off) for off in offsets],
            capture_output=True, text=True, check=True,
        ).stdout
        return [[line] for line in out.splitlines()]
    sys.exit("llvm-symbolizer not found (macOS: `brew install llvm`)")


def main():
    # Paths and names may still hold non-ASCII characters; never fail on them.
    sys.stdout.reconfigure(errors="replace")
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("report", type=Path)
    ap.add_argument("--symbols", type=Path, help="folder with bae.dSYM, or bae.exe and bae.pdb")
    args = ap.parse_args()
    build, target, frames = parse(args.report.read_text(errors="replace"))
    if not frames:
        sys.exit("the report has no `frames` section (written by BAE 0.2 and later)")
    if not target:
        sys.exit("cannot tell the platform from the report's `os:` line")
    if args.symbols:
        symbols = args.symbols
    elif build:
        symbols = download(build, target)
    else:
        sys.exit("the report has no `build:` commit; pass --symbols DIR")
    obj = debug_file(symbols, target)
    own = [(i, off) for i, module, off in frames if module in OWN_MODULES]
    names = dict(zip((i for i, _ in own), symbolize(obj, target, [off for _, off in own])))
    print(f"build {build or '?'} ({target}), symbols {obj}")
    for i, module, off in frames:
        place = f"{module}+0x{off:x}"
        resolved = names.get(i) or []
        if not resolved:
            print(f"{i:4}  {place}")
            continue
        print(f"{i:4}  {place}  {resolved[0]}")
        # ASCII only: a Windows console (cp1252) cannot print arrows.
        for inlined_into in resolved[1:]:
            print(f"{'':6}{'':{len(place)}}  inlined into {inlined_into}")


if __name__ == "__main__":
    main()
