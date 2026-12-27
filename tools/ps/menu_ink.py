"""Measure the painted rows of an unhighlighted light menu without a native row map."""

from PIL import Image, ImageChops


def painted_rows(image):
    """Return physical bounds and colors. The outer frame never belongs to a row."""
    rgb = image.convert("RGB")
    delta = ImageChops.difference(rgb, Image.new("RGB", rgb.size, (240, 240, 240)))
    mask = delta.point([255 if n >= 10 else 0 for n in range(256)] * 3)
    mask = mask.crop((1, 1, rgb.width - 1, rgb.height - 1))
    start = None
    for y, present in enumerate([*mask.getprojection()[1], 0]):
        if present and start is None:
            start = y
        if not present and start is not None:
            left, _, right, _ = mask.crop((0, start, mask.width, y)).getbbox()
            box = (left + 1, start + 1, right + 1, y + 1)
            region = rgb.crop(box)
            colors = region.getcolors(region.width * region.height)
            color = min(rgb for _, rgb in colors if rgb[0] == rgb[1] == rgb[2])
            yield (left + 1, start + 1, right - left, y - start), color
            start = None


def measure_menu_ink(image, items):
    """Pair one visible line with each reviewed item, including separators."""
    rows = []
    for index, (item, (bounds, color)) in enumerate(zip(items, painted_rows(image), strict=True)):
        separator = item["kind"] == "Separator"
        if separator != (bounds[3] <= 2):
            raise ValueError(f"Unexpected separator or label at row {index}")
        expected = 192 if separator else 0 if item["enabled"] else 109
        if color != (expected,) * 3:
            raise ValueError(f"Menu color and state disagree at row {index}")
        rows.append(dict(index=index, rect=[round(n * 96 / 144, 2) for n in bounds],
                         darkestGray="#%02X%02X%02X" % color))
    return rows
