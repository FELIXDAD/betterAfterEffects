#!/usr/bin/env python3
"""Options for LLVM that have every function compiled for size but the hot ones.

    hot.py <names of a build> <symdump program> <hot.txt> [--system mac|windows] > hot.rsp
    RUSTFLAGS=-Cllvm-args=@hot.rsp cargo build ...

The names in a program change with its packages, their features and the compiler, not with
these options: take them from a build of the same sources without them.

A function of the list that is not in the program is a function that would be slow without
anybody noticing: code moved or changed since the list was made. Then there are no options but
the list of what is gone, and sample.py makes a new one."""
import argparse, collections, re, subprocess, sys
from pathlib import Path

# The samples are from a Mac. What only a Mac has is not missing on Windows, and what draws and
# plays there is not in the samples: it stays fast as a whole.
MAC_ONLY = re.compile(r"wgpu_hal::metal|\bobjc2|core_foundation|block2|dispatch2|naga::back::msl|videotoolbox|avfoundation|coretext|core_text|bae_media::\w*mac|\bmacos\b|prores")
WINDOWS_DRAWS = re.compile(r"wgpu_hal::dx12|bae_media::media_foundation")
# More than this of the time of a job may not be gone.
MAY_BE_GONE = 1.0


def main():
    a = argparse.ArgumentParser()
    a.add_argument("names", type=Path); a.add_argument("symdump"); a.add_argument("list", type=Path)
    a.add_argument("--system", choices=("mac", "windows"), default="mac")
    a.add_argument("--anyway", action="store_true", help="for trying: go on with a list that is out of date")
    a = a.parse_args()
    names = [n for n in a.names.read_text("utf-8").split() if n.lstrip("_").startswith("R")]
    readable = subprocess.run([a.symdump, "--names"], input="\n".join(names) + "\n", capture_output=True, text=True, encoding="utf-8", check=True).stdout.splitlines()
    if len(readable) != len(names): sys.exit(f"{len(names)} names, {len(readable)} of them readable")
    hot = {}
    for line in a.list.read_text("utf-8").splitlines():
        if line and not line.startswith("#"):
            job, share, name = line.split("\t", 2)
            hot[name] = (job, float(share))
    found, copies = set(), 0
    options = ["-force-attribute=minsize"]
    for name, text in zip(names, readable):
        plain = re.sub(r"\.\d+$", "", text)
        if plain in hot or a.system == "windows" and WINDOWS_DRAWS.search(plain.split(" as ")[0]):
            copies += 1
            if plain in hot: found.add(plain)
            options.append(f"-force-remove-attribute=_{name.lstrip('_')}:minsize")
    gone = {n: hot[n] for n in hot.keys() - found if not (a.system == "windows" and MAC_ONLY.search(n))}
    lost = collections.Counter()
    for job, share in gone.values(): lost[job] += share
    print(f"{len(found)} of {len(hot)} hot functions found, {copies} copies, among {len(names)}", file=sys.stderr)
    bad = {job: share for job, share in lost.items() if share > MAY_BE_GONE}
    if gone:
        for name, (job, share) in sorted(gone.items(), key=lambda g: -g[1][1])[:20]: print(f"  gone: {share:5.2f}% of {job}: {name[:150]}", file=sys.stderr)
    if bad:
        print("The list of hot functions is out of date: " + ", ".join(f"{job} lost {share:.1f}% of its time" for job, share in sorted(bad.items(), key=lambda b: -b[1]))
              + ".\nMake a new one: python3 tools/headless/sample.py <bae-cli> <symbols.tsv.gz> --write", file=sys.stderr)
        if not a.anyway: sys.exit(3)
    print("\n".join(options))


main()
