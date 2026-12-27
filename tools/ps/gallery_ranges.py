"""Verify Filter Gallery slider captures against the reviewed control inventory."""
import argparse
import json
from pathlib import Path

from PIL import Image

from measure import ink_bounds


def scale(values):
    return [round(v * 96 / 144, 2) for v in values]


def selected_tile(image, label, en):
    """Locate the entire selection independently of the recorded click position."""
    if image.size != (834, 2082):
        raise ValueError("Expected the two right columns of the gallery at 144 DPI")
    hits = []
    for left in (13, 136, 259):
        ys = [y for y in range(58, 810) if image.getpixel((left + 1, y)) == (71, 71, 71)]
        if ys:
            top, bottom = ys[0], ys[-1] + 1
            if bottom - top not in (106, 107) or len(ys) != bottom - top:
                raise ValueError(f"Unexpected selection height for {label}")
            if image.crop((left, bottom - 1, left + 123, bottom)).getcolors(1) != [
                (123, (71, 71, 71))
            ]:
                raise ValueError(f"Unexpected selection width for {label}")
            hits.append((left, top, left + 123, bottom))
    if len(hits) != 1:
        raise ValueError(f"Expected one selected tile for {label}")
    x, y, end_x, end_y = hits[0]
    preview = ink_bounds(image, (x, y, end_x, y + 65), 144, background=71)
    caption = ink_bounds(image, (x, y + 65, end_x, end_y), 144, background=71)
    if not caption or not preview or preview[2:] != [64, 42]:
        raise ValueError(f"Missing preview or caption for {label}")
    return [
        dict(label="选中格", en="Selected Tile", background="#474747",
             rect=scale([x, y, end_x - x, end_y - y])),
        dict(label="缩览图", en="Preview", rect=preview),
        dict(label=label, en=en, rect=caption),
    ]


def initial_thumb(image, track):
    """Measure the full visible thumb, including its antialiased edges."""
    y = round(track["rect"][1] * 144 / 96)
    left, top = 445, y - 10
    red = image.crop((left, top, 786, y + 16)).getchannel("R")
    bounds = red.point([255 if v > 96 else 0 for v in range(256)]).getbbox()
    if not bounds:
        raise ValueError(f"Missing thumb on {track['label']}")
    x0, y0, x1, y1 = bounds
    return scale([left + x0, top + y0, x1 - x0, y1 - y0])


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
