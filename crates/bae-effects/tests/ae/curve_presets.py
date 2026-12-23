"""Presets for the Curves cases whose curves no script can set in After Effects.

    python3 crates/bae-effects/tests/ae/curve_presets.py [folder]

For every case with "preset": "{ROOT}/..." writes that file: After Effects' own
preset "Contrast - luminance" with the case's `points` in place of its curve.
Run it before `render_cases.jsx`; `folder` is the one that script works in.
"""
import json
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = sys.argv[1] if len(sys.argv) > 1 else "/private/tmp/bae-07-ae"
PRESET = "Image - Creative/Contrast - luminance.ffx"
CHANNELS, LENGTH = 5, 1644


def table(points):
    """The 256 levels of a natural cubic spline through 0-255 `points`, flat
    outside them: `curve` of bae-interop-ae's `streams.rs`."""
    p, n = [(x / 255, y / 255) for x, y in points], len(points)
    second, rhs, levels = [0.0] * n, [0.0] * n, []
    for i in range(1, n - 1):
        (x0, y0), (x, y), (x1, y1) = p[i - 1 : i + 2]
        t = (x - x0) / (x1 - x0)
        den = t * second[i - 1] + 2
        second[i] = (t - 1) / den
        rhs[i] = (6 * ((y1 - y) / (x1 - x) - (y - y0) / (x - x0)) / (x1 - x0) - t * rhs[i - 1]) / den
    for i in reversed(range(n - 1)):
        second[i] = second[i] * second[i + 1] + rhs[i]
    for k in range(256):
        x = k / 255
        i = max([j for j in range(n) if p[j][0] <= x], default=0)
        y = p[i][1]
        if i + 1 < n and x > p[i][0]:
            dx = p[i + 1][0] - p[i][0]
            v = (x - p[i][0]) / dx
            u = 1 - v
            y = u * y + v * p[i + 1][1] + ((u**3 - u) * second[i] + (v**3 - v) * second[i + 1]) * dx * dx / 6
        levels.append(round(min(max(y, 0), 1) * 255))
    return bytes(levels)


def curves(points):
    """The effect's data: a table per channel (which AE draws with in 8 bpc),
    then the points (which it draws with in 16 and 32 bpc)."""
    by_channel = [[] for _ in range(CHANNELS)]
    for channel, x, y in zip(points[::3], points[1::3], points[2::3]):
        by_channel[int(channel)].append((round(x * 255), round(y * 255)))
    by_channel = [sorted(p) or [(0, 0), (255, 255)] for p in by_channel]
    data = bytes([0, 1, 0, 1]) + b"".join(map(table, by_channel))
    for p in by_channel:
        data += b"".join(struct.pack(">HH", *v) for v in p).ljust(64, b"\0")
        data += struct.pack(">Ii", len(p), -1)
    assert len(data) == LENGTH
    return data


def main():
    app = os.environ.get("AE_APP_DIR", "/Applications/Adobe After Effects 2026")
    source = open(os.path.join(app, "Presets", PRESET), "rb").read()
    head = b"aRbp" + struct.pack(">I", LENGTH)
    for case in json.load(open(os.path.join(HERE, "cases.json")))["cases"]:
        if not case.get("preset", "").startswith("{ROOT}/"):
            continue
        out, at = bytearray(source), source.find(head)
        assert at >= 0, "the preset has no curve"
        while at >= 0:
            out[at + 8 : at + 8 + LENGTH] = curves(case["points"]["1"])
            at = source.find(head, at + 8)
        path = case["preset"].replace("{ROOT}", ROOT)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        open(path, "wb").write(out)
        print(path)


if __name__ == "__main__":
    main()
