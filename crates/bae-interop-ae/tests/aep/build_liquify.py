"""Puts a mesh into build_liquify.jsx's project, as a brush would push it: what no script can set.
After Effects then saves it again (tools/ae/aep_resave), so that liquify.aep is as it writes it.

    build_liquify.py <the script's project> <out.aep>
"""
import math
import struct
import sys

from build_lumetri import data_of, effects, opened, save

LAYERS = 4
SIZE = (150, 110)


def pushed(at, by, radius):
    """The nodes (every 4 pixels) moved by `by` around `at`, less and less out to `radius`."""
    nodes = []
    for y in range(SIZE[1] // 4 + 1):
        for x in range(SIZE[0] // 4 + 1):
            far = math.hypot(4 * x - at[0], 4 * y - at[1]) / radius
            if far < 1:
                weight = (1 - far * far) ** 2
                nodes.append((by[0] * weight, by[1] * weight, x, y))
    right, bottom = (4 * max(n[i] for n in nodes) for i in (2, 3))
    head = struct.pack(">7I", 0x0D0D, 0x30000, 52, 0, 0, len(nodes), 0)
    head += struct.pack(">2f4f", *at, 0, right, 0, bottom)
    return head + b"".join(struct.pack(">2f2H", *n) for n in nodes)


source, out = sys.argv[1:]
data, top = opened(source)
fx = effects(top, b"ADBE LIQUIFY")[-LAYERS:]
for layer, at, by, radius in [(1, (60, 50), (-18, 11), 42), (2, (90, 60), (15, 15), 50), (3, (75, 55), (0, -24), 55)]:
    data_of(fx[layer], 14, b"ADBE LIQUIFY").data = pushed(at, by, radius)
save(out, data, top)
