"""Cross-reference reviewed Photoshop observations. Run after inventory.py and review."""
import argparse
import json
from collections import defaultdict
from pathlib import Path


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


# Units printed next to (not necessarily inside) the observed numeric fields.
UNITS = {
    "adaptive-wide-angle": ["%", "mm", None],
    "add-noise": ["%"],
    "box-blur": ["px"],
    "color-halftone": ["px", "°", "°", "°", "°"],
    "dust-scratches": ["px", "levels"],
    "emboss": ["°", "px", "%"],
    "extrude": ["px", None],
    "field-blur": ["%", None, "px", "%", "%", "levels", "levels"],
    "iris-blur": ["%", "%", "px", "%", "%", "levels", "levels"],
    "tilt-shift": ["%", "%", "px", "%", "%", "%", "levels", "levels"],
    "gaussian-blur": ["px"],
    "high-pass": ["px"],
    "lens-flare": ["%"],
    "maximum": ["px"],
    "median": ["px"],
    "minimum": ["px"],
    "motion-blur": ["°", "px"],
    "offset": ["px", "px"],
    "oil-paint": [None, None, None, None, "°", None],
    "pinch": ["%"],
    "reduce-noise": [None, "%", "%", "%"],
    "ripple": ["%"],
    "shape-blur": ["px"],
    "smart-sharpen": ["%", "px", "%", "°"],
    "spherize": ["%"],
    "surface-blur": ["px", "levels"],
    "tiles": [None, "%"],
    "twirl": ["°"],
    "unsharp-mask": ["%", "px", "levels"],
    "wave": [None, None, None, None, None, "%", "%"],
}


def initial_fields(file, ident):
    """Index the observed state for this effect, including gallery choices."""
    layouts = load(file)["layout"]
    if any("filterId" in view for view in layouts):
        matches = [view for view in layouts if view.get("filterId") == ident]
        if len(matches) != 1:
            raise ValueError(f"Expected one layout for {ident} in {file.name}")
        layout = matches[0]
    else:
        layout = layouts[0]
    fields = layout.get("fields")
    if not fields:
        return None
    result = []
    units = UNITS.get(file.stem, [None] * len(fields))
    for field, unit in zip(fields, units, strict=True):
        text = field["display"]
        unit = field.get("unit", unit)
        if text and text[-1] in ("°", "%"):
            unit = text[-1]
        result.append(dict(label=field["label"], initialText=text, unit=unit,
                           minimum=None, maximum=None))
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    root = args.root
    items = {}
    files = {}
    for name in ("menus", "panels", "tools", "filters", "shortcuts"):
        data = load(root / f"{name}.json")
        files[name] = data
        for key, rows in data.items():
            if key in ("source", "stateOrder"):
                continue
            for row in rows:
                ident = "ps:" + name[:-1] + "/" + row["id"]
                if ident in items:
                    raise ValueError(f"Duplicate inventory ID: {ident}")
                items[ident] = row

    cases = set()
    references = defaultdict(set)
    folder = root / "interaction"
    for file in sorted(folder.glob("*.json")):
        data = load(file)
        md = file.with_suffix(".md").read_text(encoding="utf-8")
        if not data["cases"] or data["cases"][0]["id"] not in md:
            raise ValueError(f"Missing first case in {file.stem}.md")
        for case in data["cases"]:
            code = case["id"]
            if code in cases:
                raise ValueError(f"Duplicate case: {code}")
            cases.add(code)
            for ident in case["covers"]:
                if ident not in items:
                    raise ValueError(f"{code} refers to unknown {ident}")
                references[ident].add(file.stem)

    layouts = load(folder / "options.json")["layout"]
    if len({d["toolId"] for d in layouts}) != len(layouts):
        raise ValueError("Duplicate options bar")
    for bar in layouts:
        tool = bar["toolId"]
        if not tool.startswith("ps:tool/") or "options" not in references[tool]:
            raise ValueError(f"Missing tool observation: {tool}")
        items[tool]["options"] = [
            dict(label=opt["label"], initialText=opt.get("initialText"),
                 minimum=None, maximum=None) for opt in bar["options"]
        ]

    for ident, row in items.items():
        refs = sorted(references.get(ident, ()))
        if refs:
            row["observations"] = refs
            if ident.startswith("ps:filter/") and len(refs) == 1:
                row["parameters"] = initial_fields(folder / (refs[0] + ".json"), ident)
        else:
            row.pop("observations", None)

    for name, data in files.items():
        path = root / f"{name}.json"
        new = json.dumps(data, ensure_ascii=False, indent=2) + "\n"
        if path.read_text(encoding="utf-8") == new:
            continue
        if args.check:
            raise ValueError(f"Out-of-date links: {path}")
        path.write_text(new, encoding="utf-8", newline="\n")
    print(f"{len(cases)} cases, {len(references)} inventory IDs with observations")


if __name__ == "__main__":
    main()
