"""Read Photoshop's stored composite planes without a preview renderer or 8-bit conversion."""
import csv
import json
import sys
from pathlib import Path

import numpy as np
from psd_tools.psd import PSD


def pixels(path):
    with path.open("rb") as f:
        doc = PSD.read(f)
    h = doc.header
    dtype = {8: "u1", 16: ">u2", 32: ">f4"}[h.depth]
    buf = doc.image_data.get_data(h, split=False)
    return np.frombuffer(buf, dtype).reshape(h.channels, h.height, h.width)


def save(path, header, rows):
    with path.open("w", encoding="utf8", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(header)
        writer.writerows(rows)
    assert path.stat().st_size < 1_000_000


def brushes(local, output):
    states = {}
    for line in (local / "brush-states.txt").read_text("utf-8-sig").splitlines():
        tag, descriptor = line.split("\t")
        states[tag] = json.loads(descriptor)["currentToolOptions"]
    assert len(states) == 48
    switches = ("useTipDynamics", "useScatter", "useTexture", "useColorDynamics", "usePaintDynamics",
                "useBrushPose", "noise", "wetEdges", "repeat", "smoothing", "protectTexture")
    dots, lines, centers = [], [], []
    for tag, options in states.items():
        kind, *values = tag.split("-")
        depth, size, hardness = map(int, values)
        tip = options["brush"]
        assert tip["_obj"] == "computedBrush" and tip["roundness"]["_value"] == 100
        assert (tip["diameter"]["_value"], tip["hardness"]["_value"]) == (size, hardness)
        assert (options["flow"], tip["spacing"]["_value"]) == ((10,25) if kind == "line" else (100,400))
        assert not any(options[k] for k in switches)
        assert not options["dualBrush"]["useDualBrush"]
        assert all(options["foregroundColor"][k] == 0 for k in ("red","grain","blue"))
        assert options["opacity"] == 100 and options["mode"]["_value"] == "normal"
        rgb = pixels(local / (tag + ".psd"))
        assert rgb.shape[0] == 3 and np.array_equal(rgb[0], rgb[1]) and np.array_equal(rgb[0], rgb[2])
        a = rgb[0]
        center = size + 32
        peak = (1 << depth) - 1
        assert a.shape[0] == 2 * center + 1
        assert (a[[0, -1], :] == peak).all() and (a[:, [0, -1]] == peak).all()
        key = (depth, size, hardness)
        if kind == "dot":
            for i in range(center+1):
                dots.append((*key, i, a[center, center+i], a[center, center-i],
                             a[center+i, center], a[center-i, center]))
            changed = np.flatnonzero(a[center, center:] < peak)
            centers.append((*key, a[center, center], a[center, center+size//2], changed[-1]))
        else:
            assert a.shape[1] == 2 * center + 1 + 4 * size
            for i, value in enumerate(a[center]):
                lines.append((*key, i-center, value))
    save(output / "brush-dot.csv", ["bits","diameter","hardness","r","right","left","down","up"], dots)
    save(output / "brush-line.csv", ["bits","diameter","hardness","x","value"], lines)
    columns = ("r", "h0", "h10", "h20", "h30", "h40", "h50", "h60", "h70", "h80", "h90", "h100")
    scan = {(h, r): (a, b, c, d) for bits, size, h, r, a, b, c, d in dots if bits == 16 and size == 500}
    assert all(len(set(v)) == 1 for v in scan.values())
    save(output / "brush-hardness.csv", columns,
         [[r] + [scan[h, r][0] for h in range(0,101,10)] for r in range(533)])
    print(len(dots), len(lines))
    for row in centers:
        print(*(int(v) for v in row))


if __name__ == "__main__":
    brushes(Path(sys.argv[1]), Path(sys.argv[2]))
