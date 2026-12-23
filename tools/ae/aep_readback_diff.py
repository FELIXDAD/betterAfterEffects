#!/usr/bin/env python3
"""Compare two readbacks of tools/ae/aep_check (--out): what After Effects
sees in the original project and in the one BAE wrote.

    tools/ae/aep_readback_diff.py original.json written.json

Footage items and comps are matched by name (BAE may wrap them in a folder,
so the item count is not compared), layers by index, properties by their
matchName path.
Numbers are equal within 0.001; an expression's error (one that names an
effect AE does not find, say) is compared too. A property read as null with no keys and no
expression (AE marks a text path set and then cleared as modified, with no
value) counts as absent. Prints each difference; exit code 1 if any.
"""
import json
import sys

TOLERANCE = 1e-3


def same(a, b):
    if isinstance(a, (int, float)) and isinstance(b, (int, float)) and not isinstance(a, bool):
        return abs(a - b) <= TOLERANCE * max(1.0, abs(a))
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    return a == b


def informative(p):
    return p.get("value") is not None or "keys" in p or "expression" in p


def diff(original, written):
    out = []
    footage = {f["name"]: f for f in written.get("footage", [])}
    for f in original.get("footage", []):
        other = footage.get(f["name"])
        if other is None:
            out.append(f"footage {f['name']}: missing")
            continue
        for k, v in f.items():
            if not same(v, other.get(k)):
                out.append(f"footage {f['name']}: {k} {v!r} != {other.get(k)!r}")
    comps = {c["name"]: c for c in written["comps"]}
    for comp in original["comps"]:
        name = comp["name"]
        other = comps.get(name)
        if other is None:
            out.append(f"comp {name}: missing")
            continue
        for k in ("width", "height", "duration", "frameRate", "dropFrame", "resolutionFactor", "displayStartTime"):
            # Readbacks made before these were read have none of them.
            if k not in comp:
                continue
            if not same(comp[k], other.get(k)):
                out.append(f"comp {name}: {k} {comp[k]} != {other[k]}")
        if len(comp["layers"]) != len(other["layers"]):
            out.append(f"comp {name}: {len(comp['layers'])} layers != {len(other['layers'])}")
        for layer, theirs in zip(comp["layers"], other["layers"]):
            at = f"{name} / {layer['index']} {layer['name']}"
            for k in ("name", "matchName", "inPoint", "outPoint", "startTime", "enabled"):
                if not same(layer[k], theirs[k]):
                    out.append(f"{at}: {k} {layer[k]!r} != {theirs[k]!r}")
            # Which layer styles are added and on (readbacks from before
            # this was read have none on either side).
            if layer.get("layerStyles") != theirs.get("layerStyles"):
                out.append(f"{at}: layer styles {layer.get('layerStyles')} != {theirs.get('layerStyles')}")
            # An AV layer's switches (readbacks from before these were read
            # have none).
            for k in ("quality", "samplingQuality", "preserveTransparency", "frameBlendingType"):
                if k in layer and layer.get(k) != theirs.get(k):
                    out.append(f"{at}: {k} {layer.get(k)!r} != {theirs.get(k)!r}")
            props = {p["path"]: p for p in theirs["properties"] if informative(p)}
            for p in filter(informative, layer["properties"]):
                q = props.pop(p["path"], None)
                if q is None:
                    out.append(f"{at}: {p['path']} missing (was {json.dumps(p)[:120]})")
                    continue
                for k in ("value", "expression", "expressionError", "keys"):
                    if not same(p.get(k), q.get(k)):
                        out.append(f"{at}: {p['path']} {k} {json.dumps(p.get(k))[:120]} != {json.dumps(q.get(k))[:120]}")
            for path, q in props.items():
                out.append(f"{at}: {path} only in the written file ({json.dumps(q)[:120]})")
    return out


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[1], encoding="utf-8") as f:
        original = json.load(f)
    with open(sys.argv[2], encoding="utf-8") as f:
        written = json.load(f)
    lines = diff(original, written)
    for line in lines:
        print(line)
    sys.exit(1 if lines else 0)


if __name__ == "__main__":
    main()
