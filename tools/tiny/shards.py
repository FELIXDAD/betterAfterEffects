#!/usr/bin/env python3
"""tries.txt split over machines, for .github/workflows/tiny.yml.

    shards.py tries.txt <n>             the matrices, as GitHub job outputs
    shards.py tries.txt <n> --shard i   the lines of machine i
"""
import json, sys

lines = [l.rstrip("\n") for l in open(sys.argv[1]) if l.strip() and not l.startswith("#")]
assert all(l.count("|") == 5 for l in lines), "target|variant|name|passes|opt options|llc options"
# The same code next to itself: a machine downloads each only once.
lines.sort(key=lambda l: l.split("|")[:2])
n = min(int(sys.argv[2]), len(lines))
per = -(-len(lines) // n)
shards = [lines[i:i + per] for i in range(0, len(lines), per)]
if "--shard" in sys.argv:
    print("\n".join(shards[int(sys.argv[-1])]))
else:
    code = sorted({tuple(l.split("|")[:2]) for l in lines})
    print("code=" + json.dumps([{"target": t, "variant": v} for t, v in code]))
    print("shards=" + json.dumps(list(range(len(shards)))))
