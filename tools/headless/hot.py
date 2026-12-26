#!/usr/bin/env python3
"""Options for LLVM that have every function compiled for size but the hot ones.

    hot.py <names of a build> <symdump program> <hot.txt>... > hot.rsp
    RUSTFLAGS=-Cllvm-args=@hot.rsp cargo build ...

The names in a program change with its packages, their features and the compiler, not with
these options: take them from a build of the same sources without them."""
import subprocess, sys

names = [n for n in open(sys.argv[1]).read().split() if n.lstrip("_").startswith("R")]
readable = subprocess.run([sys.argv[2], "--names"], input="\n".join(names) + "\n", capture_output=True, text=True, encoding="utf-8", check=True).stdout.splitlines()
if len(readable) != len(names):
    sys.exit(f"{len(names)} names, {len(readable)} of them readable")
hot = {line.rstrip("\n") for path in sys.argv[3:] for line in open(path, encoding="utf-8") if not line.startswith("#")}
# (The samples are from a Mac: what draws on Windows is not in them.)
DRAWS = "wgpu_hal::dx12"
found, copies = set(), 0
print("-force-attribute=minsize")
for name, text in zip(names, readable):
    if text in hot or DRAWS in text.split(" as ")[0]:
        copies += 1
        if text in hot: found.add(text)
        print(f"-force-remove-attribute=_{name.lstrip('_')}:minsize")
print(f"{len(found)} of {len(hot)} hot functions found, {copies} copies, among {len(names)}", file=sys.stderr)
if len(found) < len(hot) // 2:
    sys.exit("too few: the program would be slow")
