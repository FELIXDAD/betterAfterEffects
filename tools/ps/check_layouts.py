"""Check measured geometry. Screenshots, when available, stay outside the repository."""
import argparse
import json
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


def verify(root, shots):
    count = states = rects = 0
    seen = set()
    folder = root / "interaction"
    records = sorted(folder.glob("*.json"))
    if {p.stem for p in records} != {p.stem for p in folder.glob("*.md")}:
        raise ValueError("Different Markdown and JSON record sets")
    images = set()
    for path in records:
        doc = json.loads(path.read_text(encoding="utf-8"))
        text = path.with_suffix(".md").read_text(encoding="utf-8")
        count += 1
        for case in doc["cases"]:
            if case["id"] not in text:
                raise ValueError(f"{path.name}: case missing in Markdown: {case['id']}")
        for name in screenshots(doc):
            if not name.endswith(".png") or "/" in name or "\\" in name or ":" in name:
                raise ValueError(f"{path.name}: invalid screenshot name")
            images.add(name)
        for view in doc.get("layout", []):
            name = view["screenshot"]
            if name in seen:
                raise ValueError(f"Duplicate measurement: {name}")
            seen.add(name)
            raw = view["sizePx"]
            if len(raw) != 2 or any(type(v) is not int or v < 1 for v in raw):
                raise ValueError(f"{name}: invalid physical size")
            if shots:
                from PIL import Image
                with Image.open(shots / name) as image:
                    if list(image.size) != raw:
                        raise ValueError(f"{name}: image and window sizes differ")
            if [round(v * 96 / 144, 2) for v in raw] != view["size"]:
                raise ValueError(f"{name}: incorrect 144 DPI conversion")
            for key in ("controls", "native", "ink", "tracks", "options", "containers"):
                for item in view.get(key, []):
                    _, _, width, height = item["rect"]
                    if width <= 0 or height <= 0:
                        raise ValueError(f"{name}: empty {key} rectangle")
                    rects += 1
            states += 1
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
