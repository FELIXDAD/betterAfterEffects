"""Check measured geometry. Screenshots, when available, stay outside the repository."""
import argparse
import json
import re
from pathlib import Path


def screenshots(value):
    if isinstance(value, dict):
        for key, item in value.items():
            if key == "screenshot":
                yield item
            else:
                yield from screenshots(item)
    elif isinstance(value, list):
        for item in value:
            yield from screenshots(item)


def check_panel_menu(view, siblings, shortcuts):
    """Check rendered menu rows, including branches with a disabled arrow."""
    name = view["screenshot"]
    commands = set()
    for index, row in enumerate(view["controls"]):
        if row["kind"] == "Separator":
            continue
        if row["kind"] != "MenuItem" or not row["label"] or not row["en"]:
            raise ValueError(f"{name}: missing menu label at row {index}")
        ref = row.get("shortcutRef")
        if ref is not None and ref not in shortcuts:
            raise ValueError(f"{name}: no panel shortcut {ref}")
        command = row["nativeCommand"]
        if row["submenu"]:
            child = f"{Path(name).stem}-{index}.png"
            if command is not None or not row.get("arrow"):
                raise ValueError(f"{name}: invalid submenu at row {index}")
            if row["enabled"] and child not in siblings:
                raise ValueError(f"{name}: missing layout for {child}")
        elif not isinstance(command, int) or (row.get("arrow") and row["enabled"]):
            raise ValueError(f"{name}: invalid command at row {index}")
        elif row["enabled"]:
            commands.add(command)
    return commands


def check_dropdown(view):
    """Check native list rows without requiring the highlight to fit a row."""
    name = view["screenshot"]
    selected = 0
    width, height = view["sizePx"]
    for index, row in enumerate(view["controls"]):
        if row["kind"] == "ListItem":
            if not row.get("label") or not row.get("en") or type(row.get("selected")) is not bool:
                raise ValueError(f"{name}: incomplete item {index}")
        elif row["kind"] != "Separator" or "selected" in row:
            raise ValueError(f"{name}: unexpected row {index}")
        selected += int(row.get("selected", False))
        if "highlightRect" in row and not row.get("selected"):
            raise ValueError(f"{name}: highlight on unselected row {index}")
        for key in ("rect", "highlightRect"):
            if key in row:
                x, y, w, h = (round(n * 144 / 96) for n in row[key])
                if min(x, y) < 0 or min(w, h) <= 0 or x + w > width or y + h > height:
                    raise ValueError(f"{name}: {key} outside dropdown at {index}")
    if selected > 1:
        raise ValueError(f"{name}: multiple selected rows in a combo box")


def check_track(image, track, name):
    """Both ends share a row pattern. A thumb may interrupt its interior."""
    from PIL import Image, ImageChops

    x, y, w, h = (round(n * 144 / 96) for n in track["rect"])
    rail = image.crop((x, y, x + w, y + h)).convert("RGB")
    edge = rail.crop((0, 0, 1, h))
    colors = ["#%02X%02X%02X" % edge.getpixel((0, j)) for j in range(h)]
    if list(dict.fromkeys(colors)) != track["colors"]:
        raise ValueError(f"{name}: wrong track colors at {x}, {y}")
    reference = edge.resize(rail.size, Image.Resampling.NEAREST)
    gap = ImageChops.difference(rail, reference).getbbox()
    if gap and (gap[0] == 0 or gap[2] == w or gap[2] - gap[0] > 17):
        raise ValueError(f"{name}: review track ends and thumb at {x}, {y}")


def verify(root, shots):
    count = states = rects = 0
    seen = set()
    folder = root / "interaction"
    records = sorted(folder.glob("*.json"))
    if {p.stem for p in records} != {p.stem for p in folder.glob("*.md")}:
        raise ValueError("Different Markdown and JSON record sets")
    images = set()
    shortcuts = json.loads((root / "shortcuts.json").read_text(encoding="utf-8"))
    panel_shortcuts = {row["id"] for row in shortcuts["panels"]}
    case_ids = set()
    sources = []
    menus = {}
    for path in records:
        doc = json.loads(path.read_text(encoding="utf-8"))
        text = path.with_suffix(".md").read_text(encoding="utf-8")
        recorded = re.search(r"实测 (\d+) 条", text.partition("\n\n")[2].partition("\n\n")[0])
        if recorded and int(recorded[1]) != len(doc["cases"]):
            raise ValueError(f"{path.name}: case count differs from Markdown")
        count += 1
        for case in doc["cases"]:
            case_ids.add(case["id"])
            if "sourceCase" in case:
                sources.append(case)
            if case["id"] not in text:
                raise ValueError(f"{path.name}: case missing in Markdown: {case['id']}")
        for name in screenshots(doc):
            if not name.endswith(".png") or "/" in name or "\\" in name or ":" in name:
                raise ValueError(f"{path.name}: invalid screenshot name")
            images.add(name)
        layouts = doc.get("layout", [])
        siblings = {view["screenshot"] for view in layouts}
        for view in layouts:
            name = view["screenshot"]
            if name in seen:
                raise ValueError(f"Duplicate measurement: {name}")
            seen.add(name)
            if name.startswith("popup-"):
                menus[view["case"]] = check_panel_menu(view, siblings, panel_shortcuts)
            if name.startswith("panel-choice-"):
                check_dropdown(view)
            if "menuItems" in view:
                items = view["menuItems"]
                if view["controls"] or len(items) != len(view["ink"]):
                    raise ValueError(f"{name}: expected visible menu bounds only")
                for i, (item, ink) in enumerate(zip(items, view["ink"])):
                    if ink["index"] != i or item["kind"] not in {"Separator", "MenuItem"}:
                        raise ValueError(f"{name}: invalid menu row {i}")
                    if item["kind"] == "MenuItem" and not (
                        item.get("label") and item.get("en")
                        and type(item.get("enabled")) is bool and type(item.get("checked")) is bool
                    ):
                        raise ValueError(f"{name}: incomplete menu row {i}")
            raw = view["sizePx"]
            if len(raw) != 2 or any(type(v) is not int or v < 1 for v in raw):
                raise ValueError(f"{name}: invalid physical size")
            if shots:
                from PIL import Image
                with Image.open(shots / name) as image:
                    if list(image.size) != raw:
                        raise ValueError(f"{name}: image and window sizes differ")
                    for track in view.get("tracks", []):
                        if "colors" in track:
                            check_track(image, track, name)
                    if "menuItems" in view:
                        from menu_ink import measure_menu_ink
                        if measure_menu_ink(image, view["menuItems"]) != view["ink"]:
                            raise ValueError(f"{name}: painted menu rows differ")
            if [round(v * 96 / 144, 2) for v in raw] != view["size"]:
                raise ValueError(f"{name}: incorrect 144 DPI conversion")
            for key in ("controls", "native", "ink", "tracks", "options", "containers"):
                for item in view.get(key, []):
                    _, _, width, height = item["rect"]
                    if width <= 0 or height <= 0:
                        raise ValueError(f"{name}: empty {key} rectangle")
                    rects += 1
            states += 1
    for case in sources:
        source = case["sourceCase"]
        if source not in case_ids:
            raise ValueError(f"{case['id']}: missing source case {source}")
        if "nativeCommand" in case and case["nativeCommand"] not in menus.get(source, ()):
            raise ValueError(f"{case['id']}: no enabled command in {source}")
    if shots:
        missing = sorted(name for name in images if not (shots / name).is_file())
        if missing:
            raise ValueError(f"Missing local screenshots: {missing}")
    print(f"{count} document pairs, {states} measured layouts, {rects} rectangles, "
          f"{len(images)} referenced screenshots")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--shots", type=Path)
    args = parser.parse_args()
    verify(args.root, args.shots)
