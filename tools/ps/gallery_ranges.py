"""Verify Filter Gallery slider captures against the reviewed control inventory."""
import argparse
import json
from pathlib import Path

from PIL import Image

from measure import ink_bounds


def scale(values):
    return [round(v * 96 / 144, 2) for v in values]


def endpoint_view(shots, name, values, side):
    # The capture covers the right-hand controls, excluding artwork and thumbnail tiles.
    image = Image.open(shots / name).convert("RGB")
    left, top = 3415, 160
    if image.size != (402, max(r["y"] for r in values) + 45 - top):
        raise ValueError(f"Unexpected crop: {name}")
    ink = []
    for row in values:
        y = row["y"] - top
        # Even a small shortfall in travel can change a value on a long scale.
        xs = [x for x in range(16, 383) if min(image.getpixel((x, y + 2))) >= 185]
        rail = [x for x in range(16, 383) if image.getpixel((x, y + 2)) == (87, 87, 87)]
        if len(xs) != 12 or xs[-1] - xs[0] != 11 or len(rail) < 280:
            raise ValueError(f"Missing thumb or rail: {name} at y={y}")
        expected = 52.5 if side == "low" else 352.5
        if (xs[0] + xs[-1]) / 2 != expected:
            raise ValueError(f"Missing endpoint marker: {name} at y={y}")
        bounds = ink_bounds(image, (30, y - 9, 374, y + 12), 144)
        ink.append(dict(label=row["label"], rect=bounds, thumbX=scale([xs[0], xs[-1] + 1])))
    return dict(screenshot=name, originPx=[left, top], sizePx=list(image.size),
                size=scale(image.size), side=side, ink=ink)


def measure(source, captures, shots):
    rows, views = [], []
    for original in source["layout"]:
        stem = Path(original["screenshot"]).stem
        repeat = (captures / f"confirm-{stem}.json").exists()
        tag = ("confirm-" if repeat else "limits-") + stem
        sample = json.loads((captures / (tag + ".json")).read_text(encoding="utf-8"))
        if sample["name"] != original["filterName"]:
            raise ValueError(f"Filter label mismatch: {tag}")
        values = sample["rows"]
        fields = [f for f in original["fields"] if f["kind"] == "slider"]
        images = {}
        for side in ("low", "high"):
            name = f"{tag}-{side}.png"
            images[side] = dict(screenshot=name)
            views.append(endpoint_view(shots, name, values, side))
        for field, raw in zip(fields, values, strict=True):
            if (field["label"] != raw["label"] or field["display"] != raw["before"]
                    or raw["low"] != raw["lowEnd"]
                    or raw["high"] != raw["highEnd"]):
                raise ValueError(f"Label mismatch or coupled field: {tag}")
            low, high = int(raw["low"]), int(raw["high"])
            current = int(raw["before"])
            if not low <= current <= high or low == high:
                raise ValueError(f"Invalid slider values: {tag}")
            ident = original["filterId"]
            bounds = dict(filterId=ident, label=field["label"], unit=field.get("unit"),
                          minimum=low, maximum=high, method="slider")
            rows.append(dict(filter=original["filterName"], filterRange=bounds,
                             current=current, yPx=raw["y"], images=images,
                             rightStartPx=sample["rightStartPx"]))
    return rows, views


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path)
    parser.add_argument("captures", type=Path)
    parser.add_argument("shots", type=Path)
    args = parser.parse_args()
    reference = json.loads(args.source.read_text(encoding="utf-8"))
    measured, layouts = measure(reference, args.captures, args.shots)
    print(f"{len(measured)} sliders, {len(layouts)} endpoint layouts")
