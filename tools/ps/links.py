"""Cross-reference reviewed Photoshop observations. Run after inventory.py and review."""
import argparse
import json
from collections import defaultdict
from pathlib import Path

from field_names import english
from menu_states import link_menu_states
from shortcut_map import link_defaults, report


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
    "hdr-toning": ["px", None, None, None, "%", "%", "%", "%", "%"],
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
    layouts = load(file).get("layout")
    if not layouts:
        # Immediate commands have a history observation but no parameter window.
        return None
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
    units = [None] * len(fields)
    if file.stem in UNITS:
        inputs = [i for i, field in enumerate(fields) if field.get("kind") != "dropdown"]
        for i, unit in zip(inputs, UNITS[file.stem], strict=True):
            units[i] = unit
    for field, unit in zip(fields, units, strict=True):
        text = field["display"]
        unit = field.get("unit", unit)
        if text and text[-1] in ("°", "%"):
            unit = text[-1]
        result.append(dict(label=field["label"], initialText=text, unit=unit,
                           minimum=None, maximum=None))
    for view in layouts:
        for field in view.get("extraFields", []):
            result.append(dict(label=field["label"], initialText=field["display"],
                               unit=field["unit"], when=field["when"],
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
        if name in ("filters", "tools"):
            data["source"]["fieldEnSource"] = "translation"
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
    ranges = {}
    dropdowns = {}
    controls = {}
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
            dropdown = case.get("optionList") or case.get("filterList")
            if dropdown:
                key = (dropdown.get("toolId") or dropdown["filterId"], dropdown["label"])
                if key[0] not in case["covers"] or key in dropdowns:
                    raise ValueError(f"Invalid option list in {code}")
                dropdowns[key] = code
            control = case.get("filterControl")
            if control:
                key = (control["filterId"], control["label"])
                if key[0] not in case["covers"] or key in controls:
                    raise ValueError(f"Invalid filter control in {code}")
                controls[key] = code
            bounds = case.get("optionRange") or case.get("filterRange")
            if bounds:
                ident = bounds.get("toolId") or bounds["filterId"]
                key = (ident, bounds["label"])
                if (ident not in case["covers"] or key in ranges
                        or bounds["minimum"] > bounds["maximum"]):
                    raise ValueError(f"Invalid field range in {code}")
                ranges[key] = dict(minimum=bounds["minimum"], maximum=bounds["maximum"],
                                   unit=bounds["unit"], rangeCase=code)
                if "fixturePx" in bounds:
                    ranges[key]["fixturePx"] = bounds["fixturePx"]
                if "when" in bounds:
                    ranges[key]["when"] = bounds["when"]

    layouts = load(folder / "options.json")["layout"]
    if len({d["toolId"] for d in layouts}) != len(layouts):
        raise ValueError("Duplicate options bar")
    for bar in layouts:
        tool = bar["toolId"]
        if not tool.startswith("ps:tool/") or "options" not in references[tool]:
            raise ValueError(f"Missing tool observation: {tool}")
        options = []
        for opt in bar["options"]:
            entry = dict(label=opt["label"], en=english(items[tool]["id"], opt["label"]),
                         initialText=opt.get("initialText"),
                         minimum=None, maximum=None)
            key = (tool, opt["label"])
            entry.update(ranges.pop(key, {}))
            if key in dropdowns:
                entry["listCase"] = dropdowns.pop(key)
            options.append(entry)
        items[tool]["options"] = options

    for ident, row in items.items():
        refs = sorted(references.get(ident, ()))
        if refs:
            row["observations"] = refs
            if ident.startswith("ps:filter/"):
                sources = [initial_fields(folder / (ref + ".json"), ident) for ref in refs]
                sources = [fields for fields in sources if fields]
                if len(sources) > 1:
                    raise ValueError(f"Ambiguous parameter source for {ident}")
                row["parameters"] = sources[0] if sources else None
                for field in row["parameters"] or ():
                    field["en"] = english(row["id"], field["label"])
                    key = (ident, field["label"])
                    field.update(ranges.pop(key, {}))
                    if key in dropdowns:
                        field["listCase"] = dropdowns.pop(key)
                    if key in controls:
                        field["controlCase"] = controls.pop(key)
        else:
            row.pop("observations", None)

    if dropdowns:
        raise ValueError(f"Lists without matching fields: {list(dropdowns)}")
    if ranges:
        raise ValueError(f"Ranges without matching fields: {list(ranges)}")
    if controls:
        raise ValueError(f"Controls without matching fields: {list(controls)}")

    summary = files["shortcuts"]
    matched = link_defaults(files["menus"]["menus"], files["tools"]["tools"], summary)
    states = link_menu_states(folder, files["menus"])
    for path, content in [(root / "shortcut-map.md", report(summary, matched)),
                          (root / "menu-states.md", states)]:
        if path.exists() and path.read_text(encoding="utf-8") == content:
            continue
        if args.check:
            raise ValueError(f"Out-of-date comparison: {path}")
        path.write_text(content, encoding="utf-8", newline="\n")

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
