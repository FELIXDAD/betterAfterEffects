"""Write the layered PSD build_t29.jsx imports into After Effects.

usage: python3 build_t29_psd.py <out.psd>

64 x 48, 8-bit RGB, three layers (bottom to top): "red" filling the
canvas, "green box" (a 24 x 24 square at 16, 8, so its own size differs
from the canvas) inside the group "group", "blue bar" (64 x 8 at the
bottom, half transparent); Photoshop's layer ids 37, 50, 99 (not their
order). The group's two records count among the layers (index).
Raw (uncompressed) channels; the merged image is the three composited.
"""
import sys
from struct import pack

W, H = 64, 48


def layer(name, top, left, bottom, right, rgba, layer_id, section=None):
    """A layer record and its channel data: a solid colour in its bounds;
    `layer_id` is Photoshop's (the `lyid` block); `section` makes it a
    group's record (1: the group, 3: the divider closing it)."""
    w, h = right - left, bottom - top
    planes = [bytes([c]) * (w * h) for c in rgba]
    channels = [(-1, planes[3]), (0, planes[0]), (1, planes[1]), (2, planes[2])]
    data = [pack(">H", 0) + p for _, p in channels]
    record = pack(">iiiiH", top, left, bottom, right, len(channels))
    record += b"".join(pack(">hI", cid, len(d)) for (cid, _), d in zip(channels, data))
    raw_name = name.encode("latin-1")
    pascal = bytes([len(raw_name)]) + raw_name
    pascal += bytes(-len(pascal) % 4)
    extra = pack(">I", 0) + pack(">I", 0) + pascal
    extra += b"8BIMlyid" + pack(">II", 4, layer_id)
    if section is not None:
        extra += b"8BIMlsct" + pack(">II", 4, section)
    record += b"8BIMnorm" + bytes([255, 0, 0, 0]) + pack(">I", len(extra)) + extra
    return record, b"".join(data)


def main(out):
    layers = [
        layer("red", 0, 0, H, W, (220, 40, 40, 255), 37),
        layer("</Layer group>", 0, 0, 0, 0, (0, 0, 0, 0), 60, section=3),
        layer("green box", 8, 16, 32, 40, (40, 200, 60, 255), 50),
        layer("group", 0, 0, 0, 0, (0, 0, 0, 0), 61, section=1),
        layer("blue bar", 40, 0, 48, 64, (40, 60, 220, 128), 99),
    ]
    info = pack(">h", -len(layers))  # negative: the first alpha is transparency
    info += b"".join(r for r, _ in layers) + b"".join(d for _, d in layers)
    info += bytes(-len(info) % 2)
    layer_info = pack(">I", len(info)) + info
    section = layer_info + pack(">I", 0)  # no global mask
    # The merged image (what the three show together).
    red, green, blue = [[0] * (W * H) for _ in range(3)]
    for y in range(H):
        for x in range(W):
            r, g, b = 220, 40, 40
            if 16 <= x < 40 and 8 <= y < 32:
                r, g, b = 40, 200, 60
            if y >= 40:
                a = 128 / 255
                r, g, b = (round(r * (1 - a) + 40 * a), round(g * (1 - a) + 60 * a), round(b * (1 - a) + 220 * a))
            i = y * W + x
            red[i], green[i], blue[i] = r, g, b
    merged = pack(">H", 0) + bytes(red) + bytes(green) + bytes(blue)
    header = b"8BPS" + pack(">H6xHIIHH", 1, 3, H, W, 8, 3)
    psd = header + pack(">I", 0) + pack(">I", 0) + pack(">I", len(section)) + section + merged
    with open(out, "wb") as f:
        f.write(psd)


if __name__ == "__main__":
    main(sys.argv[1])
