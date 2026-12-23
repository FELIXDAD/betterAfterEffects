#!/usr/bin/env python3
"""Compare two readbacks of tools/ae/aep_check (--out): what After Effects
sees in the original project and in the one BAE wrote.

    tools/ae/aep_readback_diff.py original.json written.json

Items are matched by AE's id and name, else by name (BAE may wrap them in a
folder, so the item count is not compared), layers by index, properties by
their matchName path. The settings of the project, of items, their sources,
layers and masks are compared one by one, as far as both readbacks have them.
Fractions are equal within 0.001; an expression's error (one that names an
effect AE does not find, say) is compared too. A property read as null with no keys and no
expression (AE marks a text path set and then cleared as modified, with no
value) counts as absent. Prints each difference; exit code 1 if any.
"""
import json
import sys

TOLERANCE = 1e-3
# Compared piece by piece.
PARTS = ("layers", "properties", "unset", "settings", "source", "markers", "index", "id")


def same(a, b):
    # Whole numbers are counts, sizes and AE's constants (2412 is another film
    # type than 2413): the same or not.
    if isinstance(a, int) and isinstance(b, int):
        return a == b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(a - b) <= TOLERANCE * max(1.0, abs(a))
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    return a == b


def informative(p):
    return p.get("value") is not None or "keys" in p or "expression" in p


def short(v):
    return json.dumps(v, ensure_ascii=False)[:120]


def fields(at, a, b, out, part=""):
    """What both have under a name of its own. The id is the reader's: the
    same project written twice need not have the same."""
    for k in a:
        if k not in PARTS and k in b and not same(a[k], b[k]):
            out.append((at, part + k, f"{short(a[k])} != {short(b[k])}"))


def settings(at, a, b, out):
    for part in ("settings", "source"):
        if part in a and part in b:
            fields(at, a[part], b[part], out, f"{part} ")


def pairs(kind, original, written, out):
    """Each thing of `original` with the one it is in `written`."""
    ours, theirs = original.get(kind), written.get(kind)
    # Readbacks from before these were read have none.
    if ours is None or theirs is None:
        return
    by_id = {t["id"]: t for t in theirs if "id" in t}
    by_name = {}
    for t in theirs:
        by_name.setdefault(t["name"], t)
    for a in ours:
        b = by_id.get(a.get("id"))
        if b is None or b["name"] != a["name"]:
            b = by_name.get(a["name"])
        at = f"{kind} {a['name']}"
        if b is None:
            out.append((at, "missing", ""))
            continue
        yield at, a, b


def properties(at, a, b, out):
    """Each property either has set. One that AE counts as set and has the
    value it has unset is the same."""
    ours, theirs = ({p["path"]: p for p in x["properties"] if informative(p)} for x in (a, b))
    for path in sorted(ours.keys() | theirs.keys()):
        x, y = (side.get(path) or {"value": layer.get("unset", {}).get(path)}
                for side, layer in ((ours, a), (theirs, b)))
        for k in ("value", "expression", "expressionError", "keys"):
            v, w = x.get(k), y.get(k)
            if same(v, w):
                continue
            if isinstance(v, dict) and isinstance(w, dict):
                for name in sorted(v.keys() | w.keys()):
                    if not same(v.get(name), w.get(name)):
                        out.append((at, f"{path} {name}", f"{short(v.get(name))} != {short(w.get(name))}"))
            elif isinstance(v, list) and isinstance(w, list) and k == "keys" and len(v) == len(w):
                for m, n in zip(v, w):
                    for name in sorted(m.keys() | n.keys()):
                        if not same(m.get(name), n.get(name)):
                            out.append((at, f"{path} key {name}", f"{different(m.get(name), n.get(name))}"))
            else:
                out.append((at, f"{path} {k}", f"{short(v)} != {short(w)}"))


def different(v, w):
    """Two values, of two texts only what differs."""
    if isinstance(v, dict) and isinstance(w, dict):
        names = [n for n in sorted(v.keys() | w.keys()) if not same(v.get(n), w.get(n))]
        return ", ".join(f"{n} {short(v.get(n))} != {short(w.get(n))}" for n in names)
    return f"{short(v)} != {short(w)}"


def diff(original, written):
    """Each difference: on what, which, and the two values."""
    out = []
    settings("project", original, written, out)
    for at, a, b in pairs("folders", original, written, out):
        settings(at, a, b, out)
    for at, a, b in pairs("footage", original, written, out):
        fields(at, a, b, out)
        settings(at, a, b, out)
    for at, a, b in pairs("comps", original, written, out):
        fields(at, a, b, out)
        settings(at, a, b, out)
        if "markers" in a and "markers" in b and not same(a["markers"], b["markers"]):
            out.append((at, "markers", f"{short(a['markers'])} != {short(b['markers'])}"))
        if len(a["layers"]) != len(b["layers"]):
            out.append((at, "layers", f"{len(a['layers'])} != {len(b['layers'])}"))
        for layer, theirs in zip(a["layers"], b["layers"]):
            here = f"{a['name']} / {layer['index']} {layer['name']}"
            fields(here, layer, theirs, out)
            settings(here, layer, theirs, out)
            # Which layer styles are added and on.
            if ("layerStyles" in layer) != ("layerStyles" in theirs):
                out.append((here, "layer styles", f"{layer.get('layerStyles')} != {theirs.get('layerStyles')}"))
            properties(here, layer, theirs, out)
    return out


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[1], encoding="utf-8") as f:
        original = json.load(f)
    with open(sys.argv[2], encoding="utf-8") as f:
        written = json.load(f)
    lines = diff(original, written)
    for at, what, values in lines:
        print(f"{at}: {what} {values}")
    sys.exit(1 if lines else 0)


if __name__ == "__main__":
    main()
