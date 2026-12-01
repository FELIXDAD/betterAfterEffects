#!/usr/bin/env python3
"""Compare two BAE interchange files prim by prim (round-trip check).

Usage: compare_interchange.py EXPECTED.json ACTUAL.json [--tol 1e-3] [--subset]
Numbers compare within the tolerance; ids, timestamps and host facts are ignored. Exit 1 on differences.
--subset: only what EXPECTED has must be in ACTUAL (a BAE export against AE's re-export, which
writes every property).
"""
import json
import sys

IGNORED_ATTRS = {"ae:id", "ae:footageMissing", "file:mtime", "file:size", "file:original", "file:relative"}
# bae-model text fields AE's scripting has no equivalent for.
BAE_ONLY_FIELDS = {"baseline_direction", "baseline_option"}
SUBSET = False


def prims(doc):
    out = {}

    def walk(p, path):
        here = path + "/" + p["name"]
        out[here] = p
        for c in p.get("children", []):
            walk(c, here)

    for p in doc["prims"]:
        walk(p, "")
    return out


def close(a, b, tol, where, diffs):
    if isinstance(a, bool) or isinstance(b, bool):
        if a != b:
            diffs.append(f"{where}: {a!r} != {b!r}")
    elif isinstance(a, (int, float)) and isinstance(b, (int, float)):
        scale = max(1.0, abs(a), abs(b))
        # AE's scripting API refuses an ease influence under 0.1 % (the UI can make 0).
        if where.endswith(".influence") and abs(a - b) <= 0.1 + 1e-9:
            return
        if abs(a - b) > tol * scale:
            diffs.append(f"{where}: {a} != {b}")
    elif isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(set(a) | set(b)):
            if k not in a and SUBSET:
                continue
            if k not in b and k in BAE_ONLY_FIELDS:
                continue
            if k not in a or k not in b:
                diffs.append(f"{where}.{k}: only in {'expected' if k in a else 'actual'}")
            else:
                close(a[k], b[k], tol, f"{where}.{k}", diffs)
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            diffs.append(f"{where}: length {len(a)} != {len(b)}")
        for i, (x, y) in enumerate(zip(a, b)):
            close(x, y, tol, f"{where}[{i}]", diffs)
    elif a != b:
        diffs.append(f"{where}: {a!r} != {b!r}")


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    tol = 1e-3
    if "--tol" in sys.argv:
        tol = float(sys.argv[sys.argv.index("--tol") + 1])
    expected, actual = (json.load(open(p, encoding="utf-8")) for p in args[:2])
    global SUBSET
    subset = SUBSET = "--subset" in sys.argv
    pe, pa = prims(expected), prims(actual)
    diffs = []
    for path in sorted(set(pe) | set(pa)):
        if path not in pa:
            diffs.append(f"{path}: missing")
            continue
        if path not in pe:
            if not subset:
                diffs.append(f"{path}: extra")
            continue
        ae, aa = pe[path].get("attrs", {}), pa[path].get("attrs", {})
        for k in sorted(set(ae) | set(aa)):
            if k in IGNORED_ATTRS:
                continue
            if k not in aa:
                diffs.append(f"{path} {k}: missing")
            elif k not in ae:
                if not subset:
                    diffs.append(f"{path} {k}: extra")
            else:
                close(ae[k], aa[k], tol, f"{path} {k}", diffs)
    for d in diffs:
        print(d)
    total = sum(len(p.get("attrs", {})) for p in pe.values())
    print(f"{len(diffs)} differences in {len(pe)} prims / {total} attributes")
    sys.exit(1 if diffs else 0)


if __name__ == "__main__":
    main()
